//! 区块的网格：开局一次上传，每帧跟着玩家加载、卸载，改了方块的区块重建。
//! 生成数据、建网格这些慢的活在工作线程上（见 `world::loader`、workers.rs），这里是主线程上那几件快的事。

use std::time::Instant;

use glam::IVec2;

use crate::player::PlayerState;
use crate::renderer::Renderer;
use crate::watchdog::{Heartbeat, Stage};
use crate::workers::Workers;
use crate::world::World;
use crate::world::chunk::chunk_containing;
use crate::world::loader::{Job, JobResult, Loader, MESHES_PER_FRAME, Received};

/// 给每个有网格的区块生成网格并上传到 GPU，日志里记下花了多久。
pub(super) fn upload_meshes(world: &World, renderer: &mut Renderer) {
    let start = Instant::now();
    let vertices: usize = world
        .meshed_chunks()
        .map(|pos| upload_mesh(world, renderer, pos))
        .sum();
    log::info!(
        "Meshes: {} chunks, {vertices} vertices, {} triangles in {} ms",
        world.meshed_count(),
        renderer.triangle_count(),
        start.elapsed().as_millis()
    );
}

/// 以谁为中心加载区块（M11c）：我脚下的区块，和别人最新报来的脚下的区块（只有主机有别人）。
/// 怪物在加入的人身边也要能走路、站在地上。
pub(super) fn load_centers(mine: IVec2, others: &[(u8, PlayerState)]) -> Vec<IVec2> {
    let others = others.iter().map(|(_, state)| chunk_containing(state.feet));
    std::iter::once(mine).chain(others).collect()
}

/// 以 `centers`（玩家脚下的区块；主机还有每个加入的人脚下的）为中心加载、卸载区块
/// （规则见 `world::loader`）。
/// 生成数据、建网格这些慢的活在工作线程上做，主线程每帧只做三件快的事，顺序不能换：
/// 1. 卸载远处的区块，删掉它们的网格（释放显存）。先做这个，下面收结果时用的就是新的范围。
/// 2. 收工作线程送回的结果，交给 `loader` 检查：数据放进世界，网格上传。
///    这一帧最多上传 `MESHES_PER_FRAME` 个，剩下的留在队列里下一帧再收。
/// 3. 发新的请求。放在收结果之后：刚收到的数据，这一帧就能发建网格的请求。
///
/// 这期间 `heartbeat` 的阶段是 `Load`，卡在这里时看门狗的日志能看出来。
/// 写成只借要用的字段的自由函数：一看参数就知道它会动哪些东西（当初是因为 `renderer` 借着
/// `self.renderer` 时只能分别借用别的字段，见 `App::window_event`）。
pub(super) fn load_chunks(
    world: &mut World,
    loader: &mut Loader,
    workers: &Workers<Job, JobResult>,
    renderer: &mut Renderer,
    heartbeat: &Heartbeat,
    centers: &[IVec2],
) {
    heartbeat.enter(Stage::Load);
    let start = Instant::now();

    let unloaded = loader.unload(world, centers);
    for &pos in &unloaded {
        renderer.remove_chunk_mesh(pos);
    }

    let (mut uploaded, mut stored, mut stale) = (0, 0, 0);
    while uploaded < MESHES_PER_FRAME
        && let Some(result) = workers.try_recv()
    {
        match loader.receive(world, centers, result) {
            Received::Mesh {
                pos,
                vertices,
                indices,
            } => {
                renderer.set_chunk_mesh(pos, &vertices, &indices);
                uploaded += 1;
            }
            Received::Data => stored += 1,
            Received::Stale(pos) => {
                stale += 1;
                log::trace!("Dropped a stale result for chunk {pos}");
            }
        }
    }

    for job in loader.requests(world, centers) {
        workers.send(job);
    }

    if uploaded + stored + stale + unloaded.len() > 0 {
        log::debug!(
            "Uploaded {uploaded} meshes, stored {stored} chunks, dropped {stale} stale results, unloaded {}, {} in flight in {:.2} ms",
            unloaded.len(),
            loader.in_flight(),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    heartbeat.enter(Stage::Update);
}

/// 生成区块 `pos` 的网格并上传到 GPU，替换掉旧的。返回顶点数。
fn upload_mesh(world: &World, renderer: &mut Renderer, pos: IVec2) -> usize {
    let (vertices, indices) = world
        .mesh(pos)
        .expect("only chunks that have a mesh are uploaded");
    renderer.set_chunk_mesh(pos, &vertices, &indices);
    vertices.len()
}

/// 这一帧改了方块、还有网格的区块（`World::take_dirty`），在主线程上每个重建一次网格并上传：
/// 一帧里改很多格也只重建一次，画之前做完。重建期间 `heartbeat` 的阶段是 `Remesh`，
/// 卡在这里时看门狗的日志能看出来。
pub(super) fn remesh_dirty(world: &mut World, renderer: &mut Renderer, heartbeat: &Heartbeat) {
    let chunks = world.take_dirty();
    if chunks.is_empty() {
        return;
    }
    let start = Instant::now();
    heartbeat.enter(Stage::Remesh);
    for &pos in &chunks {
        upload_mesh(world, renderer, pos);
    }
    heartbeat.enter(Stage::Update);
    log::debug!(
        "Remeshed {} chunks in {:.2} ms",
        chunks.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::reported;
    use glam::Vec3;

    #[test]
    fn chunks_load_around_me_and_everyone_who_reported() {
        let others = [
            (1, reported(Vec3::new(40.0, 65.0, -2.0), true, true)),
            (2, reported(Vec3::new(-0.5, 65.0, 300.0), false, false)),
        ];
        assert_eq!(
            load_centers(IVec2::new(0, 0), &others),
            [IVec2::new(0, 0), IVec2::new(2, -1), IVec2::new(-1, 18)]
        );
        assert_eq!(load_centers(IVec2::new(5, 6), &[]), [IVec2::new(5, 6)]);
    }
}
