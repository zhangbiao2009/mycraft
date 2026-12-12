//! 一张地图的地面：种子、地形、出生的那一列、摆上去的方块（结构整理第 3 批从 maps/mod.rs 分出来）。
//! 世界只拿着这一份（`World::land`），不拿整张地图：名字、目标、怪物是地图的事（见 maps/mod.rs）。
//!
//! ## 区块怎么生成
//!
//! ```text
//!  地图开始时算一次（`Map::new`）：Builder 里摆好的每一格 ──按区块分好──→ placed[区块坐标] = [(区块内坐标, 方块)…]
//!
//!  生成一个区块（主线程或者后台线程）：
//!    地形（山地的噪声 / 平地）──→ 再把 placed[这个区块] 摆上去（盖住地形，摆空气就是挖掉）
//! ```
//!
//! 每个区块只拿自己的那份，所以先生成哪个区块都一样，跨区块的城墙也不会断开。
//! 地面放在 `Arc` 里，后台线程生成区块时只克隆指针。

use std::collections::HashMap;

use glam::{IVec2, IVec3};

use super::block::Block;
use super::chunk::Chunk;
use super::terrain;

/// 地形：原来的噪声山地，或者一马平川。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Terrain {
    /// 原来的地形：噪声算高度，40–90 格，有树（见 world/terrain.rs）。
    Hills,
    /// 平地：每一列的地面都在 `height`，分层和山地一样，不长树。
    Flat { height: i32 },
}

impl Terrain {
    /// 种子是 `seed` 时，(x, z) 这一列地面最上面那格的 y（不算地图摆上去的方块）。
    pub fn surface_height(self, seed: u32, x: i32, z: i32) -> i32 {
        match self {
            Terrain::Hills => terrain::surface_height(seed, x, z),
            Terrain::Flat { height } => height,
        }
    }
}

/// 摆上去的方块按区块分好：区块坐标 → [(区块内坐标, 方块)]。
pub(crate) type Placed = HashMap<IVec2, Vec<(IVec3, Block)>>;

/// 一张地图的地面。开始时由地图做出来（`Map::new`），之后不再变。
pub struct Land {
    /// 地形噪声和怪物的随机数都用它。
    pub seed: u32,
    pub terrain: Terrain,
    /// 出生、复活的那一列 (x, z)：站在这一列最高的方块上面、这一格的中心。
    pub spawn: IVec2,
    /// 摆上去的方块，按区块分好（见 `Placed`）。
    placed: Placed,
}

impl Land {
    pub fn new(seed: u32, terrain: Terrain, spawn: IVec2, placed: Placed) -> Land {
        Land {
            seed,
            terrain,
            spawn,
            placed,
        }
    }

    /// 生成一个区块：先按地形填，再把落在这个区块里的方块摆上去（见模块注释）。
    /// 纯函数，在后台线程上跑。
    pub fn generate_chunk(&self, chunk_pos: IVec2) -> Chunk {
        let mut chunk = match self.terrain {
            Terrain::Hills => terrain::generate_chunk(self.seed, chunk_pos),
            Terrain::Flat { height } => terrain::flat_chunk(height),
        };
        for &(local, block) in self.placed.get(&chunk_pos).into_iter().flatten() {
            chunk.set(local, block);
        }
        chunk
    }
}
