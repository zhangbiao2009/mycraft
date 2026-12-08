# M6b：后台线程 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 地形生成和建网格挪到后台工作线程，主线程只收结果、上传网格：一直往一个方向走，没有明显卡顿；边走边挖，挖掉的方块不会又出现。

**Architecture:**
- `src/world/mod.rs`：`World` 里的方块数据改成 `Arc<Chunk>`，每个区块带一个版本号（从 `World` 自己的计数器取，任何改动都换一个新号）。新增 `Snapshot`：一个区块 3×3 的 `Arc` 和它们的版本号，发给后台线程建网格；`World::is_current` 检查快照过期没有。挖、放方块用 `Arc::make_mut`（写时复制）。
- `src/world/loader.rs` 改写：不再自己生成数据、建网格，变成只管"发什么请求、收到的结果要不要"的 `Loader`：`unload`（M6a 的三个圈）、`requests`（从近到远，在途数量有上限）、`receive`（数据放进世界；网格检查范围和 9 个版本号，合格才记为加载了）。后台做的两种活是纯函数 `run_job`。
- 新文件 `src/workers.rs`：通用线程池 `Workers<J, R>`。几个线程共用一个任务队列（`Arc<Mutex<Receiver<J>>>`），结果从另一个 channel 送回；工作线程 panic 时主线程也 panic；drop 时关掉队列、等线程结束。
- `app.rs`：每帧卸载 → 收结果（最多上传 4 个网格）→ 发新请求。启动仍然在主线程上一次加载齐（`World::generate`）。

**Tech Stack:** 和 M6a 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3）。线程只用标准库：`std::thread`、`std::sync::{mpsc, Arc, Mutex, Condvar}`、`std::sync::atomic`。不加新依赖。

**Spec:** `voxel-game-spec.md`。M6b 在 §7；用到的规则在 §6「区块加载」（"线程之间怎么共享区块数据"、"加载顺序和调度"、卸载）和 §2（后台线程用 `std::thread` + `std::sync::mpsc`，不用异步运行时）。对话里确认的做法记在下面 Global Constraints 的「已确认」里。

## Global Constraints

- 不加新依赖；后台线程只用 `std::thread` + `std::sync::mpsc`（spec §2 禁止 tokio 等异步运行时）。edition 2024；注释用中文，日志和 panic 信息用英文；关键概念（`Arc`、写时复制、版本号、共用一个 `Receiver`）在注释里解释。
- 纯逻辑代码（`world/*`、`workers.rs`、`player.rs`、`debug.rs`）严格 TDD，不能用 wgpu / winit 的类型。`workers.rs` 的测试开真线程：**测试里每一次等待都有 5 秒超时**，出错时测试失败，不能卡住不动。
- M6a 的规则不变：渲染距离 R = 8（`RENDER_DISTANCE`），距离按正方形算；R 以内要有网格；网格离中心超过 R + 2 卸载、释放 GPU 缓冲；方块数据超过 R + 3 删掉；从近到远（dx² + dz²，一样近按 (z, x)）；"有网格的区块 3×3 数据都在"由 `mark_meshed`、`remove_chunk` 的 assert 守着；改动清单在区块重新生成时放回；没加载的区块碰撞时实心、拾取时空气。
- spec §6「线程之间怎么共享区块数据」：区块数据用 `Arc<Chunk>`，发给后台线程的是 3×3 的 `Arc` 克隆；主线程改方块用 `Arc::make_mut`；每个区块带版本号，修改一次换一个；送回的网格带上它用的版本号，过期的直接丢掉；多个工作线程共用 `Arc<Mutex<Receiver>>` 任务队列。
- spec §6「加载顺序和调度」：每帧挑最近的还没加载的区块发请求；同时在途的请求不超过工作线程数的 2 倍（`IN_FLIGHT_PER_WORKER = 2`）；结果送回时区块已经超出范围，直接丢掉。
- 主线程每帧最多上传 **4** 个网格（`MESHES_PER_FRAME`；spec："主线程每帧上传的区块数要限流"）。
- 挖、放方块以后，照旧在主线程上立刻重建受影响的网格（M4）。
- 标题栏不变：`… | 289 chunks | …` 显示已加载的区块数。
- **已确认**（对话里定下的）：
  - 工作线程数 = CPU 核数 − 1，最少 1 个、最多 4 个（`MAX_WORKERS`）。
  - 一个共用的任务队列加一个结果 channel。两种活：生成一个区块的方块数据；用 3×3 的 `Arc` 建一个区块的网格。线程里跑的是纯函数（`run_job`）。
  - "加载了"要等网格送回主线程、通过检查、上传的那一帧才记（`mark_meshed`）。
  - **版本号**：每个区块一个，从 `World` 自己的计数器取，只增不减。放进新数据（`insert_chunk`）、改方块（`set_block`）都换一个从没用过的号。网格结果带上 3×3 共 9 个区块的版本号，**9 个都没变**才收；任何一个变了、或者数据没了，就丢掉，下一帧重新请求。
  - 网格结果离中心超过 R + 2，丢掉；数据结果离中心超过 R + 3，丢掉。**丢掉的结果也要把在途名额还回来。**
  - 工作线程 panic：主线程下一次收结果时 panic，信息说明是工作线程 panic 了，不能画面照常、地形却悄悄不再加载。
  - 退出：关掉任务队列（drop 发送端），等所有工作线程结束（join）。
  - 启动照旧在主线程上一次加载齐（`World::generate`，不经过 `Loader`：直接生成半径 R + 1 的数据、记半径 R 为加载了），网格照旧在 `resumed` 里建。
- 看门狗：每帧的加载仍在 `Stage::Load` 里做。
- 每个里程碑：`/simplify`；`cargo build`、`cargo test`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --check` 全过；学习笔记 `docs/notes/M6b.md`。命令里有管道时先 `set -o pipefail`。
- 一个任务里新加的公开条目，要到后面的任务才被用到时，先加 `#[allow(dead_code)]`，并在用到它的任务里删掉（那个任务的提交清单里写明这个文件）。

## Review Focus

1. **网格还在后台建，玩家挖了它旁边的区块。** 送回来的网格是按旧数据建的，要丢掉、重新请求；最后上传的网格里要有洞的侧面。（Task 2 `a_mesh_built_before_a_neighbor_was_edited_is_dropped_and_requested_again`）
2. **跑远以后，旧请求的结果才送回来。** 区块已经超出范围，或者数据已经删了：丢掉，不能在 `mark_meshed` 的 assert 上 panic。跑回来以后重新生成了一模一样的数据，旧结果也不能用。（Task 2 `results_for_chunks_now_out_of_range_are_dropped`、`a_mesh_whose_data_was_unloaded_meanwhile_is_dropped`；Task 1 `a_snapshot_stays_out_of_date_after_a_neighbor_is_removed_and_generated_again`）
3. **结果丢掉以后，在途名额要还回来。** 否则丢一次少一个名额，跑一阵以后加载就停了。（Task 2 上面三条测试里的 `in_flight() == 0` 和重新请求）
4. **工作线程 panic。** 主线程要 panic 并说明原因。（Task 3 `a_panicking_worker_is_reported_on_the_main_thread`）
5. **取任务时拿着锁去干活。** 几个线程实际上轮流干活，和只有一个线程一样慢。（Task 3 `workers_run_jobs_at_the_same_time`）

---

### Task 1: 区块数据用 `Arc` 共享，带版本号（`src/world/mod.rs`、`src/world/chunk.rs`）

**Files:**
- Modify: `src/world/chunk.rs`（`Chunk` 派生 `Clone`）
- Modify: `src/world/mod.rs`

**Interfaces:**
- Produces（Task 2 用）：
  - `pub struct Snapshot { pub pos: IVec2, chunks: [Arc<Chunk>; 9], versions: [u64; 9] }`：建 `pos` 的网格要用的 3×3 数据和它们的版本号，顺序和 `mesher::neighbor_index` 一样。
    - `pub fn mesh(&self) -> (Vec<Vertex>, Vec<u32>)`：调用 `mesh_chunk`。
    - `pub fn versions(&self) -> [u64; 9]`
  - `World::snapshot(&self, chunk_pos: IVec2) -> Option<Snapshot>`：3×3 数据不全时返回 `None`。
  - `World::is_current(&self, chunk_pos: IVec2, versions: &[u64; 9]) -> bool`：3×3 的数据都在，而且版本号和 `versions` 一一相等。
- 改变：
  - `chunks: HashMap<IVec2, ChunkEntry>`，`struct ChunkEntry { chunk: Arc<Chunk>, version: u64 }`（私有）；`World` 加计数器 `next_version: u64`。
  - `insert_chunk` 给新数据一个新版本号；`set_block` 用 `Arc::make_mut` 改数据，再换一个新版本号（先取号、再 `get_mut`，免得同时借用两次 `self`）。
  - `World::mesh(pos)` 改成 `self.snapshot(pos).map(|s| s.mesh())`：建网格只有这一条路。
  - `World::generate` 改成不经过 loader：半径 R + 1 的数据 `insert_chunk(pos, generate_chunk(seed, pos))`，半径 R 的 `mark_meshed`（Task 2 删掉 `load_around`）。
  - 直接读 `world.chunks[&pos]` 的已有测试改成读 `.chunk`。
- `Snapshot::versions` 和 `World::is_current` 到 Task 2 才有人用：先加 `#[allow(dead_code)]`。

- [ ] **Step 1: 写失败的测试**（加在 `world/mod.rs` 的 `tests` 里，用已有的 `SEED`、`DEEP`、`faces`、`chunks_in_radius`、`generate_chunk`）

```rust
fn version(world: &World, pos: IVec2) -> u64 {
    world.chunks[&pos].version
}

#[test]
fn every_change_to_a_chunk_gets_a_version_never_used_before() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1); // 数据 5 × 5，网格 3 × 3
    let mut seen: HashSet<u64> = world.data_chunks().map(|pos| version(&world, pos)).collect();
    assert_eq!(seen.len(), 25);
    let untouched = version(&world, IVec2::ZERO);
    world.set_block(IVec3::new(20, DEEP, 5), Block::Air).unwrap(); // 区块 (1, 0) 的中间
    assert!(seen.insert(version(&world, IVec2::new(1, 0))));
    assert_eq!(version(&world, IVec2::ZERO), untouched);
    // 卸载以后重新生成：数据一模一样，版本号也是新的
    let edge = IVec2::new(2, 0);
    for z in -1..=1 {
        world.unmark_meshed(IVec2::new(1, z));
    }
    world.remove_chunk(edge);
    world.insert_chunk(edge, generate_chunk(SEED, edge));
    assert!(seen.insert(version(&world, edge)));
}

#[test]
fn a_snapshot_keeps_the_data_it_was_taken_with() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let snapshot = world.snapshot(IVec2::ZERO).unwrap();
    let faces_before = snapshot.mesh().1.len() / 6;
    world.set_block(IVec3::new(5, DEEP, 5), Block::Air).unwrap();
    // 写时复制：世界里换成了改过的副本，快照手里还是原来那一份
    assert_eq!(snapshot.mesh().1.len() / 6, faces_before);
    assert_eq!(faces(&world, IVec2::ZERO), faces_before + 6); // 深埋的石头挖掉，四周 6 个面露出来
}

#[test]
fn a_snapshot_is_current_until_any_of_its_9_chunks_changes() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let center = world.snapshot(IVec2::ZERO).unwrap();
    let corner = world.snapshot(IVec2::new(-1, -1)).unwrap(); // 它的 3 × 3：x、z 都在 -2..=0
    assert!(world.is_current(IVec2::ZERO, &center.versions()));
    assert!(world.is_current(IVec2::new(-1, -1), &corner.versions()));
    world.set_block(IVec3::new(20, DEEP, 20), Block::Air).unwrap(); // 区块 (1, 1)：(0, 0) 的对角邻居
    assert!(!world.is_current(IVec2::ZERO, &center.versions()));
    assert!(world.is_current(IVec2::new(-1, -1), &corner.versions()));
}

#[test]
fn a_snapshot_stays_out_of_date_after_a_neighbor_is_removed_and_generated_again() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let east = IVec2::new(1, 0);
    let snapshot = world.snapshot(east).unwrap();
    for z in -1..=1 {
        world.unmark_meshed(IVec2::new(1, z));
    }
    let edge = IVec2::new(2, 0);
    world.remove_chunk(edge);
    assert!(!world.is_current(east, &snapshot.versions())); // 邻居的数据没了
    world.insert_chunk(edge, generate_chunk(SEED, edge));
    assert!(world.snapshot(east).is_some());
    assert!(!world.is_current(east, &snapshot.versions())); // 数据一模一样，版本号是新的
}
```

- [ ] **Step 2: 运行，确认失败**

Run: `cargo test -q world::tests`
Expected: 编译失败，`no method named 'snapshot'`、`no field 'version'` 之类。

- [ ] **Step 3: 实现上面 Interfaces 里的改动**

- [ ] **Step 4: 运行，确认通过**

Run: `cargo test -q && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过（包括 M6a 的所有测试）。

- [ ] **Step 5: 提交**

```bash
git add src/world/chunk.rs src/world/mod.rs
git commit -m "M6b: chunk data shared through Arc, with versions"
```

---

### Task 2: `Loader`：发请求、收结果（`src/world/loader.rs`），游戏先在主线程上就地执行

**Files:**
- Modify: `src/world/loader.rs`（整个改写：模块文档、代码、测试）
- Modify: `src/world/mod.rs`（两条测试改用 `load_now`；删掉 Task 1 的 `#[allow(dead_code)]`）
- Modify: `src/app.rs`（临时接线，Task 4 换成工作线程）

**Interfaces:**
- Consumes：Task 1 的 `World::snapshot`、`Snapshot { pos, .. }`、`Snapshot::mesh`、`Snapshot::versions`、`World::is_current`。
- Produces（`world/loader.rs`，Task 4 用）：

```rust
/// 主线程每帧最多上传几个网格。
pub const MESHES_PER_FRAME: usize = 4;

/// 交给工作线程的活。
pub enum Job {
    /// 按种子生成一个区块的方块数据。
    Generate { pos: IVec2, seed: u32 },
    /// 用 3×3 的数据给中间的区块建网格。
    Mesh(Snapshot),
}

/// 工作线程做完送回来的结果。
pub enum JobResult {
    Generated { pos: IVec2, chunk: Chunk },
    Meshed { pos: IVec2, versions: [u64; 9], vertices: Vec<Vertex>, indices: Vec<u32> },
}

/// 做一件活。纯函数，在工作线程上跑。
pub fn run_job(job: Job) -> JobResult;

/// 收下一个结果以后怎么样了。
pub enum Received {
    /// 方块数据放进了世界。
    Data,
    /// 网格通过了检查，区块记为加载了：调用方上传它。
    Mesh { pos: IVec2, vertices: Vec<Vertex>, indices: Vec<u32> },
    /// 过期了（超出范围，或者 9 个版本号有变化），丢掉了。
    Stale(IVec2),
}

pub struct Loader { /* render_distance, max_in_flight, generating: HashSet<IVec2>, meshing: HashSet<IVec2> */ }
impl Loader {
    pub fn new(render_distance: i32, max_in_flight: usize) -> Loader;
    /// 发出去、还没收回来的请求数。
    pub fn in_flight(&self) -> usize;
    /// M6a 的卸载：网格超过 R + 2 的去掉，数据超过 R + 3 的删掉。返回刚卸载网格的区块。
    pub fn unload(&self, world: &mut World, center: IVec2) -> Vec<IVec2>;
    pub fn requests(&mut self, world: &World, center: IVec2) -> Vec<Job>;
    pub fn receive(&mut self, world: &mut World, center: IVec2, result: JobResult) -> Received;
}

/// 测试用：在当前线程上把请求一批批做完，直到没有新请求（先卸载）。
#[cfg(test)]
pub fn load_now(world: &mut World, center: IVec2, render_distance: i32);
```

- 删掉 `load_around` 和 `LoadChanges`。

`requests`（顺序由它决定，测试也按它写）：

```text
对 chunks_to_mesh(world, center, R) 里不在 meshing 中的每个区块 pos（M6a 的从近到远）：
    在途数到了上限 → 停
    world.snapshot(pos) 有 → 记进 meshing，发 Job::Mesh
    没有 → 对 chunks_in_radius(pos, 1) 里没数据、也不在 generating 中的每个 n：
              在途数到了上限 → 停
              记进 generating，发 Job::Generate { pos: n, seed: world.seed() }
```

`receive`：先把 `pos` 从 `generating` / `meshing` 里去掉（不管收不收，名额都还回来），再：
- `Generated`：离中心超过 R + 3 → `Stale`；否则 `insert_chunk`（放回改动、换新版本号）→ `Data`。
- `Meshed`：离中心超过 R + 2，或者 `!world.is_current(pos, &versions)` → `Stale`；否则 `mark_meshed` → `Mesh`。

`app.rs` 临时接线：`App` 加字段 `loader: Loader`，`Loader::new(RENDER_DISTANCE, MESHES_PER_FRAME)`；`load_chunks` 先 `unload`、删掉卸载的网格，再对 `requests` 的每个 `job` 直接 `loader.receive(world, center, run_job(job))`：`Mesh` 就上传，`Stale` 写一行 debug 日志。主线程每帧最多做 4 件活，和 M6a 差不多。

- [ ] **Step 1: 写失败的测试**

`world/mod.rs` 里两条测试改用 `loader::load_now`：
- `a_chunk_meshed_after_an_edit_next_to_it_shows_the_edit`：`loader::load_now(&mut world, IVec2::new(1, 0), 1)`，`assert!(world.is_meshed(east))`，其余不变。
- `a_border_edit_still_shows_on_both_sides_after_walking_away_and_back`：两次 `load_around(.., usize::MAX)` 换成 `load_now`。

`loader.rs` 的测试整个换成下面这些（M6a 的规则测试改成用 `Loader` 写）：

```rust
use super::*;
use crate::world::block::Block;
use glam::IVec3;
use std::collections::HashSet;

const SEED: u32 = 2026;
const DEEP: i32 = 30;

fn sorted(mut v: Vec<IVec2>) -> Vec<IVec2> {
    v.sort_by_key(|p| (p.y, p.x));
    v
}

fn job_pos(job: &Job) -> IVec2 {
    match job {
        Job::Generate { pos, .. } => *pos,
        Job::Mesh(snapshot) => snapshot.pos,
    }
}

/// 把这一批活在当前线程上做完，按顺序送回。
fn deliver(loader: &mut Loader, world: &mut World, center: IVec2, jobs: Vec<Job>) -> Vec<Received> {
    jobs.into_iter().map(|job| loader.receive(world, center, run_job(job))).collect()
}

fn round(loader: &mut Loader, world: &mut World, center: IVec2) -> Vec<Received> {
    loader.unload(world, center);
    let jobs = loader.requests(world, center);
    deliver(loader, world, center, jobs)
}

/// 送回来的网格里 `pos` 那个有几个面。
fn mesh_faces(received: &[Received], pos: IVec2) -> Option<usize> {
    received.iter().find_map(|r| match r {
        Received::Mesh { pos: p, indices, .. } if *p == pos => Some(indices.len() / 6),
        _ => None,
    })
}

fn faces(world: &World, pos: IVec2) -> usize {
    world.mesh(pos).unwrap().1.len() / 6
}

#[test]
fn data_and_meshes_are_requested_nearest_first() {
    let mut world = World::new(SEED);
    let mut loader = Loader::new(2, usize::MAX);
    let jobs = loader.requests(&world, IVec2::ZERO);
    assert!(jobs.iter().all(|job| matches!(job, Job::Generate { .. })));
    let data: Vec<IVec2> = jobs.iter().map(job_pos).collect();
    assert_eq!(data.len(), 49); // 5 × 5 个区块要的 3 × 3 数据：7 × 7，每个只请求一次
    assert_eq!(data.iter().collect::<HashSet<_>>().len(), 49);
    assert_eq!(sorted(data[..9].to_vec()), sorted(chunks_in_radius(IVec2::ZERO, 1).collect()));
    deliver(&mut loader, &mut world, IVec2::ZERO, jobs);

    let meshes: Vec<IVec2> = loader.requests(&world, IVec2::ZERO).iter().map(job_pos).collect();
    assert_eq!(meshes.len(), 25);
    assert_eq!(meshes[0], IVec2::ZERO);
    let sides = [IVec2::new(0, -1), IVec2::new(-1, 0), IVec2::new(1, 0), IVec2::new(0, 1)];
    assert_eq!(sorted(meshes[1..5].to_vec()), sides);
}

#[test]
fn never_more_than_max_in_flight_requests() {
    let mut world = World::new(SEED);
    let mut loader = Loader::new(2, 6);
    let mut jobs = loader.requests(&world, IVec2::ZERO);
    assert_eq!((jobs.len(), loader.in_flight()), (6, 6));
    assert!(loader.requests(&world, IVec2::ZERO).is_empty());
    let first_two: Vec<Job> = jobs.drain(..2).collect();
    deliver(&mut loader, &mut world, IVec2::ZERO, first_two);
    assert_eq!(loader.in_flight(), 4);
    assert_eq!(loader.requests(&world, IVec2::ZERO).len(), 2);
}

#[test]
fn loading_meshes_the_square_and_keeps_one_more_ring_of_data() {
    let mut world = World::new(SEED);
    let mut loader = Loader::new(2, 4);
    for _ in 0..30 {
        round(&mut loader, &mut world, IVec2::ZERO);
    }
    assert_eq!((world.meshed_count(), world.chunk_count()), (25, 49));
    assert_eq!(loader.in_flight(), 0);
    assert!(loader.requests(&world, IVec2::ZERO).is_empty());
}

#[test]
fn crossing_a_chunk_border_back_and_forth_does_nothing() {
    let mut world = World::generate(SEED, IVec2::ZERO, 2);
    load_now(&mut world, IVec2::new(1, 0), 2);
    let counts = (world.meshed_count(), world.chunk_count());
    let mut loader = Loader::new(2, usize::MAX);
    for i in 0..10 {
        let center = IVec2::new(i % 2, 0);
        assert!(loader.unload(&mut world, center).is_empty());
        assert_eq!(loader.requests(&world, center).len(), 0);
    }
    assert_eq!((world.meshed_count(), world.chunk_count()), counts);
}

/// 网格离中心超过 R + 2 才卸载，方块数据超过 R + 3 才删：正好在边上的都留着。
/// 用 R = 3：R = 2 时 R + 2 和 R · 2 一样大，看不出写错。
#[test]
fn meshes_go_just_beyond_r_plus_2_and_data_just_beyond_r_plus_3() {
    let r = 3;
    let mut world = World::generate(SEED, IVec2::ZERO, r); // 网格 x = -3..=3，数据 x = -4..=4
    let loader = Loader::new(r, usize::MAX);
    assert!(loader.unload(&mut world, IVec2::new(2, 0)).is_empty()); // x = -3 离 2 正好 5 = R + 2
    assert!(world.has_data(IVec2::new(-4, 0))); // 离 2 正好 6 = R + 3
    let unloaded = loader.unload(&mut world, IVec2::new(3, 0));
    let west_column: Vec<IVec2> = (-3..=3).map(|z| IVec2::new(-3, z)).collect();
    assert_eq!(sorted(unloaded), west_column); // 离 3 是 6 > R + 2
    assert!(!world.has_data(IVec2::new(-4, 0))); // 离 3 是 7 > R + 3
    assert!(world.has_data(IVec2::new(-3, 0)));
}

#[test]
fn walking_in_one_direction_keeps_the_loaded_count_bounded() {
    let r = 2;
    let mut world = World::generate(SEED, IVec2::ZERO, r);
    let mut loader = Loader::new(r, 8);
    for x in 0..40 {
        let center = IVec2::new(x, 0);
        for _ in 0..3 {
            round(&mut loader, &mut world, center);
        }
        assert!(world.meshed_count() <= 81); // (2 · (r + 2) + 1)²
        assert!(world.chunk_count() <= 121); // (2 · (r + 3) + 1)²
        for pos in world.meshed_chunks() {
            assert!(chunk_distance(pos, center) <= r + 2, "{pos}");
            assert!(world.snapshot(pos).is_some(), "{pos}");
        }
    }
    // 每个区块走 3 轮、每轮最多 8 件活，跟得上：最后脚下的 5 × 5 都有网格。
    assert!(chunks_in_radius(IVec2::new(39, 0), r).all(|pos| world.is_meshed(pos)));
}

#[test]
fn a_far_jump_unloads_the_old_area_and_starts_from_the_new_center() {
    let mut world = World::generate(SEED, IVec2::ZERO, 2);
    let mut loader = Loader::new(2, usize::MAX);
    let far = IVec2::new(50, -30);
    assert_eq!(loader.unload(&mut world, far).len(), 25);
    assert_eq!((world.meshed_count(), world.chunk_count()), (0, 0));
    let first: Vec<IVec2> = loader.requests(&world, far).iter().take(9).map(job_pos).collect();
    assert_eq!(sorted(first), sorted(chunks_in_radius(far, 1).collect()));
}

#[test]
fn a_mesh_built_before_a_neighbor_was_edited_is_dropped_and_requested_again() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1); // 网格 x = -1..=1，数据 x = -2..=2
    let mut loader = Loader::new(1, usize::MAX);
    let center = IVec2::new(1, 0); // 要给 x = 2 那一列建网格：先补 x = 3 那一列的数据
    let data = loader.requests(&world, center);
    deliver(&mut loader, &mut world, center, data);
    let jobs = loader.requests(&world, center);
    let column = vec![IVec2::new(2, -1), IVec2::new(2, 0), IVec2::new(2, 1)];
    assert_eq!(sorted(jobs.iter().map(job_pos).collect()), column);
    let results: Vec<JobResult> = jobs.into_iter().map(run_job).collect(); // 做完了，还没送回
    world.set_block(IVec3::new(31, DEEP, 7), Block::Air).unwrap(); // 区块 (1, 0) 最东边一列
    for result in results {
        // 三个区块的 3 × 3 都包括 (1, 0)：都过期了
        assert!(matches!(loader.receive(&mut world, center, result), Received::Stale(_)));
    }
    assert_eq!((loader.in_flight(), world.meshed_count()), (0, 9));
    let again = loader.requests(&world, center);
    assert_eq!(sorted(again.iter().map(job_pos).collect()), column);
    let received = deliver(&mut loader, &mut world, center, again);
    let untouched = World::generate(SEED, center, 1);
    let east = IVec2::new(2, 0);
    // 洞的东侧壁是区块 (2, 0) 的一个面：送回来的网格比没挖过时正好多 1 个
    assert_eq!(mesh_faces(&received, east), Some(faces(&untouched, east) + 1));
    assert!(world.is_meshed(east));
}

/// 一批里既有网格（x = 2 那一列），也有数据（x = 4 那一列），送回来时中心已经跳到很远的地方。
/// 这里故意不先 `unload`：`receive` 自己要看范围，不能指望调用方先卸载。
#[test]
fn results_for_chunks_now_out_of_range_are_dropped() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let mut loader = Loader::new(1, usize::MAX);
    let data = loader.requests(&world, IVec2::new(1, 0));
    deliver(&mut loader, &mut world, IVec2::new(1, 0), data);
    let jobs = loader.requests(&world, IVec2::new(2, 0));
    assert!(jobs.iter().any(|job| matches!(job, Job::Mesh(_))));
    assert!(jobs.iter().any(|job| matches!(job, Job::Generate { .. })));
    let counts = (world.meshed_count(), world.chunk_count());
    let far = IVec2::new(50, 0);
    for received in deliver(&mut loader, &mut world, far, jobs) {
        assert!(matches!(received, Received::Stale(_)));
    }
    assert_eq!((world.meshed_count(), world.chunk_count()), counts);
    assert_eq!(loader.in_flight(), 0);
    assert!(!loader.requests(&world, far).is_empty()); // 名额还回来了
}

/// 网格还在路上，它的数据被卸载了；结果送回来时区块又在范围里。不能 panic，要丢掉、重新请求。
#[test]
fn a_mesh_whose_data_was_unloaded_meanwhile_is_dropped() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let mut loader = Loader::new(1, usize::MAX);
    let center = IVec2::new(1, 0);
    let data = loader.requests(&world, center);
    deliver(&mut loader, &mut world, center, data);
    let results: Vec<JobResult> = loader.requests(&world, center).into_iter().map(run_job).collect();
    loader.unload(&mut world, IVec2::new(50, 0));
    for result in results {
        assert!(matches!(loader.receive(&mut world, center, result), Received::Stale(_)));
    }
    assert_eq!((world.meshed_count(), loader.in_flight()), (0, 0));
    load_now(&mut world, center, 1);
    assert!(chunks_in_radius(center, 1).all(|pos| world.is_meshed(pos)));
}
```

- [ ] **Step 2: 运行，确认失败**

Run: `cargo test -q world::`
Expected: 编译失败，`cannot find type 'Loader'`、`cannot find function 'load_now'` 之类。

- [ ] **Step 3: 实现 `Job`、`JobResult`、`run_job`、`Received`、`Loader`、`load_now`，删掉 `load_around` / `LoadChanges`，改写模块文档（三个圈的图留着，加上"发请求、收结果、过期就丢"）；删掉 Task 1 的 `#[allow(dead_code)]`；`app.rs` 按上面的临时接线改**

- [ ] **Step 4: 运行，确认通过**

Run: `cargo build && cargo test -q && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/world/loader.rs src/world/mod.rs src/app.rs
git commit -m "M6b: the loader sends requests and checks results"
```

---

### Task 3: 线程池（`src/workers.rs`）

**Files:**
- Create: `src/workers.rs`
- Modify: `src/main.rs`（`mod workers;`）

**Interfaces:**
- Produces（Task 4 用）：

```rust
/// 最多几个工作线程。
pub const MAX_WORKERS: usize = 4;

/// 有 `available` 个 CPU 核时开几个工作线程：留一个给主线程，最少 1 个，最多 MAX_WORKERS 个。
pub fn worker_count(available: usize) -> usize;

pub struct Workers<J, R> { /* 任务发送端 Option<Sender<J>>、结果接收端 Receiver<R>、线程句柄、crashed: Arc<AtomicBool> */ }
impl<J: Send + 'static, R: Send + 'static> Workers<J, R> {
    /// 开 `count` 个线程（名字 `chunk-worker-0` …），每个都用 `work` 处理任务。
    pub fn new(count: usize, work: impl Fn(J) -> R + Send + Sync + 'static) -> Workers<J, R>;
    pub fn count(&self) -> usize;
    /// 放进任务队列。线程都已经停了时 panic（"chunk worker threads have stopped"）。
    pub fn send(&self, job: J);
    /// 拿一个做完的结果，没有就返回 None，不等待。有工作线程 panic 过时 panic（信息里有 "worker thread panicked"）。
    pub fn try_recv(&self) -> Option<R>;
}
/// drop 时关掉任务队列（drop 发送端），join 所有线程；join 出错不再 panic（可能正在因为别的 panic 退出）。
impl<J, R> Drop for Workers<J, R>;
```

做法（签名定不下来的部分）：
- 任务队列：`mpsc::channel::<J>()`，接收端放进 `Arc<Mutex<Receiver<J>>>` 给所有线程共用；结果：每个线程一个 `Sender<R>` 克隆。
- **取任务和干活要分开**：`let job = queue.lock().expect("…").recv();` 单独一句，锁在这一句结束时就放开，然后再 `work(job)`。写成 `while let Ok(job) = queue.lock().unwrap().recv() { … }` 的话，锁一直拿到循环体结束，几个线程只能轮流干活。
- `recv` 出错（发送端没了）就退出循环；`send` 结果出错（接收端没了）也退出。
- panic 检测：每个线程一开始建一个守卫，它的 `Drop` 在 `std::thread::panicking()` 时把 `crashed` 设成 `true`；`try_recv` 先查它。

整个 `workers.rs` 到 Task 4 才有人用：在 `Workers`、它的 `impl`、`worker_count`、`MAX_WORKERS` 上加 `#[allow(dead_code)]`。

- [ ] **Step 1: 写失败的测试**（`src/workers.rs` 的 `tests` 模块）

```rust
use super::*;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);

/// 最多等 5 秒拿一个结果。
fn recv_within<J: Send + 'static, R: Send + 'static>(workers: &Workers<J, R>) -> Option<R> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if let Some(result) = workers.try_recv() {
            return Some(result);
        }
        thread::sleep(Duration::from_millis(1));
    }
    None
}

#[test]
fn worker_count_leaves_a_core_for_the_main_thread_and_stops_at_4() {
    assert_eq!([1, 2, 3, 5, 48].map(worker_count), [1, 1, 2, 4, 4]);
}

#[test]
fn every_job_comes_back_exactly_once() {
    let workers = Workers::new(3, |x: u32| x * 2);
    assert_eq!(workers.count(), 3);
    for x in 0..100 {
        workers.send(x);
    }
    let mut results: Vec<u32> = (0..100).map(|_| recv_within(&workers).expect("a result within 5 s")).collect();
    results.sort();
    assert_eq!(results, (0..100).map(|x| x * 2).collect::<Vec<_>>());
    assert!(workers.try_recv().is_none());
}

/// 每个任务先报到，再等另一个任务也报到（最多 5 秒）。两个线程真的同时在干活，两个任务都等得到；
/// 如果拿着锁干活，第二个任务要等第一个做完才能开始，第一个就等不到。
#[test]
fn workers_run_jobs_at_the_same_time() {
    let started = Arc::new((Mutex::new(0), Condvar::new()));
    let shared = Arc::clone(&started);
    let workers = Workers::new(2, move |_: ()| {
        let (count, wake) = &*shared;
        let mut count = count.lock().unwrap();
        *count += 1;
        wake.notify_all();
        let (_, waited) = wake.wait_timeout_while(count, WAIT, |count| *count < 2).unwrap();
        !waited.timed_out()
    });
    workers.send(());
    workers.send(());
    assert_eq!([recv_within(&workers), recv_within(&workers)], [Some(true), Some(true)]);
}

#[test]
fn dropping_the_workers_ends_their_threads() {
    let alive = Arc::new(());
    let held = Arc::clone(&alive);
    let workers = Workers::new(3, move |x: u32| {
        let _keep = &held;
        x
    });
    workers.send(1);
    assert_eq!(recv_within(&workers), Some(1));
    drop(workers);
    // 线程都结束了，`work` 闭包（连同它拿着的 `held`）也就释放了
    assert_eq!(Arc::strong_count(&alive), 1);
}

#[test]
#[should_panic(expected = "worker thread panicked")]
fn a_panicking_worker_is_reported_on_the_main_thread() {
    let workers = Workers::new(2, |x: u32| {
        assert_ne!(x, 7, "job 7 is broken");
        x
    });
    workers.send(7);
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        workers.try_recv();
        thread::sleep(Duration::from_millis(1));
    }
}
```

- [ ] **Step 2: 运行，确认失败**

Run: `cargo test -q workers::`
Expected: 编译失败（`Workers`、`worker_count` 还不存在）。

- [ ] **Step 3: 实现 `src/workers.rs`，`main.rs` 里加 `mod workers;`**（模块文档讲清楚：为什么 `Receiver` 要包一层 `Arc<Mutex<…>>`、为什么锁要在干活之前放开、退出时怎么让线程结束）

- [ ] **Step 4: 运行，确认通过**

Run: `cargo test -q && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过；`workers::` 的测试几秒内跑完。

- [ ] **Step 5: 提交**

```bash
git add src/workers.rs src/main.rs
git commit -m "M6b: a pool of worker threads"
```

---

### Task 4: 游戏里用工作线程加载（`src/app.rs`）

**Files:**
- Modify: `src/app.rs`
- Modify: `src/world/loader.rs`（加 `IN_FLIGHT_PER_WORKER`）
- Modify: `src/workers.rs`（删掉 Task 3 的 `#[allow(dead_code)]`）
- Modify: `src/watchdog.rs`（`Stage::Load` 的说明）

**Interfaces:**
- Consumes：Task 2 的 `Loader`、`Job`、`JobResult`、`run_job`、`Received`、`MESHES_PER_FRAME`；Task 3 的 `Workers`、`worker_count`。
- Produces：`pub const IN_FLIGHT_PER_WORKER: usize = 2;`（`world/loader.rs`，spec "比如工作线程数的 2 倍"）。

改动：
- `App` 加字段 `workers: Workers<Job, JobResult>`。`App::new` 里：`worker_count(std::thread::available_parallelism().map_or(1, |n| n.get()))` 个线程，`Workers::new(count, run_job)`；`Loader::new(RENDER_DISTANCE, IN_FLIGHT_PER_WORKER * workers.count())`；日志 `Chunk workers: {count}`。
- `load_chunks` 每帧三步（顺序不能换：先卸载，收结果时的范围才是新的；先收结果，新到的数据这一帧就能发网格请求）：
  1. `loader.unload` → 每个卸载的区块 `renderer.remove_chunk_mesh`；
  2. 收结果：上传数 < `MESHES_PER_FRAME` 时 `workers.try_recv()`，交给 `loader.receive`：`Mesh` 上传并计数，`Data`、`Stale` 只计数；没有结果了就停；
  3. `loader.requests` 的每个 `job` → `workers.send`。
  - 有任何变化时 debug 日志：`Uploaded {n} meshes, stored {d} chunks, dropped {s} stale results, unloaded {u}, {f} in flight in {ms:.2} ms`。
- `Stage::Load` 的说明改成"收工作线程送回的区块、上传网格、发新请求、卸载远处的区块"。
- 文档注释（`App` 的字段、`load_chunks`）跟着改。

- [ ] **Step 1: 按上面改**

- [ ] **Step 2: 全部检查**

Run: `cargo build && cargo test -q && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 3: 冒烟测试**（照 M6a：用户在用桌面时，在 Xephyr `:5` 里跑，不抢用户的焦点和鼠标；脚本以 M6a 的 `smoke6a.py` 为底，日志关键字换成新的那一行）

Run: `RUST_LOG=warn,mycraft=debug` 启动游戏，飞行按住 W 30 秒，再切回行走在新地形上走；另外跑 3 分钟边走边挖、放方块的脚本。
Expected:
- 启动时 `289 chunks`；日志有 `Chunk workers: N`（N 在 1..=4）。
- 飞 30 秒走了 250 格以上，区块数一直在 289..=441 之间，位置一直在变；切回行走能落地、能在新地形上走。
- 主线程每帧加载用的时间（日志里 `in … ms`）的中位数明显低于 M6a 的 1.35 ms，记下中位数和最大值。
- 日志里没有 `ERROR`、`panicked`、看门狗的行；退出时进程正常结束（工作线程都 join 了）。
- 记下 `dropped … stale results` 一共出现多少次（只记录，不要求为 0）。

- [ ] **Step 4: 提交**

```bash
git add src/app.rs src/world/loader.rs src/workers.rs src/watchdog.rs
git commit -m "M6b: load chunks on worker threads"
```

---

### Task 5: 简化、变异测试和学习笔记

**Files:**
- Create: `docs/notes/M6b.md`
- Modify: `/simplify` 和变异测试改到的文件

- [ ] **Step 1: `/simplify`**：范围是 `git diff main...HEAD -- src`，说明这是学习项目、中文注释必须保留、不加 M6b 以外的功能（视锥剔除是 M6c、雾是 M7、存档是 M8）、纯逻辑模块不能依赖 wgpu / winit、不加依赖。按结果修改，跳过的写明原因。

- [ ] **Step 2: 变异测试**

```sh
cargo mutants -f src/world/loader.rs -f src/world/mod.rs -f src/workers.rs
```

存活的变异逐个看：真的漏了就补测试（在变异后的代码上失败、在原来的代码上通过）；等价变异在笔记里说明。cargo-mutants 不删语句、不改没有运算符的条件，所以下面这些要手动改一下，确认有测试失败：`receive` 里把区块从 `generating` / `meshing` 去掉的两句（名额不还）、`receive` 里的 `is_current` 检查、`insert_chunk` 和 `set_block` 换版本号的两句、守卫设置 `crashed` 的那一句、`Drop` 里 drop 发送端的那一句（测试应该超时失败，而不是卡住）。

- [ ] **Step 3: 写 `docs/notes/M6b.md`**，和前几份笔记一样的结构：
  1. 为什么要后台线程：M6a 主线程每帧加载 1.35 ms 和现在的对比；
  2. 线程和 channel：`mpsc`，为什么 `Receiver` 要放进 `Arc<Mutex<…>>`，为什么锁要在干活之前放开（`while let` 的坑）；
  3. `Arc` 和写时复制（`Arc::make_mut`）：后台线程手里的数据为什么不会被改；
  4. 版本号：为什么要看 3×3 共 9 个（挖邻居的例子），为什么从一个只增不减的计数器取（卸载再生成的例子）；
  5. 调度：在途上限、从近到远、过期的结果丢掉、丢掉也要还名额；
  6. 工作线程 panic 和退出（守卫、drop 发送端、join）；
  7. 主线程每帧做什么：卸载、收结果（最多上传 4 个）、发请求，为什么是这个顺序；
  8. 变异测试的结果；
  9. 关键代码在哪（表格）；
  10. 踩到的坑。

- [ ] **Step 4: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add -A src docs/notes/M6b.md
git commit -m "M6b: notes, cleanup and mutation tests"
```
