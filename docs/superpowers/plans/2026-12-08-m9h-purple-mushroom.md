# M9h Purple Mushroom Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A third mob, the purple mushroom: it keeps 8–14 blocks from the player and every 2 s spits an arcing spore ball that hurts the player.

**Architecture:** The spore ball is pure logic in a new `src/mobs/spore.rs` (aim, fly, hit) built on M9f's `projectile.rs`. The mushroom is a new `MobKind` in `src/mobs/mod.rs`: `decide` keeps its distance, and `step` reports `Act::Spit`. `Mobs` owns the flying spores, steps them before the mobs, and hurts the player through `Player::hurt`. The model (`mobs/model/mod.rs`) gains the mushroom's 8 boxes and a glowing spore cube, drawn in the existing entity vertex array.

**Tech Stack:** Rust 2024, glam 0.34. No new dependencies.

**Spec:** voxel-game-spec.md: §6 「怪物（M9b）」 table and behaviour bullets, 「紫蘑菇的孢子球（M9h）」, §5 module list, §7 「M9h：紫蘑菇」.

## Global Constraints

- No new crates. Pure-logic modules (`mobs/spore.rs`, `mobs/mod.rs`, `mobs/model/*`) use no wgpu or winit types.
- Comments in Chinese (a learning project; explain the why). Log and panic messages in English.
- Names and looks are this project's own: the mushroom is "紫蘑菇" / `MobKind::Mushroom`.
- Mushroom: hitbox 0.8 × 1.4, 12 health, 2.0 blocks/s for both approaching and backing off, spawn weight 1 (mudling : keg : mushroom = 3 : 1 : 1).
- Distance keeping while chasing: horizontal distance > 14 → walk toward; < 8 → walk straight away; 8–14 → stand. It always faces the player while chasing. Chase start and lose distances stay 20 / 28.
- Spit: while chasing and horizontal distance ≤ 16, every 2 s. The first spit happens immediately on entering 16. The mushroom does not spit while dying, or with no target (player flying or dead).
- Aim at the player's hitbox centre at spit time, with no lead. Horizontal speed 10; T = horizontal distance / 10, at least 0.25 s; v_y = Δy / T + ½ · g · T; g = 12.
- Hits: the first solid block on the step's segment, or the player hitbox expanded by 0.15 if nearer. Player hit: 3 damage, knockback along the flight's horizontal direction, 4 horizontal and 3 up. Block hit: the ball vanishes. Mobs are not hit.
- A ball vanishes after 4 s of flight or below y < 0. F5 (mobs off) removes flying balls.
- Look: 0.3 glowing pink-violet cube, sRGB (230, 150, 255). Mushroom colours as sRGB, converted to linear in code: stem (235, 225, 205), cap (130, 50, 170), crown (155, 75, 195), eyes glowing (255, 220, 90), mouth (45, 15, 55).

## Review Focus

1. **Player straight above or below the mushroom** (pillar, cliff). Aim must not divide by zero, and no NaN may reach the vertices. Test `a_target_straight_above_gives_a_finite_launch` (Task 1).
2. **Player exactly on top of the mushroom (to_player = 0) or backing into a wall.** No NaN direction, and the mushroom keeps a valid yaw. Test `a_mushroom_on_top_of_the_player_stays_finite` (Task 2).
3. **Player flies up or dies while balls are in flight.** Balls already flying pass through a non-target player and do no damage; no new spits. Tests `without_a_target_a_spore_flies_through` (Task 1) and `a_mushroom_without_a_target_never_spits` (Task 2).
4. **Ball blocked by a block in front of the player.** It must never damage through blocks. Test `a_block_in_front_of_the_player_shields_them` (Task 1).
5. **F5 with balls in flight, and a dying mushroom.** Balls are removed and the dying mushroom stops spitting. Tests `turning_mobs_off_removes_the_spores` (Task 4) and `a_dying_mushroom_does_not_spit` (Task 2).

---

### Task 1: Spore ball logic

**Files:**
- Create: `src/mobs/spore.rs` (declared `mod spore;` in `src/mobs/mod.rs`)

**Interfaces:**
- Consumes: `projectile::{Projectile, sweep}`, `combat::ray_aabb(origin, dir, &Aabb) -> Option<f32>` (0 when starting inside), `collision::Aabb::expand`.
- Produces (all `pub(super)`):
  - `fn aim(from: Vec3, to: Vec3) -> Vec3`
  - `struct Spore`, with `Spore::launch(from: Vec3, at: Vec3) -> Spore`, `Spore::step(&mut self, target: Option<&Aabb>, dt: f32, is_solid: impl Fn(IVec3) -> bool) -> Fate`, and `Spore::position(&self, alpha: f32) -> Vec3` (interpolated between the previous and current step).
  - `#[derive(Clone, Copy, Debug, PartialEq)] enum Fate { Flying, Gone, HitPlayer { dir: Vec3 } }`, where `dir` is the unit flight direction of the hitting segment.

- [ ] **Step 1: Write the failing tests** in `spore.rs`'s `mod tests` (DT = `crate::timestep::PHYSICS_DT`). Helper `fly_until(spore, steps, target, is_solid) -> (Fate, Vec3)` returns the first non-`Flying` fate and the last position.
  - `a_spore_aimed_at_a_point_passes_close_to_it`: for targets at (+12, 0, 0), (+9, +3, +4) and (−6, −4, 0) from (0.5, 70, 0.5), with no blocks and no target, step until the horizontal distance travelled ≥ the target's horizontal distance. The position is then within 0.2 of the target.
  - `a_target_straight_above_gives_a_finite_launch`: `aim(p, p + Y*5)` is finite, its horizontal part is 0, and y > 0. `aim(p, p)` is finite.
  - `a_spore_hits_the_player_in_its_path`: target = `Player::new((6.5, 64, 0.5)).aabb()`, launched from (0.5, 65.0, 0.5) at the box centre over ground y ≤ 63. Within 120 steps the result is `HitPlayer { dir }` with dir.x > 0.9.
  - `a_block_in_front_of_the_player_shields_them`: as above, but x = 3 is solid for y ≤ 70. The result is `Gone`, never a hit, and the position never passes x = 3.0.
  - `without_a_target_a_spore_flies_through`: the same shot with `target = None` is still `Flying` after it passes x = 7.
  - `a_spore_vanishes_after_4_seconds`: launched with `aim` from y 1000 to a point 40 blocks away, with no blocks. It is still `Flying` after 234 steps (3.9 s) and `Gone` within 246 steps (4.1 s). A window, because a timer summed in f32 over 240 steps lands a hair either side of 0.
  - `a_spore_below_the_world_is_gone`: started at y 0.5 falling, it reaches `Gone` once y < 0.
  - `position_interpolates_between_steps`: after one step, `position(0.0)` is the launch point and `position(1.0)` is the new position.
- [ ] **Step 2: Run** `cargo test spore` and expect a compile failure (no `spore` module).
- [ ] **Step 3: Implement** the module. Constants: `SPEED = 10.0`, `GRAVITY = 12.0`, `MIN_FLIGHT = 0.25`, `LIFE = 4.0`, `RADIUS = 0.15`. `step` order, mirroring `arrows.rs`:
  1. `prev = pos`; life −= dt; at life ≤ 0 return `Gone`;
  2. `flight.step(GRAVITY, dt)`;
  3. `sweep(prev, pos)` gives `reach` (the block distance, or the segment length);
  4. if `reach > 0` and the target's `aabb.expand(RADIUS)` is hit by `ray_aabb(prev, dir)` at ≤ reach, return `HitPlayer { dir }`;
  5. a block hit returns `Gone`;
  6. pos.y < 0 returns `Gone`;
  7. otherwise `Flying`.

  The module doc (Chinese) explains the aim formula (why ½·g·T, the 0.25 s floor) and why the radius expands the player box instead of the ball.
- [ ] **Step 4: Run** `cargo test spore` and expect all to pass. Then run `cargo test` and expect all to pass.
- [ ] **Step 5: Commit** `M9h: spore balls`.

### Task 2: Mushroom behaviour

**Files:**
- Modify: `src/mobs/mod.rs` (`MobKind`, stats, `pick_kind`, `decide`, `step`, `Act`, new `Mob::mouth`, module doc)

**Interfaces:**
- Consumes: nothing from Task 1 yet (`Act::Spit` carries no data).
- Produces: `MobKind::Mushroom`; `Act::Spit`; `fn mouth(&self) -> Vec3` (feet + Y·0.55 + heading(yaw)·0.35); constants `KEEP_NEAR = 8.0`, `KEEP_FAR = 14.0`, `SPIT_RANGE = 16.0`, `SPIT_INTERVAL = 2.0`, `MUSHROOM_WEIGHT = 1.0`; `MUSHROOM: Stats { width: 0.8, height: 1.4, health: 12, chase_speed: 2.0 }`.

- [ ] **Step 1: Write the failing tests**, using helper `mushroom_at(x, z)` and the existing `player_at`, `ground`, `DT`:
  - `spawns_are_three_mudlings_to_one_keg_to_one_mushroom` replaces `spawns_are_three_mudlings_to_one_keg`: 0.0 and 0.59 give Mudling, 0.6 and 0.79 give Keg, 0.8 and 0.99 give Mushroom.
  - `a_mushroom_has_a_0_8_by_1_4_body_and_dies_to_3_sword_hits`: the box size; `strike` twice leaves 2, the third leaves 0.
  - `a_far_mushroom_walks_closer_at_2_blocks_per_second`: player 18.5 away on X. After 60 steps it is chasing, x ≈ 2.5 ± 0.1, facing +X.
  - `a_near_mushroom_backs_off_facing_the_player`: player 5 away on +X. After 60 steps feet.x ≈ 0.5 − 2.0 ± 0.1 and yaw still faces +X.
  - `between_8_and_14_blocks_a_mushroom_stands`: player 11 away. After 60 steps it has moved < 0.05 horizontally.
  - `a_mushroom_spits_at_once_and_then_every_2_seconds`: player 11 away. Step 0 returns `Some(Act::Spit)`; steps 1..=114 return `None`; one of steps 115..=125 returns `Some(Act::Spit)`. A window for the same f32 reason.
  - `a_mushroom_does_not_spit_beyond_16_blocks`: player 18.5 away. No `Spit` in 30 steps, while chasing.
  - `a_mushroom_without_a_target_never_spits`: `target = None`, 300 steps, no `Spit`.
  - `a_dying_mushroom_does_not_spit`: `hurt` to 0, then step at 11 away. No `Spit` in 120 steps.
  - `a_mushroom_on_top_of_the_player_stays_finite`: player at the same feet. 60 steps; feet and yaw are finite.
  - `the_mouth_is_in_front_of_the_face`: yaw = π/2 (facing +X) gives mouth ≈ feet + (0.35, 0.55, 0).
- [ ] **Step 2: Run** `cargo test mobs::tests` and expect failures to compile (no `Mushroom`).
- [ ] **Step 3: Implement.**
  - In `decide`'s chase branch, a mushroom returns ±`normalize_or_zero` · 2.0, or zero, by the 8 / 14 band, before the `in_reach` stop.
  - In `step`, the mushroom spits when `is_chasing()`, its cooldown is ≤ 0, and the pre-walk horizontal distance ≤ 16. Then `cooldown = SPIT_INTERVAL` and it returns `Some(Act::Spit)`. Melee stays mudling-only.
  - The `mobs::update` match gets a temporary `Some(Act::Spit) => {}` arm (wired in Task 4).
  - The module doc gains a "## 紫蘑菇：保持距离" section with the 8 / 14 / 16 diagram.
- [ ] **Step 4: Run** `cargo test` and expect all to pass.
- [ ] **Step 5: Commit** `M9h: mushroom behaviour`.

### Task 3: Mushroom and spore models

**Files:**
- Modify: `src/mobs/model/mod.rs`

**Interfaces:**
- Consumes: `MobKind::Mushroom` (Task 2).
- Produces: `fn mushroom(swing: f32) -> [Part; 8]`, used by `mob_vertices`; `pub(super) fn spore_vertices(center: Vec3, out: &mut Vec<EntityVertex>)` (one glowing cube with half-size 0.15).

- [ ] **Step 1: Write the failing tests:**
  - `a_mushroom_is_1_4_tall_and_stands_on_its_feet`: the bounds' min.y equals the feet and max.y equals feet + 1.4.
  - `a_mushroom_cap_overhangs_its_stem`: the cap-coloured vertices span x ≥ 1.0 wide, and the stem-coloured vertices span ≤ 0.6. Use the existing colour-matching helper.
  - `a_mushroom_s_legs_swing_opposite_ways` (part centres 0 and 1).
  - `a_spore_is_a_glowing_0_3_cube_around_its_centre`: 36 vertices, bounds 0.3 × 0.3 × 0.3 centred on the given point, every vertex coloured SPORE (unshaded).
- [ ] **Step 2: Run** `cargo test model` and expect failures to compile.
- [ ] **Step 3: Implement.** Parts in this order: left leg, right leg (pivot (0, 0.3, 0)), stem (0.6 wide, 0.3..0.95), cap brim (1.1 wide, 0.95..1.15), crown (0.8 wide, 1.15..1.4), two glowing eyes on the stem front at y 0.72..0.82, mouth at y 0.5..0.6. Colours from the Global Constraints, as linear values with the sRGB in a comment, like the existing colours.
- [ ] **Step 4: Run** `cargo test` and expect all to pass.
- [ ] **Step 5: Commit** `M9h: mushroom and spore models`.

### Task 4: Wire the spores into `Mobs`

**Files:**
- Modify: `src/mobs/mod.rs` (`Mobs` field `spores: Vec<Spore>`, `update`, `toggle`, `vertices`, module doc)
- Create: `docs/notes/M9h.md` (Chinese learning notes)

**Interfaces:**
- Consumes: `Spore`, `Fate` (Task 1); `Act::Spit`, `Mob::mouth` (Task 2); `model::spore_vertices` (Task 3).
- Produces: constants `SPORE_DAMAGE = 3`, `SPORE_PUSH = 4.0`, `SPORE_UP = 3.0`. No public API change.

- [ ] **Step 1: Write the failing tests** (world-backed, using `world()`, `player_at_spawn`, `flying_player`, and `mobs_with`; the spawn row x ∈ −1..3 is flat):
  - `a_mushroom_next_to_the_player_spits_a_spore_that_hurts`: mushroom at feet + X·2.0. After one update there is one spore. After 60 updates the player's health is 17.
  - `a_spore_hit_pushes_the_player_away_from_the_mushroom`: after the hit, the player's feet x is below the spawn x.
  - `turning_mobs_off_removes_the_spores`: after one update (one spore), `toggle()` leaves an empty spore list and `vertices(1.0)` is empty.
  - `flying_players_are_not_hit_by_spores`: start a spore aimed at the player, then make the player fly. 60 updates; health stays 20.
  - `spores_are_drawn_with_the_mobs`: with one spore, `vertices(1.0).len()` = mob vertices + 36.
- [ ] **Step 2: Run** `cargo test mobs::tests` and expect failures (no spores).
- [ ] **Step 3: Implement.** In `update`, after spawning:
  1. compute `target`;
  2. step all spores with `|pos| world.is_solid(pos)`, keeping `Flying` and collecting `HitPlayer` dirs;
  3. for each hit, call `player.hurt(SPORE_DAMAGE, horizontal(dir).normalize_or_zero() * SPORE_PUSH, SPORE_UP)` and log at info `A spore ball hit the player`;
  4. then the mob loop, where `Act::Spit` pushes `Spore::launch(mob.mouth(), target_center)` and logs at debug `A mushroom spat a spore ball`.

  `toggle` off clears `spores`. `vertices` reserves and appends the spores. The module doc gains "## 孢子球" (order: spores before mobs, why `World::is_solid` and not the collision variant, F5).
- [ ] **Step 4: Run** `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check`, and expect all to pass.
- [ ] **Step 5: Smoke test** in Xephyr `:5`: run the game from a scratch cwd with `RUST_LOG=warn,mycraft=info,mycraft::mobs=debug`, stay on the ground for up to 90 s, and respawn by clicking when dead.
  - Expect `A mushroom spat a spore ball` and `A spore ball hit the player` with `Took 3 damage` in the log.
  - Expect a screenshot showing a purple mushroom, and no errors.
- [ ] **Step 6: Write `docs/notes/M9h.md`**, covering how to play and what to look for, the aim formula, the distance bands, why spores step before the mobs, reuse of projectile.rs, and the pitfalls met.
- [ ] **Step 7: Commit** `M9h: wire up the mushroom's spores`.
