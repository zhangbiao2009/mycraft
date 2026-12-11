//! `castle`：守城。平地中间一座石头城堡，城外东南西北的小树林里各一个刷怪点，出生点在院子里。
//! 不乱出怪。
//!
//! ```text
//!  侧面（从东往西看北墙）：
//!
//!  y 66   ▀ ▀ ▀        城垛：(x + z) 是双数的格子
//!  y 61–65 █           墙：一格厚的普通石头（max(|x|, |z|) == 12）
//!  y 64     ═          走道：木板（max(|x|, |z|) == 11），站在上面脚在 65、眼睛在 66.62，
//!                      比墙顶（66）高，能往外射箭
//!  y 60  ──┴──         地面
//!         墙外 │ 墙里
//! ```
//!
//! - 刷怪点：北边出火药桶，东边泥巴人和火药桶各一半，南边（门洞正南）出泥巴人，西边出紫蘑菇；
//! - 墙只有一格厚：有人在院子里贴着墙站时，墙外的火药桶够得着他（点引信是 3 格），会把墙炸出洞，要自己补；
//! - 南墙正中间一个门洞（x -1..=1，3 格高）。怪不寻路，朝着人直着走：南边刷怪点出的泥巴人
//!   正对着门洞，人在院子里时它们穿过门洞进来，门洞就是近身打的地方；别处来的就堵在墙外。
//!   门洞上面的走道还在，人照样能在上面走一圈；
//! - 走道上射不到贴着墙根的怪：视线要从墙顶上过去，墙外大约 8 格以内看不见墙根。
//!   想打它们，就从城垛的空当跳上墙头往下看（小心掉下去），或者从门洞出去打；
//! - 楼梯：北边在 z = -10 往东一级一级升到走道（x 2..=5），南边在 z = 10 往西（x -2..=-5）。

use glam::{IVec2, IVec3};

use crate::goal::Goal;
use crate::maps::{Builder, Map, Monsters, Nest, Terrain, Weights, mark_nest};
use crate::mobs::MobKind;
use crate::world::block::Block;

pub const ID: &str = "castle";
const SEED: u32 = 11;
/// 平地的地面（最上面那格）在这个高度，脚站在它上面一格。
const GROUND: i32 = 60;
/// 墙在 max(|x|, |z|) == `WALL` 这一圈，地面以上 5 格高（61..=65），上面一层是城垛。
const WALL: i32 = 12;
const WALL_TOP: i32 = GROUND + 5;
/// 走道在墙里面贴着墙那一圈，比墙顶低一格：站在上面脚在 65，眼睛露出墙头。
const WALKWAY: i32 = WALL_TOP - 1;
/// 刷怪点离城堡中心 26 格：在墙外 14 格的小树林里。
const NEST: i32 = 26;
/// 人在刷怪点 60 格以内它就醒着，它出的怪也从 60 格开始追：在院子里、走道上哪儿都够得着。
const WAKE: f32 = 60.0;
/// 刷怪点四个斜角上隔 4 格各一棵树（树干 5 格），围成一片小树林。
const GROVE: i32 = 4;
const TRUNK: i32 = 5;
/// 有人复活时只清掉出生点 6 格以内的怪：别把队友正在打的怪全清掉。
const RESPAWN_CLEAR: f32 = 6.0;

pub fn build() -> Map {
    let mut builder = Builder::new(SEED, Terrain::Flat { height: GROUND });
    // 墙和走道：两面东西走向（z = ±12 / ±11），两面南北走向（x = ±12 / ±11）。
    for side in [-1, 1] {
        let (wall, walk) = (side * WALL, side * (WALL - 1));
        for (a, b) in [
            (
                IVec3::new(-WALL, GROUND + 1, wall),
                IVec3::new(WALL, WALL_TOP, wall),
            ),
            (
                IVec3::new(wall, GROUND + 1, -WALL),
                IVec3::new(wall, WALL_TOP, WALL),
            ),
        ] {
            builder.fill(a, b, Block::Stone);
        }
        let inner = WALL - 1;
        builder.fill(
            IVec3::new(-inner, WALKWAY, walk),
            IVec3::new(inner, WALKWAY, walk),
            Block::Planks,
        );
        builder.fill(
            IVec3::new(walk, WALKWAY, -inner),
            IVec3::new(walk, WALKWAY, inner),
            Block::Planks,
        );
    }
    // 城垛：墙顶上隔一格一个。
    for i in -WALL..=WALL {
        for (x, z) in [(i, -WALL), (i, WALL), (-WALL, i), (WALL, i)] {
            if (x + z) % 2 == 0 {
                builder.set(IVec3::new(x, WALL_TOP + 1, z), Block::Stone);
            }
        }
    }
    // 南墙正中间的门洞：3 格宽、3 格高，上面的墙和走道还在。
    builder.fill(
        IVec3::new(-1, GROUND + 1, WALL),
        IVec3::new(1, GROUND + 3, WALL),
        Block::Air,
    );
    // 楼梯：第 k 级是一根 k 格高的木板柱子，最上面一级（k = 4）和走道一样高、挨着走道。
    // 北边沿 z = -10 往东升，南边反过来沿 z = 10 往西升。
    for k in 1..=4 {
        for (x, z) in [(k + 1, -(WALL - 2)), (-k - 1, WALL - 2)] {
            builder.fill(
                IVec3::new(x, GROUND + 1, z),
                IVec3::new(x, GROUND + k, z),
                Block::Planks,
            );
        }
    }

    let mudlings_and_kegs = Weights {
        mudling: 1.0,
        keg: 1.0,
        mushroom: 0.0,
    };
    let nest = |x, z, weights, max_alive, every| Nest {
        column: IVec2::new(x, z),
        weights,
        max_alive,
        every,
        wake: WAKE,
    };
    let nests = vec![
        // 门洞正南出泥巴人：直着走过来正好穿过门洞，门洞就是近身打的地方。
        // 火药桶在北边：堵在北墙外，有人贴着北墙站才会把墙炸开。
        nest(0, -NEST, Weights::only(MobKind::Keg), 2, 8.0),
        nest(NEST, 0, mudlings_and_kegs, 3, 7.0),
        nest(0, NEST, Weights::only(MobKind::Mudling), 3, 6.0),
        nest(-NEST, 0, Weights::only(MobKind::Mushroom), 2, 8.0),
    ];
    for nest in &nests {
        mark_nest(&mut builder, nest.column);
        for (dx, dz) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            let (x, z) = (nest.column.x + dx * GROVE, nest.column.y + dz * GROVE);
            builder.tree(x, z, TRUNK);
        }
    }

    // 目标（M12d）：守住 5 分钟。
    Map::new(
        ID,
        "Castle",
        "Hold the stone castle for 5 minutes. Monsters march in from the woods - patch what the kegs blow open.",
        1,
        IVec2::ZERO,
        Monsters {
            roaming: None,
            nests,
            respawn_clear: RESPAWN_CLEAR,
        },
        builder,
    )
    .with_goal(Goal::Survive(5 * 60))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::Probe;
    use crate::player::EYE_HEIGHT;

    /// 墙是一格厚的普通石头，南墙正中间是 3 格宽、3 格高的门洞；门洞上面还有墙、还有走道。
    #[test]
    fn the_wall_is_stone_with_a_south_gate() {
        let map = build();
        let probe = Probe::new(&map);
        let gate = |x: i32, y: i32, z: i32| z == 12 && (-1..=1).contains(&x) && y <= 63;
        for i in -12..=12 {
            for (x, z) in [(i, -12), (i, 12), (-12, i), (12, i)] {
                for y in 61..=65 {
                    let expected = if gate(x, y, z) {
                        Block::Air
                    } else {
                        Block::Stone
                    };
                    assert_eq!(
                        probe.block(IVec3::new(x, y, z)),
                        expected,
                        "({x}, {y}, {z})"
                    );
                }
                let battlement = if (x + z) % 2 == 0 {
                    Block::Stone
                } else {
                    Block::Air
                };
                assert_eq!(
                    probe.block(IVec3::new(x, 66, z)),
                    battlement,
                    "({x}, 66, {z})"
                );
            }
        }
        // 走道一圈都在，门洞上面也有；走道下面是空的，人从门洞走得进来。
        for i in -11..=11 {
            for (x, z) in [(i, -11), (i, 11), (-11, i), (11, i)] {
                assert_eq!(
                    probe.block(IVec3::new(x, 64, z)),
                    Block::Planks,
                    "({x}, {z})"
                );
            }
        }
        for y in 61..=63 {
            assert_eq!(probe.block(IVec3::new(0, y, 11)), Block::Air);
        }
    }

    /// 两段楼梯：每一级最多高 1 格，头顶上有 2 格空，最后一级和走道一样高、挨着走道；
    /// 站在走道上眼睛比墙顶高。
    #[test]
    fn the_stairs_climb_to_the_walkway() {
        let map = build();
        let probe = Probe::new(&map);
        let north = [(1, -10), (2, -10), (3, -10), (4, -10), (5, -10), (5, -11)];
        let south = [(-1, 10), (-2, 10), (-3, 10), (-4, 10), (-5, 10), (-5, 11)];
        for path in [north, south] {
            let tops: Vec<i32> = path.iter().map(|&(x, z)| probe.top(x, z)).collect();
            assert_eq!(tops, [60, 61, 62, 63, 64, 64], "{path:?}");
            for &(x, z) in &path {
                let top = probe.top(x, z);
                assert_eq!(probe.block(IVec3::new(x, top + 1, z)), Block::Air);
                assert_eq!(probe.block(IVec3::new(x, top + 2, z)), Block::Air);
            }
            let (x, z) = path[5];
            assert_eq!(probe.block(IVec3::new(x, 64, z)), Block::Planks);
        }
        // 走道上脚在 65；墙顶（没有城垛的格子）最上面一格是 65，顶面在 66。
        let wall_top = probe.top(1, -12) + 1;
        assert!(65.0 + EYE_HEIGHT > wall_top as f32);
    }

    /// 四个刷怪点都在墙外的小树林里：位置、出什么怪、最多几个、多快；周围四根硬石柱子、四棵树。
    #[test]
    fn nests_are_outside_the_wall() {
        let map = build();
        let probe = Probe::new(&map);
        let mudlings_and_kegs = Weights {
            mudling: 1.0,
            keg: 1.0,
            mushroom: 0.0,
        };
        let expected = [
            (IVec2::new(0, -26), Weights::only(MobKind::Keg), 2, 8.0),
            (IVec2::new(26, 0), mudlings_and_kegs, 3, 7.0),
            (IVec2::new(0, 26), Weights::only(MobKind::Mudling), 3, 6.0),
            (IVec2::new(-26, 0), Weights::only(MobKind::Mushroom), 2, 8.0),
        ];
        assert_eq!(map.monsters.nests.len(), expected.len());
        for (nest, (column, weights, max_alive, every)) in map.monsters.nests.iter().zip(expected) {
            assert_eq!(
                *nest,
                Nest {
                    column,
                    weights,
                    max_alive,
                    every,
                    wake: 60.0,
                }
            );
            assert!(column.x.abs().max(column.y.abs()) > 12);
            assert_eq!(probe.top(column.x, column.y), 60);
            for (dx, dz) in [(-2, -2), (-2, 2), (2, -2), (2, 2)] {
                for y in 61..=63 {
                    let pos = IVec3::new(column.x + dx, y, column.y + dz);
                    assert_eq!(probe.block(pos), Block::Hardstone, "{pos}");
                }
                for y in 61..=65 {
                    let pos = IVec3::new(column.x + 2 * dx, y, column.y + 2 * dz);
                    assert_eq!(probe.block(pos), Block::Wood, "{pos}");
                }
            }
        }
        assert_eq!(map.monsters.roaming, None);
        assert_eq!(map.monsters.respawn_clear, 6.0);
        assert_eq!((map.id, map.seed, map.spawn), ("castle", 11, IVec2::ZERO));
    }
}
