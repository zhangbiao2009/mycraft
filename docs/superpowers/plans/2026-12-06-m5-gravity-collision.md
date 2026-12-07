# M5：重力和碰撞 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 默认是行走模式：出生时站在地面上，能在地形上走、跳上 1 格高的台阶，不会卡进墙里、也不会掉出地图；F 切换到飞行（无重力、无碰撞）。

**Architecture:** 先用 TDD 写四块纯逻辑，都不依赖 wgpu 和 winit：
- `src/timestep.rs`：固定时间步长（60 Hz）的累加器，算出这一帧跑几步物理和插值系数；
- `src/collision.rs`：AABB 在方块世界里按 X、Y、Z 三个轴分别移动、碰到实心方块就停下（从 `player.rs` 挪过来的 `Aabb` 也放这里）；
- `src/player.rs`：玩家的状态（脚底位置、速度、是否着地、行走 / 飞行）和每一步物理；
- `src/world/mod.rs` + `src/player.rs`：碰撞时世界外面算不算实心、出生点、周围区块没加载完时暂停行走。

然后 `app.rs` 用固定步长驱动玩家，相机跟着插值后的眼睛位置走，F 切换模式，标题栏显示模式。

**Tech Stack:** 和 M4 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3），不加新依赖。

**Spec:** `voxel-game-spec.md`。M5 在 §7，用到的规则在：
- §4「坐标系」「世界边界和未加载区域」「操作」；
- §5「主循环」（固定时间步长、插值）；
- §6「玩家与碰撞」。

另外，对话里已经确认的做法（spec 没写到的）记在下面 Global Constraints 的「已确认」里。

## Global Constraints

- 不加新依赖。edition 2024；注释用中文，日志和 panic 信息用英文；关键概念在注释里解释。
- 纯逻辑代码（`timestep.rs`、`collision.rs`、`player.rs`、`world/*`、`debug.rs`）严格 TDD，不能用 wgpu / winit 的类型；渲染、窗口、输入代码不写单元测试、不做 mock。
- 玩家 AABB：宽 0.6、高 1.8，眼睛高度 1.62（已有常量）。
- 物理常量（spec §6，做成 `pub const`）：`GRAVITY = 32.0`、`JUMP_SPEED = 9.0`、`WALK_SPEED = 4.3`、`FLY_SPEED = 11.0`、`MAX_FALL_SPEED = 60.0`，单位是格和秒。
- 碰撞（spec §6）：**按 X、Y、Z 三个轴依次移动并解决碰撞**；一步里任何一个轴的位移超过 **0.5 格**就拆成多个子步；停下时和方块表面留 **0.001 格**的间隙（`SKIN`）。
- 主循环（spec §5）：物理用**固定时间步长 1/60 秒**；每帧最多补 **5 步**，超出的时间丢掉；渲染时按 `alpha = accumulator / dt` 在上一步和这一步之间插值玩家位置；鼠标转视角不进固定步长（照旧每帧直接转）。
- 世界边界（spec §4）：碰撞时 **y < 0 一律实心**，**y ≥ 128 一律空气**，**未加载的区块实心**（"未加载"和 M4 一样指没有网格的区块，即 `World::block` 返回 `None`）；射线拾取的规则不变（当作空气）。
- 出生点（spec §6）：x = 0.5，z = 0.5，脚站在这一列**最高的实心方块**上面（可能是树顶）。
- 玩家所在区块和它的 3×3 邻居没加载完之前，暂停行走模式的物理（spec §6）。
- 操作（spec §4）：默认行走；F 切换行走 / 飞行；空格：行走时跳、飞行时上升；Shift：飞行时下降。
- 飞行模式：无重力、无碰撞，速度 11。
- **已确认**（对话里定下的）：
  - 水平速度直接等于"输入方向 × 速度"，没有加速和惯性（空中也一样能控制方向）；
  - 按住空格，落地后自动再跳；
  - 在方块里面按 F 切回行走：把玩家往上挪到第一个身体放得下的高度，永远不会卡住；
  - 标题栏显示当前模式 `walk` / `fly`；切换时日志 `Mode: walk` / `Mode: fly`。
- 看门狗照旧：物理在 `RedrawRequested` 的 `Stage::Update` 里跑。
- 每个里程碑：`/simplify`；`cargo build`、`cargo test`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --check` 全过；学习笔记 `docs/notes/M5.md`。

## Review Focus

1. **走平地时卡在方块的接缝上。** 地面由一格格方块拼成，走过格子边界时不能被绊住、不能往下陷，速度要稳定在 4.3。（Task 3 `walking_across_flat_ground_never_catches_on_block_edges`）
2. **斜着撞墙就停住。** 斜着走进墙，应该沿着墙滑过去，而不是整个停下。（Task 3 `walking_diagonally_into_a_wall_slides_along_it`）
3. **站在边缘掉下去。** 身体只有一小部分压在方块上（悬在台阶边上）时，要能站住。（Task 3 `standing_half_over_an_edge_does_not_fall`）
4. **低天花板下起跳。** 头顶只有 0.2 格空隙时起跳，撞到天花板要马上往下落，不能贴在天花板上，也不能穿过去。（Task 3 `jumping_under_a_low_ceiling_falls_straight_back`）
5. **挖掉脚下的方块还浮在空中。** 着地状态每一步都要重新判断，脚下空了就开始往下掉。（Task 3 `digging_the_block_underfoot_makes_the_player_fall`）

---

### Task 1: 固定时间步长（`src/timestep.rs`）

**Files:**
- Create: `src/timestep.rs`
- Modify: `src/main.rs`（加 `mod timestep;`）

**Interfaces:**
- Produces:
  - `pub const PHYSICS_DT: f32 = 1.0 / 60.0;`、`pub const MAX_STEPS_PER_FRAME: u32 = 5;`
  - `#[derive(Default)] pub struct FixedTimestep { accumulator: f32 }`
  - `pub fn advance(&mut self, frame_time: f32) -> u32`：加上这一帧的时间，返回要跑几步物理。超过 `MAX_STEPS_PER_FRAME` 时只跑 5 步，多出来的整步丢掉，累加器只留不到一步的零头。
  - `pub fn alpha(&self) -> f32`：`accumulator / PHYSICS_DT`，在 `[0, 1)` 里。

- [ ] **Step 1: 写失败的测试**

```rust
const DT: f32 = PHYSICS_DT;

#[test]
fn one_step_worth_of_time_runs_one_step() {
    let mut t = FixedTimestep::default();
    assert_eq!(t.advance(DT), 1);
    assert!(t.alpha().abs() < 1e-4);
}

#[test]
fn short_frames_add_up_and_alpha_says_how_far_into_the_next_step() {
    let mut t = FixedTimestep::default();
    assert_eq!(t.advance(DT * 0.5), 0);
    assert!((t.alpha() - 0.5).abs() < 1e-4);
    assert_eq!(t.advance(DT * 0.5), 1);
    assert!(t.alpha().abs() < 1e-4);
}

/// 120 Hz 的屏幕：每两帧跑一步物理。
#[test]
fn a_120_hz_display_steps_every_other_frame() {
    let mut t = FixedTimestep::default();
    let steps: Vec<u32> = (0..6).map(|_| t.advance(DT * 0.5)).collect();
    assert_eq!(steps, [0, 1, 0, 1, 0, 1]);
}

/// 卡了一秒：最多补 5 步，剩下的时间丢掉，不会越积越多。
#[test]
fn a_long_stall_runs_at_most_5_steps_and_drops_the_rest() {
    let mut t = FixedTimestep::default();
    assert_eq!(t.advance(1.0), MAX_STEPS_PER_FRAME);
    assert!((0.0..1.0).contains(&t.alpha()));
    assert_eq!(t.advance(0.0), 0);
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test timestep`
Expected: 编译失败，找不到 `FixedTimestep`、`PHYSICS_DT`。

- [ ] **Step 3: 实现 `FixedTimestep`**。中文注释讲清楚：为什么物理要固定步长（帧率不同，跳的高度、落地的结果也不同）、累加器怎么工作（配一个 ASCII 时间轴）、为什么最多 5 步（死亡螺旋）、`alpha` 拿来干什么。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test timestep`
Expected: 4 个测试通过。`FixedTimestep` 在 Task 5 才用上，clippy 报未使用时先在 `impl` 和常量上加 `#[allow(dead_code)]`，Task 5 删掉。

- [ ] **Step 5: 提交**

```bash
git add src/timestep.rs src/main.rs
git commit -m "M5: fixed timestep"
```

### Task 2: AABB 和方块的碰撞（`src/collision.rs`）

**Files:**
- Create: `src/collision.rs`
- Modify: `src/player.rs`（`Aabb`、`TOUCH_TOLERANCE` 和测它们的 3 个测试挪到 `collision.rs`，`player.rs` 改成 `use crate::collision::Aabb`）、`src/main.rs`（加 `mod collision;`）

**Interfaces:**
- Produces:
  - `pub const SKIN: f32 = 0.001;`、`pub const MAX_SUBSTEP: f32 = 0.5;`
  - `Aabb { pub min: Vec3, pub max: Vec3 }`、`Aabb::overlaps_block(&self, IVec3) -> bool`（原样挪过来）。
  - `pub fn overlaps_solid(aabb: &Aabb, is_solid: impl Fn(IVec3) -> bool) -> bool`：AABB 覆盖到的格子里有没有实心的、并且真的重叠（只是贴着不算，用 `overlaps_block` 判断）。
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Moved { pub offset: Vec3, pub blocked: BVec3 }`
  - `pub fn move_and_collide(aabb: Aabb, displacement: Vec3, is_solid: impl Fn(IVec3) -> bool) -> Moved`：按 X、Y、Z 的顺序，每个轴单独移动；移动的那一面会进入（或正好碰到）的格子里，离得最近的实心格挡住它，停在格子前面 `SKIN` 处；**只会停下，不会往回退**（已经贴着或者陷进去一点时，这个轴就不动）。任何一个轴的位移超过 `MAX_SUBSTEP` 时，平均拆成 `ceil(最大分量 / MAX_SUBSTEP)` 个子步，每个子步都按 X、Y、Z 走一遍；某个轴被挡住后，后面的子步这个轴不再动。`offset` 是实际移动的距离，`blocked` 是每个轴有没有被挡住。

- [ ] **Step 1: 写失败的测试**（`collision.rs` 末尾）

```rust
/// 地面：y ≤ 63 的格子都是实心的，顶面在 y = 64。
fn ground(p: IVec3) -> bool { p.y <= 63 }
/// 最小角在 `min`、0.6 × 1.8 × 0.6 的盒子（和玩家一样大）。
fn body(min: Vec3) -> Aabb { Aabb { min, max: min + Vec3::new(0.6, 1.8, 0.6) } }

#[test]
fn falling_onto_the_ground_stops_one_skin_above_it() {
    let moved = move_and_collide(body(Vec3::new(0.2, 65.0, 0.2)), Vec3::new(0.0, -2.0, 0.0), ground);
    assert!((65.0 + moved.offset.y - (64.0 + SKIN)).abs() < 1e-5);
    assert_eq!(moved.blocked, BVec3::new(false, true, false));
}

#[test]
fn resting_on_the_ground_and_pushing_down_stays_put_and_is_blocked() {
    let moved = move_and_collide(body(Vec3::new(0.2, 64.0 + SKIN, 0.2)), Vec3::new(0.0, -0.01, 0.0), ground);
    assert!(moved.offset.y.abs() < 1e-6);
    assert!(moved.blocked.y);
}

#[test]
fn a_wall_stops_one_axis_and_the_others_still_move() {
    let wall = |p: IVec3| p.x >= 10;
    let moved = move_and_collide(body(Vec3::new(8.9, 64.0, 0.2)), Vec3::new(1.0, 0.0, 0.5), wall);
    assert!((8.9 + 0.6 + moved.offset.x - (10.0 - SKIN)).abs() < 1e-5);
    assert_eq!(moved.offset.z, 0.5);
    assert_eq!(moved.blocked, BVec3::new(true, false, false));
}

#[test]
fn open_air_does_not_block() {
    let d = Vec3::new(0.3, -0.4, 0.2);
    assert_eq!(move_and_collide(body(Vec3::ZERO), d, |_| false), Moved { offset: d, blocked: BVec3::FALSE });
}

/// 一步下落 25 格，也不能穿过 1 格厚的地板。
#[test]
fn a_fast_fall_does_not_pass_through_a_one_block_floor() {
    let floor = |p: IVec3| p.y == 10;
    let moved = move_and_collide(body(Vec3::new(0.2, 30.0, 0.2)), Vec3::new(0.0, -25.0, 0.0), floor);
    assert!((30.0 + moved.offset.y - (11.0 + SKIN)).abs() < 1e-4);
}

/// 正好贴着墙（没有间隙）：往墙里推不动、也不往回退；沿着墙走不受影响。
#[test]
fn a_body_touching_a_wall_slides_along_it_but_does_not_move_into_it() {
    let wall = |p: IVec3| p.x >= 10;
    let touching = body(Vec3::new(9.4, 64.0, 0.2));
    assert_eq!(move_and_collide(touching, Vec3::new(0.0, 0.0, 1.0), wall).offset, Vec3::new(0.0, 0.0, 1.0));
    let pushed = move_and_collide(touching, Vec3::new(0.1, 0.0, 0.0), wall);
    assert_eq!(pushed.offset.x, 0.0);
    assert!(pushed.blocked.x);
}

#[test]
fn a_body_only_touching_blocks_does_not_overlap_them() {
    assert!(!overlaps_solid(&body(Vec3::new(0.2, 64.0, 0.2)), ground));
    assert!(overlaps_solid(&body(Vec3::new(0.2, 63.9, 0.2)), ground));
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test collision`
Expected: 编译失败，找不到 `move_and_collide`、`Moved`、`SKIN`、`overlaps_solid`。

- [ ] **Step 3: 实现**。挪 `Aabb` 时把它的文档注释和 ASCII 图一起挪过去，`player.rs` 顶部的模块注释相应改短。中文注释讲清楚：为什么三个轴分开走（斜着撞墙能沿墙滑、不会卡在角上）、为什么要留间隙（浮点误差会让下一步算成"已经陷进去"）、为什么要拆子步（一步走太远会直接跳过薄墙，"隧穿"，配 ASCII 图）。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test collision && cargo test player`
Expected: 新的 7 个测试和挪过来的 3 个都通过；`player.rs` 剩下的测试照常通过。

- [ ] **Step 5: 提交**

```bash
git add src/collision.rs src/player.rs src/main.rs
git commit -m "M5: AABB collision against blocks"
```

### Task 3: 玩家的移动、重力和飞行（`src/player.rs`）

**Files:**
- Modify: `src/player.rs`、`src/camera.rs`（`MoveInput` 挪到 `player.rs`，`camera.rs` 和 `src/input.rs` 改成从 `crate::player` 引入）、`src/input.rs`

**Interfaces:**
- Consumes: Task 2 的 `Aabb`、`move_and_collide`、`Moved`、`overlaps_solid`、`SKIN`。
- Produces:
  - 常量：`pub const GRAVITY: f32 = 32.0; JUMP_SPEED = 9.0; WALK_SPEED = 4.3; FLY_SPEED = 11.0; MAX_FALL_SPEED = 60.0;`（`camera.rs` 自己的 `FLY_SPEED` 留到 Task 5 跟 `fly` 一起删）。
  - `pub struct MoveInput { pub forward: f32, pub right: f32, pub up: f32 }`（原样挪过来）。
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Mode { Walk, Fly }`，`pub fn name(self) -> &'static str`：`"walk"` / `"fly"`。
  - `pub struct Player`（字段私有：`feet`、`previous_feet`、`velocity`、`on_ground`、`mode`）：
    - `pub fn new(feet: Vec3) -> Player`：行走模式、静止、没着地，`previous_feet = feet`。
    - `pub fn feet(&self) -> Vec3`、`pub fn eye(&self) -> Vec3`（`eye_above_feet(feet)`）、`pub fn mode(&self) -> Mode`、`pub fn on_ground(&self) -> bool`。
    - `pub fn step(&mut self, input: &MoveInput, yaw: f32, dt: f32, is_solid: impl Fn(IVec3) -> bool)`：走一步物理，开头把 `previous_feet` 设成当前位置。
    - `pub fn toggle_mode(&mut self, is_solid: impl Fn(IVec3) -> bool)`：行走 ↔ 飞行，速度清零；切回行走时身体和实心方块重叠，就把脚底挪到上面第一个放得下的整数高度。之后 `previous_feet = feet`（瞬移不插值）。
    - `pub fn interpolated_eye(&self, alpha: f32) -> Vec3`：`previous_feet` 和 `feet` 之间按 `alpha` 插值，再加眼睛高度。
  - 水平方向的算法和原来的 `Camera::fly` 一样：yaw = 0 时前方是 -Z、右方是 +X，只看 yaw；斜着走时方向长度限制为 1。
  - 一步行走的顺序：水平速度 = 方向 × `WALK_SPEED`；按着空格并且着地 → `velocity.y = JUMP_SPEED`；`velocity.y = max(velocity.y - GRAVITY·dt, -MAX_FALL_SPEED)`；`move_and_collide(身体, velocity·dt)`；`on_ground = blocked.y && velocity.y < 0`；`blocked.y` 时 `velocity.y = 0`（落地和撞头都是）。Shift 在行走模式下没用。
  - 一步飞行：`feet += 方向（含 up）× FLY_SPEED × dt`，不碰撞、不受重力，`on_ground = false`。

- [ ] **Step 1: 写失败的测试**（`player.rs` 的测试模块里；`DT` 用 `crate::timestep::PHYSICS_DT`）

```rust
const DT: f32 = crate::timestep::PHYSICS_DT;
const STILL: MoveInput = MoveInput { forward: 0.0, right: 0.0, up: 0.0 };
/// 地面顶面在 y = 64。
fn ground(p: IVec3) -> bool { p.y <= 63 }
fn input(forward: f32, right: f32, up: f32) -> MoveInput { MoveInput { forward, right, up } }
fn run(player: &mut Player, steps: usize, inp: &MoveInput, yaw: f32, is_solid: impl Fn(IVec3) -> bool + Copy) {
    for _ in 0..steps { player.step(inp, yaw, DT, is_solid); }
}

#[test]
fn a_player_in_the_air_falls_and_lands_on_the_ground() {
    let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
    run(&mut p, 120, &STILL, 0.0, ground);
    assert!((p.feet().y - (64.0 + SKIN)).abs() < 1e-4);
    assert!(p.on_ground());
}

#[test]
fn falling_speed_is_capped_at_60_blocks_per_second() {
    let mut p = Player::new(Vec3::new(0.5, 1000.0, 0.5));
    run(&mut p, 300, &STILL, 0.0, |_| false);
    let before = p.feet().y;
    p.step(&STILL, 0.0, DT, |_| false);
    assert!((before - p.feet().y - MAX_FALL_SPEED * DT).abs() < 1e-3);
}

#[test]
fn walking_forward_moves_4_3_blocks_per_second_toward_negative_z() {
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 60, &input(1.0, 0.0, 0.0), 0.0, ground);
    assert!((p.feet().z - (0.5 - WALK_SPEED)).abs() < 0.01);
    assert!((p.feet().x - 0.5).abs() < 1e-4);
}

#[test]
fn yaw_turns_the_walking_direction_and_diagonals_are_no_faster() {
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 60, &input(1.0, 0.0, 0.0), 90f32.to_radians(), ground);
    assert!((p.feet().x - (0.5 + WALK_SPEED)).abs() < 0.01);
    let mut q = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut q, 60, &input(1.0, 1.0, 0.0), 0.0, ground);
    let moved = (q.feet() - Vec3::new(0.5, q.feet().y, 0.5)).length();
    assert!((moved - WALK_SPEED).abs() < 0.01);
}

/// 起跳能升到 1 格以上、2 格以下。
#[test]
fn a_jump_rises_more_than_one_block_but_less_than_two() {
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    p.step(&STILL, 0.0, DT, ground); // 先站稳
    p.step(&input(0.0, 0.0, 1.0), 0.0, DT, ground);
    let mut top = p.feet().y;
    for _ in 0..40 { p.step(&STILL, 0.0, DT, ground); top = top.max(p.feet().y); }
    assert!(top - 64.0 > 1.0 && top - 64.0 < 2.0, "jumped {}", top - 64.0);
}

/// 面朝 +X，按住 W 和空格：跳上 x ≥ 2 的 1 格高台阶。
#[test]
fn holding_jump_and_forward_climbs_a_one_block_step() {
    let step = |p: IVec3| p.y <= 63 || (p.x >= 2 && p.y == 64);
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 60, &input(1.0, 0.0, 1.0), 90f32.to_radians(), step);
    assert!(p.feet().x > 2.0);
    assert!(p.feet().y >= 65.0);
}

#[test]
fn a_two_block_wall_cannot_be_jumped() {
    let wall = |p: IVec3| p.y <= 63 || (p.x >= 2 && p.y <= 65);
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 120, &input(1.0, 0.0, 1.0), 90f32.to_radians(), wall);
    assert!(p.feet().x <= 2.0 - 0.3);
}

#[test]
fn flying_ignores_gravity_and_blocks() {
    let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
    p.toggle_mode(ground);
    assert_eq!(p.mode(), Mode::Fly);
    run(&mut p, 60, &STILL, 0.0, ground);
    assert_eq!(p.feet(), Vec3::new(0.5, 70.0, 0.5));
    run(&mut p, 60, &input(0.0, 0.0, -1.0), 0.0, ground); // Shift：往下飞进地里
    assert!((p.feet().y - (70.0 - FLY_SPEED)).abs() < 0.01);
}

#[test]
fn switching_to_walking_inside_blocks_lifts_the_player_onto_the_surface() {
    let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
    p.toggle_mode(ground);
    run(&mut p, 60, &input(0.0, 0.0, -1.0), 0.0, ground); // 飞到 y ≈ 59，埋在地里
    p.toggle_mode(ground);
    assert_eq!(p.mode(), Mode::Walk);
    assert_eq!(p.feet().y, 64.0);
    assert_eq!(p.interpolated_eye(0.0), p.eye());
}

#[test]
fn switching_to_walking_in_the_air_keeps_the_position() {
    let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
    p.toggle_mode(ground);
    p.toggle_mode(ground);
    assert_eq!(p.feet(), Vec3::new(0.5, 70.0, 0.5));
}

#[test]
fn the_rendered_eye_is_between_the_last_two_steps() {
    let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
    p.step(&STILL, 0.0, DT, ground);
    let before = eye_above_feet(Vec3::new(0.5, 70.0, 0.5));
    assert_eq!(p.interpolated_eye(0.0), before);
    assert!((p.interpolated_eye(1.0) - p.eye()).length() < 1e-5);
    assert!((p.interpolated_eye(0.5) - (before + p.eye()) / 2.0).length() < 1e-5);
}

// ---- Review Focus ----

#[test]
fn walking_across_flat_ground_never_catches_on_block_edges() {
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 180, &input(1.0, 1.0, 0.0), 0.3, ground);
    let moved = (p.feet() - Vec3::new(0.5, p.feet().y, 0.5)).length();
    assert!((moved - WALK_SPEED * 3.0).abs() < 0.05, "moved {moved}");
    assert!((p.feet().y - 64.0).abs() <= SKIN + 1e-4);
    assert!(p.on_ground());
}

/// 墙在 x ≥ 3；斜着朝 +X、-Z 走（yaw = 45°）：x 被墙挡住，z 照样往前。
#[test]
fn walking_diagonally_into_a_wall_slides_along_it() {
    let wall = |p: IVec3| p.y <= 63 || p.x >= 3;
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 60, &input(1.0, 0.0, 0.0), 45f32.to_radians(), wall);
    assert!(p.feet().x <= 3.0 - 0.3);
    assert!(p.feet().z < 0.5 - 2.5);
}

/// 只有 x ≤ 0 那一列有地面；脚底中心在 x = 1.2，身体（0.9..1.5）只压住 0.1 格。
#[test]
fn standing_half_over_an_edge_does_not_fall() {
    let ledge = |p: IVec3| p.y <= 63 && p.x <= 0;
    let mut p = Player::new(Vec3::new(1.2, 64.0, 0.5));
    run(&mut p, 60, &STILL, 0.0, ledge);
    assert!((p.feet().y - 64.0).abs() <= SKIN + 1e-4);
}

/// 天花板的底面在 y = 66，站着时头顶在 65.8，只有 0.2 格空隙。
#[test]
fn jumping_under_a_low_ceiling_falls_straight_back() {
    let room = |p: IVec3| p.y <= 63 || p.y == 66;
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    p.step(&STILL, 0.0, DT, room);
    p.step(&input(0.0, 0.0, 1.0), 0.0, DT, room);
    let mut top = p.feet().y;
    for _ in 0..30 { p.step(&STILL, 0.0, DT, room); top = top.max(p.feet().y); }
    assert!(top <= 66.0 - 1.8);
    assert!(p.on_ground());
}

#[test]
fn digging_the_block_underfoot_makes_the_player_fall() {
    let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
    run(&mut p, 10, &STILL, 0.0, ground);
    let dug = |q: IVec3| ground(q) && !(q.x == 0 && q.z == 0 && q.y >= 60);
    run(&mut p, 30, &STILL, 0.0, dug);
    assert!(p.feet().y < 63.0);
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test player`
Expected: 编译失败，找不到 `Player`、`Mode`、`WALK_SPEED` 等。

- [ ] **Step 3: 实现**（`MoveInput` 挪过来、`input.rs` 和 `camera.rs` 改 import）。中文注释讲清楚：半隐式欧拉（先更新速度再更新位置）、按这些常量算出来的跳跃高度（连续时 v²/2g ≈ 1.27 格，按 1/60 秒一步算会少一点）、着地是怎么判断的、为什么撞头也要把竖直速度清零。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test player && cargo test camera`
Expected: 新测试全部通过，`camera` 的测试照常通过。新代码 Task 5 才接进游戏，clippy 报未使用时临时加 `#[allow(dead_code)]`，Task 5 删掉。

- [ ] **Step 5: 提交**

```bash
git add src/player.rs src/camera.rs src/input.rs
git commit -m "M5: player movement, gravity and flying"
```

### Task 4: 世界的规则：碰撞、出生点、暂停（`src/world/mod.rs`、`src/player.rs`）

**Files:**
- Modify: `src/world/mod.rs`、`src/player.rs`

**Interfaces:**
- Consumes: Task 3 的 `Player`、`Mode`、`MoveInput`，以及它测试模块里的 `DT`、`STILL`、`input`。
- Produces:
  - `World::is_area_loaded(&self, chunk_pos: IVec2) -> bool`：这个区块和它周围 8 个区块都有网格（和 `World::block` 的"加载了"是同一个意思）。
  - `World::highest_solid(&self, x: i32, z: i32) -> Option<i32>`：这一列最高的非空气方块的 y；这一列没加载或者全是空气时 `None`。
  - `player::is_solid_for_collision(world: &World, pos: IVec3) -> bool`：y < 0 → true；y ≥ 128 → false；`world.block(pos)` 是 `None`（没加载）→ true；否则不是空气就 true。
  - `player::spawn_point(world: &World) -> Option<Vec3>`：`(0.5, highest_solid(0, 0) + 1, 0.5)`。
  - `player::update(player: &mut Player, world: &World, input: &MoveInput, yaw: f32, dt: f32)`：行走模式下，脚底所在的区块 `is_area_loaded` 不成立时什么也不做（暂停）；否则 `player.step(input, yaw, dt, |p| is_solid_for_collision(world, p))`。飞行模式不暂停。

- [ ] **Step 1: 写失败的测试**

`world/mod.rs`：

```rust
#[test]
fn an_area_is_loaded_only_when_all_nine_chunks_have_meshes() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    assert!(world.is_area_loaded(IVec2::ZERO));
    assert!(!world.is_area_loaded(IVec2::new(1, 0))); // 邻居 (2, 0) 只有数据、没有网格
    assert!(!world.is_area_loaded(IVec2::new(50, 50)));
}

#[test]
fn the_highest_solid_block_counts_anything_that_is_not_air() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    world.set_block(IVec3::new(0, 120, 0), Block::Planks);
    assert_eq!(world.highest_solid(0, 0), Some(120));
    assert_eq!(world.highest_solid(1000, 0), None);
}
```

`player.rs`：

```rust
#[test]
fn outside_the_world_is_solid_for_collision_except_above_the_sky() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    assert!(is_solid_for_collision(&world, IVec3::new(0, -1, 0)));
    assert!(!is_solid_for_collision(&world, IVec3::new(0, 128, 0)));
    assert!(is_solid_for_collision(&world, IVec3::new(1000, 64, 0))); // 没加载
    assert!(!is_solid_for_collision(&world, IVec3::new(0, 127, 0)));  // 加载了，是空气
    assert!(is_solid_for_collision(&world, IVec3::new(0, DEEP, 0)));   // 加载了，是石头
}

#[test]
fn the_player_spawns_on_the_highest_solid_block_and_stays_there() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    world.set_block(IVec3::new(0, 120, 0), Block::Planks);
    let spawn = spawn_point(&world).unwrap();
    assert_eq!(spawn, Vec3::new(0.5, 121.0, 0.5));
    let mut p = Player::new(spawn);
    for _ in 0..120 { update(&mut p, &world, &STILL, 0.0, DT); }
    assert!((p.feet().y - 121.0).abs() <= SKIN + 1e-4);
    assert!(p.on_ground());
}

#[test]
fn walking_waits_until_the_ground_around_the_player_is_loaded() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    let far = Vec3::new(800.5, 100.0, 0.5);
    let mut p = Player::new(far);
    for _ in 0..30 { update(&mut p, &world, &input(1.0, 0.0, 0.0), 0.0, DT); }
    assert_eq!(p.feet(), far);
}

#[test]
fn flying_is_not_paused_outside_the_loaded_area() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    let mut p = Player::new(Vec3::new(800.5, 100.0, 0.5));
    p.toggle_mode(|q| is_solid_for_collision(&world, q));
    for _ in 0..30 { update(&mut p, &world, &input(0.0, 0.0, 1.0), 0.0, DT); }
    assert!(p.feet().y > 100.0);
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test world && cargo test player`
Expected: 编译失败，找不到 `is_area_loaded`、`highest_solid`、`is_solid_for_collision`、`spawn_point`、`update`。

- [ ] **Step 3: 实现**。中文注释讲清楚世界边界在碰撞和拾取时为什么规则相反（碰撞时当实心：宁可走不过去，也不能掉出世界；拾取时当空气：看不见的东西不该被选中），以及为什么暂停只管行走（飞行不碰撞，没地面也无所谓，还得靠它飞回来）。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/world/mod.rs src/player.rs
git commit -m "M5: world rules for collision, spawn and loading"
```

### Task 5: 接进游戏

**Files:**
- Modify: `src/app.rs`、`src/camera.rs`、`src/debug.rs`、`src/timestep.rs`、`src/player.rs`（删掉临时的 `#[allow(dead_code)]`）

**Interfaces:**
- Consumes: Task 1 的 `FixedTimestep`、`PHYSICS_DT`；Task 3、4 的 `Player`、`Mode`、`update`、`spawn_point`、`is_solid_for_collision`。
- Produces:
  - `Camera`：删掉 `fly`、`right`、`FLY_SPEED`、三个飞行测试（`flying_forward_stays_horizontal_even_when_looking_up`、`diagonal_flying_is_not_faster`、`space_and_shift_fly_straight_up_and_down`，Task 3 有对应的玩家测试），以及两个测试里对 `right()` 的断言；加 `pub fn set_position(&mut self, eye: Vec3)`、`pub fn yaw(&self) -> f32`。
  - `debug::stats_text(report: &FrameReport, position: Vec3, mode: Mode, selected: Block, triangles: u32, vsync: bool) -> String`，格式：`"{fps} FPS | {ms} ms | xyz {x} {y} {z} | {mode.name()} | {selected:?} | {triangles} triangles | VSync {on/off}"`。

- [ ] **Step 1: 先改 `stats_text` 的测试**（TDD）：`stats_text_shows_fps_frame_time_position_block_triangles_and_vsync` 改名为 `stats_text_shows_fps_frame_time_position_mode_block_triangles_and_vsync`，两处调用都加上模式参数（一个 `Mode::Walk`、一个 `Mode::Fly`），期望的字符串在坐标后面分别加上 `| walk ` 和 `| fly `。

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test stats_text`
Expected: 编译失败（参数个数不对）。

- [ ] **Step 3: 改 `debug.rs`、`camera.rs`、`app.rs`**（按 M4 的教训，`app.rs` 也编译进测试程序，三处一起改完才能编译测试）：
  - `App` 加字段 `player: Player`、`timestep: FixedTimestep`；`App::new` 用 `spawn_point(&world).expect("the spawn column is generated")` 建玩家，相机放在 `player.eye()`；删掉 `start_position()`（以及只有它用到的 import）和 `MAX_FRAME_DT`。
  - 按键：`KeyCode::KeyF` → `player.toggle_mode(|p| is_solid_for_collision(&world, p))`，日志 `Mode: walk` / `Mode: fly`（用 `Mode::name`）。
  - `RedrawRequested`：`frame_time` 照旧算统计；`for _ in 0..timestep.advance(frame_time) { player::update(&mut player, &world, &keys.move_input(), camera.yaw(), PHYSICS_DT) }`；然后 `camera.set_position(player.interpolated_eye(timestep.alpha()))`；射线拾取照旧用 `camera.position()`。
  - 右键放方块：`place_target(&world, hit, player.eye())`（用物理上的真实位置，不用插值后的）。
  - 标题栏传 `player.mode()`。

- [ ] **Step 4: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 冒烟测试**（X11，用 XTest 脚本驱动，脚本放 scratchpad；看标题栏里的 xyz 和模式）
  - 启动后 3 秒：标题是 `walk`，y 不变（站在地面上，没往下掉）。
  - 锁定鼠标，按住 W 2 秒：x、z 在变，y 跟着地形变但不会一直下降。
  - 按一下空格：y 先升后落回原来的高度。
  - 按 F：标题变成 `fly`，日志 `Mode: fly`；按住空格 1 秒，y 大约 +11；再按 F：`walk`，y 往下降然后停住。
  - 3 分钟自动复现脚本（`repro.py`）：没有 panic、没有看门狗的行。
  - X11、Wayland 各启动一次：没有 error / panic / validation。

  Expected：都符合。"在自己挖的坑里能走出来"这类手感留给验收时手动试。

- [ ] **Step 6: 提交**

```bash
git add src/app.rs src/camera.rs src/debug.rs src/timestep.rs src/player.rs src/input.rs
git commit -m "M5: walk and fly in the game"
```

### Task 6: 简化、变异测试和学习笔记

**Files:**
- Create: `docs/notes/M5.md`
- Modify: `/simplify` 和变异测试改到的文件

- [ ] **Step 1: `/simplify`**：范围是 `git diff main...HEAD -- src`，说明这是学习项目、中文注释必须保留、不加 M5 以外的功能、纯逻辑模块不能依赖 wgpu / winit、不加依赖。按结果修改，跳过的写明原因。

- [ ] **Step 2: 变异测试**：

```sh
cargo mutants -f src/timestep.rs -f src/collision.rs -f src/player.rs -f src/world/mod.rs -f src/debug.rs -j 4
```

存活的变异逐个看：真的漏了就补测试（补的测试在变异后的代码上要失败、在原来的代码上要通过）；等价变异（改了也不影响结果）在笔记里说明。

- [ ] **Step 3: 写 `docs/notes/M5.md`**，和前几份笔记一样的结构：
  1. 固定时间步长和插值（ASCII 时间轴：渲染帧和物理步对不齐时，累加器怎么走、alpha 是多少）；
  2. 重力、跳跃和半隐式欧拉（跳跃高度的计算）；
  3. 三个轴分开解决碰撞（ASCII 图：斜着撞墙沿墙滑）；
  4. 间隙 `SKIN`、子步和隧穿；
  5. 着地判断；
  6. 世界边界：碰撞时当实心、拾取时当空气；暂停；世界边上的"空气墙"（M6 之前）；
  7. 出生点、F 切换和"挪出方块"；
  8. 变异测试的结果；
  9. 关键代码在哪（表格）；
  10. 踩到的坑。

- [ ] **Step 4: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add -A src docs/notes/M5.md
git commit -m "M5: notes, cleanup and mutation tests"
```
