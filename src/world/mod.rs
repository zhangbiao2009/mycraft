//! 世界：方块数据和由方块数据生成的网格。
//!
//! `World` 按区块坐标存放所有已经生成的区块，并给网格生成器拼好它要的 3×3 邻居；
//! 也负责按世界坐标读写方块，改了方块以后告诉调用方哪些区块的网格要重建。

pub mod block;
pub mod chunk;
pub mod loader;
pub mod mesher;
pub mod noise;
pub mod terrain;

use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3};

use crate::world::block::{Block, Face};
use crate::world::chunk::{CHUNK_HEIGHT, Chunk, split_block_pos};
use crate::world::mesher::{Vertex, mesh_chunk, neighbor_index};

/// 渲染距离 R：以相机所在的区块为中心，画 (2R + 1)² 个区块。R = 8 时是 17 × 17 = 289 个。
pub const RENDER_DISTANCE: i32 = 8;

/// 以 `center` 为中心、边长 2·radius + 1 的正方形里的所有区块坐标。
///
/// 半径按正方形算，不按圆：区块本来就是方格，正方形最简单，spec 里的 (2R + 1)² 说的就是它。
fn chunks_in_radius(center: IVec2, radius: i32) -> impl Iterator<Item = IVec2> {
    (-radius..=radius)
        .flat_map(move |dz| (-radius..=radius).map(move |dx| center + IVec2::new(dx, dz)))
}

/// 世界：方块数据、哪些区块已经加载了，还有玩家改过的方块。
///
/// 一个区块要走两步才算"加载了"：
/// 1. 方块数据：按种子生成出来，存进来（`insert_chunk`）；
/// 2. 网格：它和周围 8 个邻居的数据都齐了，才能建网格；建好以后记下来（`mark_meshed`）。
///
/// 只有走完第 2 步的区块算加载了：看得见、选得中、改得了，碰撞时按里面的方块算。
/// 只有数据的区块看不见，当作没加载：碰撞时是实心，拾取时是空气。
///
/// 规矩：**有网格的区块，3×3 的数据一定都在**（挖方块以后重建网格要用）。
/// `mark_meshed` 和 `remove_chunk` 都会检查这一条。
pub struct World {
    seed: u32,
    /// 已经生成的方块数据，按区块坐标存放。
    chunks: HashMap<IVec2, Chunk>,
    /// 网格已经建好的区块：只有它们算"加载了"。
    meshed: HashSet<IVec2>,
    /// 玩家改过的方块：区块坐标 → (区块内坐标 → 方块)。区块卸载以后还留着，重新生成时放回去。
    edits: HashMap<IVec2, HashMap<IVec3, Block>>,
}

impl World {
    /// 什么都还没加载的空世界。
    pub fn new(seed: u32) -> World {
        World {
            seed,
            chunks: HashMap::new(),
            meshed: HashSet::new(),
            edits: HashMap::new(),
        }
    }

    /// 生成以 `center` 为中心的世界：半径 `render_distance` 以内的区块全部加载，
    /// 方块数据多生成一圈（半径 `render_distance + 1`）。
    ///
    /// 为什么数据要比网格多一圈：区块边上的面挨着邻居区块里的方块，生成网格时要看邻居。
    /// 最外面那一圈只当邻居用、不画，这样要画的每个区块，3×3 邻居都是齐的。
    ///
    /// 和游戏里每帧的加载是同一套代码（`loader::load_around`），只是不限数量，一次加载齐。
    pub fn generate(seed: u32, center: IVec2, render_distance: i32) -> World {
        let mut world = World::new(seed);
        loader::load_around(&mut world, center, render_distance, usize::MAX);
        world
    }

    /// 世界种子：区块卸载以后再生成，要用同一个种子才能得到同样的地形。
    pub fn seed(&self) -> u32 {
        self.seed
    }

    /// 一共有多少个区块的数据。
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// 有多少个区块加载了（网格建好了）。标题栏显示的就是它。
    pub fn meshed_count(&self) -> usize {
        self.meshed.len()
    }

    /// `chunk_pos` 这个区块有没有方块数据。
    pub fn has_data(&self, chunk_pos: IVec2) -> bool {
        self.chunks.contains_key(&chunk_pos)
    }

    /// 所有有方块数据的区块。
    pub fn data_chunks(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.chunks.keys().copied()
    }

    /// 存下刚生成的区块 `chunk`，再把玩家在这个区块里改过的方块放回去：
    /// 区块卸载以后再生成，按种子生成出来的是原来的地形，改动要从清单里补上。
    pub fn insert_chunk(&mut self, chunk_pos: IVec2, mut chunk: Chunk) {
        if let Some(edits) = self.edits.get(&chunk_pos) {
            for (&local, &block) in edits {
                chunk.set(local, block);
            }
        }
        self.chunks.insert(chunk_pos, chunk);
    }

    /// 删掉 `chunk_pos` 的方块数据（卸载）。改动清单不删：重新生成时还要放回去。
    ///
    /// 它和 8 个邻居都不能有网格，否则就破坏了"有网格的区块，3×3 的数据一定都在"。
    pub fn remove_chunk(&mut self, chunk_pos: IVec2) {
        assert!(
            chunks_in_radius(chunk_pos, 1).all(|pos| !self.is_meshed(pos)),
            "chunk {chunk_pos} is still needed by a meshed chunk"
        );
        self.chunks.remove(&chunk_pos);
    }

    /// `chunk_pos` 的网格建好了：从现在起它算加载了。它和 8 个邻居的数据必须都在。
    pub fn mark_meshed(&mut self, chunk_pos: IVec2) {
        assert!(
            self.neighborhood(chunk_pos).is_some(),
            "chunk {chunk_pos} cannot be meshed without the data of its 3x3 neighborhood"
        );
        self.meshed.insert(chunk_pos);
    }

    /// `chunk_pos` 的网格删掉了：从现在起它算没加载（数据还在）。
    pub fn unmark_meshed(&mut self, chunk_pos: IVec2) {
        self.meshed.remove(&chunk_pos);
    }

    /// 以 `chunk_pos` 为中心的 3×3 个区块，按 `mesher::mesh_chunk` 要求的顺序排好。
    /// 有任何一个还没生成，就返回 `None`。
    fn neighborhood(&self, chunk_pos: IVec2) -> Option<[&Chunk; 9]> {
        // 先全部填成中间的区块，再把 9 个位置（包括中间）逐个换成对应的区块。
        let mut chunks = [self.chunks.get(&chunk_pos)?; 9];
        for offset in chunks_in_radius(IVec2::ZERO, 1) {
            chunks[neighbor_index(offset)] = self.chunks.get(&(chunk_pos + offset))?;
        }
        Some(chunks)
    }

    /// `chunk_pos` 这个区块加载了没有：网格建好了（`mark_meshed`）才算。
    ///
    /// 只有数据、还没有网格的区块（最外一圈，或者还没轮到建网格的）当作"没加载"：
    /// 画面上看不见它。如果它也能选中、能改，就会选中、挖掉看不见的方块。
    ///
    /// 有网格就说明 3×3 的数据都在，所以这也正是 spec 里"玩家所在区块和它的 3×3 邻居加载完了"的条件
    /// （见 `player::update`）。
    pub fn is_meshed(&self, chunk_pos: IVec2) -> bool {
        self.meshed.contains(&chunk_pos)
    }

    /// 这一列最高的实心方块的 y。这一列没加载或者全是空气时返回 `None`。
    pub fn highest_solid(&self, x: i32, z: i32) -> Option<i32> {
        (0..CHUNK_HEIGHT)
            .rev()
            .find(|&y| self.block(IVec3::new(x, y, z)).is_some_and(Block::is_solid))
    }

    /// 所有加载了（有网格）的区块。
    pub fn meshed_chunks(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.meshed.iter().copied()
    }

    /// 生成 `chunk_pos` 这个区块的网格。它和 8 个邻居的数据不全时返回 `None`。
    pub fn mesh(&self, chunk_pos: IVec2) -> Option<(Vec<Vertex>, Vec<u32>)> {
        let neighbors = self.neighborhood(chunk_pos)?;
        Some(mesh_chunk(chunk_pos, neighbors))
    }

    /// 世界坐标 `pos` 那一格是什么方块。
    /// y 不在 0..128 里，或者所在的区块没有网格（当作没加载），返回 `None`。
    pub fn block(&self, pos: IVec3) -> Option<Block> {
        let (chunk_pos, local) = self.locate(pos)?;
        Some(self.chunks[&chunk_pos].get(local))
    }

    /// 把 `pos` 那一格改成 `block`，返回原来的方块和网格需要重建的区块。
    /// 改不了（`block(pos)` 是 `None`）时什么也不改，返回 `None`。
    ///
    /// 方块在区块边上时，挨着的邻居区块也要重建：
    ///
    /// ```text
    ///          区块 A │ 区块 B
    ///   ┌───┬───┬───┐ ┌───┬───┐
    ///   │   │   │ a │ │ b │   │   b 朝 -X 的那个面画不画，取决于 a 是不是透明的（面剔除）。
    ///   └───┴───┴───┘ └───┴───┘   挖掉 a，这个面就露出来了；可它属于区块 B 的网格，
    ///                 │           所以 B 的网格也要重建。
    /// ```
    ///
    /// 对角的区块和这一格没有共用的面，现在不用重建。M7 加了环境光遮蔽（AO）以后，
    /// 角上的方块也会影响顶点的明暗，那时才需要。
    pub fn set_block(&mut self, pos: IVec3, block: Block) -> Option<(Block, Vec<IVec2>)> {
        let (chunk_pos, local) = self.locate(pos)?;
        let chunk = self
            .chunks
            .get_mut(&chunk_pos)
            .expect("every meshed chunk has data");
        let old = chunk.get(local);
        chunk.set(local, block);
        // 记进改动清单：这个区块卸载以后再生成时，要把这一格改回来。
        self.edits
            .entry(chunk_pos)
            .or_default()
            .insert(local, block);

        // 这一格的 6 个面各挨着一格：挨着的那一格在别的区块里，那个区块也要重建。
        // 上下两面挨着的格子总在同一个区块里（区块在 y 方向不分块）。
        let mut dirty = vec![chunk_pos];
        for face in Face::ALL {
            let (neighbor, _) = split_block_pos(pos + face.normal());
            if neighbor != chunk_pos && self.is_meshed(neighbor) {
                dirty.push(neighbor);
            }
        }
        Some((old, dirty))
    }

    /// 世界坐标拆成（区块坐标，区块内坐标）；y 超出范围或者区块没有网格时返回 `None`。
    fn locate(&self, pos: IVec3) -> Option<(IVec2, IVec3)> {
        let (chunk_pos, local) = split_block_pos(pos);
        ((0..CHUNK_HEIGHT).contains(&pos.y) && self.is_meshed(chunk_pos))
            .then_some((chunk_pos, local))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{Block, Face};
    use crate::world::chunk::{CHUNK_HEIGHT, CHUNK_SIZE, chunk_origin, split_block_pos};
    use crate::world::mesher::{mesh_chunk, neighbor_index};
    use crate::world::terrain::generate_chunk;
    use glam::IVec3;
    use std::collections::HashSet;

    const SEED: u32 = 2026;

    #[test]
    fn chunks_in_radius_covers_a_square_of_side_2r_plus_1() {
        let center = IVec2::new(3, -2);
        assert_eq!(chunks_in_radius(center, 0).collect::<Vec<_>>(), [center]);
        let square: HashSet<IVec2> = chunks_in_radius(center, 2).collect();
        assert_eq!(square.len(), 25);
        assert!(
            square
                .iter()
                .all(|p| (p.x - 3).abs() <= 2 && (p.y + 2).abs() <= 2)
        );
        assert_eq!(chunks_in_radius(IVec2::ZERO, RENDER_DISTANCE).count(), 289);
    }

    #[test]
    fn generate_keeps_one_extra_ring_of_data() {
        let center = IVec2::new(3, -2);
        let world = World::generate(SEED, center, 1);
        assert_eq!(world.chunk_count(), 25);
        for pos in chunks_in_radius(center, 1) {
            assert!(world.neighborhood(pos).is_some(), "{pos}");
        }
        assert!(world.neighborhood(IVec2::new(5, -2)).is_none());
    }

    #[test]
    fn neighborhood_puts_each_neighbor_at_its_documented_index() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let chunks = world.neighborhood(IVec2::ZERO).unwrap();
        for offset in chunks_in_radius(IVec2::ZERO, 1) {
            assert!(
                std::ptr::eq(chunks[neighbor_index(offset)], &world.chunks[&offset]),
                "{offset}"
            );
        }
    }

    /// spec M3 的验收"区块之间的接缝处没有多余的面，也没有缺失的面"。
    /// 对照组不用 3×3 数组：每个面挨着的那一格，直接到整个世界里查。
    #[test]
    fn meshes_match_a_brute_force_face_count_across_chunk_seams() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        for pos in chunks_in_radius(IVec2::ZERO, 1) {
            let (_, indices) = mesh_chunk(pos, world.neighborhood(pos).unwrap());
            assert_eq!(indices.len() / 6, brute_force_faces(&world, pos), "{pos}");
        }
    }

    /// y = 30 在任何地方都是石头：地面最低 40，表面 4 层（草和 3 层土，或 4 层沙）以下全是石头，即 y ≤ 36。
    const DEEP: i32 = 30;

    #[test]
    fn only_chunks_inside_the_render_distance_are_meshed() {
        let world = World::generate(SEED, IVec2::new(3, -2), 1);
        assert_eq!(world.meshed_chunks().count(), 9);
        assert!(world.meshed_chunks().all(|pos| world.is_meshed(pos)));
        assert!(!world.is_meshed(IVec2::new(5, -2))); // 最外一圈：只有数据
        assert!(world.mesh(IVec2::new(5, -2)).is_none());
    }

    #[test]
    fn block_reads_the_right_chunk_even_at_negative_coordinates() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        for pos in [
            IVec3::new(-1, 60, -1),
            IVec3::new(-16, 45, 15),
            IVec3::new(5, 70, -9),
        ] {
            let (chunk, local) = split_block_pos(pos);
            assert_eq!(
                world.block(pos),
                Some(world.chunks[&chunk].get(local)),
                "{pos}"
            );
        }
    }

    #[test]
    fn block_is_none_outside_the_height_range_and_the_meshed_area() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        assert_eq!(world.block(IVec3::new(0, -1, 0)), None);
        assert_eq!(world.block(IVec3::new(0, 128, 0)), None);
        assert_eq!(world.block(IVec3::new(32, 60, 0)), None); // 区块 (2, 0)：最外一圈
        assert_eq!(world.block(IVec3::new(100, 60, 0)), None); // 根本没生成
    }

    #[test]
    fn set_block_changes_the_block_and_reports_its_chunk() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        let pos = IVec3::new(5, DEEP, 7);
        assert_eq!(world.block(pos), Some(Block::Stone));
        assert_eq!(
            world.set_block(pos, Block::Air),
            Some((Block::Stone, vec![IVec2::ZERO]))
        );
        assert_eq!(world.block(pos), Some(Block::Air));
    }

    #[test]
    fn editing_a_block_on_a_chunk_border_also_reports_the_neighbors() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        let edge: HashSet<IVec2> = world
            .set_block(IVec3::new(0, DEEP, 7), Block::Air)
            .unwrap()
            .1
            .into_iter()
            .collect();
        assert_eq!(edge, HashSet::from([IVec2::ZERO, IVec2::new(-1, 0)]));
        let corner: HashSet<IVec2> = world
            .set_block(IVec3::new(15, DEEP, 15), Block::Air)
            .unwrap()
            .1
            .into_iter()
            .collect();
        assert_eq!(
            corner,
            HashSet::from([IVec2::ZERO, IVec2::new(1, 0), IVec2::new(0, 1)])
        );
    }

    #[test]
    fn neighbors_without_a_mesh_are_not_reported() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        // 区块 (1, 0) 的最东边一列，东边的区块 (2, 0) 在最外一圈，没有网格。
        assert_eq!(
            world.set_block(IVec3::new(31, DEEP, 5), Block::Air),
            Some((Block::Stone, vec![IVec2::new(1, 0)]))
        );
    }

    #[test]
    fn blocks_outside_the_height_range_or_the_meshed_area_cannot_be_set() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        assert_eq!(world.set_block(IVec3::new(0, 128, 0), Block::Stone), None);
        assert_eq!(world.set_block(IVec3::new(0, -1, 0), Block::Stone), None);
        let ring = IVec3::new(32, DEEP, 0);
        assert_eq!(world.set_block(ring, Block::Air), None);
        let (chunk, local) = split_block_pos(ring);
        assert_eq!(world.chunks[&chunk].get(local), Block::Stone);
    }

    /// spec M4 的验收："在区块边界处挖和放，两边区块的网格都能正确更新"。
    #[test]
    fn digging_on_a_chunk_border_updates_both_meshes() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        let (center, west) = (IVec2::ZERO, IVec2::new(-1, 0));
        let before = (faces(&world, center), faces(&world, west));
        // 挖掉区块 (0, 0) 最西边一列地下深处的一块石头：自己区块里露出 5 个面（上、下、南、北、东），
        // 西边的邻居露出 1 个面（它朝 +X 的那一面）。
        let (_, dirty) = world.set_block(IVec3::new(0, DEEP, 7), Block::Air).unwrap();
        for pos in dirty {
            assert_eq!(faces(&world, pos), brute_force_faces(&world, pos), "{pos}");
        }
        assert_eq!(faces(&world, center), before.0 + 5);
        assert_eq!(faces(&world, west), before.1 + 1);
    }

    #[test]
    fn the_highest_solid_block_counts_anything_that_is_not_air() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, 120, 0), Block::Planks);
        assert_eq!(world.highest_solid(0, 0), Some(120));
        assert_eq!(world.highest_solid(1000, 0), None);
    }

    /// 加载时按世界自己的种子生成：区块卸载以后再生成，才是原来的地形。
    #[test]
    fn chunks_are_generated_with_the_world_seed() {
        let seed = 7;
        let world = World::generate(seed, IVec2::ZERO, 1);
        assert_eq!(world.seed(), seed);
        for pos in chunks_in_radius(IVec2::ZERO, 2) {
            assert!(world.chunks[&pos] == generate_chunk(seed, pos), "{pos}");
        }
    }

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

    /// 区块 (1, 0) 最东边挖一个洞，这时区块 (2, 0) 还没有网格。之后建它的网格，要按挖过以后的数据建：
    /// 洞深埋在地下、四周都是石头，它的东侧壁是区块 (2, 0) 的一个面，比没挖过时正好多 1 个。
    #[test]
    fn a_chunk_meshed_after_an_edit_next_to_it_shows_the_edit() {
        let hole = IVec3::new(31, DEEP, 7); // 区块 (1, 0) 最东边一列
        let east = IVec2::new(2, 0);
        // 有网格的是 x 方向的区块 -1..=1；区块 (2, 0) 只有数据。
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        world.set_block(hole, Block::Air).unwrap();
        let changes = loader::load_around(&mut world, IVec2::new(1, 0), 1, usize::MAX);
        assert!(changes.meshed.contains(&east));
        assert_eq!(world.block(hole), Some(Block::Air));
        let untouched = World::generate(SEED, IVec2::new(1, 0), 1);
        assert_eq!(faces(&world, east), faces(&untouched, east) + 1);
        assert_eq!(faces(&world, east), brute_force_faces(&world, east));
    }

    #[test]
    fn a_border_edit_still_shows_on_both_sides_after_walking_away_and_back() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        let border = IVec3::new(0, DEEP, 7); // 区块 (0, 0) 最西边一列，挨着区块 (-1, 0)
        world.set_block(border, Block::Air).unwrap();
        let sides = [IVec2::ZERO, IVec2::new(-1, 0)];
        let expected = sides.map(|pos| faces(&world, pos));
        loader::load_around(&mut world, IVec2::new(20, 0), 1, usize::MAX);
        assert!(sides.iter().all(|&pos| !world.has_data(pos)));
        loader::load_around(&mut world, IVec2::ZERO, 1, usize::MAX);
        assert_eq!(world.block(border), Some(Block::Air));
        assert_eq!(sides.map(|pos| faces(&world, pos)), expected);
    }

    /// 区块 `pos` 的网格里有几个面（每个面 2 个三角形、6 个索引）。
    fn faces(world: &World, pos: IVec2) -> usize {
        world.mesh(pos).unwrap().1.len() / 6
    }

    /// 数一个区块里看得见的面：每个面挨着的那一格，用世界坐标到 `world.chunks` 里直接查。
    fn brute_force_faces(world: &World, chunk_pos: IVec2) -> usize {
        let chunk = &world.chunks[&chunk_pos];
        let origin = chunk_origin(chunk_pos);
        let mut faces = 0;
        for y in 0..CHUNK_HEIGHT {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let local = IVec3::new(x, y, z);
                    if chunk.get(local) == Block::Air {
                        continue;
                    }
                    for face in Face::ALL {
                        let neighbor = origin + local + face.normal();
                        let visible = if neighbor.y < 0 {
                            false
                        } else if neighbor.y >= CHUNK_HEIGHT {
                            true
                        } else {
                            let (pos, local) = split_block_pos(neighbor);
                            world.chunks[&pos].get(local).is_transparent()
                        };
                        faces += usize::from(visible);
                    }
                }
            }
        }
        faces
    }
}
