# M9f: Bow and Arrows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Q switches between the sword and a bow; holding the left button draws the bow (full in 1 s), releasing shoots an arrow that arcs under gravity, hurts mobs by how far it was drawn and sticks in blocks for 5 s.

**Architecture:** `projectile.rs` holds the reusable flight step and the block sweep, so M9h's spore balls can use them too. `combat.rs` gets the weapon switch, the draw timer and the arrow damage. `Mobs::arrow_hit` hurts the nearest standing mob along a segment, sharing its ray search with the sword. `arrows.rs` owns every arrow: shoot, fly, hit, stick, vanish. Mobs and blocks reach it through closures, so its tests need no world and no mobs. `mobs/model.rs` builds the bow (camera space, like the sword) and the arrow (world space, appended to the mob vertices).

**Tech Stack:** Rust 2024, wgpu 31, winit 0.30.13, glam 0.34.3, bytemuck 1.25.2.

**Spec:** `voxel-game-spec.md`: controls table (left button, Q), §5 module list, §6 "### 弓和箭（M9f）", §7 "### M9f：弓箭".

## Global Constraints

- No new dependencies.
- Pure-logic modules (`projectile.rs`, `arrows.rs`, `combat.rs`, `mobs/*`) must not use wgpu or winit types.
- Comments are in Chinese; log and panic messages are in English.
- No text rendering (spec §4). No other games' names, textures or assets.
- `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` all pass.
- Q switches; the game starts with the sword; switching cancels a draw without shooting.
- Draw d = held time / 1 s, at most 1. Release shoots; d < 0.1 doesn't shoot.
- With the bow, left doesn't dig or hit mobs; right still places.
- Death, Esc, focus loss or Q cancels a draw. Arrows are infinite.
- Flight:
  - from the eye along the look, speed 40 × d blocks/s;
  - gravity 16 blocks/s²; no drag;
  - each physics step the tip sweeps its segment: first the nearest solid block (raycast), then the nearest non-dying mob AABB nearer than that block;
  - never hits the player;
  - vanishes after 10 s in flight, or below y < 0.
- Mob hit:
  - damage round(6 × d), so a mudling dies in 4 arrows and a keg in 2;
  - red 0.3 s;
  - knockback along the arrow's horizontal direction, 5 × d horizontal and 3 × d up;
  - the arrow vanishes;
  - an arrow-killed keg doesn't explode, and a hit doesn't put out a fuse;
  - arrow kills count in the title.
- Block hit: the tip stops on the face it hit and keeps its orientation. It stays 5 s, and vanishes at once if its block stops being solid.
- Bow model (camera space, drawn in the sword's pass):
  - brown grip plus two limbs bending back;
  - light-grey string from tip to tip;
  - drawing pulls the string middle back by up to 0.25, with an arrow nocked on it.
- Arrow model:
  - 0.5 long, pointing along its flight;
  - dark grey head, brown shaft, white feathers;
  - world space, in the mob vertex array, interpolated between the last two steps.
- Chinese learning notes go in `docs/notes/M9f.md`.

## Review Focus

1. **A release after Esc, focus loss, death or Q** must shoot nothing. `Bow::cancel` is unit-tested (Task 2); the wiring is checked in the Task 6 smoke test.
2. **A click while dead with the bow out** respawns and does not start a draw. Releasing that click after the respawn shoots nothing. Checked in the Task 6 smoke test.
3. **Shooting point-blank at a wall** (eye 0.1 from the face) must stick in that wall, not pass through. Test `an_arrow_shot_point_blank_at_a_wall_sticks_in_it` in Task 4.
4. **Shooting straight up or down**:
   - the arrow must still be oriented, including the `from_rotation_arc` antiparallel case;
   - its knockback has no horizontal direction, so it only lifts.
   - Tests: `an_arrow_is_0_5_long_and_points_along_its_direction` (directions include +Z and −Y) in Task 4, and `an_arrow_fired_straight_down_only_lifts` in Task 3.
5. **A stuck arrow whose chunk unloads** reads as not solid, so it vanishes without panicking. That is the same path as a dug-out block: test `a_stuck_arrow_disappears_as_soon_as_its_block_is_gone` in Task 5.

---

### Task 1: `projectile.rs`: flight step and block sweep

**Files:**
- Create: `src/projectile.rs`
- Modify: `src/main.rs` (add `mod projectile;`)

**Interfaces:**
- Consumes: `raycast::raycast(origin, direction, max_distance, is_solid) -> Option<RayHit { block, normal }>`, `combat::ray_aabb(origin, dir, &Aabb) -> Option<f32>`.
- Produces:
  - `pub struct Projectile { pub pos: Vec3, pub vel: Vec3 }`;
  - `impl Projectile { pub fn step(&mut self, gravity: f32, dt: f32) }`: velocity first, then position (semi-implicit Euler, as in body.rs);
  - `pub struct BlockHit { pub block: IVec3, pub distance: f32 }` (`Clone, Copy, Debug, PartialEq`);
  - `pub fn sweep(from: Vec3, to: Vec3, is_solid: impl Fn(IVec3) -> bool) -> Option<BlockHit>`. It returns the first solid block on the segment, and `distance` is measured from `from` to where the segment enters that block. A block touched exactly at `to` counts. A zero-length segment hits nothing. The cell containing `from` is not checked (raycast's rule).

- [ ] **Step 1: Write the failing tests** in `src/projectile.rs`:
  - `a_projectile_moves_with_its_velocity_and_falls_under_gravity`:
    - start `pos (0,100,0)`, `vel (10,0,0)`; 60 × `step(16.0, 1.0/60.0)`;
    - `pos.x` ≈ 10;
    - `vel.y` ≈ −16;
    - `pos.y` ≈ `100 − 16/3600 × 1830` (= 91.867); all ±1e-3.
  - `without_gravity_it_flies_straight`: `step(0.0, 0.5)` twice from the origin with `vel (1,2,3)` gives `pos (1,2,3)`.
  - `a_sweep_finds_the_first_solid_block_and_how_far_its_face_is`:
    - solid = `(3,10,0)` and `(5,10,0)`;
    - `sweep((0.5,10.5,0.5), (6.5,10.5,0.5))` → `BlockHit { block: (3,10,0), distance: 2.5 }` (±1e-5).
  - `a_sweep_that_stops_short_of_a_block_hits_nothing`:
    - same solids; `to = (2.9,10.5,0.5)` → `None`;
    - `to = (3.0,10.5,0.5)` → hit at 2.5.
  - `a_diagonal_sweep_reports_the_distance_along_the_segment`:
    - solid = `y < 9`;
    - `sweep((0.2,10.5,0.5), (3.2,7.5,0.5))` → block `(1,8,0)`, distance `1.5·√2` (±1e-4).
  - `a_zero_length_sweep_hits_nothing`: `from == to`, everything solid → `None`.
- [ ] **Step 2: Run** `cargo test projectile`. Expected: compile error (module or items missing).
- [ ] **Step 3: Implement.** `sweep`:
  - raycast along `to − from` with max distance `|to − from|`;
  - then `ray_aabb(from, unit dir, unit cube at block)` for the distance.
  - Module doc in Chinese: why the step changes velocity before position, and why a sweep is needed. Moving 0.67 blocks per step can skip a thin corner, the same argument as raycast.rs.
- [ ] **Step 4: Run** `cargo test projectile`. Expected: 6 passed.
- [ ] **Step 5: Commit** `M9f: projectile flight and block sweep`.

### Task 2: `combat.rs`: weapon switch, draw timer, arrow damage

**Files:**
- Modify: `src/combat.rs`

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub enum Weapon { #[default] Sword, Bow }`
    - `pub fn toggle(self) -> Weapon`
    - `pub fn name(self) -> &'static str`: `"sword"` or `"bow"`.
  - `#[derive(Default)] pub struct Bow { held: Option<f32> }`
    - `pub fn start(&mut self)`: begins drawing, held 0;
    - `pub fn update(&mut self, dt: f32)`: adds dt only while drawing;
    - `pub fn draw(&self) -> Option<f32>`: d in 0..=1, `None` when not drawing;
    - `pub fn release(&mut self) -> Option<f32>`: stops drawing, `Some(d)` when d ≥ 0.1;
    - `pub fn cancel(&mut self)`.
  - Private consts `FULL_DRAW: f32 = 1.0`, `MIN_DRAW: f32 = 0.1`, `ARROW_DAMAGE: f32 = 6.0`.
  - `pub const ARROW_PUSH: f32 = 5.0`, `pub const ARROW_UP: f32 = 3.0`.
  - `pub fn arrow_damage(draw: f32) -> u32`: `round(6 × d)`.

- [ ] **Step 1: Write the failing tests:**
  - `the_game_starts_with_the_sword_and_q_alternates_with_the_bow`: `Weapon::default() == Sword`; `.toggle() == Bow`; `.toggle().toggle() == Sword`; names `"sword"` and `"bow"`.
  - `a_bow_draws_fully_in_one_second`:
    - fresh bow: `draw() == None`, and `update(1.0)` leaves it `None`;
    - after `start()`: `Some(0.0)`; then `update(0.5)` → `Some(0.5)`; then `update(0.7)` → `Some(1.0)`.
  - `releasing_shoots_at_the_current_draw_and_stops_drawing`: start, `update(0.6)`, `release() == Some(0.6)` (±1e-6), then `draw() == None`, `release() == None`.
  - `a_tap_under_a_tenth_of_a_second_shoots_nothing`:
    - start, `update(0.09)`, `release() == None`;
    - start, `update(0.1)`, `release() == Some(0.1)`.
  - `cancelling_drops_the_draw_without_a_shot`: start, `update(0.8)`, `cancel()`, `draw() == None`, `release() == None`.
  - `a_full_draw_arrow_does_6_and_weaker_draws_round`: `arrow_damage` of 1.0, 0.75, 0.5, 0.25, 0.1 → 6, 5, 3, 2, 1.
- [ ] **Step 2: Run** `cargo test combat`. Expected: compile error.
- [ ] **Step 3: Implement.** Add a module-doc paragraph "## 拉弓".
- [ ] **Step 4: Run** `cargo test combat`. Expected: all pass.
- [ ] **Step 5: Commit** `M9f: weapon switch, bow draw timer, arrow damage`.

### Task 3: `Mobs::arrow_hit`

**Files:**
- Modify: `src/mobs/mod.rs`

**Interfaces:**
- Consumes: `combat::{arrow_damage, ARROW_PUSH, ARROW_UP, ray_aabb}`.
- Produces: `pub fn arrow_hit(&mut self, from: Vec3, dir: Vec3, reach: f32, draw: f32) -> Option<u32>`.
  - `dir` is a unit vector.
  - The nearest non-dying mob whose AABB the ray enters within `reach` takes `arrow_damage(draw)`, with push `horizontal(dir).normalize_or_zero() × ARROW_PUSH × draw` and up `ARROW_UP × draw`, through `Mob::hurt`.
  - A kill adds 1 to `kills`.
  - Returns `Some(health left)`, or `None` if nothing was hit.
  - Dying mobs are passed through.
- Refactor: `swing` and `arrow_hit` share one private "nearest standing mob along a ray within reach" helper.

- [ ] **Step 1: Write the failing tests** (in `mod tests`, using `mobs_with`, `mudling_at`, `keg_at`, `EYE`, `DT`, `ground`):
  - `four_full_draw_arrows_kill_a_mudling_and_count_as_a_kill`: mudling at `(0.5, -1.5)`; 4 × `arrow_hit(EYE, NEG_Z, 10.0, 1.0)` → `[Some(14), Some(8), Some(2), Some(0)]`; `kills() == 1`.
  - `two_full_draw_arrows_kill_a_keg`: keg at `(0.5, -1.5)` → `[Some(4), Some(0)]`.
  - `an_arrow_stops_at_its_reach`: mudling near face at z = −1.15 (1.65 from `EYE`); reach 1.6 → `None` with health 20; reach 1.7 → `Some(14)`.
  - `an_arrow_flies_past_a_falling_mob_into_the_one_behind`: mudlings at z −1.5 and −2.5; 4 hits kill the first; the 5th → `Some(14)` on the second; `kills() == 1`.
  - `an_arrow_pushes_along_its_flight_and_lifts_by_its_draw`:
    - dir `(0,-0.5,-1).normalize()`, full draw; `pose(1.0).red`;
    - one `step(None, …, DT, ground)`: `moved.z < -0.05`, `|moved.x| < 0.03`, `moved.y` ≈ `(3.0 − 32.0·DT)·DT` (±2e-3);
    - repeat at draw 0.5: health 17, `moved.y` ≈ `(1.5 − 32.0·DT)·DT`.
  - `an_arrow_fired_straight_down_only_lifts` (Review Focus 4): mudling at `(0.5, 0.5)`, `from (0.5, 70, 0.5)`, dir `NEG_Y` → `Some(14)`; one step: `|moved.x|, |moved.z| < 0.03`, `moved.y > 0`; everything finite.
  - `an_arrow_killed_burning_keg_never_explodes`:
    - `lit_keg()` puts it in `mobs_with`;
    - two full-draw arrows from `(0.5, 64.6, 3.0)` along `NEG_Z` → `Some(4)` (fuse still `Some`), then `Some(0)`;
    - `steps_until_it_blows(&mut mobs.list[0], …, 120)` is empty.
- [ ] **Step 2: Run** `cargo test mobs::tests::` filtered to the new names. Expected: compile error (`arrow_hit` missing).
- [ ] **Step 3: Implement** `arrow_hit` and the shared helper. Update the module doc: kills now count sword and arrow kills.
- [ ] **Step 4: Run** `cargo test mobs`. Expected: all pass, including the existing sword tests.
- [ ] **Step 5: Commit** `M9f: arrows hurt mobs`.

### Task 4: Bow and arrow models

**Files:**
- Modify: `src/mobs/model.rs`

**Interfaces:**
- Produces:
  - `pub fn arrow_vertices(tip: Vec3, dir: Vec3, out: &mut Vec<EntityVertex>)`: `ARROW_BOXES = 4` boxes;
  - `pub fn bow_vertices(to_world: Affine3A, draw: Option<f32>) -> Vec<EntityVertex>`: 5 boxes, plus the nocked arrow's 4 when `draw` is `Some`.
- Colours (linear, computed from sRGB):
  - `BOW_WOOD` (140, 90, 45);
  - `STRING` (220, 220, 220);
  - `FEATHER` (240, 240, 240);
  - the shaft reuses `HANDLE`, the head reuses `GUARD`.
- Arrow local frame: tip at the origin, pointing −Z.
  - Head `(-0.025,-0.025,0)..(0.025,0.025,0.08)`.
  - Shaft `(-0.0125,-0.0125,0.08)..(0.0125,0.0125,0.5)`.
  - Two crossed feathers `(-0.04,-0.004,0.38)..(0.04,0.004,0.49)` and `(-0.004,-0.04,0.38)..(0.004,0.04,0.49)`.
  - World transform: `translation(tip) · from_quat(Quat::from_rotation_arc(NEG_Z, dir.normalize()))`.
- Bow local frame: grip centre at the origin, up +Y, the target toward −Z.
  - Grip `(-0.025,-0.07,-0.025)..(0.025,0.07,0.025)`.
  - Upper limb `(-0.02,0.07,-0.015)..(0.02,0.32,0.015)`, `Part::swinging` about `(0,0.07,0)` by `+LIMB_BEND`.
  - Lower limb mirrored, about `(0,-0.07,0)` by `−LIMB_BEND`. `LIMB_BEND = 0.35`, so the tips bend back to +Z.
  - The tips are the far-end centres of the limbs.
  - The string is two boxes 0.012 thick from the nock `N = (0, 0, tip.z + 0.25 × d)` to each tip, oriented with `from_rotation_arc(Y, (tip − N).normalize())`.
  - When drawing, an arrow sits at x = −0.035 with its tail at N, pointing −Z.
  - Placement: `to_world · translation(BOW_GRIP (0.38, -0.25, -0.9)) · rotation_z(BOW_LEAN 0.3)`.

- [ ] **Step 1: Write the failing tests** (`to_world = Affine3A::IDENTITY` unless stated):
  - `an_arrow_is_0_5_long_and_points_along_its_direction`:
    - for dirs `NEG_Z`, `Z`, `NEG_Y`, `(1,-1,2).normalize()`, tip `(3,4,5)`;
    - every vertex has `s = (v − tip)·dir` in `[-0.5−1e-4, 1e-4]` and lateral distance < 0.06;
    - some `s > -0.01`, some `s < -0.49`;
    - `4 × BOX_VERTICES` vertices.
  - `an_arrow_has_a_dark_head_a_brown_shaft_and_white_feathers`:
    - head-coloured vertices (base colour `GUARD`) all have `s > -0.1`;
    - `FEATHER` ones all have `s < -0.35`;
    - `assert_srgb(FEATHER, [240,240,240])`.
  - `the_bow_is_brown_wood_with_a_light_grey_string`:
    - at rest, `5 × BOX_VERTICES` vertices: 3 boxes in `BOW_WOOD`, 2 in `STRING`;
    - `assert_srgb(BOW_WOOD, [140,90,45])`, `assert_srgb(STRING, [220,220,220])`.
  - `the_bow_is_held_on_the_right_in_front_of_the_near_plane`: for `None`, `Some(0.0)` and `Some(1.0)`, every vertex has x > 0.1 and z < −0.1.
  - `the_drawn_string_and_arrow_stay_on_screen_at_4_3`: at `Some(1.0)`, every string and arrow vertex has `x/−z < tan35°·4/3` and `|y/−z| < tan35°`.
  - `drawing_pulls_the_string_back_up_to_0_25`: the string's largest z moves back by 0.25 at full draw and 0.125 at half (±0.01) compared with rest.
  - `an_arrow_is_nocked_only_while_drawing`:
    - `None` has no arrow-coloured vertices;
    - `Some(0.0)` adds `4 × BOX_VERTICES`;
    - the arrow's largest z moves back 0.25 (±0.01) from `Some(0.0)` to `Some(1.0)`.
  - `the_bow_follows_the_camera`: as the sword test, with a rotated and translated `to_world`.
- [ ] **Step 2: Run** `cargo test model`. Expected: compile error.
- [ ] **Step 3: Implement.**
  - Factor out a private `arrow_boxes(transform, out)` used by both functions.
  - Extend the module doc with "## 弓" and "## 箭", covering how `from_rotation_arc` orients a box along a segment and why the string is two boxes.
- [ ] **Step 4: Run** `cargo test model`. Expected: all pass.
- [ ] **Step 5: Commit** `M9f: bow and arrow models`.

### Task 5: `arrows.rs`: every arrow

**Files:**
- Create: `src/arrows.rs`
- Modify: `src/main.rs` (`mod arrows;`)

**Interfaces:**
- Consumes: Task 1's `Projectile`, `sweep`, `BlockHit`; Task 4's `model::arrow_vertices(tip, dir, out)`.
- Produces:
  - `pub struct Arrows` (`Default`), with private consts `SPEED 40.0`, `GRAVITY 16.0`, `FLIGHT_TIME 10.0`, `STUCK_TIME 5.0`;
  - `pub fn shoot(&mut self, eye: Vec3, look: Vec3, draw: f32)`: tip at `eye`, velocity `look.normalize() × 40 × draw`;
  - `pub fn update(&mut self, is_solid: impl Fn(IVec3) -> bool, hit_mob: impl FnMut(Vec3, Vec3, f32, f32) -> Option<u32>, dt: f32) -> Vec<u32>`:
    - one physics step;
    - `hit_mob(from, unit dir, reach, draw)` is `Mobs::arrow_hit`'s shape, where `reach` is the block-hit distance, or the segment length when no block is hit;
    - returns the health left for each mob hit this step;
  - `pub fn count(&self) -> usize`;
  - `pub fn vertices(&self, alpha: f32, out: &mut Vec<EntityVertex>)`: appends each arrow:
    - tip at `prev.lerp(pos, alpha)`;
    - direction is the velocity while flying, or the direction kept when it stuck.
- Per arrow, the state is flying (with age) or stuck (with block and time left).
- A flying step:
  - age += dt; age ≥ 10 → remove;
  - `prev = pos`; `projectile.step(16, dt)`;
  - sweep `prev → pos`;
  - ask `hit_mob` with reach = block distance (or the full segment); a hit removes the arrow;
  - else a block hit puts the tip at `prev + dir × distance` and makes it stuck for 5 s;
  - else if `pos.y < 0` → remove.
- A stuck step: `prev = pos`; time left −= dt; remove when ≤ 0 or `!is_solid(block)`.

- [ ] **Step 1: Write the failing tests** (no solids unless stated; `DT = 1/60`):
  - `a_full_draw_arrow_flies_40_blocks_per_second_along_the_look`: shoot from `(0,100,0)` along `NEG_Z` at draw 1; one update → tip z ≈ −40/60, y ≈ 100 − 16/3600 (±1e-4).
  - `a_half_draw_arrow_flies_half_as_fast`: tip z ≈ −20/60 after one step.
  - `an_arrow_arcs_down_at_16_per_second_squared`: after 60 steps the vertical velocity ≈ −16 (±1e-3).
  - `a_fuller_draw_lands_farther`:
    - ground = `y < 64`; shoot from `(0.5, 65.6, 0.5)` at 45° up toward −Z; step until stuck;
    - draw 1 lands 95..110 blocks away horizontally;
    - draw 0.5 lands 20..32 away.
  - `an_arrow_sticks_with_its_tip_on_the_face_it_hit`:
    - wall = cells with z == −6 (face at z = −5); shoot from `(0.5,100.5,0.5)` along `NEG_Z`, full draw;
    - after 10 steps it is stuck: tip z == −5.0 (±1e-4), block z == −6;
    - 10 more steps leave the tip unchanged.
  - `an_arrow_shot_point_blank_at_a_wall_sticks_in_it` (Review Focus 3): same wall, eye at z = −4.9 → stuck after one step at z = −5.0.
  - `a_mob_is_only_looked_for_before_the_block`:
    - wall face at z = −1, shoot from z = 0.5, full draw;
    - record `hit_mob`'s reach each step (return `None`);
    - the 3rd step's reach ≈ 1/6 (±1e-4), the earlier ones ≈ 2/3.
  - `an_arrow_that_hits_a_mob_vanishes_and_reports_its_health`:
    - `hit_mob` returns `Some(14)`; one update returns `vec![14]`; `count() == 0`;
    - the closure saw `from == eye`, `dir ≈ look`, `draw == 1.0`.
  - `a_stuck_arrow_disappears_after_5_seconds`: still there 4.9 s after sticking, gone at 5.05 s.
  - `a_stuck_arrow_disappears_as_soon_as_its_block_is_gone` (Review Focus 5): stuck in the wall; next update with `is_solid = |_| false` → `count() == 0`.
  - `an_arrow_that_hits_nothing_disappears_after_10_seconds`: shot horizontally from y = 2000; there at 9.9 s, gone at 10.05 s.
  - `an_arrow_below_y_0_disappears`: shot along `NEG_Y` from `(0.5, 1.0, 0.5)`; gone within 5 steps.
  - `the_drawn_arrow_is_interpolated_between_its_last_two_steps`:
    - after one step, vertices at alpha 0 have their front-most point (min z) ≈ the eye;
    - at alpha 1, ≈ −40/60 (±1e-3).
- [ ] **Step 2: Run** `cargo test arrows`. Expected: compile error.
- [ ] **Step 3: Implement.** The module doc in Chinese covers:
  - the per-step sweep;
  - why mobs are checked only up to the block;
  - why the arrow is not checked against the player;
  - interpolation.
- [ ] **Step 4: Run** `cargo test arrows`. Expected: all pass.
- [ ] **Step 5: Commit** `M9f: arrows fly, hit, stick and vanish`.

### Task 6: Wiring, smoke test, notes

**Files:**
- Modify: `src/renderer/entity.rs`, `src/renderer/mod.rs`:
  - rename `sword` to `hand`, `set_sword` to `set_hand`, `draw_sword` to `draw_hand`;
  - the comments say "the weapon in the right hand".
- Modify: `src/app.rs`
- Create: `docs/notes/M9f.md`

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Rename** in the renderer. `cargo build` passes.
- [ ] **Step 2: App fields** `weapon: Weapon`, `bow: Bow`, `arrows: Arrows` (defaults).
- [ ] **Step 3: Input.**
  - `KeyCode::KeyQ`: toggle the weapon, `bow.cancel()`, log `Weapon: {name}`.
  - Grabbed `Pressed` left:
    - dead → the respawn branch, unchanged;
    - bow → `bow.start()`, with no dig and no mob hit;
    - sword → unchanged.
  - New grabbed `Released` left with the bow:
    - if `bow.release()` gives `Some(d)` → `arrows.shoot(camera position, camera forward, d)`;
    - log `Shot an arrow (draw {d:.2})`.
  - Escape and `Focused(false)` also call `bow.cancel()`.
- [ ] **Step 4: Frame loop.**
  - In each physics step after `mobs.update`, call `arrows.update`:
    - `is_solid` uses picking's rule, `world.block(pos).is_some_and(Block::is_solid)`;
    - the mob closure is `self.mobs.arrow_hit`;
    - log each hit `Arrow hit a mob, {h} health left`, and on 0 `Killed a mob ({k} kills)`.
  - After the physics loop, `bow.cancel()` if the player is dead.
  - `bow.update(frame_time)` next to `sword.update`.
  - Set the hand to `sword_vertices` or `bow_vertices(to_world, bow.draw())` by weapon.
  - Append `arrows.vertices(alpha, …)` to the mob vertices.
- [ ] **Step 5: Verify:**
  - `cargo build`;
  - `cargo test` (all pass);
  - `cargo clippy --all-targets -- -D warnings`;
  - `cargo fmt --check`.
- [ ] **Step 6: Smoke test** in Xephyr `:5`, with the game's cwd in the scratchpad.
  - Q → the log shows `Weapon: bow` and a screenshot shows the bow.
  - Hold left 1.2 s, then a screenshot shows the drawn string and nocked arrow.
  - Release → `Shot an arrow (draw 1.00)`.
  - Shoot at the ground → a screenshot shows the stuck arrow; 6 s later it is gone.
  - Tap left 0.05 s → no shot.
  - Hold, press Esc, release → no shot.
  - Q back → `Weapon: sword`.
- [ ] **Step 7: Write `docs/notes/M9f.md`** in Chinese:
  - projectile integration and the sweep;
  - the draw timer as a small state machine;
  - the closure seam in `Arrows::update`;
  - `from_rotation_arc`;
  - how to play-test M9f.
- [ ] **Step 8: Commit** `M9f: wire up the bow and arrows`.
