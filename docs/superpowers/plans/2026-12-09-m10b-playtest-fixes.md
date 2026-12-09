# M10b Play-Test Fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix four things the user found while playing: footsteps sound like a machine "哒哒哒", the shot sounds like a plucked string, the purple mushroom hits you through walls, and the first-person bow's lower limb is hidden behind the sleeve.

**Architecture:** Footsteps get a new recipe and four takes; the mixer picks a take per play and never repeats the last one. The shot becomes a noise whoosh through a sweeping two-pole band-pass (state-variable filter); Karplus–Strong goes. `Mob::step` asks a new pure `sees(from, to, is_solid)` (the existing voxel DDA) before a mushroom spits. The first-person bow leans outward and sits a little higher.

**Tech Stack:** Rust, glam, cpal (no new dependencies).

**Spec:** `voxel-game-spec.md` — 「声音（M10）」 (synthesis bullets, the walk and shoot rows), 「紫蘑菇的孢子球（M9h）」 (看得见才吐), 「弓和箭（M9f）」 (弓的姿势), milestone 「M10b」.

## Global Constraints

- Comments in Chinese, explanatory (learning project); log and panic messages in English.
- No new dependencies.
- The audio callback must not allocate or lock (the take picker uses `crate::rng::Rng`, no allocation).
- Every synthesized sample stays in −1..1; every sound starts and ends at 0.
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` all pass.
- The spec must not name other games.

## Review Focus

1. Every take of every sound at 44.1 and 48 kHz: in −1..1, first and last samples near 0, same duration at both rates → extend `every_sound_starts_and_ends_quietly` and `every_sound_is_in_range_and_not_silent` to loop over takes (Task 1).
2. Many footsteps in a row: never the same take twice running, all four get used; one-take sounds always play take 0 → `steps_never_repeat_a_take_back_to_back` (Task 1).
3. The player straight above the mushroom or level along an axis (ray direction with zero components) → `sight_along_an_axis` (Task 3; after /simplify the sight check is `projectile::sweep`, whose axis cases are covered by raycast's `zero_direction_components_never_move_along_those_axes` and sweep's level-along-X tests).
4. An unloaded chunk between the mushroom and the player counts as a wall (`Mob::step` already gets the collision rule, where unloaded is solid) → `a_mushroom_does_not_spit_into_unloaded_chunks` (Task 3; after /simplify merged with the wall test into `a_mushroom_does_not_spit_at_what_it_cannot_see`).
5. The narrowest window (4:3): the lower bow tip stays on screen with a margin → `the_lower_bow_limb_shows_below_the_fist` uses 4:3 (Task 4).

---

### Task 1: Footsteps: a softer step, four takes, never the same twice running

**Files:**
- Modify: `src/sound/synth.rs` (`takes`, `render` gains `take`, `footstep` recipe, `rise` envelope helper; duration Step 0.16, loudness Step 0.2)
- Modify: `src/sound/mixer.rs` (bank is `Vec<Vec<Vec<f32>>>` = sound → take → samples; `Voice.take`; `Mixer` keeps `rng: Rng` and `last_take: [usize; Sound::ALL.len()]`)
- Modify: `src/sound/output.rs` (render every take into the bank)

**Interfaces:**
- Produces: `synth::takes(sound: Sound) -> usize` (Step 4, everything else 1); `synth::render(sound: Sound, take: usize, rate: u32) -> Vec<f32>` (seed `0x5EED + index + 1000 · take`); `Mixer::new(bank: Vec<Vec<Vec<f32>>>)`.

- [ ] **Step 1: Write the failing tests** (synth.rs)
  - `a_step_has_four_different_takes`: `takes(Step) == 4`, every other sound 1; the four Step renders at 48 kHz have the same length and differ pairwise.
  - `a_step_rises_softly_instead_of_clicking`: RMS in 2 ms windows (48 kHz): the loudest window starts at ≥ 6 ms, and the first window's RMS < 0.5 × the loudest. For every take.
  - `a_step_lasts_longer_than_a_click`: windows (2 ms) with RMS ≥ 0.25 × loudest add up to ≥ 40 ms. For every take.
  - Existing all-sound tests loop over every take.
- [ ] **Step 2: Run** `cargo test sound` — Expected: compile error (`takes`, 3-arg `render` missing).
- [ ] **Step 3: Implement** in synth.rs: `takes`, `render(sound, take, rate)`, `footstep(len, seed, rate)`: 8 grains of band-passed noise (onsets: first in 0–3 ms, grain k at k · 8.75 ms ± 3.5 ms; each grain 1 ms rise, 8 ms decay; gain × e^(−onset / 0.05)), band 500–3000 Hz (`highpass` + `lowpass`), plus a heel thud `tone(110±10 → 70, decay 0.025)` at 0.35; then `rise(out, rate, 0.010)` (linear 10 ms ramp). Parameters vary per take from an `Rng` seeded with the take's seed.
- [ ] **Step 4: Write the failing mixer test** `steps_never_repeat_a_take_back_to_back`: a bank where Step has 4 one-sample takes valued 0.1, 0.2, 0.3, 0.4 and Hit one take; play Step 200 times, reading `next_frame()` after each; no two consecutive values equal and all four seen; Hit always gives its only take.
- [ ] **Step 5: Implement** `Voice.take`, `Mixer::pick_take(sound) -> usize` (one take → 0; else uniform over the other takes than the last), update `next_frame` and output.rs.
- [ ] **Step 6: Run** `cargo test` — Expected: all pass. Commit.

### Task 2: The shot is a whoosh, not a plucked string

**Files:**
- Modify: `src/sound/synth.rs` (Shoot recipe, `sweep_bandpass`, remove `pluck` and `pluck_repeats_every_period`; duration Shoot 0.30)

**Interfaces:**
- Consumes: Task 1's `render(sound, take, rate)`.

- [ ] **Step 1: Write the failing test** `the_shot_is_a_falling_whoosh_not_a_note` (48 kHz):
  - no ringing note: normalised autocorrelation `Σ x[i]·x[i+lag] / Σ x[i]²` stays below 0.3 for every lag from 2 ms to 20 ms;
  - falling: zero crossings per second in 0–40 ms > 1.4 × those in 120–180 ms.
- [ ] **Step 2: Run** — Expected: FAIL on the autocorrelation (the pluck repeats every 1/196 s).
- [ ] **Step 3: Implement** `sweep_bandpass(samples, from, to, q, rate)`: Chamberlin state-variable filter, `f = 2 sin(π · fc / rate)`, `low += f·band; high = x − low − q·band; band += f·high; out = band`; `fc` slides exponentially from `from` to `to` over the length. Shoot = noise → `sweep_bandpass(3200 → 900, damping 0.5)` twice (one pass leaks too much hiss above the band) → `rise(0.012)` → `decay(0.08)`. Delete `pluck`.
- [ ] **Step 4: Run** `cargo test` — Expected: pass. Commit.

### Task 3: The purple mushroom spits only when it can see you

**Files:**
- Modify: `src/mobs/mod.rs` (`fn sees(from: Vec3, to: Vec3, is_solid: impl Fn(IVec3) -> bool) -> bool` using `raycast::raycast`; the Mushroom arm of `Mob::step` needs `sees(self.mouth(), player.center(), &is_solid)`; `walk` gets `&is_solid`)

**Interfaces:**
- Consumes: `crate::raycast::raycast(origin, direction, max_distance, is_solid) -> Option<RayHit>`.

- [ ] **Step 1: Write the failing tests**
  - `a_mushroom_does_not_spit_through_a_wall`: mushroom at (0.5, 0.5), player at (11.5, 0.5), a wall of solid blocks at x = 5 for y 64..=67 on top of `ground`; 60 steps → no `Spit`; then without the wall, the next step is `Spit` (the cooldown did not wait).
  - `a_mushroom_does_not_spit_into_unloaded_chunks`: same, but every block with x ≥ 5 is solid at any height (unloaded) → no `Spit`.
  - `sight_along_an_axis`: `sees` straight up through air is true, through a block straight up is false, level along X through air true.
- [ ] **Step 2: Run** — Expected: the first two FAIL (it spits); `sight_along_an_axis` fails to compile.
- [ ] **Step 3: Implement** `sees` and the extra condition.
- [ ] **Step 4: Run** `cargo test` — Expected: pass. Commit.

### Task 4: The first-person bow's lower limb shows

**Files:**
- Modify: `src/mobs/model/mod.rs` (`BOW_GRIP` → (0.38, −0.2, −0.9), `BOW_LEAN` → −0.25 with the doc saying positive tips the upper tip left; extract `fn bow_pose(to_world) -> Affine3A` used by `bow_vertices`; `fn lower_tip()`)
- Modify: `src/mobs/model/figure.rs` (test)

- [ ] **Step 1: Write the failing test** `the_lower_bow_limb_shows_below_the_fist` (figure.rs): for the middle and the end of the lower limb (camera coords via `bow_pose(IDENTITY)`):
  - on a 4:3 screen within 90 % of the half-height and half-width (vertical FOV 70°);
  - the straight line from the eye (origin) to the point does not pass through the fist or the sleeve: transform both ends into the arm's coordinates (`bow_hand(IDENTITY) * from_quat(along)`), `combat::ray_aabb` against the fist box (±FIST_HALF) and the sleeve box (±SLEEVE_HALF, z FIST_HALF..|FOREARM|) must not hit nearer than the point.
- [ ] **Step 2: Run** — Expected: FAIL (hidden behind the sleeve with lean +0.3).
- [ ] **Step 3: Implement** the new constants and `bow_pose`.
- [ ] **Step 4: Run** `cargo test` — Expected: pass, including the existing bow tests (on the right, in front of the near plane, drawn string on screen at 4:3). Commit.

### Finishing

- Notes `docs/notes/M10b.md` (Chinese), README's sound line (no Karplus–Strong), M10 notes table mentions.
- Smoke on Xephyr :5: record footsteps and a shot from the null sink (shot: no autocorrelation peak; steps audible), screenshot the bow (sky behind it), send the user a WAV of the new sounds.
