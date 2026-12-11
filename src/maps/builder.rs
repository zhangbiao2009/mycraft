//! 做地图用的工具（M12a）：在世界坐标里摆方块、填长方体、种树，问地形在某一列有多高。
//!
//! 地图文件只用它，不直接碰区块：摆好以后 `finish` 一次按区块分好（见 maps/mod.rs）。
//! 同一格摆两次，后摆的算数；摆空气就是把地形挖掉。

use std::collections::HashMap;

use glam::{IVec2, IVec3};

use crate::maps::Terrain;
use crate::world::block::Block;
use crate::world::chunk::{CHUNK_HEIGHT, split_block_pos};
use crate::world::terrain::tree_blocks;

/// 摆上去的方块按区块分好：区块坐标 → [(区块内坐标, 方块)]。
pub(super) type Placed = HashMap<IVec2, Vec<(IVec3, Block)>>;

/// 正在做的一张地图：种子、地形，和摆上去的方块（世界坐标 → 方块）。
pub struct Builder {
    seed: u32,
    terrain: Terrain,
    blocks: HashMap<IVec3, Block>,
}

impl Builder {
    pub fn new(seed: u32, terrain: Terrain) -> Builder {
        Builder {
            seed,
            terrain,
            blocks: HashMap::new(),
        }
    }

    /// (x, z) 这一列地形的地面高度（最上面那格的 y），不算已经摆上去的方块。
    pub fn ground(&self, x: i32, z: i32) -> i32 {
        self.terrain.surface_height(self.seed, x, z)
    }

    /// 在 `pos` 摆一格 `block`。y 不在 0..128 里时不摆：世界里没有那里。
    pub fn set(&mut self, pos: IVec3, block: Block) {
        if (0..CHUNK_HEIGHT).contains(&pos.y) {
            self.blocks.insert(pos, block);
        }
    }

    /// 把 `a` 和 `b` 两个角之间的长方体（两头都包括，角按什么顺序给都行）全摆成 `block`。
    pub fn fill(&mut self, a: IVec3, b: IVec3, block: Block) {
        let (lo, hi) = (a.min(b), a.max(b));
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    self.set(IVec3::new(x, y, z), block);
                }
            }
        }
    }

    /// 一圈方墙：x、z 都在 `-half..=half` 里、并且 x 或 z 正好是 ±`half` 的那些列，
    /// 从 `bottom` 摆到 `top`（两头都包括）全是 `block`。两面东西走向（z = ±half）、
    /// 两面南北走向（x = ±half），四个角两边都盖到。
    pub fn ring(&mut self, half: i32, bottom: i32, top: i32, block: Block) {
        for side in [-half, half] {
            self.fill(
                IVec3::new(-half, bottom, side),
                IVec3::new(half, top, side),
                block,
            );
            self.fill(
                IVec3::new(side, bottom, -half),
                IVec3::new(side, top, half),
                block,
            );
        }
    }

    /// 在 (x, z) 这一列的地面上种一棵树干 `trunk` 格高的树，和地形里的树一个样子
    /// （见 `terrain::tree_blocks`）。树叶不盖掉已经摆上去的方块（比如旁边那棵树的树干）。
    pub fn tree(&mut self, x: i32, z: i32, trunk: i32) {
        let ground = IVec3::new(x, self.ground(x, z), z);
        for (pos, block) in tree_blocks(ground, trunk) {
            if block == Block::Wood || !self.blocks.contains_key(&pos) {
                self.set(pos, block);
            }
        }
    }

    /// 做完了：交出种子、地形，和按区块分好的方块（区块坐标 → [(区块内坐标, 方块)]）。
    pub(super) fn finish(self) -> (u32, Terrain, Placed) {
        let mut placed = Placed::new();
        for (pos, block) in self.blocks {
            let (chunk_pos, local) = split_block_pos(pos);
            placed.entry(chunk_pos).or_default().push((local, block));
        }
        (self.seed, self.terrain, placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::terrain;

    fn flat() -> Builder {
        Builder::new(1, Terrain::Flat { height: 60 })
    }

    /// 长方体的两个角按什么顺序给都一样，两头都包括。
    #[test]
    fn fill_takes_corners_in_any_order() {
        let (a, b) = (IVec3::new(2, 62, -1), IVec3::new(-1, 61, 1));
        let mut forward = flat();
        forward.fill(a, b, Block::Stone);
        let mut backward = flat();
        backward.fill(b, a, Block::Stone);
        assert_eq!(forward.blocks, backward.blocks);
        assert_eq!(forward.blocks.len(), 4 * 2 * 3);
        assert_eq!(
            forward.blocks.get(&IVec3::new(-1, 61, -1)),
            Some(&Block::Stone)
        );
        assert_eq!(
            forward.blocks.get(&IVec3::new(2, 62, 1)),
            Some(&Block::Stone)
        );
    }

    /// y 不在 0..128 里的格子不摆（世界里没有那里）；后摆的盖掉先摆的。
    #[test]
    fn set_outside_the_height_range_is_ignored() {
        let mut builder = flat();
        builder.set(IVec3::new(0, -1, 0), Block::Stone);
        builder.set(IVec3::new(0, 128, 0), Block::Stone);
        assert!(builder.blocks.is_empty());
        builder.set(IVec3::new(0, 127, 0), Block::Stone);
        builder.set(IVec3::new(0, 127, 0), Block::Planks);
        assert_eq!(
            builder.blocks.get(&IVec3::new(0, 127, 0)),
            Some(&Block::Planks)
        );
    }

    /// `ground` 是地形本身的高度：山地按噪声，平地处处一样。
    #[test]
    fn ground_is_the_terrain_surface() {
        let hills = Builder::new(2026, Terrain::Hills);
        for (x, z) in [(0, 0), (-37, 12), (90, -200)] {
            assert_eq!(hills.ground(x, z), terrain::surface_height(2026, x, z));
        }
        assert_eq!(flat().ground(-500, 77), 60);
    }

    /// 一圈方墙：四条边都摆上，四个角也有，中间和外面都不摆。
    #[test]
    fn a_ring_is_the_edge_of_the_square() {
        let mut builder = flat();
        builder.ring(2, 61, 62, Block::Stone);
        // 5 × 5 的边上有 16 列，每列 2 格高。
        assert_eq!(builder.blocks.len(), 16 * 2);
        for pos in [
            IVec3::new(-2, 61, -2),
            IVec3::new(2, 62, 2),
            IVec3::new(0, 61, 2),
            IVec3::new(-2, 62, 1),
        ] {
            assert_eq!(builder.blocks.get(&pos), Some(&Block::Stone), "{pos}");
        }
        for pos in [
            IVec3::new(0, 61, 0),
            IVec3::new(1, 61, 1),
            IVec3::new(3, 61, 0),
            IVec3::new(2, 63, 2),
        ] {
            assert_eq!(builder.blocks.get(&pos), None, "{pos}");
        }
    }

    /// 树站在地面上：树干从地面上一格起，树冠在树干顶上。
    #[test]
    fn a_tree_stands_on_the_ground() {
        let mut builder = flat();
        builder.tree(3, -4, 5);
        for y in 61..=65 {
            assert_eq!(
                builder.blocks.get(&IVec3::new(3, y, -4)),
                Some(&Block::Wood),
                "y = {y}"
            );
        }
        assert_eq!(
            builder.blocks.get(&IVec3::new(3, 66, -4)),
            Some(&Block::Leaves)
        );
        assert_eq!(
            builder.blocks.get(&IVec3::new(5, 64, -4)),
            Some(&Block::Leaves)
        );
        assert_eq!(builder.blocks.get(&IVec3::new(3, 60, -4)), None);
    }
}
