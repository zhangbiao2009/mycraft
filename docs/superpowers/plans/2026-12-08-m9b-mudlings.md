# M9b：泥巴人 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 玩家周围会刷出泥巴人：发现玩家就追过来，贴身时每秒打一下（掉 2 点血、被往后推），跑远了会跟丢；F5 开关怪物，标题栏显示怪物数。

**Architecture:**
- 新文件 `src/body.rs`：从 `Player` 里抽出"身体"（位置、竖直速度、着地、碰撞盒大小、击退），玩家和怪物共用同一套重力、碰撞、跳跃和击退。`is_solid_for_collision` 也搬过来。
- 新文件 `src/rng.rs`：xorshift64 随机数。
- 新文件 `src/mobs/mod.rs`：一个怪物的行为（`Mob`：追、跟丢、游荡、被挡住就跳、贴身攻击）和所有怪物（`Mobs`：生成、消失、F5、复活时清场、把攻击落到玩家身上）。
- 新文件 `src/mobs/model.rs`：泥巴人的长方体模型 → 顶点（纯函数）。
- 新文件 `src/renderer/entity.rs` + `src/renderer/shaders/entity.wgsl`：怪物的管线，每帧把所有怪物的顶点写进一个缓冲、一次画完。准星、心和怪物共用的"简单管线"函数从 `overlay.rs` 搬到 `pipeline.rs`。
- `src/player.rs` 用 `Body`，加 `hurt`；`src/health.rs` 的 `damage` 返回伤害有没有生效；`src/app.rs` 接上 F5、每步更新怪物、每帧交顶点；`src/debug.rs` 标题栏加怪物数。

**Tech Stack:** 和 M9a 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3、bytemuck 1.25.2）。不加新依赖。

**Spec:** `voxel-game-spec.md`。M9b 在 §7；规则在 §6「怪物（M9b）」，击退在 §6「剑和战斗（M9c）」的"击退"一条；F5 和标题栏在 §4；文件位置在 §5。

## Global Constraints

- 不加新依赖（随机数自己写，不加 `rand`）。edition 2024；注释用中文，日志和 panic 信息用英文；关键概念在注释里解释（为什么玩家和怪物共用身体、击退的指数衰减为什么和帧率无关、xorshift、追击用两个距离防抖、模型的层级变换、旋转不改变三角形的绕序）。
- 纯逻辑代码（`body.rs`、`rng.rs`、`mobs/mod.rs`、`mobs/model.rs`、`player.rs`、`health.rs`、`debug.rs`、`collision.rs`）严格 TDD，不能用 wgpu / winit 的类型。GPU 部分和 `app.rs` 不写单元测试，靠冒烟测试。
- spec §6 的数值，原样照抄：
  - 泥巴人：碰撞盒 0.7 × 1.6（宽 × 高），生命值 20，追击速度 3.0 格/秒，贴身时每 1 秒打一下、2 点。外形：泥土褐色的矮壮人形，两条腿、身体、两条垂着的手臂、方头，两只发光的橙色眼睛；纯色，乘上和方块一样的分面亮度，不用贴图（眼睛发光，不乘亮度）。
  - 物理：重力、碰撞、跳跃、击退和玩家用同一套代码；怪物之间、怪物和玩家之间不互相推挤。
  - 追击：玩家活着、是行走模式、并且在 20 格以内时开始追，直线朝玩家走；追击中玩家离开 28 格以外就跟丢。
  - 游荡：每隔 3–6 秒随机决定一次，一半概率站着不动，一半朝随机方向以 1.2 格/秒走。
  - 着地并且水平方向被挡住时起跳（起跳速度和玩家一样）。怪物面朝移动的方向；走路时腿和手臂前后摆动，相位随走过的距离增加。
  - 贴身：泥巴人的碰撞盒向四周扩大 0.3 格以后和玩家的碰撞盒重叠。攻击后冷却 1 秒。
  - 击退：额外的水平速度，按指数衰减（衰减率 8/秒），叠加在走路的速度上；竖直速度直接设成向上的值。泥巴人打玩家：水平 6 格/秒、向上 5 格/秒，方向从怪物指向玩家。
  - 生成：怪物开着时每 3 秒尝试一次，总数少于 6 时，在玩家周围水平距离 20–36 格的随机一列找生成点；那一列的区块要有网格，最高的实心方块要是草、土、沙子或石头，上面要放得下身体。不满足就这一次不生成。
  - 消失：离玩家水平距离超过 80 格，或者所在的区块没有网格了，直接移除。玩家复活时，移除离复活点 16 格以内的怪物。
  - F5：关掉时移除所有怪物并停止生成；启动时是开着的。
  - 渲染：每帧在 CPU 上把所有怪物的长方体拼成一个顶点数组（世界坐标，位置在上一步和这一步之间插值），一个顶点缓冲、一次 draw call；单独一条管线（位置 + 颜色），开深度测试和背面剔除，和方块共用相机的 uniform。
  - 飞行模式下不受任何伤害。
- spec §4：标题栏显示怪物数，仍是每 0.5 秒更新一次。
- **已确认**（本计划定下的，执行时照做）：
  - M9b 只有泥巴人，`MobKind` 只有 `Mudling` 一种；按权重选种类留到 M9d 加火药桶时再写。泥巴人的生命值 20 存在 `Mob` 里，M9b 里还没有东西会扣它（剑是 M9c）。
  - 距离一律按水平距离（x、z）算：追击 20 / 跟丢 28、生成 20–36、消失 80、复活清场 16。
  - 追击和攻击的对象：玩家活着并且是行走模式时才有（`target`）；没有对象时正在追的怪物立刻跟丢。`Player::hurt` 里再挡一次飞行（飞行时不受伤、不被击退），以后的伤害来源都走它。
  - 伤害没生效（无敌时间里、已经死了、在飞）时不击退；攻击冷却照常开始。
  - 怪物和玩家的水平位置完全重合时：追击方向为 0（不转身），击退方向改用怪物的朝向。
  - 复活清场：`Mobs::update` 记住上一步玩家是不是死着；这一步活过来了，就移除离玩家（已经在出生点那一列上）水平 16 格以内的怪物。
  - 四肢摆动：`swing = 0.6 rad × sin(walked × π / 1.0)`（走 1 格摆半个周期），这一步没动（水平移动 < 0.0001 格）时 `swing = 0`，站着时四肢是直的。左腿 `+swing`、右腿 `−swing`、左臂 `−swing`、右臂 `+swing`；绕 X 轴转，正角度让下端往前（−Z）。
  - 泥巴人的模型（本地坐标：脚底中心为原点，面朝 −Z，单位：格）：

    | 部件 | min | max | 转轴（绕 X） | 颜色 |
    |---|---|---|---|---|
    | 左腿 | (−0.24, 0, −0.12) | (−0.02, 0.5, 0.12) | 髋 (0, 0.5, 0)，`+swing` | 腿 |
    | 右腿 | (0.02, 0, −0.12) | (0.24, 0.5, 0.12) | 髋，`−swing` | 腿 |
    | 身体 | (−0.26, 0.5, −0.16) | (0.26, 1.1, 0.16) | — | 泥 |
    | 左臂 | (−0.42, 0.55, −0.1) | (−0.26, 1.1, 0.1) | 肩 (0, 1.05, 0)，`−swing` | 泥 |
    | 右臂 | (0.26, 0.55, −0.1) | (0.42, 1.1, 0.1) | 肩，`+swing` | 泥 |
    | 头 | (−0.25, 1.1, −0.25) | (0.25, 1.6, 0.25) | — | 泥 |
    | 左眼 | (−0.17, 1.36, −0.27) | (−0.07, 1.44, −0.25) | — | 眼（不乘亮度） |
    | 右眼 | (0.07, 1.36, −0.27) | (0.17, 1.44, −0.25) | — | 眼（不乘亮度） |

    颜色（线性值）：泥 `[0.156, 0.076, 0.030]`（sRGB 110, 78, 48），腿 `[0.102, 0.048, 0.019]`（sRGB 90, 62, 38），眼 `[1.0, 0.305, 0.013]`（sRGB 255, 150, 30）。
  - 标题格式：`… | walk | HP 20/20 | 3 mobs | Planks | …`，关掉时是 `… | mobs off | …`。
  - 画的顺序：方块 → 怪物 → 选中框和准星 → 闪红 → 心。
  - 随机数种子：`WORLD_SEED as u64`。
- 每个里程碑：`/simplify`；`cargo build`、`cargo test`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --check` 全过；学习笔记 `docs/notes/M9b.md`。命令里有管道时先 `set -o pipefail`。
- 一个任务里新加的公开条目，要到后面的任务才被用到时，先加 `#[allow(dead_code)]`，并在用到它的任务里删掉。

## Review Focus

1. **怪物正好站在玩家的位置上**（水平距离 0）：追击方向、朝向、击退方向都不能变成 NaN，不然怪物和玩家会一起消失或飞走。（Task 2 `a_mudling_standing_exactly_on_the_player_stays_finite`；Task 3 `a_hit_from_exactly_the_same_spot_pushes_along_the_mudling_s_facing`）
2. **被击退的途中切飞行、或者死了复活**：击退速度要清零，不能飞着、或者刚复活就自己往一边滑。（Task 1 `teleport_cancels_knockback`）
3. **站着不动的泥巴人**：四肢是直的，不能停在迈了一半的姿势上。（Task 4 `a_standing_mudling_has_straight_limbs`）
4. **玩家飞到很远的地方**：留在卸载区块里的怪物要被移除，也不能在没有网格的列里生成。（Task 3 `mobs_in_unloaded_chunks_disappear_even_when_close`、`no_spawn_spot_in_an_unloaded_column`）
5. **死在怪物堆里**：死着的时候怪物不追、不打尸体；复活后出生点 16 格以内的怪物没了，不会一复活又被围住。（Task 3 `a_dead_player_is_not_hit_and_respawning_clears_mobs_within_16_blocks`）

---

### Task 1: 共用的身体、随机数、玩家被打

**Files:**
- Create: `src/body.rs`, `src/rng.rs`
- Modify: `src/player.rs`（身体换成 `Body`；加 `hurt`、`feet`）、`src/health.rs`（`damage` 返回 `bool`）、`src/collision.rs`（`Aabb::expand`、`Aabb::intersects`）、`src/main.rs`（`mod body; mod rng;`）

**Interfaces:**
- Produces:
  - `rng::Rng`：`new(seed: u64) -> Rng`（种子 0 换成一个固定的非零数）、`next_u64(&mut self) -> u64`（xorshift64：`x ^= x << 13; x ^= x >> 7; x ^= x << 17`）、`next_f32(&mut self) -> f32`（[0, 1)，取高 24 位）、`range(&mut self, low: f32, high: f32) -> f32`（[low, high)）。
  - `body::Body`：`new(feet: Vec3, width: f32, height: f32) -> Body`、`feet(&self) -> Vec3`、`on_ground(&self) -> bool`、`aabb(&self) -> Aabb`、`aabb_at(&self, feet: Vec3) -> Aabb`、`interpolated_feet(&self, alpha: f32) -> Vec3`、`begin_step(&mut self)`（记下这一步开始的位置，渲染插值用）、`walk(&mut self, velocity: Vec3, jump: bool, dt: f32, is_solid: impl Fn(IVec3) -> bool) -> BVec3`（水平速度 `velocity`（y 不用）加上击退速度；`jump` 并且着地时起跳；重力、碰撞；返回哪些轴被挡住；走完后击退速度乘 `exp(−8·dt)`）、`fly(&mut self, displacement: Vec3)`、`knock(&mut self, push: Vec3, up: f32)`（击退速度 = `push` 的水平部分，竖直速度 = `up`，离地）、`teleport(&mut self, feet: Vec3)`（位置、上一步位置都设成 `feet`，竖直速度和击退清零，离地）。
  - `body::{GRAVITY, JUMP_SPEED}`（从 player.rs 搬来，值不变：32、9）、`body::is_solid_for_collision(world: &World, pos: IVec3) -> bool`（从 player.rs 原样搬来）。
  - `Aabb::expand(&self, margin: f32) -> Aabb`（六个方向各扩大 `margin`）、`Aabb::intersects(&self, other: &Aabb) -> bool`（三个轴上都真的重叠；只是贴着不算）。
  - `Health::damage(&mut self, amount: u32) -> bool`：真的扣了血才返回 `true`。
  - `Player::feet(&self) -> Vec3`、`Player::hurt(&mut self, amount: u32, push: Vec3, up: f32) -> bool`：飞行时什么也不做、返回 `false`；否则 `health.damage(amount)`，生效了才 `body.knock(push, up)`；返回伤害有没有生效。

- [ ] **Step 1: 写失败的测试**

`src/rng.rs`：
```rust
#[test]
fn the_same_seed_gives_the_same_numbers() { /* 两个 Rng::new(7) 前 100 个 next_u64 相同；Rng::new(8) 的不同 */ }
#[test]
fn seed_zero_still_produces_numbers() { /* Rng::new(0) 前 10 个 next_u64 都不是 0 */ }
#[test]
fn floats_are_in_0_to_1_and_spread_evenly() {
    // 10000 个 next_f32 都在 [0, 1)，平均值在 0.48..0.52；range(3.0, 6.0) 都在 [3, 6)
}
```

`src/body.rs`（`ground` 是 `p.y < 64` 的平地，`DT = 1.0 / 60.0`）：
```rust
#[test]
fn knockback_fades_below_a_tenth_within_0_3_seconds() {
    // 站在地上（feet y 64），knock(Vec3::X * 6.0, 0.0)；每步 walk(Vec3::ZERO, false, DT, ground)
    // 第 1 步的 x 位移记作 first；第 19 步（0.3 秒后）的 x 位移 < first / 10；
    // 2 秒后总共走了 0.6..0.8 格（∫6·e^(−8t)dt = 0.75）
}
#[test]
fn knockback_adds_to_walking() { /* 走 +Z 3 格/秒，knock(+X·6, 0)：一步之后 x、z 都增加了 */ }
#[test]
fn a_knock_sets_the_vertical_speed_and_lifts_off_the_ground() {
    // 站在地上，knock(Vec3::ZERO, 5.0)；走 6 步后 feet.y > 64.2，并且 !on_ground()
}
#[test]
fn teleport_cancels_knockback() {
    // knock(+X·6, 5)；teleport(新位置)；之后站在地上走 30 步，x 不变
}
#[test]
fn a_blocked_walk_reports_the_blocked_axis() {
    // x ≥ 2 是墙（p.x >= 2 || p.y < 64）；从 x 1.5 以 +X 4 格/秒走 10 步：返回值 x 为 true，feet.x ≤ 2 − 0.35
}
```

`src/collision.rs`：
```rust
#[test]
fn expanded_boxes_touching_by_a_gap_do_not_intersect() {
    // a = [0,1]³，b = [1.5,2.5]×[0,1]×[0,1]：a.intersects(&b) == false；a.expand(0.3).intersects(&b) == false（只差 0.2）；
    // a.expand(0.6).intersects(&b) == true；a.intersects(&a) == true；
    // 贴着（b 从 x = 1 开始）不算：a.intersects(&touching) == false
}
```

`src/health.rs`：
```rust
#[test]
fn damage_reports_whether_it_took_effect() {
    // 满血 damage(2) == true；紧接着 damage(2) == false（无敌）；damage(0) == false；
    // 死了以后 damage(1) == false
}
```

`src/player.rs`（`ground`、`run` 是已有的测试工具）：
```rust
#[test]
fn a_hit_hurts_and_pushes_the_player() {
    // 站在平地上（先 run 10 步落地）；hurt(2, Vec3::X * 6.0, 5.0) == true；points 18；
    // 再 run 20 步（不按键）：feet.x 增加了 0.4 格以上，中途离开过地面
}
#[test]
fn a_flying_player_is_not_hurt_or_pushed() { /* toggle 成飞行；hurt(2, +X·6, 5) == false；points 20；run 20 步 feet 不变 */ }
#[test]
fn a_hit_during_invulnerability_does_not_push() {
    // 第一下 hurt 之后 run 24 步（0.4 秒，落地了、击退也几乎没了）；第二下 hurt == false；
    // 之后 run 20 步，x 的变化 < 0.05
}
```
另外：已有的玩家测试里 `p.feet` 改成 `p.body.feet()`、`p.on_ground` 改成 `p.body.on_ground()`，断言不变（它们是这次重构的安全网）。

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test 2>&1 | tail -5`
Expected: 编译失败（`Body`、`Rng`、`expand`、`hurt` 不存在，`damage` 没有返回值）。

- [ ] **Step 3: 实现**

按 Interfaces 写 `rng.rs`、`body.rs`、`Aabb::expand / intersects`、`Health::damage -> bool`。`Player` 的 `feet`、`previous_feet`、`vertical_speed`、`on_ground` 换成 `body: Body`（宽 0.6、高 1.8）；`step` 的行走分支调 `body.walk(wish.clamp_length_max(1.0) * WALK_SPEED, input.up > 0.0, dt, is_solid)`，摔伤照旧用 `body.on_ground()` 和 `body.feet().y`；飞行分支调 `body.fly(...)`；`update` 开头调 `body.begin_step()`；`teleport` 改成调 `body.teleport(feet)` 再设 `fall_start`。玩家模块注释里"半隐式欧拉"那段搬到 `body.rs` 的模块注释，玩家这边留一句指过去。`body.rs` 模块注释解释：为什么玩家和怪物共用身体；击退为什么乘 `exp(−8·dt)`（每步乘同一个因子，1 秒总共乘 `e^−8`，和一秒分成几步无关）。新的公开条目要到 Task 2、3 才用的先加 `#[allow(dead_code)]`。

- [ ] **Step 4: 跑全部测试、clippy、fmt**

Run: `cargo test 2>&1 | tail -3 && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo fmt --check`
Expected: 全部通过；已有的 252 个测试一个没少。

- [ ] **Step 5: 提交**

```bash
git add src/body.rs src/rng.rs src/player.rs src/health.rs src/collision.rs src/main.rs
git commit -m "M9b: shared body physics with knockback, xorshift rng, Player::hurt"
```

### Task 2: 一个泥巴人的行为

**Files:**
- Create: `src/mobs/mod.rs`
- Modify: `src/main.rs`（`mod mobs;`）、`src/body.rs` / `src/rng.rs` / `src/collision.rs`（删掉 Task 1 加的、这里用到的 `allow`）

**Interfaces:**
- Consumes: Task 1 的 `Body`、`Rng`、`Aabb::expand / intersects`、`camera::heading`。
- Produces:
  - `pub enum MobKind { Mudling }`；`pub const MAX_MOBS: usize = 6;`
  - `pub struct Mob`，字段里有：`kind`、`body: Body`（泥巴人 0.7 × 1.6）、`health: u32`（20）、`yaw: f32`（面朝方向，和相机同一个约定：`heading(yaw)` 是前方）、`walked: f32`（一共走过的水平距离）、`moving: bool`（这一步水平移动超过 0.0001 格）、行为状态（追击 / 游荡：剩余秒数 + 速度）、`bumped: bool`（上一步水平方向被挡住）、`cooldown: f32`。
  - `Mob::new(kind: MobKind, feet: Vec3) -> Mob`（一开始是"游荡、剩余 0 秒"，第一步就做决定）、`Mob::feet(&self) -> Vec3`、`Mob::is_chasing(&self) -> bool`、`Mob::yaw(&self) -> f32`。
  - `Mob::step(&mut self, target: Option<&Aabb>, rng: &mut Rng, dt: f32, is_solid: impl Fn(IVec3) -> bool) -> bool`：一个物理步（`body.begin_step()` 由调用者先调）。顺序：更新追击 / 游荡状态 → 算想走的水平速度和朝向 → `body.walk(velocity, bumped && on_ground, dt, is_solid)` → 记下 `bumped`（x 或 z 被挡住，并且想走）、`walked`、`moving` → 冷却减 `dt` → 贴身（`touches`）并且冷却到 0 时返回 `true`、冷却设成 1 秒。
  - `pub fn touches(mob: &Aabb, player: &Aabb) -> bool`：`mob.expand(0.3).intersects(player)`。
  - 追击方向 = 玩家脚底减怪物脚底的水平部分 `normalize_or_zero()`；方向为 0 时不转身。朝向 `yaw = dir.x.atan2(−dir.z)`。

- [ ] **Step 1: 写失败的测试**（`ground` 是 `p.y < 64`；怪物脚底 y 64；`player_at(x, z)` 返回脚底在 `(x, 64, z)` 的 0.6 × 1.8 的 `Aabb`）

```rust
#[test]
fn a_mudling_chases_a_player_within_20_blocks_at_3_blocks_per_second() {
    // 怪物在 (0.5, 64, 0.5)，玩家在 x 15.5；走 60 步：is_chasing()，x 增加了 3.0 ± 0.1，
    // heading(yaw()) 和 +X 的点积 > 0.99
}
#[test]
fn a_player_21_blocks_away_is_not_noticed() { /* 玩家在 x 21.5：一步之后 !is_chasing() */ }
#[test]
fn a_chase_continues_to_28_blocks_and_is_lost_beyond() {
    // 玩家在 15 格外开始追；玩家挪到 27.5 格外：一步后还在追；挪到 28.6 格外：一步后跟丢
}
#[test]
fn without_a_target_the_chase_stops_at_once() { /* 追着的怪物，target 为 None 的一步之后 !is_chasing() */ }
#[test]
fn wandering_is_standing_or_walking_at_1_2_and_each_choice_lasts_3_to_6_seconds() {
    // 20 个种子，各跑 40 秒（target None）：每一步的水平速度不是 0 就是 1.2 ± 0.01；两种都出现过；
    // 每段"速度向量不变"的连续步数（最后一段除外）≥ 179 步（3 秒）。
}
#[test]
fn a_blocked_mudling_jumps_onto_a_one_block_step() {
    // 地面：p.y < 64，或者 x ≥ 3 并且 p.y < 65（一格台阶）；玩家在 (10.5, 65, 0.5)；
    // 怪物从 (0.5, 64, 0.5) 追 3 秒：feet.x > 3.5，feet.y ≈ 65（± 0.01）
}
#[test]
fn touching_means_the_box_grown_by_0_3_overlaps_the_player() {
    // 怪物 0.7 宽、玩家 0.6 宽：中心水平距离 0.94 时 touches 为 true，0.96 时为 false
}
#[test]
fn a_mudling_next_to_the_player_attacks_once_a_second() {
    // 玩家在 x 0.5 + 0.9；150 步（2.5 秒）里 step 返回 true 的次数是 3（第 1、61、121 步）
}
#[test]
fn a_mudling_standing_exactly_on_the_player_stays_finite() {
    // 怪物和玩家的脚底同一点；走 60 步：feet、yaw 都是有限的数（is_finite）
}
#[test]
fn a_mudling_starts_with_20_health_and_a_0_7_by_1_6_body() { /* aabb 尺寸 0.7 × 1.6 × 0.7；health 20 */ }
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test mobs 2>&1 | tail -5`
Expected: 编译失败（`mobs` 模块不存在）。

- [ ] **Step 3: 实现 `Mob`、`MobKind`、`touches`**

模块注释解释：追击为什么用两个距离（20 开始、28 跟丢，中间 8 格的"缓冲"免得在边界上一步追一步不追）；游荡的决定怎么用随机数；被挡住就跳的"上一步被挡住、这一步起跳"。常量：`CHASE_SPEED 3.0`、`WANDER_SPEED 1.2`、`CHASE_START 20.0`、`CHASE_LOSE 28.0`、`WANDER_MIN 3.0`、`WANDER_MAX 6.0`、`REACH_MARGIN 0.3`、`ATTACK_COOLDOWN 1.0`、`MUDLING_HEALTH 20`、`MUDLING_WIDTH 0.7`、`MUDLING_HEIGHT 1.6`。游荡的决定：`left = rng.range(3, 6)`；`rng.next_f32() < 0.5` 时站着，否则方向角 `rng.range(0, TAU)`、速度 1.2。`Mobs`（Task 3）还没写，`Mob` 先加 `#[allow(dead_code)]`。

- [ ] **Step 4: 跑全部测试、clippy、fmt**

Run: `cargo test 2>&1 | tail -3 && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/mobs/mod.rs src/main.rs src/body.rs src/rng.rs src/collision.rs
git commit -m "M9b: a mudling chases, wanders, jumps over steps and attacks when touching"
```

### Task 3: 所有怪物：生成、消失、开关、打到玩家

**Files:**
- Modify: `src/mobs/mod.rs`、`src/player.rs`（删掉 `hurt` / `feet` 的 `allow`）

**Interfaces:**
- Consumes: Task 2 的 `Mob`、`touches`、`MAX_MOBS`；Task 1 的 `Player::hurt`、`Player::feet`、`is_solid_for_collision`、`overlaps_solid`。
- Produces:
  - `pub struct Mobs`（怪物列表、`Rng`、`enabled`、生成计时、上一步玩家是不是死着）。
  - `Mobs::new(seed: u64) -> Mobs`（开着）、`count(&self) -> usize`、`enabled(&self) -> bool`、`toggle(&mut self)`（关掉时清空）、`iter(&self) -> impl Iterator<Item = &Mob>`。
  - `Mobs::update(&mut self, world: &World, player: &mut Player, dt: f32)`：在 `player::update` 之后、每个物理步调一次。顺序：
    1. 上一步玩家死着、这一步活了：移除离玩家水平 16 格以内的怪物；
    2. 开着时生成计时加 `dt`，满 3 秒减 3 秒，`count() < 6` 时试一次 `spawn_spot`，成功就加一个泥巴人；
    3. `target` = 玩家活着并且是行走模式时 `Some(player.aabb())`；
    4. 每个怪物：`body.begin_step()`，`step(target, rng, dt, |p| is_solid_for_collision(world, p))`；返回 `true` 时 `player.hurt(2, dir * 6.0, 5.0)`，`dir` 是怪物指向玩家的水平方向，重合时用 `heading(mob.yaw())`；
    5. 移除离玩家水平距离超过 80 格、或者所在区块 `!world.is_meshed(..)` 的怪物；
    6. 记下玩家现在是不是死着。
  - `fn spawn_spot(world: &World, around: Vec3, rng: &mut Rng) -> Option<Vec3>`：角度 `rng.range(0, TAU)`、距离 `rng.range(20, 36)`，取那一点所在的列，交给 `spawn_feet`。
  - `fn spawn_feet(world: &World, x: i32, z: i32) -> Option<Vec3>`：区块有网格、`highest_solid` 有值、那个方块是草 / 土 / 沙子 / 石头、脚底 `(x + 0.5, y + 1, z + 0.5)` 处 0.7 × 1.6 的身体不和实心方块重叠（`overlaps_solid` + `is_solid_for_collision`）时返回脚底。

- [ ] **Step 1: 写失败的测试**（世界用 `World::generate(SEED, IVec2::ZERO, 3)`，有网格的区块是 −3..=3，方块 x、z 范围 −48..64；玩家在 `spawn_point`）

```rust
#[test]
fn a_spawn_column_needs_natural_ground_and_room_for_the_body() {
    // 出生点那一列：spawn_feet 是 Some(脚底 = 出生点)；
    // 在最高的方块上面放一块木板：None（不在玩家盖的东西上生成）；
    // 拿掉木板、在地面上方第 2 格放一块石头（身体放不下）：None
}
#[test]
fn no_spawn_spot_in_an_unloaded_column() { /* spawn_feet(world, 1000, 0) == None */ }
#[test]
fn spawn_spots_are_20_to_36_blocks_away() {
    // 200 次 spawn_spot：每个 Some 的水平距离在 19.2..36.8（取整到列中心最多偏 0.71）；至少有 20 个 Some
}
#[test]
fn mudlings_appear_at_most_one_per_3_seconds_and_never_more_than_6() {
    // 玩家飞着（不会被追、被打）；跑 120 秒：数量从不超过 6；任意连续 179 步里最多增加 1 个；
    // 3 秒前是 0；120 秒内至少出现过 1 个
}
#[test]
fn toggling_off_removes_every_mob_and_stops_spawning() {
    // 先刷出至少 1 个；toggle：count 0、!enabled；再跑 30 秒还是 0；再 toggle：30 秒内又有了
}
#[test]
fn mobs_beyond_80_blocks_disappear() { /* 手动放一个在玩家 x + 81 处（列表里直接 push）：update 之后没了；x + 60 的还在（那里有网格） */ }
#[test]
fn mobs_in_unloaded_chunks_disappear_even_when_close() { /* 放在 x 70（区块 4 没网格，距离 < 80）：update 之后没了 */ }
#[test]
fn a_mudling_hits_a_walking_player_for_2_and_pushes_them_away() {
    // 怪物放在玩家 +X 0.9 格处；update 一次：玩家 18 点；之后 player::update 20 步：玩家的 x 减小了 0.4 格以上
}
#[test]
fn a_hit_from_exactly_the_same_spot_pushes_along_the_mudling_s_facing() {
    // 怪物脚底和玩家脚底同一点，怪物 yaw = π/2（面朝 +X）；update 一次后 player::update 20 步：玩家 x 增加，位置是有限的数
}
#[test]
fn a_flying_player_is_neither_chased_nor_hit() { /* 玩家飞着，怪物贴着放；update 3 秒：20 点，怪物没在追 */ }
#[test]
fn a_dead_player_is_not_hit_and_respawning_clears_mobs_within_16_blocks() {
    // 玩家 damage(20) 死了；怪物贴着玩家放一个，出生点那一列水平 10 格处放一个，30 格处放一个；
    // 每步先 player::update 再 mobs.update，跑到玩家复活：死着的这 3 秒贴着的那个没在追；
    // 复活后（再跑 1 步）10 格处的没了，30 格处的还在，玩家 20 点
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test mobs 2>&1 | tail -5`
Expected: 编译失败（`Mobs`、`spawn_feet`、`spawn_spot` 不存在）。

- [ ] **Step 3: 实现 `Mobs`、`spawn_spot`、`spawn_feet`**

常量：`SPAWN_INTERVAL 3.0`、`SPAWN_MIN 20.0`、`SPAWN_MAX 36.0`、`DESPAWN_DISTANCE 80.0`、`RESPAWN_CLEAR 16.0`、`HIT_DAMAGE 2`、`HIT_PUSH 6.0`、`HIT_UP 5.0`。注释解释：怪物只在主线程上更新，所以一个 `Rng` 按顺序取数没问题；为什么复活清场要记住"上一步死着"。去掉 Task 2 里 `Mob` 的 `allow`（`Mobs` 用到了的部分）。

- [ ] **Step 4: 跑全部测试、clippy、fmt**

Run: `cargo test 2>&1 | tail -3 && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/mobs/mod.rs src/player.rs
git commit -m "M9b: mobs spawn around the player, despawn far away, F5 switch, hits land on the player"
```

### Task 4: 模型、渲染、接进游戏

**Files:**
- Create: `src/mobs/model.rs`、`src/renderer/entity.rs`、`src/renderer/shaders/entity.wgsl`、`docs/notes/M9b.md`
- Modify: `src/mobs/mod.rs`（`Mob::pose`、`Mobs::vertices`）、`src/world/mesher.rs`（`face_shade`、`face_corners` 改成 `pub`）、`src/renderer/pipeline.rs`（接收从 overlay.rs 搬来的简单管线函数）、`src/renderer/overlay.rs`、`src/renderer/hud.rs`、`src/renderer/mod.rs`（`entities` 字段、`set_entities`、画的顺序）、`src/debug.rs`（标题栏怪物数）、`src/app.rs`（`mobs` 字段、F5、每步 `mobs.update`、每帧交顶点）

**Interfaces:**
- Consumes: Task 3 的 `Mobs`（`update`、`toggle`、`enabled`、`count`、`iter`）；Task 2 的 `Mob` 字段 `walked`、`moving`、`yaw`。
- Produces:
  - `model::EntityVertex { position: [f32; 3], color: [f32; 3] }`（`#[repr(C)]`、`Pod`）；`model::BOX_VERTICES = 36`；`model::MAX_VERTICES_PER_MOB = 8 * 36`。
  - `model::Pose { kind: MobKind, feet: Vec3, yaw: f32, swing: f32 }`；`model::mob_vertices(pose: &Pose, out: &mut Vec<EntityVertex>)`；`fn box_vertices(min: Vec3, max: Vec3, transform: Affine3A, color: [f32; 3], shaded: bool, out: &mut Vec<EntityVertex>)`：6 个面，每面的 4 个角用 `mesher::face_corners`（按 min..max 缩放），三角形 `0,1,2, 0,2,3`（和方块一样从外面看是逆时针），颜色乘 `mesher::face_shade(face)`（`shaded` 为 false 时不乘）。部件的变换：`平移(feet) · 绕 Y 转(−yaw) · 平移(转轴) · 绕 X 转(角度) · 平移(−转轴)`。
  - `Mob::pose(&self, alpha: f32) -> Pose`（位置插值；`swing` 按"已确认"里的公式）、`Mobs::vertices(&self, alpha: f32) -> Vec<EntityVertex>`。
  - `pipeline::SimplePipeline`（原来的 `OverlayPipeline`，多两个字段 `depth_write: bool`、`cull_mode: Option<wgpu::Face>`）、`pipeline::create_simple_pipeline(...)`、`pipeline::vertex_buffer(...)`。准星、选中框、心传 `depth_write: false, cull_mode: None`，行为不变。
  - `entity::Entities`：`new(device, surface_format, bind_group_layout) -> Entities`（深度 Less、写深度、剔除背面、不混合；容量 `MAX_MOBS * MAX_VERTICES_PER_MOB`）、`set(&mut self, queue, vertices: &[EntityVertex])`（超出容量的截掉）、`draw(&self, pass)`（0 个顶点时不画）。`Renderer::set_entities(&mut self, vertices: &[EntityVertex])`。
  - `debug::stats_text(report, player, mobs: Option<usize>, selected, loaded, drawn, settings)`：`Some(n)` 显示 `n mobs`，`None` 显示 `mobs off`。

- [ ] **Step 1: 写失败的测试**

`src/mobs/model.rs`（`pose(yaw, swing)` 是脚底在原点的泥巴人姿势；`MUD`、`LEG`、`EYE` 是颜色常量）：
```rust
#[test]
fn a_mudling_is_1_6_tall_and_stands_on_its_feet() { /* swing 0：顶点 y 的最小值 0、最大值 1.6（± 1e-5）；顶点数 == MAX_VERTICES_PER_MOB */ }
#[test]
fn a_mudling_looks_where_it_is_heading() {
    // yaw 取 0、1.0、−2.5：EYE 颜色的顶点的平均位置（水平部分）和 heading(yaw) 的点积 > 0.2
}
#[test]
fn every_triangle_faces_away_from_its_box() {
    // box_vertices 一个任意旋转（绕 Y 0.7、再绕 X 0.3）的盒子：每个三角形的法线 (v1−v0)×(v2−v0) 和"三角形中心 − 盒子中心"的点积 > 0
}
#[test]
fn legs_swing_opposite_each_other() {
    // yaw 0、swing 0.5：LEG 颜色、y < 0.25 的顶点里，x < 0（左腿）的 z 平均值 < 0（往前），x > 0 的 > 0
}
#[test]
fn a_standing_mudling_has_straight_limbs() {
    // Mob::new 之后 target None、站着不动的一步（moving 为 false）：pose(1.0).swing == 0
}
#[test]
fn eyes_glow_and_the_body_is_shaded_by_face() {
    // EYE 顶点的颜色正好等于 EYE；MUD 部件顶面（法线朝 +Y）的颜色等于 MUD，侧面的颜色比 MUD 暗
}
```

`src/debug.rs`：
```rust
#[test]
fn stats_text_shows_the_mob_count_or_off() {
    // Some(3) → 含 "| HP 20/20 | 3 mobs | Planks |"；None → 含 "| mobs off |"
}
```
已有的标题栏测试按新格式加上 `| 0 mobs |`（或 `mobs off`）。

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test 2>&1 | tail -5`
Expected: 编译失败（`model` 模块不存在，`stats_text` 参数个数不对）。

- [ ] **Step 3: 实现模型、`Mob::pose`、`Mobs::vertices`、标题栏**

模型按"已确认"里的表。`model.rs` 模块注释解释层级变换（先在转轴处绕 X 摆、再整体绕 Y 转身、最后搬到脚底）和"旋转不改变绕序，所以背面剔除照样对"。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test 2>&1 | tail -3`
Expected: 全部通过。

- [ ] **Step 5: GPU 部分和接线**

- `entity.wgsl`：`@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;`（和方块共用 bind group 0）；顶点 `@location(0) position: vec3<f32>`、`@location(1) color: vec3<f32>`；片元输出 `vec4(color, 1.0)`。
- 把 `OverlayPipeline` / `create_pipeline` / `vertex_buffer` 从 overlay.rs 搬到 pipeline.rs，改名 `SimplePipeline` / `create_simple_pipeline`，加两个字段；overlay.rs 和 hud.rs 跟着改。
- `Renderer`：`entities` 字段；`set_entities`；画完方块后 `entities.draw`，再画 overlay 和 hud。
- `App`：`mobs: Mobs::new(WORLD_SEED as u64)`；物理循环里每步 `player::update` 之后 `self.mobs.update(&self.world, &mut self.player, PHYSICS_DT)`；F5：`self.mobs.toggle()`，日志 `Mobs: on` / `Mobs: off`；每帧 `renderer.set_entities(&self.mobs.vertices(alpha))`；标题栏传 `self.mobs.enabled().then(|| self.mobs.count())`。
- 去掉所有剩下的 `#[allow(dead_code)]`。

- [ ] **Step 6: 全部检查 + 冒烟测试**

Run: `cargo build 2>&1 | tail -1 && cargo test 2>&1 | tail -3 && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo fmt --check`
Expected: 全部通过。

在 Xephyr `:5` 里跑冒烟测试（标题栏读位置、HP、怪物数）：
- 站着等：怪物数从 0 增加，最多 6；截图里能看到泥巴人；
- 怪物数 > 0 后站着不动：HP 下降（被打），日志 `Took 2 damage`；被打时位置被推开；
- F 飞起来：之后 HP 不再下降；
- F5：标题栏 `mobs off`，再按一次 `… mobs`；
- 退出码 0，日志里没有 error / panic / watchdog。

- [ ] **Step 7: 学习笔记 `docs/notes/M9b.md`**

冒烟测试结果；共用身体；击退的指数衰减（为什么和帧率无关）；xorshift；追击的两个距离；生成的条件；模型的层级变换和绕序；踩到的坑。

- [ ] **Step 8: 提交**

```bash
git add src/mobs/model.rs src/mobs/mod.rs src/renderer/entity.rs src/renderer/shaders/entity.wgsl src/renderer/pipeline.rs src/renderer/overlay.rs src/renderer/hud.rs src/renderer/mod.rs src/world/mesher.rs src/debug.rs src/app.rs docs/notes/M9b.md
git commit -m "M9b: mudlings drawn as boxes, F5 switch, mob count in the title"
```
