# M6a：动态加载（主线程） Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 区块跟着玩家加载和卸载：一直往一个方向走，地形连续生成；标题栏显示的已加载区块数保持稳定，不会一直增长；挖过、放过的方块走远再回来还在。

**Architecture:**
- `src/world/mod.rs`：`World` 只管存储。它记住方块数据、哪些区块的网格已经建好（只有这些区块算"加载了"），以及一份玩家改过的方块清单；区块重新生成时，把清单里的改动放回去。
- 新文件 `src/world/loader.rs`：加载的规则。每帧以玩家脚下的区块为中心，先卸载远处的，再从近到远补最多 4 个网格。它在主线程上直接改 `World`，返回网格有变化的区块。M6b 把执行挪到后台线程时，这些规则不变。
- `app.rs` 每帧调用它，然后上传新网格、删掉卸载的网格；启动时用同一套代码，但不限数量。

**Tech Stack:** 和 M5 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3），不加新依赖。

**Spec:** `voxel-game-spec.md`。M6a 在 §7，用到的规则在：
- §4「世界边界和未加载区域」；
- §6「网格生成（面剔除）」（数据区比网格区大一圈）和「区块加载」（加载顺序、卸载的滞后、释放 GPU 缓冲）；
- §4「调试信息」（已加载区块数）。

对话里已经确认的做法记在下面 Global Constraints 的「已确认」里。

## Global Constraints

- 不加新依赖。edition 2024；注释用中文，日志和 panic 信息用英文；关键概念在注释里解释。
- 纯逻辑代码（`world/*`、`player.rs`、`debug.rs`）严格 TDD，不能用 wgpu / winit 的类型；渲染、窗口代码不写单元测试、不做 mock。
- 渲染距离 R：默认 **8 个区块（半径）**，做成可调的常量（已有 `world::RENDER_DISTANCE`）。距离按正方形算（x、z 方向差的较大值），和 (2R + 1)² 一致。
- **数据区比网格区大一圈**（spec §6）：一个区块和它周围 8 个邻居（3×3）的方块数据都在，才能给它建网格。
- 加载顺序（spec §6）：每帧按玩家当前位置，挑**最近的**还没加载的区块；每帧加载的数量有上限。
- **卸载距离比加载距离大 2 个区块**（滞后，spec §6）；卸载时释放 GPU 缓冲。
- 未加载的区块（spec §4）：**碰撞时当作实心，射线拾取时当作空气**（`World::block` 返回 `None`，规则不变）。
- 修改方块后照旧在主线程上立即重建受影响区块的网格（M4）。
- 标题栏显示**已加载区块数**（"本帧实际绘制的区块数"留给 M6c）。
- **已确认**（对话里定下的）：
  - "加载了" = 网格已经建好，由 `World` 记录。方块数据齐了但网格还没轮到的区块算没加载。
  - 中心 = 玩家脚底所在的区块。
  - 网格半径 R（8）以内要有网格；网格离中心超过 **R + 2**（10）就卸载；方块数据离中心超过 **R + 3**（11）就删掉。
  - 每帧最多新建 **4** 个网格（`MESHES_PER_FRAME`）；为它们补的方块数据不计数。
  - 从近到远：按直线距离的平方 dx² + dz² 排，一样近的再按 (z, x) 排，顺序是确定的。
  - **改动清单**：玩家改过的每一格（区块坐标 → 区块内坐标 → 方块）一直留在内存里；区块重新生成时放回去。同一格改多次，以最后一次为准。M8 存档会用到它。
  - 启动时用同一套加载代码，但不限数量，一次加载齐（`World::generate`），然后再算出生点。
  - 标题栏格式：`… | Planks | 289 chunks | 651022 triangles | VSync on`。
  - 修 M5 留下的小问题：行走物理因为脚下没加载而暂停时，把 `previous_feet` 设成当前位置，画面不抖。
- 看门狗：每帧的加载在新的 `Stage::Load` 里做。
- 每个里程碑：`/simplify`；`cargo build`、`cargo test`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --check` 全过；学习笔记 `docs/notes/M6a.md`。

## Review Focus

1. **在已加载范围的边上挖方块，旁边的区块之后才加载出来。** 新网格要按挖过以后的数据来建，洞的侧面要有面，不能多也不能少。（Task 2 `a_chunk_meshed_after_an_edit_next_to_it_shows_the_edit`）
2. **在区块边界上来回走。** 不能反复卸载、重新加载（网格白白重建、画面闪）。（Task 2 `crossing_a_chunk_border_back_and_forth_unloads_nothing`）
3. **一下子跳得很远**（卡了一下以后补 5 步物理、飞得很快）。旧区块要全部卸载，而且不能留下"有网格但邻居数据不全"的区块，否则之后在那里挖方块、重建网格时会 panic。（Task 2 `a_far_jump_unloads_the_old_area_and_starts_from_the_new_center`）
4. **在区块边界上挖了坑，走远再走回来。** 坑还在，两边区块的面都对。（Task 2 `a_border_edit_still_shows_on_both_sides_after_walking_away_and_back`）
5. **脚下的区块还没加载**（比如飞出去以后切回行走）。物理暂停、画面不抖，加载好以后照常走。（Task 3 `a_paused_player_holds_still_on_screen`）

---

### Task 1: `World` 记录网格和改动（`src/world/mod.rs`）

**Files:**
- Modify: `src/world/mod.rs`

**Interfaces:**
- Produces（`World` 的新方法，Task 2 用）：
  - `pub fn new(seed: u32) -> World`：什么都没加载的空世界。
  - `pub fn seed(&self) -> u32`
  - `pub fn has_data(&self, chunk_pos: IVec2) -> bool`
  - `pub fn insert_chunk(&mut self, chunk_pos: IVec2, chunk: Chunk)`：存下一个刚生成的区块，并放回改动清单里属于它的改动。
  - `pub fn remove_chunk(&mut self, chunk_pos: IVec2)`：删掉方块数据（改动清单不删）。它和 8 个邻居里有任何一个有网格时 panic：`assert!`，信息用英文。
  - `pub fn mark_meshed(&mut self, chunk_pos: IVec2)`：这个区块算加载了。3×3 数据不全时 panic（`assert!`）。
  - `pub fn unmark_meshed(&mut self, chunk_pos: IVec2)`：这个区块算没加载了。
  - `pub fn meshed_count(&self) -> usize`
  - `pub fn data_chunks(&self) -> impl Iterator<Item = IVec2> + '_`
- 改变含义：`is_meshed` 改成查"已加载"集合（不再从 3×3 数据推出来）；`meshed_chunks` 遍历这个集合；`set_block` 把每次改动记进改动清单。
- `World::generate(seed, center, render_distance)` 签名和行为不变：先用 `new` + `insert_chunk`（半径 R + 1）+ `mark_meshed`（半径 R）实现，Task 2 改成调用 loader。

新增字段：

```rust
seed: u32,
/// 网格已经建好的区块：只有它们算"加载了"。
meshed: HashSet<IVec2>,
/// 玩家改过的方块：区块坐标 → (区块内坐标 → 方块)。区块卸载以后还留着，重新生成时放回去。
edits: HashMap<IVec2, HashMap<IVec3, Block>>,
```

- [ ] **Step 1: 写失败的测试**（加在 `world/mod.rs` 的 `tests` 里，用已有的 `SEED`、`DEEP`、`chunks_in_radius`，再 `use crate::world::terrain::generate_chunk`）

```rust
#[test]
fn a_chunk_with_all_its_data_but_no_mesh_is_not_loaded() {
    let mut world = World::new(SEED);
    assert_eq!((world.chunk_count(), world.meshed_count()), (0, 0));
    for pos in chunks_in_radius(IVec2::ZERO, 1) {
        world.insert_chunk(pos, generate_chunk(SEED, pos));
    }
    let stone = IVec3::new(5, DEEP, 5);
    assert!(world.has_data(IVec2::ZERO));
    assert!(!world.is_meshed(IVec2::ZERO));
    assert_eq!(world.block(stone), None); // 碰撞时实心、拾取时空气
    world.mark_meshed(IVec2::ZERO);
    assert!(world.is_meshed(IVec2::ZERO));
    assert_eq!(world.block(stone), Some(Block::Stone));
    assert_eq!(world.meshed_count(), 1);
}

#[test]
fn unmarking_a_mesh_unloads_the_chunk_but_keeps_its_data() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    world.unmark_meshed(IVec2::ZERO);
    assert!(!world.is_meshed(IVec2::ZERO));
    assert_eq!(world.block(IVec3::new(5, DEEP, 5)), None);
    assert_eq!(world.meshed_count(), 8);
    assert!(!world.meshed_chunks().any(|pos| pos == IVec2::ZERO));
    assert!(world.has_data(IVec2::ZERO));
}

#[test]
fn edits_are_put_back_when_a_chunk_is_generated_again() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let dug = IVec3::new(5, DEEP, 5);
    let placed = IVec3::new(6, 120, 6);
    world.set_block(dug, Block::Air).unwrap();
    world.set_block(placed, Block::Stone).unwrap();
    world.set_block(placed, Block::Planks).unwrap(); // 同一格改两次，以最后一次为准
    for pos in chunks_in_radius(IVec2::ZERO, 1) {
        world.unmark_meshed(pos);
    }
    world.remove_chunk(IVec2::ZERO);
    assert!(!world.has_data(IVec2::ZERO));
    world.insert_chunk(IVec2::ZERO, generate_chunk(SEED, IVec2::ZERO));
    world.mark_meshed(IVec2::ZERO);
    assert_eq!(world.block(dug), Some(Block::Air));
    assert_eq!(world.block(placed), Some(Block::Planks));
}

#[test]
#[should_panic]
fn a_chunk_without_all_its_neighbors_data_cannot_be_meshed() {
    let mut world = World::new(SEED);
    world.insert_chunk(IVec2::ZERO, generate_chunk(SEED, IVec2::ZERO));
    world.mark_meshed(IVec2::ZERO);
}

#[test]
#[should_panic]
fn data_next_to_a_meshed_chunk_cannot_be_removed() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    world.remove_chunk(IVec2::new(2, 0)); // 区块 (1, 0) 有网格，它要用 (2, 0) 的数据
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test world::tests`
Expected: 编译失败，`World::new`、`insert_chunk`、`mark_meshed` 等不存在。

- [ ] **Step 3: 实现上面 Interfaces 里的方法和字段**，改 `is_meshed`、`meshed_chunks`、`set_block`（记进 `edits`）、`generate`（用新方法实现，行为不变），并更新它们的文档注释（`is_meshed` 现在的意思是"网格已经建好"）。`mesh` 照旧按 3×3 数据生成。

- [ ] **Step 4: 跑全部测试**

Run: `cargo test`
Expected: 全部通过，包括 `world::tests` 里原来的测试（`generate` 的行为没变）和 `player.rs` 的测试。

- [ ] **Step 5: 提交**

```bash
git add src/world/mod.rs
git commit -m "M6a: World tracks loaded chunks and player edits"
```

---

### Task 2: 加载的规则（`src/world/loader.rs`）

**Files:**
- Create: `src/world/loader.rs`
- Modify: `src/world/mod.rs`（`pub mod loader;`；`World::generate` 改用 `load_around`；加两个测试）

**Interfaces:**
- Consumes: Task 1 的 `World` 方法；`world::chunks_in_radius`（私有，子模块能用）；`terrain::generate_chunk(seed, chunk_pos) -> Chunk`。
- Produces:

```rust
/// 每帧最多新建几个网格。
pub const MESHES_PER_FRAME: usize = 4;

/// 这一次加载里，网格有变化的区块。
#[derive(Debug, Default, PartialEq)]
pub struct LoadChanges {
    /// 刚算作加载了的区块：调用方为它们生成网格、上传到 GPU。
    pub meshed: Vec<IVec2>,
    /// 刚卸载的区块：调用方删掉它们的网格，释放 GPU 缓冲。
    pub unloaded: Vec<IVec2>,
}

/// 以 `center` 为中心加载、卸载一次：
/// 1. 卸载：网格离 `center` 超过 `render_distance + 2` 的 `unmark_meshed`；
///    方块数据离 `center` 超过 `render_distance + 3` 的 `remove_chunk`；
/// 2. 加载：半径 `render_distance` 以内还没有网格的区块，从近到远取最多 `max_new_meshes` 个：
///    先生成它 3×3 里缺的方块数据（`insert_chunk`，不计数），再 `mark_meshed`。
pub fn load_around(world: &mut World, center: IVec2, render_distance: i32, max_new_meshes: usize) -> LoadChanges
```

- `World::generate(seed, center, render_distance)` = `World::new(seed)` + `load_around(&mut world, center, render_distance, usize::MAX)`。
- 距离（私有函数）：`(a - b).abs().max_element()`；"从近到远"的排序见 Global Constraints。

- [ ] **Step 1: 写失败的测试**（`loader.rs` 的 `tests` 里，`const SEED: u32 = 2026;`）

```rust
fn sorted(mut v: Vec<IVec2>) -> Vec<IVec2> {
    v.sort_by_key(|p| (p.y, p.x));
    v
}

#[test]
fn the_nearest_chunks_are_meshed_first() {
    let mut world = World::new(SEED);
    assert_eq!(load_around(&mut world, IVec2::ZERO, 2, 1).meshed, [IVec2::ZERO]);
    let next = load_around(&mut world, IVec2::ZERO, 2, 4).meshed;
    let sides = vec![IVec2::new(0, -1), IVec2::new(-1, 0), IVec2::new(1, 0), IVec2::new(0, 1)];
    assert_eq!(sorted(next), sides);
}

#[test]
fn at_most_max_new_meshes_per_call_until_the_square_is_full() {
    let mut world = World::new(SEED);
    let mut calls = 0;
    loop {
        let changes = load_around(&mut world, IVec2::ZERO, 2, 4);
        if changes.meshed.is_empty() {
            break;
        }
        assert!(changes.meshed.len() <= 4);
        calls += 1;
    }
    assert_eq!(calls, 7); // 25 个，每次 4 个
    assert_eq!(world.meshed_count(), 25);
    assert_eq!(world.chunk_count(), 49); // 数据多一圈：7 × 7
}

#[test]
fn crossing_a_chunk_border_back_and_forth_unloads_nothing() {
    let mut world = World::generate(SEED, IVec2::ZERO, 2);
    load_around(&mut world, IVec2::new(1, 0), 2, usize::MAX);
    let (meshed, data) = (world.meshed_count(), world.chunk_count());
    for i in 0..10 {
        let changes = load_around(&mut world, IVec2::new(i % 2, 0), 2, usize::MAX);
        assert!(changes.unloaded.is_empty() && changes.meshed.is_empty(), "{changes:?}");
    }
    assert_eq!((world.meshed_count(), world.chunk_count()), (meshed, data));
}

#[test]
fn walking_in_one_direction_keeps_the_loaded_count_bounded() {
    let r = 2;
    let mut world = World::generate(SEED, IVec2::ZERO, r);
    for x in 0..40 {
        let center = IVec2::new(x, 0);
        for _ in 0..3 {
            load_around(&mut world, center, r, 4);
        }
        assert!(world.meshed_count() <= 81); // (2 · (r + 2) + 1)²
        assert!(world.chunk_count() <= 121); // (2 · (r + 3) + 1)²
        for pos in world.meshed_chunks() {
            assert!(chunk_distance(pos, center) <= r + 2, "{pos}");
            assert!(chunks_in_radius(pos, 1).all(|n| world.has_data(n)), "{pos}");
        }
    }
    // 每个区块走 3 帧、每帧 4 个，跟得上：最后脚下的 5 × 5 都有网格。
    assert!(chunks_in_radius(IVec2::new(39, 0), r).all(|pos| world.is_meshed(pos)));
}

#[test]
fn the_changes_match_what_was_loaded_and_unloaded() {
    let mut world = World::generate(SEED, IVec2::ZERO, 2);
    let before: HashSet<IVec2> = world.meshed_chunks().collect();
    let changes = load_around(&mut world, IVec2::new(3, 2), 2, 6);
    let after: HashSet<IVec2> = world.meshed_chunks().collect();
    let unloaded: HashSet<IVec2> = changes.unloaded.iter().copied().collect();
    let meshed: HashSet<IVec2> = changes.meshed.iter().copied().collect();
    assert!(unloaded.is_subset(&before) && meshed.is_disjoint(&before));
    let expected: HashSet<IVec2> = before.difference(&unloaded).copied().chain(meshed).collect();
    assert_eq!(after, expected);
}

#[test]
fn a_far_jump_unloads_the_old_area_and_starts_from_the_new_center() {
    let mut world = World::generate(SEED, IVec2::ZERO, 2);
    let far = IVec2::new(50, -30);
    let changes = load_around(&mut world, far, 2, 4);
    assert_eq!(changes.unloaded.len(), 25);
    assert_eq!(changes.meshed.len(), 4);
    assert!(changes.meshed.contains(&far));
    assert!(world.data_chunks().all(|pos| chunk_distance(pos, far) <= 2 + 3));
    for pos in world.meshed_chunks() {
        assert!(chunks_in_radius(pos, 1).all(|n| world.has_data(n)), "{pos}");
    }
}
```

加在 `world/mod.rs` 的 `tests` 里（这里有 `brute_force_faces`）：

```rust
#[test]
fn a_chunk_meshed_after_an_edit_next_to_it_shows_the_edit() {
    // 有网格的是 x 方向的区块 -1..=1；区块 (2, 0) 只有数据。
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    world.set_block(IVec3::new(31, DEEP, 7), Block::Air).unwrap(); // 区块 (1, 0) 最东边一列
    let east = IVec2::new(2, 0);
    let changes = loader::load_around(&mut world, IVec2::new(1, 0), 1, usize::MAX);
    assert!(changes.meshed.contains(&east));
    let (_, indices) = world.mesh(east).unwrap();
    assert_eq!(indices.len() / 6, brute_force_faces(&world, east));
}

#[test]
fn a_border_edit_still_shows_on_both_sides_after_walking_away_and_back() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let border = IVec3::new(0, DEEP, 7); // 区块 (0, 0) 最西边一列，挨着区块 (-1, 0)
    world.set_block(border, Block::Air).unwrap();
    let faces = |world: &World, pos: IVec2| world.mesh(pos).unwrap().1.len() / 6;
    let sides = [IVec2::ZERO, IVec2::new(-1, 0)];
    let expected = sides.map(|pos| faces(&world, pos));
    loader::load_around(&mut world, IVec2::new(20, 0), 1, usize::MAX);
    assert!(sides.iter().all(|&pos| !world.has_data(pos)));
    loader::load_around(&mut world, IVec2::ZERO, 1, usize::MAX);
    assert_eq!(world.block(border), Some(Block::Air));
    assert_eq!(sides.map(|pos| faces(&world, pos)), expected);
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test world::`
Expected: 编译失败，`loader` 模块不存在。

- [ ] **Step 3: 实现 `loader.rs`**（模块文档说明三个圈、滞后、从近到远和每帧限量的原因，画 ASCII 图），在 `world/mod.rs` 加 `pub mod loader;`，把 `World::generate` 改成调用 `load_around`。

- [ ] **Step 4: 跑全部测试**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/world/loader.rs src/world/mod.rs
git commit -m "M6a: load and unload chunks around a center"
```

---

### Task 3: 玩家所在的区块、暂停时画面不抖（`src/player.rs`）

**Files:**
- Modify: `src/player.rs`

**Interfaces:**
- Produces: `impl Player { pub fn chunk(&self) -> IVec2 }`：脚底所在的区块（Task 4 用作加载的中心）。`player::update` 也改用它。
- 行为：`update` 因为脚下的区块没加载而暂停时，把 `previous_feet` 设成 `feet`。

- [ ] **Step 1: 写失败的测试**（`player.rs` 的 `tests` 里）

```rust
#[test]
fn the_player_is_in_the_chunk_under_its_feet() {
    assert_eq!(Player::new(Vec3::new(-0.5, 70.0, 16.0)).chunk(), IVec2::new(-1, 1));
    assert_eq!(Player::new(Vec3::new(15.9, 200.0, -0.1)).chunk(), IVec2::new(0, -1));
}

/// 世界半径 1：区块 (2, 0) 只有数据、没有网格。
#[test]
fn a_paused_player_holds_still_on_screen() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    let mut p = Player::new(Vec3::new(40.5, 80.0, 8.5));
    p.mode = Mode::Fly;
    update(&mut p, &world, &input(1.0, 0.0, 0.0), 90f32.to_radians(), DT); // 飞了一步
    p.mode = Mode::Walk;
    update(&mut p, &world, &STILL, 0.0, DT); // 脚下没加载：暂停
    assert_eq!(p.interpolated_eye(0.0), p.interpolated_eye(1.0));
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test player::tests`
Expected: 编译失败（没有 `chunk`）；加上 `chunk` 以后，`a_paused_player_holds_still_on_screen` 失败（两个眼睛位置差了一步）。

- [ ] **Step 3: 实现**，并更新 `update` 的文档注释。

- [ ] **Step 4: 跑全部测试**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/player.rs
git commit -m "M6a: the player's chunk; no camera shake while paused"
```

---

### Task 4: 接进游戏

**Files:**
- Modify: `src/debug.rs`（标题栏加区块数）
- Modify: `src/watchdog.rs`（`Stage::Load`）
- Modify: `src/renderer/mod.rs`（`remove_chunk_mesh`）
- Modify: `src/app.rs`

**Interfaces:**
- Consumes: Task 2 的 `loader::load_around`、`MESHES_PER_FRAME`、`LoadChanges`；Task 1 的 `World::meshed_count`；Task 3 的 `Player::chunk`。
- Produces:
  - `debug::stats_text(report, position, mode, selected, chunks: usize, triangles, vsync)`；
  - `Stage::Load`（放在 `Remesh` 后面，`ALL` 变成 10 个），描述 `"loading and unloading chunks around the player"`；
  - `Renderer::remove_chunk_mesh(&mut self, chunk_pos: IVec2)`：删掉这个区块的网格。`Mesh` 被 drop 时 wgpu 释放它的缓冲；`set_chunk_mesh` 的空网格分支也改用它。

- [ ] **Step 1: 改测试**：`stats_text_shows_fps_frame_time_position_mode_block_chunks_triangles_and_vsync`（改名），两次调用都加上 `chunks` 参数：

```rust
stats_text(&report, Vec3::new(0.5, 66.62, -3.27), Mode::Walk, Block::Planks, 289, 8704, true)
// "64 FPS | 15.6 ms | xyz 0.5 66.6 -3.3 | walk | Planks | 289 chunks | 8704 triangles | VSync on"
stats_text(&report, Vec3::ZERO, Mode::Fly, Block::Grass, 0, 0, false)
// "64 FPS | 15.6 ms | xyz 0.0 0.0 0.0 | fly | Grass | 0 chunks | 0 triangles | VSync off"
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test debug::tests`
Expected: 编译失败（参数个数不对）。

- [ ] **Step 3: 实现 `stats_text`、`Stage::Load`、`remove_chunk_mesh`，再接到 `app.rs`**：
  - `RedrawRequested`：物理跑完以后、设置相机和射线拾取之前，进入 `Stage::Load`，调用 `load_around(&mut self.world, self.player.chunk(), RENDER_DISTANCE, MESHES_PER_FRAME)`。先对 `unloaded` 调 `remove_chunk_mesh`，再对 `meshed` 调已有的 `upload_mesh`，然后回到 `Stage::Update`。有变化时写一行 `log::debug!`（区块数和毫秒数）。
  - 标题栏传 `self.world.meshed_count()`。
  - 启动不变：`App::new` 里 `World::generate`（现在是不限量的加载），`resumed` 里 `upload_meshes`。更新 `App::new` 和 `world` 字段的注释。

- [ ] **Step 4: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 冒烟测试**（在 M5 的 `smoke5.py` 基础上改；屏幕锁了就照 M5 的做法在 Xephyr 里跑）：
  - 启动后标题栏是 `289 chunks`；
  - 按 F 飞行，按住 W 飞 30 秒（大约 330 格，20 个区块）：每秒读一次标题栏，区块数一直在 289–441 之间，坐标一直在变；
  - 按 F 切回行走，落地以后能走；
  - 日志里没有 `ERROR`、`panic`、看门狗的警告。
  - 再跑一次 M5 的 `repro.py`（3 分钟随机操作），不卡死。

- [ ] **Step 6: 提交**

```bash
git add src/debug.rs src/watchdog.rs src/renderer/mod.rs src/app.rs
git commit -m "M6a: stream chunks around the player in the game"
```

---

### Task 5: 简化、变异测试和学习笔记

**Files:**
- Create: `docs/notes/M6a.md`
- Modify: `/simplify` 和变异测试改到的文件

- [ ] **Step 1: `/simplify`**：范围是 `git diff main...HEAD -- src`，说明这是学习项目、中文注释必须保留、不加 M6a 以外的功能（后台线程是 M6b、视锥剔除是 M6c、存档是 M8）、纯逻辑模块不能依赖 wgpu / winit、不加依赖。按结果修改，跳过的写明原因。

- [ ] **Step 2: 变异测试**：

```sh
cargo mutants -f src/world/loader.rs -f src/world/mod.rs -f src/player.rs -f src/debug.rs
```

存活的变异逐个看：真的漏了就补测试（补的测试在变异后的代码上要失败、在原来的代码上要通过）；等价变异在笔记里说明。cargo-mutants 不会改没有运算符的条件、也不会删语句（M5 的教训），所以 `edits` 的记录和放回、`unmark_meshed` / `remove_chunk` 的调用要另外手动改一下，确认有测试会失败。

- [ ] **Step 3: 写 `docs/notes/M6a.md`**，和前几份笔记一样的结构：
  1. 为什么要动态加载；加载、卸载的三个圈（ASCII 图）；
  2. 从近到远、每帧限量（为什么按直线距离排；为什么限量）；
  3. 滞后：为什么卸载距离要大 2（在边界上来回走的例子）；
  4. "加载了"现在是什么意思；"有网格的区块 3×3 数据都在"这条规矩，以及卸载的顺序怎么保证它；
  5. 改动清单：卸载以后改动不丢，M8 会用到；
  6. 启动：同一套代码，不限量；
  7. 释放显存：wgpu 的缓冲什么时候释放；
  8. 变异测试的结果；
  9. 关键代码在哪（表格）；
  10. 踩到的坑。

- [ ] **Step 4: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add -A src docs/notes/M6a.md
git commit -m "M6a: notes, cleanup and mutation tests"
```
