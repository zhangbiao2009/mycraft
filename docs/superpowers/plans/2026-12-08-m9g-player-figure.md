# M9g Player Figure Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The player gets a body. In first person, a hand and sleeve hold the sword or bow at the lower right. V switches to a third-person camera behind the player that shows the whole figure: walking, looking around, swinging the sword, drawing the bow.

**Architecture:**
- Pure geometry lives in a new child module, `mobs/model/figure.rs`. `mobs/model.rs` becomes `mobs/model/mod.rs`, so the child can reuse the parent's private `Part`, `parts_vertices`, sword and bow parts without widening visibility.
- The camera keeps its position at the **eye**, so every caller that aims (picking, sword, arrows) is unchanged. A new `back` distance pulls only the view matrix behind the eye.
- `app.rs` picks, each frame:
  - first person: hand vertices in the hand pass;
  - third person: figure vertices appended to the mob batch, and an empty hand pass.

**Tech Stack:** Rust, glam 0.34, wgpu 31 (renderer untouched except comments), winit 0.30.

**Spec:** `voxel-game-spec.md`, sections "### 玩家的样子（M9g）" and "### M9g：玩家形象", plus the V row of the controls table.

## Global Constraints

- No new dependencies.
- Pure-logic modules (`camera.rs` math, `mobs/model/*`, `player.rs`, `body.rs`) must not use wgpu or winit types.
- Comments are in Chinese; log and panic messages are in English.
- No text rendering.
- No other game's names, textures or assets. The figure's colours are this project's own: mustard jacket, slate trousers, dark-brown boots and hair.
- Figure size, with the local origin at the feet centre and the figure facing −Z (right hand = +X):
  - 1.8 tall, eyes at 1.62;
  - hip 0.75, shoulder 1.35, neck 1.35.
- Third-person camera:
  - 4 blocks behind the eye along −look;
  - pulled in to 0.3 before the first solid block, found with `raycast_with_distance`;
  - never closer than 0 (the eye).
- In third person, aiming still uses the eye ray.
- The figure is drawn with the mobs and arrows, in world space, with interpolated feet. It still stands while the player is dead.

## Review Focus

1. **A wall, the ground or a ceiling right behind the eye** (backing into a wall, looking straight up while standing on the ground, a 2-high tunnel). The camera must stop in front of it and never show the far side. Tests `the_camera_stops_short_of_a_wall_behind` and `looking_up_the_camera_stops_above_the_ground` (Task 2).
2. **Pressing V mid-swing or mid-draw.** The swing or draw carries on in the other view, because the state is shared rather than per view. Smoke test in Task 5.
3. **Pitch at ±89° in third person.** The head turns nearly 90° about the neck and must stay attached to the body. Test `the_head_turns_with_pitch_about_the_neck` checks that the neck point does not move (Task 4).
4. **Walking against a wall.** No horizontal movement means no limb swing, so the legs must not cycle while the player is blocked. Test `limbs_hold_still_when_the_step_did_not_move` (Task 1).
5. **Dying in third person.** The figure stays drawn, and the death overlay (hud pass) covers it. The wiring is checked in the Task 5 smoke test.

---

### Task 1: Shared walk cycle

**Files:**
- Modify: `src/body.rs` — add `Body::horizontal_step`.
- Modify: `src/mobs/model.rs` — add `limb_swing`, and move `MAX_SWING`, `SWING_STRIDE` and `MOVING_EPSILON` here from `mobs/mod.rs`.
- Modify: `src/mobs/mod.rs` — `Mob::pose` and `Mob::update` use the helpers.
- Modify: `src/player.rs` — add a `walked` field and the `walked()`, `horizontal_step()` and `interpolated_feet(alpha)` accessors.

**Interfaces:**
- Produces:
  - `Body::horizontal_step(&self) -> f32`: the length of `step_displacement()` with y dropped;
  - `model::limb_swing(walked: f32, step: f32) -> f32`: `MAX_SWING * sin(walked·π/SWING_STRIDE)` when `step > MOVING_EPSILON`, otherwise 0;
  - `Player::walked(&self) -> f32`;
  - `Player::horizontal_step(&self) -> f32`;
  - `Player::interpolated_feet(&self, alpha: f32) -> Vec3`.

- [ ] **Step 1: Write the failing tests.**
  - In `model.rs`:
    - `limbs_hold_still_when_the_step_did_not_move`: `limb_swing(0.5, 0.0) == 0.0` and `limb_swing(0.5, 1e-5) == 0.0`.
    - `limbs_swing_with_the_distance_walked`: `limb_swing(0.5, 0.07)` ≈ `MAX_SWING` (sin π/2), and `limb_swing(1.0, 0.07)` ≈ 0.
  - In `player.rs`:
    - `walking_adds_up_the_distance_walked`: walk forward for 60 steps on flat ground; `walked()` ≈ 4.3 (±0.05) and `horizontal_step()` ≈ 4.3/60.
    - `standing_still_walks_nowhere`: after 30 steps with no input, `horizontal_step() == 0.0`.
- [ ] **Step 2: Run** `cargo test limb walked standing_still`. Expected: compile errors (functions missing).
- [ ] **Step 3: Implement.** In `Player::step`, after either `walk` or `fly`, do `self.walked += self.body.horizontal_step()`. `Mob` drops its own `horizontal(step_displacement)` computations in favour of `body.horizontal_step()` and `model::limb_swing`.
- [ ] **Step 4: Run** `cargo test`. Expected: all pass, including the existing mob walk tests.
- [ ] **Step 5: Commit** "M9g: shared walk cycle".

### Task 2: Camera behind the eye

**Files:**
- Modify: `src/camera.rs`.

**Interfaces:**
- Produces:
  - `pub enum View { #[default] First, Third }` (derives `Clone, Copy, Debug, Default, PartialEq, Eq`), with `toggle(self) -> View` and `name(self) -> &'static str` ("first person" / "third person");
  - `Camera::set_back(&mut self, back: f32)`;
  - `Camera::pitch(&self) -> f32`;
  - `pub fn third_person_back(eye: Vec3, look: Vec3, is_solid: impl Fn(IVec3) -> bool) -> f32`;
  - consts `THIRD_PERSON_BACK: f32 = 4.0` and `WALL_GAP: f32 = 0.3`.
- `Camera::position()` keeps meaning the eye. `view_proj` looks from `position - forward·back`. `to_world` stays at the eye, because it is only used for the first-person hand.

- [ ] **Step 1: Write the failing tests:**
  - `view_toggles_between_first_and_third_person`.
  - `third_person_looks_at_the_eye_from_behind`: with `set_back(4.0)`, `view_proj` maps the eye to NDC x, y ≈ 0 and clip w ≈ 4. `position()` is still the eye.
  - `with_nothing_behind_the_camera_backs_off_4`: `third_person_back(eye, look, |_| false) == 4.0`.
  - `the_camera_stops_short_of_a_wall_behind`: eye at z = 0.5 looking −Z, wall `|p| p.z == 2`, whose face is at z = 2, so 1.5 away. Result ≈ 1.2.
  - `a_wall_right_behind_puts_the_camera_at_the_eye`: wall face 0.2 behind gives 0.0.
  - `looking_up_the_camera_stops_above_the_ground`: eye at y = 11.62, ground `|p| p.y <= 9` (face at y = 10), look = up 80°. The camera point `eye - look·back` has y ≥ 10.
- [ ] **Step 2: Run** `cargo test camera`. Expected: compile errors.
- [ ] **Step 3: Implement** with `raycast_with_distance(eye, -look, THIRD_PERSON_BACK, is_solid)`, then `map_or(THIRD_PERSON_BACK, |(_, d)| (d - WALL_GAP).max(0.0))`.
- [ ] **Step 4: Run** `cargo test`. Expected: all pass.
- [ ] **Step 5: Commit** "M9g: third-person camera distance".

### Task 3: First-person hand

**Files:**
- Move: `src/mobs/model.rs` → `src/mobs/model/mod.rs` (`git mv`, no content change in this step).
- Create: `src/mobs/model/figure.rs`; register it with `mod figure; pub use figure::*;` in `model/mod.rs`.
- Modify: `src/mobs/model/mod.rs`. Extract these helpers and use them in `sword_vertices` and `bow_vertices`, without changing their output:
  - `fn chop(progress: Option<f32>) -> f32`;
  - `fn sword_hand(to_world, progress) -> Affine3A`, which is `to_world · T(GRIP) · Rx(−chop)`;
  - `fn bow_hand(to_world) -> Affine3A`, which is `to_world · T(BOW_GRIP)`;
  - `fn bow_with_arrow(transform, draw, out)`, the bow parts plus the nocked arrow while drawing.
- Spec module list: change `model.rs` to `model/` (`mod.rs`: mobs, sword, bow, arrow; `figure.rs`: the player).

**Interfaces:**
- Produces:
  - `pub enum Held { Sword(Option<f32>), Bow(Option<f32>) }`: swing progress or draw;
  - `pub fn hand_vertices(to_world: Affine3A, held: Held) -> Vec<EntityVertex>`: the weapon vertices (same as `sword_vertices` / `bow_vertices`) followed by `ARM_BOXES = 2` boxes, a skin fist centred on the grip and a jacket sleeve;
  - colour consts `JACKET [0.71, 0.367, 0.025]`, `TROUSERS [0.040, 0.055, 0.107]`, `BOOTS [0.073, 0.030, 0.012]`, `SKIN [0.848, 0.522, 0.319]`, `HAIR [0.025, 0.012, 0.006]`, `PUPIL [0.01, 0.01, 0.02]`.
- Geometry:
  - The fist is a 0.12 cube.
  - The sleeve is 0.13 square and runs from the fist to `fist + FOREARM`, where `FOREARM = (0.35, −0.55, 0.45)` in camera space and the far end is off-screen at the lower right. It is oriented with `Quat::from_rotation_arc(Vec3::Z, FOREARM.normalize())`.
  - Sword fist: the handle middle, i.e. `(0, −0.07, 0)` in sword space mapped through `Rz(LEAN)·Rx(TILT)` into the `sword_hand` frame. The arm therefore chops with the sword.
  - Bow fist: the `bow_hand` origin, which is the riser centre.

- [ ] **Step 1: Write the failing tests** in `figure.rs`, using `to_world = Affine3A::IDENTITY`:
  - `the_hand_adds_a_fist_and_a_sleeve_to_the_weapon`: the vertex count equals the weapon's plus `ARM_BOXES·BOX_VERTICES`, for both weapons. With a drawn bow, the arrow is included.
  - `the_fist_holds_the_sword_handle`: the fist's centre (mean of its 36 vertices) is within 0.01 of the handle's centre (mean of the first 36 sword vertices), at progress `None` and `Some(0.5)`.
  - `the_fist_holds_the_bow_grip`: the fist centre is within 0.01 of `BOW_GRIP`.
  - `the_sleeve_runs_off_the_lower_right_of_the_screen`: the sleeve's far-end centre has `x > 0` and `y / −z < −tan(35°)` (below the bottom edge), and every sleeve vertex has `x > 0`.
- [ ] **Step 2: Run** `cargo test figure`. Expected: compile errors.
- [ ] **Step 3: Implement.** Do the `git mv` and the helper extraction first, and confirm `cargo test` still passes before adding `figure.rs` code.
- [ ] **Step 4: Run** `cargo test`. Expected: all pass, and the existing sword and bow tests are unchanged.
- [ ] **Step 5: Commit** "M9g: first-person hand".

### Task 4: Third-person figure

**Files:**
- Modify: `src/mobs/model/figure.rs`.

**Interfaces:**
- Consumes: `Held`, the colours, `sword_parts`, `bow_with_arrow`, `Part`, `parts_vertices`, `about`.
- Produces:
  - `pub struct Figure { pub feet: Vec3, pub yaw: f32, pub pitch: f32, pub swing: f32, pub held: Held }`;
  - `pub fn figure_vertices(figure: &Figure, out: &mut Vec<EntityVertex>)`: the body first (`BODY_BOXES = 14`), then the weapon.
- Body boxes, in local coordinates (left side = −X; mirror for the right side):
  - Leg: `[−0.24,0.15,−0.12]..[−0.01,0.75,0.12]` TROUSERS. Boot: `[−0.24,0,−0.15]..[−0.01,0.15,0.12]` BOOTS. Both swing about HIP `(0,0.75,0)`; the left side uses `+swing`.
  - Torso: `[−0.25,0.75,−0.14]..[0.25,1.35,0.14]` JACKET.
  - Sleeve: `[−0.41,0.87,−0.1]..[−0.25,1.35,0.1]` JACKET. Hand: `[−0.40,0.75,−0.09]..[−0.26,0.87,0.09]` SKIN. Both swing about SHOULDER `(0,1.35,0)`. The left arm uses `−swing`.
  - The right arm's angle depends on what it holds:
    - sword: `0.3 + SWING_LIFT·sin(π·p)`, with `SWING_LIFT = 1.2`;
    - bow: `π/2`.
  - Head: `[−0.22,1.35,−0.22]..[0.22,1.71,0.22]` SKIN. Hair: `[−0.23,1.71,−0.23]..[0.23,1.8,0.23]` and `[−0.23,1.45,0.22]..[0.23,1.71,0.25]`. Pupils: `[±0.05..±0.15, 1.58..1.65, −0.24..−0.22]` PUPIL. All four swing about NECK `(0,1.35,0)` by `pitch`.
- Whole body: `T(feet) · Ry(−yaw)`, the same convention as mobs.
- Weapon in the right hand, with the hand's centre at local `(0.33, 0.81, 0)`:
  - sword: `body · about(SHOULDER, Rx(angle)) · T(0.33, 0.81, −0.1) · Rx(−π/2)`, so the blade points forward from the fist;
  - bow: `body · T(hand centre after the π/2 arm rotation)`, i.e. local `(0.33, 1.35, −0.54)`; the bow stays upright and its arrow points −Z.

- [ ] **Step 1: Write the failing tests** (feet at `(10, 64, −3)` unless stated otherwise):
  - `the_figure_stands_on_its_feet_and_is_1_8_tall`: across the body vertices, min y = feet.y and max y = feet.y + 1.8 (pitch 0).
  - `the_figure_faces_its_yaw`: at yaw = π/2 (facing +X), the pupils' centre x > feet.x + 0.2.
  - `the_head_turns_with_pitch_about_the_neck`:
    - at pitch 0.8 the pupils are higher than at pitch 0, and at −0.8 lower;
    - at pitch ±1.55, every head vertex stays within 0.6 of the neck point `feet + (0, 1.35, 0)`.
  - `walking_swings_the_legs_opposite_ways`: with swing 0.5 at yaw 0, the left boot centre z < feet.z and the right boot centre z > feet.z.
  - `the_sword_is_in_the_right_hand_and_points_forward`: at yaw 0, the sword vertices' mean x > feet.x + 0.2, and their min z < feet.z − 0.6.
  - `swinging_the_sword_lifts_the_right_arm`: the right hand's centre y at progress `Some(0.5)` is greater than at `None`.
  - `the_bow_is_held_out_at_shoulder_height`: the bow vertices' centre is within 0.1 of feet + `(0.33, 1.35, −0.54)` at yaw 0.
  - `a_drawn_bow_carries_an_arrow`: the vertex count with `Bow(Some(1.0))` = count with `Bow(None)` + `ARROW_VERTICES`.
- [ ] **Step 2: Run** `cargo test figure`. Expected: compile errors.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test`. Expected: all pass.
- [ ] **Step 5: Commit** "M9g: third-person figure".

### Task 5: Wiring, smoke test and notes

**Files:**
- Modify: `src/app.rs`, `src/renderer/entity.rs`, `src/renderer/mod.rs` (comments only).
- Create: `docs/notes/M9g.md`.

**Interfaces:**
- Consumes everything above.
- New `App` field: `view: View`. `KeyCode::KeyV` toggles it and logs `View: {name}`.
- Each frame, after the eye is interpolated:
  - set `held` from the weapon;
  - `camera.set_back(0.0)` in first person, or `third_person_back(eye, camera.forward(), |p| self.world.is_solid(p))` in third person;
  - first person: `set_hand(&hand_vertices(to_world, held))`;
  - third person: `figure_vertices(&Figure { feet: player.interpolated_feet(alpha), yaw: camera.yaw(), pitch: camera.pitch(), swing: limb_swing(player.walked(), player.horizontal_step()), held }, &mut entities)` and `set_hand(&[])`.

- [ ] **Step 1: Wire it up.** Then run `cargo build`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check`. Expected: clean.
- [ ] **Step 2: Smoke test** in Xephyr `:5`, with mobs off and screenshots compared by region:
  - first person: the hand is visible at the lower right with the sword and with the bow;
  - V logs `View: third person`, and the screen centre changes (the figure appears);
  - walking in third person: two screenshots taken mid-walk differ in the figure region;
  - V mid-draw keeps the draw, and releasing shoots (`Shot an arrow`);
  - V again returns to first person;
  - backing into a wall in third person: the screenshot shows no sky through the wall;
  - no errors in the log.
- [ ] **Step 3: Write** `docs/notes/M9g.md` (Chinese): how to play, what the smoke test saw, the camera-behind-the-eye idea, why the camera keeps the eye position, the child module visibility trick, and pitfalls.
- [ ] **Step 4: Run** `cargo test`. Expected: all pass. Commit "M9g: wire up the player figure".
