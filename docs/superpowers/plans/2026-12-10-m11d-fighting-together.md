# M11d Fighting Together Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Guests hit the host's monsters with sword and bow, the host checks and applies the hits, everyone hears every hit, and monsters hurt guests.

**Architecture:** Every hit becomes an `Event::Struck { by, at, health }` recorded by `Mobs` and sent to guests with the mob frames; sounds, logs and kill counts come from that event on every machine. A guest judges its own hits against the mobs `Remote` draws, sends `ToHost::Strike`, and the host applies it through `Mobs::struck_by` after a reach check. Guests apply `Event::Hurt` events carrying their own id.

**Tech Stack:** Rust, glam, serde + postcard (no new dependencies).

**Spec:** voxel-game-spec.md — section 6 "- **一起打怪（M11d）**：" and "### M11d：联机：一起打怪".

## Global Constraints

- Explanatory Chinese comments; English logs and panics; no new dependencies.
- The game loop never blocks on the network; nothing from the network may panic the game.
- Enum variants on the wire are only appended; `NET_VERSION` = 4.
- Playing alone behaves as before: same sounds, same log lines (`Hit a mob, N health left`, `Arrow hit a mob, N health left`, `Killed a mob (K kills)`), same kill count.
- Slack for the host's sword reach check: 1.5 blocks over `SWORD_REACH`.

## Review Focus

- **A guest hits a mob that died or despawned on the host meanwhile**: ignored, no second kill, no panic. Test: `a_hit_on_a_falling_or_missing_mob_is_ignored` (Task 2).
- **Two players hit the same mob in one frame**: both apply in arrival order; exactly one kill event. Test: `two_hits_that_kill_report_one_kill` (Task 2).
- **A guest clicking during the sword cooldown**: nothing is sent. Test: `a_guest_swing_in_cooldown_sends_nothing` (Task 4).
- **A strike with a non-finite or huge direction from a broken guest**: no panic, no NaN mob positions. Test: `a_strike_with_a_bad_direction_is_ignored` (Task 2).
- **The guest loses the host mid-fight**: hits go to its own `Mobs` again. Wiring: `runs_mobs()` chooses the path (Task 5), smoke.

---

### Task 1: Hits become events

**Files:** Modify `src/mobs/mod.rs`, `src/arrows.rs`, `src/sound/mod.rs`, `src/app.rs`.

**Interfaces:**
- Produces: `Event::Struck { by: u8, at: Vec3, health: u32 }` (appended); `Swing::Hit` (no fields); `Mobs::swing(&mut self, by: u8, eye, look, reach, sword) -> Swing`; `Mobs::arrow_hit(&mut self, by: u8, from, dir, reach, draw) -> bool`; `Mobs` keeps `pending: Vec<Event>`, returned first by `update`; `Mobs::kills` removed; `Arrows::update(is_solid, hit_mob: impl FnMut(Vec3, Vec3, f32, f32) -> bool, dt)`; `ArrowEvent::HitMob { at }`; `sound::struck_sounds(by: u8, me: u8, health: u32) -> &'static [Sound]` replaces `hit_sounds`.

- [ ] Step 1: Failing tests — mobs: `a_sword_hit_is_reported_with_who_where_and_health` (swing by 2 → next `update` returns `Struck { by: 2, at: mob centre, health: 15 }` first), `an_arrow_hit_is_reported` (by 3); existing `Swing::Hit { health }` / `kills()` asserts read `Struck` events instead; sound: `struck_sounds(1, 0, 5) == [Hit]`, `(1, 0, 0) == [Hit, MobDeath]`, `(0, 0, 5) == []`, `(0, 0, 0) == [MobDeath]` (the hitter already heard `Hit` when it hit); arrows: closures return `bool`.
- [ ] Step 2: `cargo test` → the new tests fail to compile / fail.
- [ ] Step 3: Implement.
- [ ] Step 4: App — a sword or arrow hit plays `Sound::Hit` at once (at the mob for arrows: `HitMob { at }`; sword at the eye as today). `Event::Struck` plays `struck_sounds(by, me, health)` at `at`; own: `log_mob_hit("Hit a mob", ..)` and kill counted in `App::kills`; others: `Player {by} hit a mob, {health} health left`. (Arrows and swords both give `Struck`; own log line says `Hit a mob`.)
- [ ] Step 5: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` → clean; commit "M11d: hits become events".

### Task 2: The host applies others' hits

**Files:** Modify `src/mobs/mod.rs`.

**Interfaces:**
- Produces: `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub enum Hit { Sword, Arrow { draw: f32 } }`; `pub struct Strike { pub id: u32, pub hit: Hit, pub dir: Vec3 }` (same derives); `Mobs::struck_by(&mut self, by: u8, eye: Option<Vec3>, strike: Strike) -> bool`; `const STRIKE_SLACK: f32 = 1.5`.

- [ ] Step 1: Failing tests: `a_guest_sword_hit_within_reach_hurts_the_mob` (→ `true`, health 15, `Struck { by: 1, .. }` pending), `a_guest_sword_hit_out_of_reach_is_ignored` (eye 5.1 from the box → `false`, health 20), `a_guest_sword_hit_without_a_known_eye_is_ignored`, `a_hit_on_a_falling_or_missing_mob_is_ignored`, `a_guest_arrow_hit_is_not_range_checked`, `an_arrow_draw_over_full_counts_as_full` (draw 7.0 hurts like 1.0), `two_hits_that_kill_report_one_kill`, `a_strike_with_a_bad_direction_is_ignored` (NaN / zero `dir` → `false`).
- [ ] Step 2: run → fail. Step 3: implement (distance from the eye to the box: clamp the eye into the box; `dir` must be finite and non-zero, then normalised). Step 4: `cargo test` → pass; commit "M11d: the host applies others' hits".

### Task 3: The guest aims at what it sees

**Files:** Modify `src/mobs/remote.rs`.

**Interfaces:**
- Produces: `pub enum Aim { Standing(u32), Falling }`; `Remote::aim(&self, now, eye, look, reach) -> Option<Aim>` (nearest standing on the ray within reach; else `Falling` if only falling ones; else `None`), replacing `Remote::aimed`.

- [ ] Step 1: Failing tests: `a_swing_finds_the_first_standing_mob_within_reach`, `a_falling_mob_alone_on_the_ray_is_falling`, `a_standing_mob_behind_a_falling_one_is_aimed_at`.
- [ ] Step 2–4: run → fail; implement; pass; commit "M11d: the guest aims at what it sees".

### Task 4: Hits on the wire

**Files:** Modify `src/net/protocol.rs`, `src/net/mod.rs`.

**Interfaces:**
- Consumes: `Strike`, `Hit` (Task 2), `Remote::aim` (Task 3), `Sword::{ready, struck}`.
- Produces: `ToHost::Strike(Strike)` (appended); `NET_VERSION = 4`; `Session::swing(&self, now, eye, look, reach, sword: &mut Sword) -> Swing` (guest; others `Swing::Miss`); `Session::shoot(&self, now, from, dir, reach, draw) -> bool` (guest; others `false`); `Session::take_strikes(&mut self) -> Vec<(u8, Strike)>` (host; others empty); `Session::aimed_mob` removed.

- [ ] Step 1: Failing tests: `a_guest_swing_at_a_drawn_mob_reaches_the_host` (`take_strikes` == `[(1, Strike { id, hit: Sword, dir })]`), `a_guest_swing_in_cooldown_sends_nothing`, `a_guest_arrow_hit_reaches_the_host`, protocol round trip for `ToHost::Strike`.
- [ ] Step 2–4: run → fail; implement; pass; commit "M11d: hits on the wire".

### Task 5: The game fights together

**Files:** Modify `src/app.rs`, `README.md`; Create `docs/notes/M11d.md`.

- [ ] Step 1: Host: after `receive`, apply `take_strikes` through `struck_by` with the striker's eye (`feet + EYE_HEIGHT` from `remote_players`); log `Ignored a hit from player {by} on mob {id}` when refused.
- [ ] Step 2: Swing: `runs_mobs` → `mobs.swing(me, ..)`, else `session.swing(now, ..)`. Arrows: the hit closure uses `mobs.arrow_hit(me, ..)` or `session.shoot(now, ..)`.
- [ ] Step 3: Guest: take `session.mob_events(now)` right after the physics loop and `apply_hurts(.., me, ..)` before the hurt sound and health log.
- [ ] Step 4: `cargo test`, clippy, fmt. Smoke (Xephyr :5): guest swings while turning next to chasing mobs → host log `Player 1 hit a mob`, guest log `Hit a mob`; guest takes damage (`Took N damage`); alone unchanged.
- [ ] Step 5: Notes `docs/notes/M11d.md` (Chinese), README LAN bullets; commit "M11d: fight together".
