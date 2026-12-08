# M9d：火药桶 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 第二种怪：火药桶。它走到玩家身边会停下、闪白、变大，1.5 秒后爆炸：炸出一个坑（3 格以内的方块变成空气，受影响的区块各重建一次），炸伤玩家和旁边的怪物并把它们推开，爆炸处一个橙黄色的立方体涨大后消失，屏幕闪白。玩家跑到 7 格以外它会熄火；爆炸前砍死它（2 剑）就不会爆炸。

**Architecture:**
- `src/combat.rs`（纯逻辑）：`blast`（按距离算爆炸的伤害和击退）、`Flash`（闪白的亮度和淡出）。`src/collision.rs` 加 `Aabb::center`。
- `src/world/mod.rs`：`World::explode(center, radius)`：把一个球里的方块改成空气，返回去重后要重建的区块。
- `src/mobs/mod.rs`：`MobKind::Keg`；每种怪的大小、血量、追击速度放一张表；生成按权重（泥巴人 3、火药桶 1）；火药桶的引信（3 格点燃、7 格熄灭、1.5 秒爆炸）；`Mobs::update` 处理爆炸（伤玩家、伤别的怪、移除火药桶、记下爆炸的特效），并把这一步的爆炸中心交给调用方。
- `src/mobs/model.rs`：火药桶的模型、闪白、变大；爆炸的橙黄色立方体。
- `src/app.rs` 拿到爆炸中心以后改方块、重建网格、开始闪白；`src/renderer/hud.rs` 多画一层白色闪屏。

**Tech Stack:** 和 M9c 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3、bytemuck 1.25.2）。不加新依赖。

**Spec:** `voxel-game-spec.md`。M9d 在 §7；规则在 §6「怪物（M9b）」的表（火药桶那一列）和「火药桶的爆炸（M9d）」；伤害、击退、死亡在「剑和战斗（M9c）」；文件位置在 §5（`combat.rs` 管"爆炸的范围和伤害"）。

## Global Constraints

- 不加新依赖。edition 2024；注释用中文，日志和 panic 信息用英文；关键概念在注释里解释（按权重随机、引信的两个距离、球里的方块、改完再统一重建、伤害随距离线性减小、不连锁）。
- 纯逻辑代码（`combat.rs`、`collision.rs`、`world/mod.rs`、`mobs/mod.rs`、`mobs/model.rs`）严格 TDD，不能用 wgpu / winit 的类型。GPU 部分和 `app.rs` 不写单元测试，靠冒烟测试。
- spec §6 的数值，原样照抄：
  - 火药桶：竖着的木桶当身体，带两圈深色铁箍；两条短腿；顶上一根引信；正面两只白色小眼睛。碰撞盒 0.8 × 1.2；生命值 10（剑每下 5 点，2 下死）；追击速度 2.5 格/秒；生成权重 1（泥巴人 3）。名字和外形是自己设计的，不照搬其他游戏。
  - 引信：玩家在 3 格以内（两个身体中心的距离）时点燃，火药桶停下不动；引信烧 1.5 秒后爆炸。燃烧中玩家跑到 7 格以外，引信熄灭（计时清零），继续追。被剑砍中不会熄灭引信。
  - 燃烧时的样子：身体每 0.2 秒闪一次白；身体逐渐变大，爆炸前变到 1.2 倍。
  - 爆炸，中心是火药桶身体的中心：方块中心离爆炸中心不超过 3 格的方块全部变成空气（y 范围外、没有网格的区块跳过），所有方块都改完以后，受影响的区块每个只重建一次；对玩家和其他怪物，按身体中心到爆炸中心的距离 d，d < 6 时伤害 = 15 × (1 − d / 6)，四舍五入，6 格以外没有伤害，不考虑方块挡住冲击波；击退方向从爆炸中心指向被炸的一方，水平 12 × (1 − d / 6) 格/秒，向上 6 格/秒；爆炸处一个橙黄色的立方体在 0.25 秒内从 1 格涨到 4 格，然后消失；玩家在 16 格以内时屏幕闪白（做法和受伤闪红一样），越近越亮，0.4 秒内淡出；炸掉的方块不掉落任何东西。
  - 被剑砍死的火药桶不爆炸；被别的爆炸炸死的火药桶也不爆炸（不连锁）。
  - 怪物共用的规则（M9b、M9c）不变：游荡 1.2 格/秒、被挡住就跳、20 / 28 格追和跟丢、80 格或区块卸载移除、复活清场、F5；被砍中变红 0.3 秒、击退 8 + 5；死了倒下 0.5 秒后移除。
- **已确认**（本计划定下的，执行时照做）：
  - 每种怪的数值放一张表 `stats(kind) -> Stats { width, height, health, chase_speed }`：泥巴人 0.7 × 1.6、20、3.0；火药桶 0.8 × 1.2、10、2.5。游荡速度两种都是 1.2。
  - 火药桶没有贴身攻击（只有泥巴人打人）。
  - 生成的种类：找到生成点以后才再取一个随机数 `r`（0..1），`pick_kind(r)`：`r < 0.75` 泥巴人，否则火药桶。没找到生成点时不多取随机数。
  - 引信只在玩家**能被打**（活着、在行走，`target` 是 `Some`）时点燃。已经点着以后看不到玩家（玩家死了、飞起来）：照样烧完、爆炸（炸方块；飞着的玩家不受伤）。"跑到 7 格以外"只在看得到玩家时判断。
  - 点燃的那一步计时从 0 开始，之后每步加 `dt`；计时 ≥ 1.5 的那一步爆炸。燃烧时不走（速度 0，仍受重力和击退），脸朝着玩家（看得到时）。熄灭的那一步就照常追。
  - 点燃、熄灭写日志：`A powder keg's fuse is lit`、`A powder keg's fuse went out`（info）。
  - 爆炸的伤害和击退由 `combat::blast` 算；**伤害四舍五入成 0 时（d > 5.8）返回 `None`**：和其他 0 点伤害一样，什么也不发生（不击退）。
  - 爆炸伤怪物：`Mob::hurt(amount, push, up)`（扣血、变红 0.3 秒、击退，血到 0 开始倒下），剑的 `strike` 也改成调用它。倒下中的怪物不受爆炸伤害；爆炸的那个火药桶自己不算在内。
  - 击杀数只算**剑砍死**的（`Mobs::swing` 里 `health == 0`）。被炸死的泥巴人、炸掉的火药桶都不算。
  - 爆炸的火药桶直接移除（没有倒下的动画）。
  - 爆炸中心：火药桶碰撞盒的中心 `body.aabb().center()`（不插值，物理上的位置）。玩家：`player.aabb().center()`。
  - 爆炸的特效（橙黄色立方体）放在 `Mobs` 里，跟着物理步计时；`Mobs::vertices` 把它和怪物拼进同一个顶点数组。F5 关掉怪物时也清掉特效。立方体不变暗（`glowing`），颜色 `[1.0, 0.515, 0.021]`（sRGB 255, 190, 40），边长 `1 + 3 × min(age / 0.25, 1)`，`age ≥ 0.25` 时移除。
  - 闪白：`Flash` 每帧用这一帧的时间更新（只是画面效果，和剑的动画一样）。亮度峰值 `0.8 × (1 − d / 16)`（d 是玩家身体中心到爆炸中心的距离，d ≥ 16 时不闪），0.4 秒内线性淡到 0。又一次爆炸时，新的峰值不比现在的亮度暗才换成新的（不会把正在闪的变暗）。HUD 先画红色闪屏，再画白色闪屏，最后画心。
  - 改方块：`World::explode` 对每个方块调用现有的 `set_block`（它会跳过 y 范围外和没网格的区块、记下改动、给出邻居区块），已经是空气的方块跳过；把所有 `dirty` 合并去重。`app.rs` 每次爆炸调用一次，每个区块上传一次，日志 `Explosion at ({x:.1}, {y:.1}, {z:.1}): removed {n} blocks, remeshed {m} chunks in {ms:.2} ms`。
  - 火药桶的模型（本地坐标：脚底中心是原点，面朝 −Z，单位：格）：

    | 部件 | min | max | 颜色（线性值） |
    |---|---|---|---|
    | 左腿 | (−0.25, 0, −0.1) | (−0.05, 0.25, 0.1) | 深木色 `[0.127, 0.053, 0.017]`（sRGB 100, 65, 35），绕 (0, 0.25, 0) 摆 `swing` |
    | 右腿 | (0.05, 0, −0.1) | (0.25, 0.25, 0.1) | 同上，摆 `−swing` |
    | 桶身 | (−0.4, 0.25, −0.4) | (0.4, 1.05, 0.4) | 木色 `[0.305, 0.127, 0.038]`（sRGB 150, 100, 55） |
    | 下铁箍 | (−0.42, 0.38, −0.42) | (0.42, 0.46, 0.42) | 铁 `[0.045, 0.045, 0.053]`（sRGB 60, 60, 65） |
    | 上铁箍 | (−0.42, 0.84, −0.42) | (0.42, 0.92, 0.42) | 同上 |
    | 引信 | (−0.03, 1.05, −0.03) | (0.03, 1.2, 0.03) | `[0.021, 0.017, 0.013]`（sRGB 40, 35, 30） |
    | 左眼 | (−0.2, 0.6, −0.42) | (−0.1, 0.7, −0.4) | 白 `[1, 1, 1]`，不变暗 |
    | 右眼 | (0.1, 0.6, −0.42) | (0.2, 0.7, −0.4) | 同上 |

    铁箍、眼睛比桶身往外凸 0.02 格，免得 z-fighting。一样是 8 个长方体，`MAX_VERTICES_PER_MOB` 不变。
  - 闪白：燃烧计时 `t` 满足 `t % 0.2 < 0.1` 时是白的（颜色和白色 `[1, 1, 1]` 各取一半，再变暗）。变红优先于闪白（燃烧中被砍中时显示红）。
  - 变大：`scale = 1 + 0.2 × min(t / 1.5, 1)`，以脚底为中心等比放大整个模型；没在烧、倒下中都是 1。变换：`平移(脚底) · 绕 Y 转(−yaw) · 绕转轴倒下 · 缩放(scale) · 四肢`。
  - 倒下的转轴两种怪共用（x = −0.42）。
- 每个里程碑：`/simplify`；`cargo build`、`cargo test`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --check` 全过；学习笔记 `docs/notes/M9d.md`。命令里有管道时先 `set -o pipefail`。
- 一个任务里新加的条目，要到后面的任务才被用到时，先在那个条目上加 `#[allow(dead_code)]`，并在用到它的任务里删掉。

## Review Focus

1. **在区块的角上爆炸**：周围 4 个区块都被炸到，每个只重建一次，没有缺面或多余的面。（Task 1 `an_explosion_on_a_chunk_corner_reports_each_of_the_four_chunks_once`）
2. **在加载范围的边上、或者贴着世界底部爆炸**：没网格的区块和 y < 0 的格子跳过，不 panic，也不把没网格的区块报成要重建。（Task 1 `an_explosion_skips_unmeshed_chunks_and_rows_outside_the_world`）
3. **被炸的一方正好在爆炸中心的正上方 / 同一点**：只往上推，不出 NaN。（Task 1 `a_blast_from_straight_below_only_pushes_up`）
4. **燃烧中被砍死，或者被别的火药桶炸死**：不爆炸，像泥巴人一样倒下；燃烧中只被砍一下：引信不灭，照样爆炸。（Task 2 `a_keg_killed_while_burning_never_explodes`、`a_sword_hit_does_not_put_the_fuse_out`；Task 3 `a_keg_killed_by_a_blast_does_not_explode_in_turn`）
5. **引信点着以后玩家飞起来**：照样爆炸，方块照炸，飞着的玩家不掉血。（Task 3 `a_lit_keg_still_explodes_after_the_player_takes_off_but_spares_the_flier`）

---

### Task 1: 爆炸的伤害、闪白、炸方块

**Files:**
- Modify: `src/combat.rs`（`BLAST_RADIUS`、`Blast`、`blast`、`Flash`）、`src/collision.rs`（`Aabb::center`）、`src/world/mod.rs`（`World::explode`）

**Interfaces:**
- Consumes: `World::set_block(pos, block) -> Option<(Block, Vec<IVec2>)>`、`World::block(pos) -> Option<Block>`。
- Produces:
  - `Aabb::center(&self) -> Vec3`（Task 2 用）。
  - `combat::BLAST_RADIUS: f32 = 3.0`（炸方块的半径，Task 4 用）。
  - `combat::Blast { pub damage: u32, pub push: Vec3, pub up: f32 }`（`Clone, Copy, Debug, PartialEq`）；`combat::blast(center: Vec3, target: Vec3) -> Option<Blast>`（Task 3 用）：`d = |target − center|`，`k = 1 − d / 6`；`damage = round(15 k)`，`push = horizontal(target − center).normalize_or_zero() × 12 k`，`up = 6`；`d ≥ 6` 或 `damage == 0` 时 `None`。
  - `combat::Flash`（`Default`，亮度 0；Task 4 用）：`start(&mut self, distance: f32)`、`update(&mut self, dt: f32)`、`opacity(&self) -> f32`。常量 `FLASH_PEAK = 0.8`、`FLASH_RANGE = 16.0`、`FLASH_TIME = 0.4`。
  - `World::explode(&mut self, center: Vec3, radius: f32) -> (usize, Vec<IVec2>)`（Task 4 用）：变成空气的方块数、要重建的区块（每个只出现一次）。

- [ ] **Step 1: 写失败的测试**

`src/combat.rs`：
```rust
#[test]
fn a_blast_hurts_15_at_its_centre_and_less_further_out() {
    // 中心 c = (0, 64, 0)：target = c → damage 15；c + (1.5, 0, 0) → 11（11.25）；
    // c + (3, 0, 0) → 8（7.5 四舍五入）；c + (5.7, 0, 0) → 1
}
#[test]
fn a_blast_does_nothing_from_5_8_blocks_on() {
    // c + (5.9, 0, 0)、(6, 0, 0)、(10, 0, 0)：None
}
#[test]
fn a_blast_pushes_away_from_its_centre_horizontally_and_6_up() {
    // c + (3, 0, 0)：push (6, 0, 0)（± 1e-5），up 6；
    // c + (0, 1, −2)：push 只有 −Z 分量，长度 12 × (1 − √5 / 6)（± 1e-4）
}
#[test]
fn a_blast_from_straight_below_only_pushes_up() {
    // c + (0, 2, 0)：damage 10，push == Vec3::ZERO（没有 NaN），up 6；target == c：push ZERO
}
#[test]
fn a_flash_starts_brighter_when_nearer_and_fades_in_0_4_s() {
    // start(0.0) → opacity 0.8；另一个 start(8.0) → 0.4；start(16.0)、start(20.0) → 0；
    // start(0.0)、update(0.2) → 0.4（± 1e-5）；再 update(0.2) → 0
}
#[test]
fn a_weaker_flash_does_not_dim_a_brighter_one() {
    // start(0.0)、start(12.0) → 仍是 0.8；start(8.0)、update(0.3)（0.1）、start(8.0) → 0.4
}
```
`src/world/mod.rs`（`DEEP = 30` 一带全是石头）：
```rust
#[test]
fn an_explosion_turns_blocks_within_3_of_its_centre_into_air() {
    // World::generate(SEED, IVec2::ZERO, 1)；中心 (8.5, DEEP + 0.5, 8.5)、半径 3：
    // 返回的数量 123（离一个方块中心不超过 3 的格点数）；(8, DEEP, 8)、(11, DEEP, 8)（正好 3）是空气；
    // (12, DEEP, 8)、(10, DEEP + 2, 10)（√12 ≈ 3.46）还是石头；返回的区块只有 (0, 0)
}
#[test]
fn an_explosion_on_a_chunk_corner_reports_each_of_the_four_chunks_once() {
    // 中心 (0.0, DEEP + 0.5, 0.0)：数量 112；区块列表没有重复，集合是 {(0,0), (−1,0), (0,−1), (−1,−1)}
}
#[test]
fn an_explosion_skips_unmeshed_chunks_and_rows_outside_the_world() {
    // 渲染距离 1：区块 −1..=1 有网格，2 没有。中心 (31.5, DEEP + 0.5, 8.5)：
    // 区块列表不含 (2, 0)；(32, DEEP, 8) 读出来仍是 None（没网格）。中心 (8.5, 0.5, 8.5)：不 panic，(8, 0, 8) 变成空气
}
#[test]
fn exploding_where_everything_is_already_air_changes_nothing() {
    // 中心 (8.5, 120.5, 8.5)：(0, 空列表)
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test 2>&1 | tail -5`
Expected: 编译失败（`blast`、`Flash`、`explode` 不存在）。

- [ ] **Step 3: 实现**

`Aabb::center`、`combat::{BLAST_RADIUS, Blast, blast, Flash}`、`World::explode`（见 Interfaces 和"已确认"）。`World::explode` 遍历 `floor(center − r) ..= floor(center + r)` 的格子，方块中心 `pos + 0.5` 离中心 ≤ r、并且 `block(pos)` 是 `Some(非空气)` 的才 `set_block(pos, Air)`，`dirty` 放进 `HashSet` 去重，最后转成 `Vec`。`combat.rs` 模块注释加"## 爆炸"：伤害随距离线性减小、为什么 0 点伤害什么也不做、击退方向为什么只用水平分量；`World::explode` 的注释解释"改完再统一重建"。

这些条目要到后面的任务才用到：`Aabb::center` 先加 `#[allow(dead_code)]`（Task 2 删），`Blast`、`blast`（Task 3 删），`BLAST_RADIUS`、`Flash`、`World::explode`（Task 4 删）。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test 2>&1 | tail -3`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/combat.rs src/collision.rs src/world/mod.rs
git commit -m "M9d: blast damage and push by distance, the white flash, blowing a sphere of blocks into air"
```

### Task 2: 火药桶：外形、生成、引信

**Files:**
- Modify: `src/mobs/mod.rs`、`src/mobs/model.rs`、`src/collision.rs`（去掉 `Aabb::center` 的 `allow`）

**Interfaces:**
- Consumes: Task 1 的 `Aabb::center`。
- Produces:
  - `MobKind::Keg`。`fn stats(kind: MobKind) -> Stats`（`Stats { width, height, health, chase_speed }`）。`fn pick_kind(r: f32) -> MobKind`。
  - `Mob` 新字段 `fuse: Option<f32>`（燃烧了多久；没在烧是 `None`）、`exploded: bool`；`fn center(&self) -> Vec3`。
  - `Mob::step(...) -> Option<Act>`（原来返回 `bool`），`enum Act { Hit, Explode }`：`Hit` 是泥巴人这一步打玩家，`Explode` 是火药桶这一步爆炸。
  - `Mobs::update(&mut self, world: &World, player: &mut Player, dt: f32) -> Vec<Vec3>`：这一步爆炸的中心（大多数时候是空的）。爆炸的火药桶标 `exploded`，在这一步的 `retain` 里移除。（爆炸伤人、伤怪、特效在 Task 3。）
  - `Pose` 新字段 `white: bool`、`scale: f32`。
  - `model::keg(swing: f32) -> [Part; 8]`。

- [ ] **Step 1: 写失败的测试**

`src/mobs/mod.rs`（`keg_at(x, z)` 和 `mudling_at` 一样站在地面 64 上；`player_at(x, z)` 的玩家脚底也在 64，所以两个身体中心差 0.3 格高）：
```rust
#[test]
fn a_keg_has_a_0_8_by_1_2_body_and_10_health() {
    // keg_at(0.5, 0.5)：aabb 宽 0.8、高 1.2；health 10
}
#[test]
fn spawns_are_three_mudlings_to_one_keg() {
    // pick_kind(0.0)、pick_kind(0.74) → Mudling；pick_kind(0.75)、pick_kind(0.99) → Keg
}
#[test]
fn a_keg_chases_at_2_5_blocks_per_second() {
    // 照 a_mudling_chases_a_player_within_20_blocks_at_3_blocks_per_second：玩家在 10 格外，60 步后走了 2.5（± 0.05）
}
#[test]
fn a_keg_lights_its_fuse_within_3_blocks_and_stands_still() {
    // 火药桶在 (0.5, 0.5)，玩家在 (0.5, 3.3)（身体中心距离 √(2.8² + 0.3²) ≈ 2.82）：
    // 一步以后 fuse == Some(0.0)；之后 30 步水平位置不变（± 1e-4），从不返回 Act::Hit
}
#[test]
fn a_keg_does_not_light_its_fuse_for_a_player_3_5_blocks_away() {
    // 玩家在 (0.5, 4.0)（中心距离 ≈ 3.51）：一步以后 fuse == None，并且朝玩家走了
}
#[test]
fn a_lit_keg_explodes_after_1_5_seconds() {
    // 点燃以后：前 87 步（1.45 秒）都不返回 Explode；到第 93 步（1.55 秒）以前返回了一次 Explode
}
#[test]
fn the_fuse_goes_out_when_the_player_is_beyond_7_and_the_keg_chases_again() {
    // 点燃、走 30 步，然后玩家挪到 (0.5, 8.5)（中心距离 > 7）：下一步 fuse == None，并且朝玩家走了；
    // 再挪回 (0.5, 3.3)：重新点燃，fuse 从 0 开始（再走 87 步也不爆炸）
}
#[test]
fn a_burning_keg_keeps_burning_while_the_player_is_between_3_and_7() {
    // 点燃以后玩家挪到 (0.5, 6.0)（中心距离 ≈ 5.5）：一直烧，1.55 秒内爆炸
}
#[test]
fn a_sword_hit_does_not_put_the_fuse_out() {
    // 点燃、走 10 步，strike(Vec3::NEG_Z)：health 5，fuse 还是 Some；照样在 1.55 秒内爆炸
}
#[test]
fn a_keg_killed_while_burning_never_explodes() {
    // 点燃，砍两下（health 0，开始倒下）：之后 2 秒的每一步都不返回 Explode
}
#[test]
fn a_keg_never_hits_the_player_in_melee() {
    // 火药桶和玩家贴在一起（火药桶没有近战攻击）：引信会点着、1.5 秒后爆炸，所以只看前 80 步：从不返回 Act::Hit
}
#[test]
fn an_exploding_keg_is_removed_and_its_centre_reported() {
    // Mobs 层：一个引信已经烧到 Some(1.49) 的火药桶，玩家在旁边：update 返回 [火药桶这一步的中心]（± 1e-4），
    // 之后 count() == 0；kills() 仍是 0
}
#[test]
fn a_burning_keg_flashes_white_every_0_2_s_and_swells_to_1_2() {
    // Mob::pose：fuse Some(0.05) → white true；Some(0.15) → false；Some(0.25) → true；
    // scale：Some(0.0) → 1.0，Some(0.75) → 1.1，Some(1.5) → 1.2；fuse None → scale 1、white false；
    // 倒下中（dying Some）→ scale 1、white false
}
```
`src/mobs/model.rs`：
```rust
#[test]
fn a_keg_is_a_barrel_on_short_legs_1_2_high_with_a_fuse_on_top() {
    // keg 的姿势（站着、scale 1）：8 × BOX_VERTICES 个顶点；所有顶点 y 在 0..=1.2；
    // y 正好是 1.2 的顶点 x、z 都在 ±0.03 以内（引信）
}
#[test]
fn a_keg_has_two_white_eyes_on_its_front() {
    // 颜色正好是 [1, 1, 1] 的顶点：都在 z ≤ −0.4，一半 x < 0、一半 x > 0
}
#[test]
fn a_flashing_keg_is_mixed_half_with_white_and_red_wins() {
    // white: true 时桶身顶面的颜色 = (WOOD + 1) / 2 × 顶面亮度；white 和 red 都 true 时和只有 red 时一样
}
#[test]
fn a_swelling_keg_grows_from_its_feet() {
    // scale 1.2：最高点 1.44（± 1e-4），最低点仍是 0，x 范围是 scale 1 时的 1.2 倍
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test 2>&1 | tail -5`
Expected: 编译失败（`MobKind::Keg`、`keg_at`、`pick_kind`、`Act` 等不存在）。

- [ ] **Step 3: 实现**

- 常量：`KEG_WIDTH 0.8`、`KEG_HEIGHT 1.2`、`KEG_HEALTH 10`、`KEG_CHASE_SPEED 2.5`、`MUDLING_CHASE_SPEED 3.0`（原来的 `CHASE_SPEED` 改名）、`FUSE_LIGHT 3.0`、`FUSE_OUT 7.0`、`FUSE_TIME 1.5`、`FLASH_PERIOD 0.2`、`MAX_SWELL 1.2`、生成权重 `MUDLING_WEIGHT 3`、`KEG_WEIGHT 1`（`pick_kind` 用它们算出 0.75）。
- `Mob::step`：倒下的分支不变（所以砍死的火药桶不会爆炸）。火药桶：在 `decide` 之前处理引信（见"已确认"）；燃烧中速度是 0、不调用 `decide`；`fuse ≥ FUSE_TIME` 的那一步返回 `Some(Act::Explode)`。泥巴人的贴身攻击照旧，只对 `MobKind::Mudling`。追击速度从 `stats(kind)` 取。
- `Mobs::update`：生成时 `pick_kind(self.rng.next_f32())`（找到生成点以后）；`Act::Explode` → `mob.exploded = true`，收集 `mob.center()`；`retain` 加 `!mob.exploded`；返回收集到的中心。
- `Mob::pose` 给出 `white`、`scale`；`model::mob_vertices` 按 `kind` 选 `mudling` / `keg`，颜色先看红、再看白，`body` 变换在倒下之后乘 `Affine3A::from_scale(Vec3::splat(scale))`。
- 模块注释：`mobs/mod.rs` 加"## 火药桶的引信"（3 / 7 两个距离，和 20 / 28 一样是为了不来回切换）和"## 按权重随机"；`model.rs` 加"## 火药桶"（变大为什么以脚底为中心）。
- 已有的 Mobs 层测试如果依赖"生成出来的都是泥巴人"（比如等它贴身打人），改成直接放泥巴人（`mobs_with`）；`Mob::step` 返回值改了，已有断言 `true` / `false` 的改成 `Some(Act::Hit)` / `None`。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test 2>&1 | tail -3`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/mobs/mod.rs src/mobs/model.rs src/collision.rs
git commit -m "M9d: powder kegs: a barrel on short legs, one spawn in four, the fuse lights at 3, goes out beyond 7, blows after 1.5 s"
```

### Task 3: 爆炸伤人、伤怪，橙黄色的立方体

**Files:**
- Modify: `src/mobs/mod.rs`、`src/mobs/model.rs`、`src/combat.rs`（去掉 `Blast`、`blast` 的 `allow`）

**Interfaces:**
- Consumes: Task 1 的 `combat::blast(center, target) -> Option<Blast>`；Task 2 的 `Mobs::update` 收集的爆炸中心、`Mob::exploded`、`Mob::center`。
- Produces:
  - `Mob::hurt(&mut self, amount: u32, push: Vec3, up: f32) -> u32`（剩下的血；`amount == 0` 时什么也不做）；`strike(look)` 改成调用它。
  - `Mobs` 新字段 `blasts: Vec<(Vec3, f32)>`（爆炸中心、过了多久）；`model::blast_vertices(center: Vec3, age: f32, out: &mut Vec<EntityVertex>)`。

- [ ] **Step 1: 写失败的测试**

`src/mobs/mod.rs`（Mobs 层，用 `world()`、`player_at_spawn`；泥巴人、火药桶放在出生点附近和出生点一样高的地面上（`mudling_near` 的做法）；要爆炸的火药桶直接把 `fuse` 设成 `Some(1.49)`，下一步就爆炸）：
```rust
#[test]
fn a_blast_hurts_and_pushes_the_player() {
    // 火药桶在玩家 +X 方向 2 格：update 以后玩家掉了 round(15 × (1 − d / 6)) 点
    // （d 是两个身体中心的距离，测试里用 Aabb::center 算）；再走一步，玩家往 +X 移动了、并且往上了
}
#[test]
fn a_blast_hurts_and_pushes_a_mudling_nearby_and_turns_it_red() {
    // 泥巴人在火药桶另一边 2 格：health 20 − 伤害，pose 红，下一步离开爆炸中心
}
#[test]
fn a_mudling_killed_by_a_blast_falls_over_but_is_not_a_kill() {
    // 泥巴人先 strike 三下（剩 5 点）、离中心 1 格：被炸死，开始倒下；kills() 只算剑砍死的：还是 0
    // （测试开头三下没砍死，kills 本来就是 0）
}
#[test]
fn a_keg_killed_by_a_blast_does_not_explode_in_turn() {
    // 第二个火药桶先 strike 一下（剩 5 点）、引信也点着了（fuse Some(1.0)）、离中心 1 格：被炸死；
    // 之后 2 秒的 update 都不再返回爆炸中心
}
#[test]
fn nothing_beyond_5_8_blocks_is_hurt_or_pushed() {
    // 泥巴人离中心 6.5 格：health 20，pose 不红，下一步水平位移 < 0.03（游荡一步最多 0.02）
}
#[test]
fn a_lit_keg_still_explodes_after_the_player_takes_off_but_spares_the_flier() {
    // 引信 Some(1.0)，玩家 toggle_mode 飞起来（不动）：之后 1 秒内照样返回爆炸中心；玩家的血不变
}
#[test]
fn the_blast_cube_grows_from_1_to_4_blocks_in_a_quarter_second_then_goes() {
    // 爆炸以后 vertices() 里有一个边长 1 的立方体（颜色正好 [1.0, 0.515, 0.021]，不变暗）；
    // 7 步（≈ 0.117 s）以后边长 ≈ 1 + 3 × 0.117 / 0.25（± 0.05）；15 步（0.25 s）以后没有了
}
#[test]
fn turning_mobs_off_also_clears_the_blast_cube() {
    // 爆炸以后 toggle()：vertices() 是空的
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test 2>&1 | tail -5`
Expected: 编译失败或断言失败（爆炸还不伤人、没有特效）。

- [ ] **Step 3: 实现**

`Mobs::update`：每一步先让 `blasts` 里的特效过 `dt`，`age ≥ 0.25` 的去掉；所有怪物走完以后，对每个爆炸中心：玩家 `blast(center, player.aabb().center())` → `player.hurt(damage, push, up)`；每个没倒下、没爆炸的怪物 `blast(center, mob.center())` → `mob.hurt(...)`；`blasts.push((center, 0.0))`。`toggle` 关掉时 `blasts.clear()`。`Mobs::vertices` 最后拼上 `model::blast_vertices`。模块注释"## 爆炸"：谁受伤、为什么不连锁（被炸死的进入倒下，倒下的分支不点引信、不爆炸）、击杀数只算剑。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test 2>&1 | tail -3`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/mobs/mod.rs src/mobs/model.rs src/combat.rs
git commit -m "M9d: blasts hurt and push the player and other mobs, no chains, an orange cube grows and goes"
```

### Task 4: 接进游戏：炸方块、闪白、冒烟测试、笔记

**Files:**
- Modify: `src/app.rs`、`src/renderer/hud.rs`、`src/renderer/mod.rs`、`src/world/mod.rs`、`src/combat.rs`（去掉剩下的 `allow`）
- Create: `docs/notes/M9d.md`

**Interfaces:**
- Consumes: `Mobs::update(...) -> Vec<Vec3>`、`World::explode(center, BLAST_RADIUS) -> (usize, Vec<IVec2>)`、`combat::Flash`。
- Produces:
  - `Renderer::set_flash(&mut self, opacity: f32)`；`Hud::set_flash(&mut self, queue, opacity: f32)`（白色闪屏：自己的顶点缓冲，不透明度变了才重写；0 时不画）。`Hud::draw` 的顺序：红色闪屏、白色闪屏、心。
  - `app.rs`：`flash: Flash` 字段；自由函数 `explode(world, renderer, heartbeat, center: Vec3)`（照 `edit_block` 的样子：`Stage::Remesh`、每个区块 `upload_mesh` 一次、日志见"已确认"）。

- [ ] **Step 1: 实现**

- 物理循环里收集每一步 `self.mobs.update(...)` 返回的爆炸中心；循环之后，对每个中心：`explode(...)`、`self.flash.start(中心到 self.player.aabb().center() 的距离)`。每帧 `self.flash.update(frame_time)`、`renderer.set_flash(self.flash.opacity())`。
- 去掉 Task 1 留下的其余 `allow(dead_code)`。

- [ ] **Step 2: 全部检查 + 冒烟测试**

Run: `cargo build 2>&1 | tail -1 && cargo test 2>&1 | tail -3 && cargo clippy --all-targets -- -D warnings 2>&1 | tail -1 && cargo fmt --check`
Expected: 全部通过。

在 Xephyr `:5` 里跑冒烟测试（标题栏读位置、HP、怪物数；日志；截图）：
- 站在出生点等（最多 5 分钟），直到日志出现 `A powder keg's fuse is lit`；马上截图（火药桶可能不在视野里，拍到了就看：木桶、两圈铁箍、引信、白眼睛，闪白、变大）；
- 1.5 秒后日志 `Explosion at …: removed N blocks, remeshed M chunks`（N > 0，M ≥ 1）；爆炸那一刻截图（屏幕发白）；日志里有 `Took … damage`（玩家在 6 格以内、不在无敌时间里时）；
- 按 F 飞起来、往上飞 10 格、往正下方看，截图：地上一个坑，坑边上没有缺面、没有多余的面；
- 退出码 0，日志里没有 error / panic / watchdog。

- [ ] **Step 3: 学习笔记 `docs/notes/M9d.md`**

冒烟测试结果；按权重随机；引信的两个距离（3 / 7）；球里的方块（为什么用方块中心、123 格）；改完再统一重建（`HashSet` 去重，区块边界、角上的邻居）；伤害和击退随距离线性减小、四舍五入成 0 时什么也不做；不连锁是怎么做到的（倒下的分支）；闪白的亮度和淡出；变大以脚底为中心；踩到的坑。

- [ ] **Step 4: 提交**

```bash
git add src/app.rs src/renderer/hud.rs src/renderer/mod.rs src/world/mod.rs src/combat.rs docs/notes/M9d.md
git commit -m "M9d: kegs blow craters, the screen flashes white, notes"
```
