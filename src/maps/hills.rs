//! `hills`：原来的世界（M12a 以前只有它）。种子 2026 的噪声山地，出生点 (0, 0)，
//! 怪物到处乱出。不加 `--map` 时就是它，和以前一模一样。

use glam::IVec2;

use crate::maps::{Builder, Map};
use crate::mobs::Monsters;
use crate::world::Terrain;

pub const ID: &str = "hills";
/// 原来写在 main.rs 里的世界种子。
const SEED: u32 = 2026;

pub fn build() -> Map {
    with_seed(SEED)
}

/// 同样的山地，换一个种子（测试里用来造不同的世界）。
pub fn with_seed(seed: u32) -> Map {
    Map::new(
        ID,
        "Hills",
        "The rolling hills you know. Monsters roam everywhere.",
        1,
        IVec2::ZERO,
        Monsters::hills(),
        Builder::new(seed, Terrain::Hills),
    )
}
