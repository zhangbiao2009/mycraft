//! `arena`：三个人一起打怪。平地中间一个方形的竞技场：沙地，四周一圈 5 格高的硬石墙，
//! 四个角各一个刷怪点（两个出泥巴人、一个出火药桶、一个出紫蘑菇），用四根硬石柱子标出来。
//! 出生点在正中间的木板上。不乱出怪。
//!
//! ```text
//!  z = -25  ┌──────────────────────────┐   ┌─┐ 硬石墙（max(|x|, |z|) == 25）
//!           │ 泥巴人               火药桶 │   ● 刷怪点 (±14, ±14)
//!           │   ●                    ●   │   ▪ 出生点的木板（-1..=1）
//!           │                            │
//!           │            ▪               │
//!           │                            │
//!           │   ●                    ●   │
//!           │ 紫蘑菇               泥巴人 │
//!  z = 25   └──────────────────────────┘
//!         x = -25                      x = 25
//! ```

use glam::{IVec2, IVec3};

use crate::goal::Goal;
use crate::maps::{Builder, Map, Monsters, Nest, Terrain, Weights, mark_nest};
use crate::mobs::MobKind;
use crate::world::block::Block;

pub const ID: &str = "arena";
const SEED: u32 = 7;
/// 平地的地面（最上面那格）在这个高度，脚站在它上面一格。
const GROUND: i32 = 60;
/// 墙在 max(|x|, |z|) == `WALL` 这一圈：里面的沙地是 -24..=24。
const WALL: i32 = 25;
/// 墙从地面以下 5 格（火药桶炸出的坑钻不过去）到地面以上 5 格（跳不过去）。
const WALL_BOTTOM: i32 = GROUND - 5;
const WALL_TOP: i32 = GROUND + 5;
/// 四个角的刷怪点在 (±14, ±14)：离出生点 20 格，离墙 11 格。
const NEST: i32 = 14;
/// 人在刷怪点 40 格以内它就醒着，它出的怪也从 40 格开始追：站在竞技场里哪儿都够得着。
const WAKE: f32 = 40.0;
/// 有人复活时只清掉出生点 6 格以内的怪：别把队友正在打的怪全清掉。
const RESPAWN_CLEAR: f32 = 6.0;

pub fn build() -> Map {
    let mut builder = Builder::new(SEED, Terrain::Flat { height: GROUND });
    let inside = WALL - 1;
    builder.fill(
        IVec3::new(-inside, GROUND, -inside),
        IVec3::new(inside, GROUND, inside),
        Block::Sand,
    );
    // 四面墙：两面东西走向（z = ±25），两面南北走向（x = ±25），四个角两边都盖到。
    for side in [-WALL, WALL] {
        let (bottom, top) = (WALL_BOTTOM, WALL_TOP);
        builder.fill(
            IVec3::new(-WALL, bottom, side),
            IVec3::new(WALL, top, side),
            Block::Hardstone,
        );
        builder.fill(
            IVec3::new(side, bottom, -WALL),
            IVec3::new(side, top, WALL),
            Block::Hardstone,
        );
    }
    // 出生点的木板：一眼看出中间在哪。
    builder.fill(
        IVec3::new(-1, GROUND, -1),
        IVec3::new(1, GROUND, 1),
        Block::Planks,
    );

    let nest = |x, z, kind, max_alive, every| Nest {
        column: IVec2::new(x, z),
        weights: Weights::only(kind),
        max_alive,
        every,
        wake: WAKE,
    };
    let nests = vec![
        nest(-NEST, -NEST, MobKind::Mudling, 3, 5.0),
        nest(NEST, NEST, MobKind::Mudling, 3, 5.0),
        nest(NEST, -NEST, MobKind::Keg, 2, 8.0),
        nest(-NEST, NEST, MobKind::Mushroom, 2, 8.0),
    ];
    for nest in &nests {
        mark_nest(&mut builder, nest.column);
    }

    // 目标（M12d）：大家一起打倒 30 个怪物。
    Map::new(
        ID,
        "Arena",
        "A walled arena. Monsters pour out of four corner pens - defeat 30 of them together.",
        1,
        IVec2::ZERO,
        Monsters {
            roaming: None,
            nests,
            respawn_clear: RESPAWN_CLEAR,
        },
        builder,
    )
    .with_goal(Goal::Defeat(30))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::Probe;

    /// 墙一圈都是硬石：地面以上 61..=65 每一格，地面以下也有（炸出的坑钻不过去）。
    #[test]
    fn the_arena_wall_is_unbreakable_and_closed() {
        let map = build();
        let probe = Probe::new(&map);
        for i in -25..=25 {
            for (x, z) in [(i, -25), (i, 25), (-25, i), (25, i)] {
                for y in 55..=65 {
                    let pos = IVec3::new(x, y, z);
                    assert_eq!(probe.block(pos), Block::Hardstone, "{pos}");
                }
                assert_eq!(probe.block(IVec3::new(x, 66, z)), Block::Air);
            }
        }
    }

    /// 出生点在正中间的木板上；别处的地面是沙子。
    #[test]
    fn the_spawn_is_inside_on_the_pad() {
        let map = build();
        let probe = Probe::new(&map);
        assert_eq!(map.spawn, IVec2::ZERO);
        assert_eq!(probe.top(0, 0), 60);
        for (x, z) in [(0, 0), (-1, -1), (1, 1)] {
            assert_eq!(probe.block(IVec3::new(x, 60, z)), Block::Planks);
        }
        for (x, z) in [(2, 0), (10, -10), (-24, 24)] {
            assert_eq!(probe.block(IVec3::new(x, 60, z)), Block::Sand);
        }
    }

    /// 四个角的刷怪点：位置、出什么怪、最多几个、多快，周围四根硬石柱子，刷怪点那一列是空的沙地。
    #[test]
    fn four_nests_in_the_corners_with_the_right_monsters() {
        let map = build();
        let probe = Probe::new(&map);
        let expected = [
            (IVec2::new(-14, -14), MobKind::Mudling, 3, 5.0),
            (IVec2::new(14, 14), MobKind::Mudling, 3, 5.0),
            (IVec2::new(14, -14), MobKind::Keg, 2, 8.0),
            (IVec2::new(-14, 14), MobKind::Mushroom, 2, 8.0),
        ];
        assert_eq!(map.monsters.nests.len(), expected.len());
        for (nest, (column, kind, max_alive, every)) in map.monsters.nests.iter().zip(expected) {
            assert_eq!(
                *nest,
                Nest {
                    column,
                    weights: Weights::only(kind),
                    max_alive,
                    every,
                    wake: 40.0,
                }
            );
            assert_eq!(probe.top(column.x, column.y), 60);
            assert_eq!(probe.block(IVec3::new(column.x, 60, column.y)), Block::Sand);
            for (dx, dz) in [(-2, -2), (-2, 2), (2, -2), (2, 2)] {
                for y in 61..=63 {
                    let pos = IVec3::new(column.x + dx, y, column.y + dz);
                    assert_eq!(probe.block(pos), Block::Hardstone, "{pos}");
                }
            }
        }
    }

    /// 不乱出怪；复活只清 6 格（别把队友正在打的怪清掉）。
    #[test]
    fn no_roaming_monsters() {
        let map = build();
        assert_eq!(map.monsters.roaming, None);
        assert_eq!(map.monsters.respawn_clear, 6.0);
        assert_eq!((map.id, map.seed), ("arena", 7));
    }
}
