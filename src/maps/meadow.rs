//! `meadow`：没有怪物的草地，大家一起盖东西。平地上稀稀拉拉地长着树，出生点周围空着。

use glam::IVec2;

use crate::hash::hash;
use crate::maps::{Builder, Map};
use crate::mobs::Monsters;
use crate::world::Terrain;
use crate::world::terrain::trunk_height;

pub const ID: &str = "meadow";
const SEED: u32 = 13;
/// 树长在出生点周围 x、z 都在 -96..=96 的这一大片里（再远就是光秃秃的草地）。
const REACH: i32 = 96;
/// 大约每 60 列一棵树：和地形种树一样，用（种子 ^ 盐，x，z）的哈希挑列，结果每次都一样。
const TREE_CHANCE: u32 = 60;
const TREE_SALT: u32 = 0x6d65_6164;
/// 出生点周围这么多格以内不长树：一进来不撞树。
const CLEAR: i32 = 6;
/// 两棵树的树干至少隔这么多格以外：不然树冠挤在一起，像一团。
const GAP: i32 = 2;

pub fn build() -> Map {
    let mut builder = Builder::new(SEED, Terrain::Flat { height: 60 });
    let mut trunks: Vec<IVec2> = Vec::new();
    for z in -REACH..=REACH {
        for x in -REACH..=REACH {
            // 树干 4–6 格，和地形里的树一样从哈希里取。
            let Some(trunk) = trunk_height(hash(SEED ^ TREE_SALT, x, z), TREE_CHANCE) else {
                continue;
            };
            let near_spawn = x.abs().max(z.abs()) <= CLEAR;
            if near_spawn {
                continue;
            }
            let here = IVec2::new(x, z);
            if trunks
                .iter()
                .any(|t| (*t - here).abs().max_element() <= GAP)
            {
                continue;
            }
            trunks.push(here);
            builder.tree(x, z, trunk);
        }
    }
    Map::new(
        ID,
        "Meadow",
        "A quiet meadow with no monsters - build together.",
        1,
        IVec2::ZERO,
        Monsters::none(),
        builder,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::Probe;
    use crate::world::block::Block;
    use glam::IVec3;

    /// 没有怪物；出生点周围 6 格以内没有树干，出生点站在草上。
    #[test]
    fn no_monsters_and_a_clear_spawn() {
        let map = build();
        let probe = Probe::new(&map);
        assert_eq!(map.monsters, Monsters::none());
        assert_eq!(
            (map.id, map.land.seed, map.land.spawn),
            ("meadow", 13, IVec2::ZERO)
        );
        assert_eq!(probe.top(0, 0), 60);
        assert_eq!(probe.block(IVec3::new(0, 60, 0)), Block::Grass);
        for z in -6..=6 {
            for x in -6..=6 {
                assert_ne!(probe.block(IVec3::new(x, 61, z)), Block::Wood, "({x}, {z})");
            }
        }
    }

    /// 树长在草上，树干 4–6 格高；大约每 60 列一棵；两棵树的树干至少隔 3 格（不挤在一起）。
    #[test]
    fn trees_stand_on_grass() {
        let map = build();
        let probe = Probe::new(&map);
        let mut trunks = Vec::new();
        for z in -96..=96 {
            for x in -96..=96 {
                if probe.block(IVec3::new(x, 61, z)) != Block::Wood {
                    continue;
                }
                assert_eq!(
                    probe.block(IVec3::new(x, 60, z)),
                    Block::Grass,
                    "({x}, {z})"
                );
                let trunk = (61..).take_while(|&y| probe.block(IVec3::new(x, y, z)) == Block::Wood);
                let trunk = trunk.count();
                assert!((4..=6).contains(&trunk), "trunk of {trunk} at ({x}, {z})");
                trunks.push(IVec2::new(x, z));
            }
        }
        // 193 × 193 列，每 60 列一棵大约 620 棵；隔开以后少一些。
        assert!(
            (300..=650).contains(&trunks.len()),
            "{} trees",
            trunks.len()
        );
        for (i, a) in trunks.iter().enumerate() {
            for b in &trunks[i + 1..] {
                let gap = (*a - *b).abs().max_element();
                assert!(gap > 2, "trees at {a} and {b}");
            }
        }
    }
}
