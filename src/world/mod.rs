//! 世界：方块数据和由方块数据生成的网格。
//!
//! `World` 按区块坐标存放所有已经生成的区块，并给网格生成器拼好它要的 3×3 邻居；
//! 也负责按世界坐标读写方块，改了方块以后告诉调用方哪些区块的网格要重建。

pub mod block;
pub mod chunk;
pub mod mesher;
pub mod noise;
pub mod terrain;

use std::collections::HashMap;

use glam::{IVec2, IVec3};

use crate::world::block::{Block, Face};
use crate::world::chunk::{CHUNK_HEIGHT, Chunk, split_block_pos};
use crate::world::mesher::{Vertex, mesh_chunk, neighbor_index};
use crate::world::terrain::generate_chunk;

/// 渲染距离 R：以相机所在的区块为中心，画 (2R + 1)² 个区块。R = 8 时是 17 × 17 = 289 个。
pub const RENDER_DISTANCE: i32 = 8;

/// 以 `center` 为中心、边长 2·radius + 1 的正方形里的所有区块坐标。
///
/// 半径按正方形算，不按圆：区块本来就是方格，正方形最简单，spec 里的 (2R + 1)² 说的就是它。
fn chunks_in_radius(center: IVec2, radius: i32) -> impl Iterator<Item = IVec2> {
    (-radius..=radius)
        .flat_map(move |dz| (-radius..=radius).map(move |dx| center + IVec2::new(dx, dz)))
}

/// 已经生成好的方块数据，按区块坐标存放。
pub struct World {
    chunks: HashMap<IVec2, Chunk>,
}

impl World {
    /// 生成以 `center` 为中心、半径 `render_distance + 1` 的全部区块数据。
    ///
    /// 为什么数据要比网格多一圈：区块边上的面挨着邻居区块里的方块，生成网格时要看邻居。
    /// 最外面那一圈只当邻居用、不画，这样要画的每个区块，3×3 邻居都是齐的。
    pub fn generate(seed: u32, center: IVec2, render_distance: i32) -> World {
        let chunks = chunks_in_radius(center, render_distance + 1)
            .map(|pos| (pos, generate_chunk(seed, pos)))
            .collect();
        World { chunks }
    }

    /// 一共有多少个区块的数据。
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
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

    /// `chunk_pos` 这个区块有没有网格：3×3 个区块都有数据，才生成得了它的网格。
    ///
    /// 最外一圈缺邻居，只有数据、没有网格，当作"没加载"：它只是给网格生成器当邻居用的，
    /// 画面上看不见。如果它也能选中、能改，飞到世界边上时就会选中、挖掉看不见的方块。
    ///
    /// 这也正是 spec 里"玩家所在区块和它的 3×3 邻居加载完了"的条件（见 `player::update`）。
    pub fn is_meshed(&self, chunk_pos: IVec2) -> bool {
        self.neighborhood(chunk_pos).is_some()
    }

    /// 这一列最高的实心方块的 y。这一列没加载或者全是空气时返回 `None`。
    pub fn highest_solid(&self, x: i32, z: i32) -> Option<i32> {
        (0..CHUNK_HEIGHT)
            .rev()
            .find(|&y| self.block(IVec3::new(x, y, z)).is_some_and(Block::is_solid))
    }

    /// 所有有网格的区块。
    pub fn meshed_chunks(&self) -> impl Iterator<Item = IVec2> {
        self.chunks
            .keys()
            .copied()
            .filter(|&pos| self.is_meshed(pos))
    }

    /// 生成 `chunk_pos` 这个区块的网格。没有网格的区块（最外一圈、没生成的）返回 `None`。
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
        let faces = |world: &World, pos: IVec2| world.mesh(pos).unwrap().1.len() / 6;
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
