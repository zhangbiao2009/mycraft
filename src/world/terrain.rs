//! 地形生成。M2 只有一块平地；M3 换成用噪声生成的起伏地形。

use glam::IVec3;

use crate::world::block::Block;
use crate::world::chunk::{CHUNK_SIZE, Chunk};

/// 平地最上面那层草的高度。草下面是 3 层土，再往下全是石头，正好占满区块的下面一半。
const FLAT_GRASS_Y: i32 = 63;
/// 草下面有几层土。
const DIRT_LAYERS: i32 = 3;

/// 一块平地：y 0–59 石头，60–62 土，63 草，再往上是空气。
pub fn flat_chunk() -> Chunk {
    let mut chunk = Chunk::new();
    for y in 0..=FLAT_GRASS_Y {
        let block = if y == FLAT_GRASS_Y {
            Block::Grass
        } else if y >= FLAT_GRASS_Y - DIRT_LAYERS {
            Block::Dirt
        } else {
            Block::Stone
        };
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                chunk.set(IVec3::new(x, y, z), block);
            }
        }
    }
    chunk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::CHUNK_HEIGHT;

    #[test]
    fn flat_chunk_is_stone_then_three_dirt_then_one_grass() {
        let chunk = flat_chunk();
        for x in 0..CHUNK_SIZE {
            for z in 0..CHUNK_SIZE {
                for y in 0..CHUNK_HEIGHT {
                    let expected = match y {
                        0..=59 => Block::Stone,
                        60..=62 => Block::Dirt,
                        63 => Block::Grass,
                        _ => Block::Air,
                    };
                    assert_eq!(chunk.get(IVec3::new(x, y, z)), expected, "({x}, {y}, {z})");
                }
            }
        }
    }
}
