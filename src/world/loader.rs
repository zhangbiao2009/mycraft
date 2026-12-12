//! 按玩家的位置加载、卸载区块（spec §6「区块加载」）。
//!
//! 以玩家脚下的区块为中心画三个圈（距离按正方形算，R 是渲染距离）：
//!
//! ```text
//!   ┌─────────────────────────────────┐  R + 3 以外：方块数据也删掉
//!   │ ┌─────────────────────────────┐ │  R + 2 以外：卸载网格，释放显存
//!   │ │                             │ │
//!   │ │      ┌───────────────┐      │ │
//!   │ │      │   R 以内：    │      │ │  R 以内：都要有网格，没有的从近到远补
//!   │ │      │   要有网格    │      │ │
//!   │ │      │       @       │      │ │  @ = 玩家脚下的区块
//!   │ │      └───────────────┘      │ │
//!   │ │                             │ │  R 和 R + 2 之间：有就留着，没有也不补
//!   │ └─────────────────────────────┘ │
//!   └─────────────────────────────────┘
//! ```
//!
//! **滞后**：加载到 R，卸载却要到 R + 2 以外。如果两个用同一个距离，玩家在区块边界上来回走，
//! 每跨一次，就有一整排区块卸载、再加载一遍。中间隔开 2 圈，往回走几步什么都不用做。
//!
//! **数据为什么到 R + 3 以外才删**：有网格的区块最远在 R + 2，它的 3×3 邻居最远在 R + 3。
//! 先卸载网格、再删数据，"有网格的区块 3×3 数据都在"这条规矩（见 `World`）就不会被破坏。
//!
//! **几个中心（M11c）**：联机时主机替每个人加载（怪物在加入的人身边也要能走路、站在地上），
//! 每个人脚下都是一个中心。上面三个圈按离得**最近**的那个中心量：几个正方形合起来，
//! 离谁近都留着，离每个人都远了才卸载。一个人玩、加入的一方只有自己一个中心，和以前一样。
//!
//! **发请求、收结果**：生成方块数据、建网格比较慢，交给后台的工作线程做（见 `workers.rs`）。
//! `Loader` 只管两件事：每帧发哪些请求（`requests`），送回来的结果收不收（`receive`）。
//! 真正干活的是纯函数 `run_job`，在哪个线程上跑结果都一样，所以测试可以直接在当前线程上跑，
//! 还能故意让结果"晚到"。
//!
//! **从近到远、在途有上限**：最要紧的是脚下和眼前的地形。每帧按直线距离 dx² + dz² 从近到远，
//! 挑还没有网格的区块：它 3×3 的数据齐了，就发一个建网格的请求；不齐，就先为缺的数据发生成请求。
//! 一样近的再按 (z, x) 排，顺序是确定的。发出去、还没收回来的请求（在途）不超过一个上限：
//! 玩家跑远以后，队列里不会堆满已经没用的旧请求。
//!
//! **过期的结果丢掉**：结果送回来时，世界可能已经变了。
//! - 区块已经超出范围（网格超过 R + 2，数据超过 R + 3）：丢掉。
//! - 网格是按旧数据建的：建网格的这段时间里，它的 3×3 里有区块被改过、卸载过或者重新生成过，
//!   版本号对不上（见 `World::is_current`）：丢掉，再按新数据重新请求（`load_chunks` 先收结果、后发请求，
//!   同一帧里就会重新发出去）。
//!   不丢的话，玩家刚挖掉的方块会在这个网格里"又出现"。
//!
//! 不管收不收，这个请求都不算在途了：名额要还回来，否则丢一次少一个名额，加载会慢慢停下来。
//! "记为加载了"（`mark_meshed`）要等网格送回来、通过检查才记，调用方紧接着上传它。

use std::collections::HashSet;
use std::sync::Arc;

use glam::IVec2;

use crate::world::Land;
use crate::world::chunk::Chunk;
use crate::world::mesher::Vertex;
use crate::world::{Snapshot, World, chunk_distance, chunks_in_radius};

/// 主线程每帧最多上传几个网格。上传一个不算慢，但一帧里收到很多时也要分几帧做，免得卡一下。
pub const MESHES_PER_FRAME: usize = 4;

/// 每个工作线程平均最多几个在途的请求（spec §6：在途的上限"比如工作线程数的 2 倍"）。
/// 请求每帧只发一次，所以这也是每帧最多发几个活：4 个线程每帧最多 8 个，和 M6a 每帧 4 个网格（加上它们要的数据）
/// 差不多。一个活不到 0.3 ms，线程大半帧都闲着，加载的速度由这个上限决定。再多，玩家跑远以后排着的旧请求就多了。
pub const IN_FLIGHT_PER_WORKER: usize = 2;

/// 网格的卸载距离比加载距离大几个区块（滞后，spec §6）。
const UNLOAD_MARGIN: i32 = 2;

/// 交给工作线程的一件活。
pub enum Job {
    /// 按地图的地面生成一个区块的方块数据（M12a 以前带的是种子）。地面在 `Arc` 里，只克隆指针。
    Generate { pos: IVec2, land: Arc<Land> },
    /// 用 3×3 的数据给中间的区块建网格。
    Mesh(Snapshot),
}

/// 工作线程做完送回来的结果。
pub enum JobResult {
    Generated {
        pos: IVec2,
        chunk: Chunk,
    },
    /// 带着建网格时 9 个区块的版本号，主线程用它判断网格过期没有。
    Meshed {
        pos: IVec2,
        versions: [u64; 9],
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
    },
}

/// 做一件活。纯函数：不碰 `World`，只用 `job` 里带的东西，在工作线程上跑。
pub fn run_job(job: Job) -> JobResult {
    match job {
        Job::Generate { pos, land } => JobResult::Generated {
            pos,
            chunk: land.generate_chunk(pos),
        },
        Job::Mesh(snapshot) => {
            let (vertices, indices) = snapshot.mesh();
            JobResult::Meshed {
                pos: snapshot.pos,
                versions: snapshot.versions(),
                vertices,
                indices,
            }
        }
    }
}

/// 收下一个结果以后怎么样了。
pub enum Received {
    /// 方块数据放进了世界。
    Data,
    /// 网格通过了检查，区块记为加载了：调用方上传它。
    Mesh {
        pos: IVec2,
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
    },
    /// 过期了（超出范围，或者 9 个版本号有变化），丢掉了。
    Stale(IVec2),
}

/// 加载的调度：记着哪些请求在途，决定发什么请求、收不收结果。不自己干活，也不开线程。
pub struct Loader {
    render_distance: i32,
    max_in_flight: usize,
    /// 发了生成请求、还没收到数据的区块。
    generating: HashSet<IVec2>,
    /// 发了建网格请求、还没收到网格的区块。
    meshing: HashSet<IVec2>,
}

impl Loader {
    /// `render_distance` 是 R；在途的请求最多 `max_in_flight` 个。
    pub fn new(render_distance: i32, max_in_flight: usize) -> Loader {
        Loader {
            render_distance,
            max_in_flight,
            generating: HashSet::new(),
            meshing: HashSet::new(),
        }
    }

    /// 发出去、还没收回来的请求数。
    pub fn in_flight(&self) -> usize {
        self.generating.len() + self.meshing.len()
    }

    /// 网格离中心超过它就卸载：R + 2。主机只画自己周围这么远的区块（M11c，见 `Renderer::set_draw_area`）。
    pub fn mesh_limit(&self) -> i32 {
        self.render_distance + UNLOAD_MARGIN
    }

    /// 方块数据离中心超过它就删掉：R + 3（有网格的区块最远的邻居）。
    fn data_limit(&self) -> i32 {
        self.mesh_limit() + 1
    }

    /// 卸载：离每个中心都超过 R + 2 的网格去掉，超过 R + 3 的方块数据删掉。返回刚卸载网格的区块，
    /// 调用方删掉它们的 GPU 缓冲。
    ///
    /// `centers`：一个人玩、加入的一方只有自己脚下的区块；主机还有每个加入的人脚下的（M11c，
    /// 怪物在他们身边也要能走路）。离得最近的那个中心说了算。
    pub fn unload(&self, world: &mut World, centers: &[IVec2]) -> Vec<IVec2> {
        // 先卸载网格、再删数据，顺序不能反（见模块文档）。
        let unloaded = far_from(world.meshed_chunks(), centers, self.mesh_limit());
        for &pos in &unloaded {
            world.unmark_meshed(pos);
        }
        for pos in far_from(world.data_chunks(), centers, self.data_limit()) {
            world.remove_chunk(pos);
        }
        unloaded
    }

    /// 这一次要发的请求：从近到远（离得最近的那个中心），在途的总数不超过上限（规则见模块文档）。
    pub fn requests(&mut self, world: &World, centers: &[IVec2]) -> Vec<Job> {
        let mut jobs = Vec::new();
        // 在途的已经满了（加载时大多数帧是这样）：不用再去找要建网格的区块。
        if self.in_flight() >= self.max_in_flight {
            return jobs;
        }
        for pos in chunks_to_mesh(world, centers, self.render_distance) {
            if self.in_flight() >= self.max_in_flight {
                break;
            }
            if self.meshing.contains(&pos) {
                continue;
            }
            if let Some(snapshot) = world.snapshot(pos) {
                self.meshing.insert(pos);
                jobs.push(Job::Mesh(snapshot));
                continue;
            }
            // 3×3 的数据还不齐：先把缺的生成出来，齐了以后再发建网格的请求。
            for neighbor in chunks_in_radius(pos, 1) {
                if self.in_flight() >= self.max_in_flight {
                    break;
                }
                // `insert` 返回 false 说明它已经在途了，不重复请求。
                if !world.has_data(neighbor) && self.generating.insert(neighbor) {
                    jobs.push(Job::Generate {
                        pos: neighbor,
                        land: Arc::clone(world.land()),
                    });
                }
            }
        }
        jobs
    }

    /// 收下一个送回来的结果（规则见模块文档）。不管收不收，它都不再算在途。
    pub fn receive(&mut self, world: &mut World, centers: &[IVec2], result: JobResult) -> Received {
        match result {
            JobResult::Generated { pos, chunk } => {
                self.generating.remove(&pos);
                if nearest(pos, centers) > self.data_limit() {
                    return Received::Stale(pos);
                }
                world.insert_chunk(pos, chunk);
                Received::Data
            }
            JobResult::Meshed {
                pos,
                versions,
                vertices,
                indices,
            } => {
                self.meshing.remove(&pos);
                if nearest(pos, centers) > self.mesh_limit() || !world.is_current(pos, &versions) {
                    return Received::Stale(pos);
                }
                world.mark_meshed(pos);
                Received::Mesh {
                    pos,
                    vertices,
                    indices,
                }
            }
        }
    }
}

/// 测试用：在当前线程上把请求一批批做完，直到没有新的请求（先卸载）。
#[cfg(test)]
pub fn load_now(world: &mut World, center: IVec2, render_distance: i32) {
    load_around(world, &[center], render_distance);
}

/// 测试用：同上，围着好几个中心（主机替每个人加载，M11c）。
#[cfg(test)]
pub fn load_around(world: &mut World, centers: &[IVec2], render_distance: i32) {
    let mut loader = Loader::new(render_distance, usize::MAX);
    loader.unload(world, centers);
    loop {
        let jobs = loader.requests(world, centers);
        if jobs.is_empty() {
            break;
        }
        deliver(&mut loader, world, centers, jobs);
    }
}

/// 测试用：把这一批活在当前线程上做完，按顺序送回，返回每个结果收下以后怎么样了。
#[cfg(test)]
fn deliver(
    loader: &mut Loader,
    world: &mut World,
    centers: &[IVec2],
    jobs: Vec<Job>,
) -> Vec<Received> {
    jobs.into_iter()
        .map(|job| loader.receive(world, centers, run_job(job)))
        .collect()
}

/// 区块 `pos` 离最近的那个中心多远（按正方形算，见 `chunk_distance`）。没有中心时算无穷远。
fn nearest(pos: IVec2, centers: &[IVec2]) -> i32 {
    centers
        .iter()
        .map(|&center| chunk_distance(pos, center))
        .min()
        .unwrap_or(i32::MAX)
}

/// `chunks` 里离每个中心都超过 `limit` 的区块。
fn far_from(chunks: impl Iterator<Item = IVec2>, centers: &[IVec2], limit: i32) -> Vec<IVec2> {
    chunks
        .filter(|&pos| nearest(pos, centers) > limit)
        .collect()
}

/// 离哪个中心都在半径 `radius` 以内、还没有网格的区块（几个正方形合起来，重叠的只算一次），
/// 从近到远排好：按离最近的那个中心的直线距离，一样近的再按 (z, x)（见模块文档）。
fn chunks_to_mesh(world: &World, centers: &[IVec2], radius: i32) -> Vec<IVec2> {
    let mut chunks: Vec<IVec2> = centers
        .iter()
        .flat_map(|&center| chunks_in_radius(center, radius))
        .filter(|&pos| !world.is_meshed(pos))
        .collect();
    // 排序的键里有区块自己的坐标，每个区块的键都不一样：不稳定排序也是同一个顺序，
    // 两个正方形重叠处的同一个区块排在一起，`dedup` 去掉重复的。
    chunks.sort_unstable_by_key(|&pos| {
        let squared = centers
            .iter()
            .map(|&center| (pos - center).length_squared())
            .min();
        (squared, pos.y, pos.x)
    });
    chunks.dedup();
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::Block;
    use glam::IVec3;

    const SEED: u32 = 2026;
    /// y = 30 在任何地方都是石头：地面最低 40，表面 4 层（草和 3 层土，或 4 层沙）以下全是石头，即 y ≤ 36。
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

    /// 游戏里的一帧：先卸载，再发请求，这一批都做完送回。
    fn round(loader: &mut Loader, world: &mut World, center: IVec2) {
        round_around(loader, world, &[center]);
    }

    /// 同上，围着好几个中心（主机给每个人加载，M11c）。
    fn round_around(loader: &mut Loader, world: &mut World, centers: &[IVec2]) {
        loader.unload(world, centers);
        let jobs = loader.requests(world, centers);
        deliver(loader, world, centers, jobs);
    }

    /// 网格 x = -1..=1、数据 x = -2..=2 的世界，中心挪到 (1, 0)，它要的数据（x = 3 那一列）已经送到：
    /// 下一次请求就是给 x = 2 那一列建网格。
    fn east_column_data_ready() -> (World, Loader) {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let mut loader = Loader::new(1, usize::MAX);
        let center = IVec2::new(1, 0);
        let data = loader.requests(&world, &[center]);
        deliver(&mut loader, &mut world, &[center], data);
        (world, loader)
    }

    /// 送回来的网格里 `pos` 那个有几个面。
    fn mesh_faces(received: &[Received], pos: IVec2) -> Option<usize> {
        received.iter().find_map(|r| match r {
            Received::Mesh {
                pos: p, indices, ..
            } if *p == pos => Some(indices.len() / 6),
            _ => None,
        })
    }

    fn faces(world: &World, pos: IVec2) -> usize {
        world.mesh(pos).unwrap().1.len() / 6
    }

    #[test]
    fn data_and_meshes_are_requested_nearest_first() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let mut loader = Loader::new(2, usize::MAX);
        let jobs = loader.requests(&world, &[IVec2::ZERO]);
        assert!(jobs.iter().all(|job| matches!(job, Job::Generate { .. })));
        let data: Vec<IVec2> = jobs.iter().map(job_pos).collect();
        assert_eq!(data.len(), 49); // 5 × 5 个区块要的 3 × 3 数据：7 × 7，每个只请求一次
        assert_eq!(data.iter().collect::<HashSet<_>>().len(), 49);
        assert_eq!(
            sorted(data[..9].to_vec()),
            sorted(chunks_in_radius(IVec2::ZERO, 1).collect())
        );
        deliver(&mut loader, &mut world, &[IVec2::ZERO], jobs);

        let meshes: Vec<IVec2> = loader
            .requests(&world, &[IVec2::ZERO])
            .iter()
            .map(job_pos)
            .collect();
        assert_eq!(meshes.len(), 25);
        assert_eq!(meshes[0], IVec2::ZERO);
        let sides = [
            IVec2::new(0, -1),
            IVec2::new(-1, 0),
            IVec2::new(1, 0),
            IVec2::new(0, 1),
        ];
        assert_eq!(sorted(meshes[1..5].to_vec()), sides);
    }

    /// 主机给两个离得很远的人加载（M11c）：两个人周围都有网格，中间的不加载。
    #[test]
    fn two_centers_load_both_squares() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let mut loader = Loader::new(2, usize::MAX);
        let centers = [IVec2::ZERO, IVec2::new(40, 0)];
        for _ in 0..4 {
            round_around(&mut loader, &mut world, &centers);
        }
        for center in centers {
            assert!(chunks_in_radius(center, 2).all(|pos| world.is_meshed(pos)));
        }
        assert_eq!((world.meshed_count(), world.chunk_count()), (50, 98));
        assert!(!world.has_data(IVec2::new(20, 0)));
        assert!(loader.requests(&world, &centers).is_empty());
    }

    /// 离哪个中心近都算：离第一个人远、离第二个人近的区块不卸载。
    #[test]
    fn a_chunk_is_kept_while_any_center_is_near() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let mut loader = Loader::new(2, usize::MAX);
        let both = [IVec2::ZERO, IVec2::new(6, 0)];
        for _ in 0..4 {
            round_around(&mut loader, &mut world, &both);
        }
        // 离第一个人 5 > R + 2，可离第二个人只有 1：留着。
        assert!(loader.unload(&mut world, &both).is_empty());
        assert!(world.is_meshed(IVec2::new(5, 0)));
        // 第二个人走了：离第一个人 5 格的卸载，正好 R + 2 = 4 格的留着。
        loader.unload(&mut world, &[IVec2::ZERO]);
        assert!(!world.is_meshed(IVec2::new(5, 0)));
        assert!(world.is_meshed(IVec2::new(4, 0)));
    }

    /// 两个人脚下的数据最先要：从近到远按离得最近的那个人算。
    #[test]
    fn chunks_near_either_center_come_first() {
        let world = World::new(crate::maps::hills_with_seed(SEED));
        let mut loader = Loader::new(2, usize::MAX);
        let centers = [IVec2::ZERO, IVec2::new(40, 0)];
        let first: Vec<IVec2> = loader
            .requests(&world, &centers)
            .iter()
            .take(18)
            .map(job_pos)
            .collect();
        let expected: Vec<IVec2> = centers
            .iter()
            .flat_map(|&center| chunks_in_radius(center, 1))
            .collect();
        assert_eq!(sorted(first), sorted(expected));
    }

    #[test]
    fn never_more_than_max_in_flight_requests() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let mut loader = Loader::new(2, 6);
        let mut jobs = loader.requests(&world, &[IVec2::ZERO]);
        assert_eq!((jobs.len(), loader.in_flight()), (6, 6));
        assert!(loader.requests(&world, &[IVec2::ZERO]).is_empty());
        let first_two: Vec<Job> = jobs.drain(..2).collect();
        deliver(&mut loader, &mut world, &[IVec2::ZERO], first_two);
        assert_eq!(loader.in_flight(), 4);
        assert_eq!(loader.requests(&world, &[IVec2::ZERO]).len(), 2);
    }

    #[test]
    fn loading_meshes_the_square_and_keeps_one_more_ring_of_data() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let mut loader = Loader::new(2, 4);
        for _ in 0..30 {
            round(&mut loader, &mut world, IVec2::ZERO);
        }
        assert_eq!((world.meshed_count(), world.chunk_count()), (25, 49));
        assert_eq!(loader.in_flight(), 0);
        assert!(loader.requests(&world, &[IVec2::ZERO]).is_empty());
    }

    #[test]
    fn crossing_a_chunk_border_back_and_forth_does_nothing() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 2);
        load_now(&mut world, IVec2::new(1, 0), 2);
        let counts = (world.meshed_count(), world.chunk_count());
        let mut loader = Loader::new(2, usize::MAX);
        for i in 0..10 {
            let center = IVec2::new(i % 2, 0);
            assert!(loader.unload(&mut world, &[center]).is_empty());
            assert_eq!(loader.requests(&world, &[center]).len(), 0);
        }
        assert_eq!((world.meshed_count(), world.chunk_count()), counts);
    }

    /// 网格离中心超过 R + 2 才卸载，方块数据超过 R + 3 才删：正好在边上的都留着。
    /// 用 R = 3：R = 2 时 R + 2 和 R · 2 一样大，看不出写错。
    #[test]
    fn meshes_go_just_beyond_r_plus_2_and_data_just_beyond_r_plus_3() {
        let r = 3;
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, r); // 网格 x = -3..=3，数据 x = -4..=4
        let loader = Loader::new(r, usize::MAX);
        assert!(loader.unload(&mut world, &[IVec2::new(2, 0)]).is_empty()); // x = -3 离 2 正好 5 = R + 2
        assert!(world.has_data(IVec2::new(-4, 0))); // 离 2 正好 6 = R + 3
        let unloaded = loader.unload(&mut world, &[IVec2::new(3, 0)]);
        let west_column: Vec<IVec2> = (-3..=3).map(|z| IVec2::new(-3, z)).collect();
        assert_eq!(sorted(unloaded), west_column); // 离 3 是 6 > R + 2
        assert!(!world.has_data(IVec2::new(-4, 0))); // 离 3 是 7 > R + 3
        assert!(world.has_data(IVec2::new(-3, 0)));
    }

    #[test]
    fn walking_in_one_direction_keeps_the_loaded_count_bounded() {
        let r = 2;
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, r);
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
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 2);
        let mut loader = Loader::new(2, usize::MAX);
        let far = IVec2::new(50, -30);
        assert_eq!(loader.unload(&mut world, &[far]).len(), 25);
        assert_eq!((world.meshed_count(), world.chunk_count()), (0, 0));
        let first: Vec<IVec2> = loader
            .requests(&world, &[far])
            .iter()
            .take(9)
            .map(job_pos)
            .collect();
        assert_eq!(sorted(first), sorted(chunks_in_radius(far, 1).collect()));
    }

    #[test]
    fn a_mesh_built_before_a_neighbor_was_edited_is_dropped_and_requested_again() {
        let (mut world, mut loader) = east_column_data_ready();
        let center = IVec2::new(1, 0);
        let jobs = loader.requests(&world, &[center]);
        let column = vec![IVec2::new(2, -1), IVec2::new(2, 0), IVec2::new(2, 1)];
        assert_eq!(sorted(jobs.iter().map(job_pos).collect()), column);
        let results: Vec<JobResult> = jobs.into_iter().map(run_job).collect(); // 做完了，还没送回
        world
            .set_block(IVec3::new(31, DEEP, 7), Block::Air)
            .unwrap(); // 区块 (1, 0) 最东边一列
        for result in results {
            // 三个区块的 3 × 3 都包括 (1, 0)：都过期了
            assert!(matches!(
                loader.receive(&mut world, &[center], result),
                Received::Stale(_)
            ));
        }
        assert_eq!((loader.in_flight(), world.meshed_count()), (0, 9));
        let again = loader.requests(&world, &[center]);
        assert_eq!(sorted(again.iter().map(job_pos).collect()), column);
        let received = deliver(&mut loader, &mut world, &[center], again);
        let untouched = World::generate(crate::maps::hills_with_seed(SEED), center, 1);
        let east = IVec2::new(2, 0);
        // 洞的东侧壁是区块 (2, 0) 的一个面：送回来的网格比没挖过时正好多 1 个
        assert_eq!(
            mesh_faces(&received, east),
            Some(faces(&untouched, east) + 1)
        );
        assert!(world.is_meshed(east));
    }

    /// 一批里既有网格（x = 2 那一列），也有数据（x = 4 那一列），送回来时中心已经跳到很远的地方。
    /// 这里故意不先 `unload`：`receive` 自己要看范围，不能指望调用方先卸载。
    #[test]
    fn results_for_chunks_now_out_of_range_are_dropped() {
        let (mut world, mut loader) = east_column_data_ready();
        let jobs = loader.requests(&world, &[IVec2::new(2, 0)]);
        assert!(jobs.iter().any(|job| matches!(job, Job::Mesh(_))));
        assert!(jobs.iter().any(|job| matches!(job, Job::Generate { .. })));
        let counts = (world.meshed_count(), world.chunk_count());
        let far = IVec2::new(50, 0);
        for received in deliver(&mut loader, &mut world, &[far], jobs) {
            assert!(matches!(received, Received::Stale(_)));
        }
        assert_eq!((world.meshed_count(), world.chunk_count()), counts);
        assert_eq!(loader.in_flight(), 0);
        assert!(!loader.requests(&world, &[far]).is_empty()); // 名额还回来了
    }

    /// 结果送回来时正好踩在门槛上：数据离中心正好 R + 3、网格正好 R + 2，都还要收下（和 `unload` 留下的一样）。
    #[test]
    fn results_exactly_at_r_plus_3_for_data_and_r_plus_2_for_meshes_are_kept() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let mut loader = Loader::new(1, usize::MAX);
        let asked_from = IVec2::new(1, 0);
        let back = IVec2::new(-1, 0); // 送回来时玩家已经往回走了两个区块
        let data = loader.requests(&world, &[asked_from]);
        assert!(data.iter().all(|job| job_pos(job).x == 3)); // 离 `back` 正好 4 = R + 3
        let received = deliver(&mut loader, &mut world, &[back], data);
        assert!(received.iter().all(|r| matches!(r, Received::Data)));
        let meshes = loader.requests(&world, &[asked_from]);
        assert!(meshes.iter().all(|job| job_pos(job).x == 2)); // 离 `back` 正好 3 = R + 2
        let received = deliver(&mut loader, &mut world, &[back], meshes);
        assert_eq!(received.len(), 3);
        assert!(received.iter().all(|r| matches!(r, Received::Mesh { .. })));
        assert!((-1..=1).all(|z| world.is_meshed(IVec2::new(2, z))));
    }

    /// 网格还在路上，它的数据被卸载了；结果送回来时区块又在范围里。不能 panic，要丢掉、重新请求。
    #[test]
    fn a_mesh_whose_data_was_unloaded_meanwhile_is_dropped() {
        let (mut world, mut loader) = east_column_data_ready();
        let center = IVec2::new(1, 0);
        let results: Vec<JobResult> = loader
            .requests(&world, &[center])
            .into_iter()
            .map(run_job)
            .collect();
        loader.unload(&mut world, &[IVec2::new(50, 0)]);
        for result in results {
            assert!(matches!(
                loader.receive(&mut world, &[center], result),
                Received::Stale(_)
            ));
        }
        assert_eq!((world.meshed_count(), loader.in_flight()), (0, 0));
        load_now(&mut world, center, 1);
        assert!(chunks_in_radius(center, 1).all(|pos| world.is_meshed(pos)));
    }
}
