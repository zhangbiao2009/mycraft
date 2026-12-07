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
//! 建网格要用的数据（R + 1 以内）在建网格之前按需生成。
//!
//! **从近到远、每帧限量**：最要紧的是脚下和眼前的地形。一帧里建太多网格会卡（每个约 0.3 ms），
//! 所以每帧最多建 `MESHES_PER_FRAME` 个，剩下的下一帧接着补。"近"按直线距离 dx² + dz² 排，
//! 加载出来的范围像一个圆一样往外长；一样近的再按 (z, x) 排，顺序是确定的。
//!
//! 这里只改 `World` 里的记录；生成网格、上传到 GPU、释放显存由调用方做（见 `app.rs`）。
//! 现在都在主线程上、同一帧里做完，所以"记为加载了"可以先记、网格紧接着就建。
//! M6b 把生成挪到后台线程以后，加载的顺序、滞后和限量这些规则不变，
//! 但"记为加载了"要等网格真正送回主线程、上传好以后再记。

use glam::IVec2;

use crate::world::terrain::generate_chunk;
use crate::world::{World, chunks_in_radius};

/// 每帧最多新建几个网格。一个网格（包括上传）大约 0.3 ms，4 个大约 1 ms。
pub const MESHES_PER_FRAME: usize = 4;

/// 网格的卸载距离比加载距离大几个区块（滞后，spec §6）。
const UNLOAD_MARGIN: i32 = 2;

/// 这一次加载里，网格有变化的区块。
#[derive(Debug)]
pub struct LoadChanges {
    /// 刚算作加载了的区块：调用方为它们生成网格、上传到 GPU。
    pub meshed: Vec<IVec2>,
    /// 刚卸载的区块：调用方删掉它们的网格，释放 GPU 缓冲。
    pub unloaded: Vec<IVec2>,
}

/// 以 `center` 为中心加载、卸载一次：
/// 1. 卸载：离 `center` 超过 `render_distance + 2` 的网格，和超过 `render_distance + 3` 的方块数据；
/// 2. 加载：半径 `render_distance` 以内还没有网格的区块，从近到远取最多 `max_new_meshes` 个，
///    先生成它们 3×3 里缺的方块数据（不计数），再记为加载了。
///
/// 启动时 `max_new_meshes` 传 `usize::MAX`，一次加载齐（见 `World::generate`）。
pub fn load_around(
    world: &mut World,
    center: IVec2,
    render_distance: i32,
    max_new_meshes: usize,
) -> LoadChanges {
    // 先卸载网格、再删数据，顺序不能反（见模块文档）。
    let mesh_limit = render_distance + UNLOAD_MARGIN;
    let unloaded = far_from(world.meshed_chunks(), center, mesh_limit);
    for &pos in &unloaded {
        world.unmark_meshed(pos);
    }
    for pos in far_from(world.data_chunks(), center, mesh_limit + 1) {
        world.remove_chunk(pos);
    }

    let mut meshed = chunks_to_mesh(world, center, render_distance);
    meshed.truncate(max_new_meshes);
    for &pos in &meshed {
        for neighbor in chunks_in_radius(pos, 1) {
            if !world.has_data(neighbor) {
                world.insert_chunk(neighbor, generate_chunk(world.seed(), neighbor));
            }
        }
        world.mark_meshed(pos);
    }
    LoadChanges { meshed, unloaded }
}

/// 两个区块之间的距离，按正方形算：x、z 方向上差得多的那一个。
/// "距离不超过 r" 的区块正好是边长 2r + 1 的正方形，和 `chunks_in_radius` 一致。
fn chunk_distance(a: IVec2, b: IVec2) -> i32 {
    (a - b).abs().max_element()
}

/// `chunks` 里离 `center` 超过 `limit` 的区块。
fn far_from(chunks: impl Iterator<Item = IVec2>, center: IVec2, limit: i32) -> Vec<IVec2> {
    chunks
        .filter(|&pos| chunk_distance(pos, center) > limit)
        .collect()
}

/// 半径 `radius` 以内还没有网格的区块，从近到远排好（排序规则见模块文档）。
fn chunks_to_mesh(world: &World, center: IVec2, radius: i32) -> Vec<IVec2> {
    let mut chunks: Vec<IVec2> = chunks_in_radius(center, radius)
        .filter(|&pos| !world.is_meshed(pos))
        .collect();
    chunks.sort_by_key(|&pos| ((pos - center).length_squared(), pos.y, pos.x));
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const SEED: u32 = 2026;

    fn sorted(mut v: Vec<IVec2>) -> Vec<IVec2> {
        v.sort_by_key(|p| (p.y, p.x));
        v
    }

    #[test]
    fn the_nearest_chunks_are_meshed_first() {
        let mut world = World::new(SEED);
        assert_eq!(
            load_around(&mut world, IVec2::ZERO, 2, 1).meshed,
            [IVec2::ZERO]
        );
        let next = load_around(&mut world, IVec2::ZERO, 2, 4).meshed;
        let sides = vec![
            IVec2::new(0, -1),
            IVec2::new(-1, 0),
            IVec2::new(1, 0),
            IVec2::new(0, 1),
        ];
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
            assert!(
                changes.unloaded.is_empty() && changes.meshed.is_empty(),
                "{changes:?}"
            );
        }
        assert_eq!((world.meshed_count(), world.chunk_count()), (meshed, data));
    }

    /// 网格离中心超过 R + 2 才卸载，方块数据超过 R + 3 才删：正好在边上的都留着。
    /// 用 R = 3：R = 2 时 R + 2 和 R · 2 一样大，看不出写错。
    #[test]
    fn meshes_go_just_beyond_r_plus_2_and_data_just_beyond_r_plus_3() {
        let r = 3;
        // 有网格的区块 x = -3..=3，方块数据 x = -4..=4。每次最多新建 0 个，只看卸载。
        let mut world = World::generate(SEED, IVec2::ZERO, r);
        let changes = load_around(&mut world, IVec2::new(2, 0), r, 0);
        assert!(changes.unloaded.is_empty(), "{changes:?}"); // x = -3 离 2 正好 5 = R + 2
        assert!(world.has_data(IVec2::new(-4, 0))); // 离 2 正好 6 = R + 3
        let changes = load_around(&mut world, IVec2::new(3, 0), r, 0);
        let west_column: Vec<IVec2> = (-3..=3).map(|z| IVec2::new(-3, z)).collect();
        assert_eq!(sorted(changes.unloaded), west_column); // 离 3 是 6 > R + 2
        assert!(!world.has_data(IVec2::new(-4, 0))); // 离 3 是 7 > R + 3
        assert!(world.has_data(IVec2::new(-3, 0)));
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
                assert!(world.neighborhood(pos).is_some(), "{pos}");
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
        let expected: HashSet<IVec2> = before
            .difference(&unloaded)
            .copied()
            .chain(meshed)
            .collect();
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
        assert!(
            world
                .data_chunks()
                .all(|pos| chunk_distance(pos, far) <= 2 + 3)
        );
        for pos in world.meshed_chunks() {
            assert!(world.neighborhood(pos).is_some(), "{pos}");
        }
    }
}
