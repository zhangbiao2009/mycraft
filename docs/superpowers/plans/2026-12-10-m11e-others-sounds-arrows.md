# M11e Others' Sounds and Arrows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every player hears the others' footsteps, hurts, deaths and sword swings at where they are drawn, and sees the others' arrows fly and stick.

**Architecture:** Footsteps and hurts come from comparing each other player's shown state (now − 0.1 s) frame to frame, with the same rules as one's own (`sound::footstep`, `sound::hurt_sound`); `PlayerState` gains `on_ground` and `health`. Swings and shots are discrete "acts" sent through the host (`ToHost::Act`, `ToGuest::Act`), queued by the receiver in `net::acts::Acts` and done at display time; a shot spawns a cosmetic arrow in a second `Arrows` that sticks in blocks and vanishes on a drawn standing mob without hurting it.

**Tech Stack:** Rust, glam, serde + postcard (no new dependencies).

**Spec:** voxel-game-spec.md — section 6 "- **别人的声音和箭（M11e）**：" and "### M11e：联机：收尾（别人的声音和箭）".

## Global Constraints

- Explanatory Chinese comments; English logs and panics; no new dependencies.
- The game loop never blocks on the network; nothing from the network may panic the game.
- Enum variants on the wire are only appended; `NET_VERSION` = 5.
- Playing alone behaves exactly as before (same sounds, same logs); one's own sounds stay non-positional.
- Acts more than 0.5 s older than the display time are dropped; a receiver keeps at most 0.6 s of acts.
- Draw from the network is clamped to 0..=1; non-finite numbers or a zero-length look are ignored.

## Review Focus

- **A broken peer sends NaN, infinite or zero-length numbers in an act**: ignored, no panic, no NaN arrow. Test: `bad_numbers_are_ignored` (Task 2).
- **The host's window is hidden for minutes while guests swing and shoot**: no burst of sounds or arrows on return, queue stays small. Tests: `a_stale_act_is_dropped`, `old_acts_are_not_kept_while_nobody_takes_them` (Task 2).
- **A player first appears (joins, or the guest first sees the list)**: no footstep or hurt burst from comparing against nothing. Test: `the_first_shown_state_is_only_remembered` (Task 1).
- **A player respawns (health 0 → 20, teleported)**: silent. Test: `healing_or_respawning_is_silent` (Task 1).
- **A guest's own acts are not echoed back to it** (it would hear its own swing twice). Test: `a_guest_does_not_get_its_own_act_back` (Task 2).

---

### Task 1: Hear the others walk, get hurt and die

**Files:** Modify `src/sound/mod.rs`, `src/net/protocol.rs`, `src/net/track.rs`, `src/net/mod.rs`, `src/app.rs` (and every test that builds a `PlayerState`).

**Interfaces:**
- Produces: `PlayerState { .., on_ground: bool, health: u32 }` (appended fields); `NET_VERSION = 5`; `sound::hurt_sound(before: u32, now: u32) -> Option<Sound>` (points instead of `&Health`); `Track::noises(&mut self, now: Instant) -> Vec<(Sound, Vec3)>`; `Session::others_noises(&mut self, now: Instant) -> Vec<(Sound, Vec3)>`.

- [ ] Step 1: Failing tests in `track.rs`:
  - `a_step_sounds_when_the_shown_walk_crosses_a_stride` — states walked 0.0 and 1.0 (on ground, vulnerable) 50 ms apart; `noises` at shown 0 ms → `[]`, at shown 30 ms (walked 0.6) → `[(Step, feet)]`;
  - `no_step_while_flying_or_dead` (`vulnerable: false`) and `no_step_in_the_air` (`on_ground: false`) → `[]`;
  - `a_landing_sounds_a_step` — `on_ground` false then true, walked unchanged → `[(Step, ..)]` once the shown time reaches the second state;
  - `losing_health_sounds_hurt_at_the_eye` — health 20 → 15 → `[(Hurt, player::eye_above_feet(feet))]`; `dropping_to_zero_sounds_death_only` → `[(Death, ..)]`;
  - `healing_or_respawning_is_silent` — 0 → 20 → `[]`;
  - `the_first_shown_state_is_only_remembered` — first call on a track whose state is already hurt and mid-stride → `[]`.
  - `sound/mod.rs`: existing `hurt_sound` tests take points.
- [ ] Step 2: `cargo test` → fail (no `noises`, no fields).
- [ ] Step 3: Implement. `between` takes `on_ground` and `health` from `a`. `Track` keeps `heard: Option<PlayerState>` (last shown state used for sounds); `noises` compares it with `shown(now)`: footstep when `after.vulnerable && sound::footstep(Stride of before, Stride of after)` at `after.feet`; hurt via `hurt_sound(before.health, after.health)` at `eye_above_feet(after.feet)`. `Session::others_noises` collects over the host's seats and the guest's list (mutable).
- [ ] Step 4: App: `PlayerState` gets `on_ground: self.player.body().on_ground()` and `health: self.player.health().points()`; `hurt_sound(before.points(), now.points())`; each frame after receiving, `for (sound, at) in self.session.others_noises(now) { self.audio.play_at(sound, at) }`.
- [ ] Step 5: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` → clean; commit "M11e: hear the others walk, get hurt and die".

### Task 2: Acts on the wire

**Files:** Create `src/net/acts.rs`; modify `src/net/protocol.rs`, `src/net/mod.rs`, `src/mobs/remote.rs` (`STALE` becomes `pub(crate)`).

**Interfaces:**
- Produces: `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub enum Act { Swing { eye: Vec3 }, Shot { eye: Vec3, look: Vec3, draw: f32 } }` in `protocol.rs`; `Act::checked(self) -> Option<Act>`; `ToHost::Act(Act)` and `ToGuest::Act { by: u8, act: Act }` (appended); `net::acts::Acts` with `push(&mut self, at: Instant, by: u8, act: Act)` and `take(&mut self, now: Instant) -> Vec<(u8, Act)>`; `Session::act(&self, act: Act)`; `Session::take_acts(&mut self, now: Instant) -> Vec<(u8, Act)>`.

- [ ] Step 1: Failing tests:
  - `acts.rs`: `an_act_comes_out_at_display_time` (pushed at t; `take(t + 99 ms)` → `[]`, `take(t + 100 ms)` → `[(1, act)]`, then `[]`); `a_stale_act_is_dropped` (`take(t + 601 ms)` → `[]`); `bad_numbers_are_ignored` (NaN eye, infinite look, zero look, NaN draw → nothing queued); `an_overfull_draw_is_full` (draw 7.0 → 1.0, −1.0 → 0.0, look normalised); `old_acts_are_not_kept_while_nobody_takes_them` (push 100 acts 50 ms apart → queue holds only those within 0.6 s of the newest).
  - `protocol.rs`: round-trip `ToHost::Act`, `ToGuest::Act`.
  - `net/mod.rs`: `a_guest_s_act_reaches_the_host_and_the_other_guest` (`two_guests()`; guest 1 acts → host `take_acts` and guest 2 `take_acts` give `(1, act)` after `DELAY`); `the_host_s_act_reaches_every_guest` (`(0, act)`); `a_guest_does_not_get_its_own_act_back`; `acting_alone_does_nothing`.
- [ ] Step 2: run → fail. Step 3: implement (`Acts::push` calls `checked`, then drops entries older than 600 ms before `at`; `take` drops entries before `now − DELAY − STALE`, returns those at or before `now − DELAY`). The host relays in `poll` after draining all seats, to every seat but the sender. Step 4: `cargo test` → pass; clippy, fmt; commit "M11e: acts on the wire".

### Task 3: See and hear the others' swings and arrows

**Files:** Modify `src/mobs/mod.rs`, `src/net/mod.rs`, `src/arrows.rs` (docs), `src/app.rs`.

**Interfaces:**
- Consumes: `Act`, `Session::act`, `Session::take_acts` (Task 2); `Remote::aim` (M11d).
- Produces: `Mobs::touches(&self, from: Vec3, dir: Vec3, reach: f32) -> bool` (a standing mob on the segment; no damage, no event); `Session::arrow_touches(&self, now, mobs: &Mobs, from, dir, reach) -> bool` (guest: `Remote::aim`; others: `Mobs::touches`); `App::their_arrows: Arrows`.

- [ ] Step 1: Failing tests: `touching_a_mob_does_not_hurt_it` (true, health 20, no `Struck` in the next `update`), `a_falling_mob_is_not_touched`; `net`: `a_guest_s_arrow_touches_the_mobs_it_draws` (guest from `guest_sees_a_mudling` → true toward the mudling, false away).
- [ ] Step 2–4: run → fail; implement; pass.
- [ ] Step 5: App: pressing left with the sword sends `Act::Swing { eye }`; a shot sends `Act::Shot { eye, look, draw }`. Each frame `take_acts(now)`: `Swing` → `play_at(Sound::Swing, eye)`; `Shot` → `their_arrows.shoot(eye, look, draw)` and `play_at(Sound::Shoot, eye)`. Physics step: `their_arrows.update(is_solid, |from, dir, reach, _| session.arrow_touches(now, &mobs, from, dir, reach), dt)`; `Stuck { at }` → `ArrowStick` at `at`; `HitMob` → nothing. Draw `their_arrows` with the others. Fix the `arrows.rs` doc that names `Session::shoot` (now `Session::arrow_hit`), mention others' arrows.
- [ ] Step 6: `cargo test`, clippy, fmt → clean; commit "M11e: see and hear the others' swings and arrows".

### Task 4: Docs

**Files:** `README.md`, `docs/notes/M11e.md` (Chinese).

- [ ] README: LAN bullets mention others' footsteps, hurt sounds, swings and arrows.
- [ ] Notes: how to try it; shown-state sounds (why compare frame to frame, why the first frame is silent); acts (why a message and not a state field, why at display time, why the host relays); others' arrows (cosmetic, who judges); smoke results; pitfalls.
- [ ] Commit "M11e: docs".
