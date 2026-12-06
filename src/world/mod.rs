//! 世界：方块数据和由方块数据生成的网格。
//!
//! `World` 按区块坐标存放所有已经生成的区块，并给网格生成器拼好它要的 3×3 邻居。

pub mod block;
pub mod chunk;
pub mod mesher;
pub mod noise;
pub mod terrain;

use std::collections::HashMap;

use glam::IVec2;

use crate::world::chunk::Chunk;
use crate::world::mesher::neighbor_index;
use crate::world::terrain::generate_chunk;

/// 渲染距离 R：以相机所在的区块为中心，画 (2R + 1)² 个区块。R = 8 时是 17 × 17 = 289 个。
pub const RENDER_DISTANCE: i32 = 8;

/// 以 `center` 为中心、边长 2·radius + 1 的正方形里的所有区块坐标。
///
/// 半径按正方形算，不按圆：区块本来就是方格，正方形最简单，spec 里的 (2R + 1)² 说的就是它。
pub fn chunks_in_radius(center: IVec2, radius: i32) -> impl Iterator<Item = IVec2> {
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
    pub fn neighborhood(&self, chunk_pos: IVec2) -> Option<[&Chunk; 9]> {
        // 先全部填成中间的区块，再把 9 个位置（包括中间）逐个换成对应的区块。
        let mut chunks = [self.chunks.get(&chunk_pos)?; 9];
        for offset in chunks_in_radius(IVec2::ZERO, 1) {
            chunks[neighbor_index(offset)] = self.chunks.get(&(chunk_pos + offset))?;
        }
        Some(chunks)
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
