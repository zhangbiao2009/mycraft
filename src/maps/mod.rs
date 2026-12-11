//! 地图（M12a）：一张地图决定地形、摆在上面的建筑、人在哪里出生，还有它自己的怪物。
//!
//! ## 地图写在代码里
//!
//! 每张地图是这个文件夹里的一个文件，和游戏一起编译（见 spec「地图、存档和文字（M12）」）：
//! - 不用加解析数据文件的库；
//! - 能用循环和函数盖东西（一圈墙、一排树），写错了编译时就知道，还能写测试；
//! - 联机时大家是同一个版本的游戏，地图也就一样，主机只要告诉别人地图的 `id` 和 `revision`。
//!
//! 代价是加一张地图要重新编译，反正更新游戏本来就要 `git pull` 再编译。
//!
//! ## 区块怎么生成
//!
//! ```text
//!  地图开始时算一次：Builder 里摆好的每一格 ──按区块分好──→ placed[区块坐标] = [(区块内坐标, 方块)…]
//!
//!  生成一个区块（主线程或者后台线程）：
//!    地形（山地的噪声 / 平地）──→ 再把 placed[这个区块] 摆上去（盖住地形，摆空气就是挖掉）
//! ```
//!
//! 每个区块只拿自己的那份，所以先生成哪个区块都一样，跨区块的城墙也不会断开。
//! 地图放在 `Arc` 里，后台线程生成区块时只克隆指针。
//!
//! ## `revision`
//!
//! 地图的样子改了（墙挪了、场地变大了）就把它加 1。旧存档里的改动放在新样子上会对不上，
//! 联机时两台电脑的同一张地图也可能不一样：存档和"欢迎"里都带着它，对不上就认得出来。

mod arena;
mod builder;
mod castle;
mod hills;
mod meadow;

#[cfg(test)]
use std::sync::Arc;

use glam::{IVec2, IVec3};

use crate::goal::Goal;
use crate::mobs::MobKind;
use crate::world::block::Block;
use crate::world::chunk::Chunk;
use crate::world::terrain;

pub use builder::Builder;
use builder::Placed;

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

/// 三种怪物各占多少（按权重随机，见 mobs 的模块注释"按权重随机"）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub mudling: f32,
    pub keg: f32,
    pub mushroom: f32,
}

impl Weights {
    /// 只出 `kind` 这一种。
    pub fn only(kind: MobKind) -> Weights {
        let one = |k| if k == kind { 1.0 } else { 0.0 };
        Weights {
            mudling: one(MobKind::Mudling),
            keg: one(MobKind::Keg),
            mushroom: one(MobKind::Mushroom),
        }
    }

    /// 按权重选一种：`r` 是 0..1 的随机数。把 0..1 按权重切成三段，依次是泥巴人、火药桶、紫蘑菇。
    pub fn pick(&self, r: f32) -> MobKind {
        let x = r * (self.mudling + self.keg + self.mushroom);
        if x < self.mudling {
            MobKind::Mudling
        } else if x < self.mudling + self.keg {
            MobKind::Keg
        } else {
            MobKind::Mushroom
        }
    }
}

/// 到处乱出：每 2 秒给每个人试一次，他周围 80 格以内不到 `max_near` 个，就在 20–36 格外找一列生成。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roaming {
    pub max_near: usize,
    pub weights: Weights,
}

/// 刷怪点：地图上固定的一列（见 spec「地图里的怪物」）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nest {
    /// 哪一列 (x, z)：怪出在这一列最高的方块上面、这一格的中心。
    pub column: IVec2,
    pub weights: Weights,
    /// 它出的、还在的怪最多几个。
    pub max_alive: usize,
    /// 醒着时每过几秒试一次。
    pub every: f32,
    /// 有活着的人在它水平这么多格以内时醒着；它出的怪也从这么远开始追人。
    pub wake: f32,
}

/// 地图里的怪物。
#[derive(Clone, Debug, PartialEq)]
pub struct Monsters {
    /// 到处乱出；`None` 就是不乱出。
    pub roaming: Option<Roaming>,
    /// 刷怪点，按这个顺序试。
    pub nests: Vec<Nest>,
    /// 有人复活时，清掉复活点水平这么多格以内的怪物。
    pub respawn_clear: f32,
}

impl Monsters {
    /// 原来的规则（`hills` 用）：到处乱出，每人周围最多 10 个，泥巴人 : 火药桶 : 紫蘑菇 = 3 : 1 : 1；
    /// 没有刷怪点；复活清 16 格。
    pub fn hills() -> Monsters {
        Monsters {
            roaming: Some(Roaming {
                max_near: 10,
                weights: Weights {
                    mudling: 3.0,
                    keg: 1.0,
                    mushroom: 1.0,
                },
            }),
            nests: Vec::new(),
            respawn_clear: 16.0,
        }
    }

    /// 没有怪物（复活照样清 16 格，反正没有怪可清）。
    pub fn none() -> Monsters {
        Monsters {
            roaming: None,
            nests: Vec::new(),
            respawn_clear: 16.0,
        }
    }
}

/// 一张地图。开始时由它的 `build` 函数做出来，之后不再变。
pub struct Map {
    /// 英文小写：启动参数 `--map`、存档文件名、联机时告诉别人用的都是它。
    pub id: &'static str,
    /// 菜单和标题栏上显示的名字。
    pub name: &'static str,
    /// 一句英文介绍（M12c 的菜单上显示）。
    pub about: &'static str,
    /// 地图的样子改了就加 1（见模块注释）。
    pub revision: u32,
    /// 地形噪声和怪物的随机数都用它。
    pub seed: u32,
    pub terrain: Terrain,
    /// 出生、复活的那一列 (x, z)：站在这一列最高的方块上面、这一格的中心。
    pub spawn: IVec2,
    /// 怪物怎么出（见 `Monsters`）。
    pub monsters: Monsters,
    /// 目标（M12d，见 goal.rs）：一起打倒几个怪物、守住几秒；没有就是随便玩。
    pub goal: Option<Goal>,
    /// 摆上去的方块，按区块分好（见 `Placed`）。
    placed: Placed,
}

impl Map {
    /// 用 `builder` 摆好的方块（种子和地形也在它里面）做一张地图。
    pub fn new(
        id: &'static str,
        name: &'static str,
        about: &'static str,
        revision: u32,
        spawn: IVec2,
        monsters: Monsters,
        builder: Builder,
    ) -> Map {
        let (seed, terrain, placed) = builder.finish();
        Map {
            id,
            name,
            about,
            revision,
            seed,
            terrain,
            spawn,
            monsters,
            goal: None,
            placed,
        }
    }

    /// 给地图加上目标（M12d）。`Map::new` 做出来的地图没有目标。
    pub fn with_goal(self, goal: Goal) -> Map {
        Map {
            goal: Some(goal),
            ..self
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

/// 刷怪点的记号（刷怪点本身看不见）：它四个斜角上隔一格（(±2, ±2)）各一根 3 格高的硬石柱子，
/// 一眼知道怪从哪里来，怪也从柱子中间走得出来。
fn mark_nest(builder: &mut Builder, column: IVec2) {
    for (dx, dz) in [(-2, -2), (-2, 2), (2, -2), (2, 2)] {
        let (x, z) = (column.x + dx, column.y + dz);
        let ground = builder.ground(x, z);
        builder.fill(
            IVec3::new(x, ground + 1, z),
            IVec3::new(x, ground + 3, z),
            Block::Hardstone,
        );
    }
}

/// 地图清单里的一项：id，和做出这张地图的函数。
pub struct MapInfo {
    pub id: &'static str,
    pub build: fn() -> Map,
}

/// 所有的地图，按菜单上的顺序（M12c）。第一张是不加 `--map` 时用的。
pub static MAPS: &[MapInfo] = &[
    MapInfo {
        id: hills::ID,
        build: hills::build,
    },
    MapInfo {
        id: arena::ID,
        build: arena::build,
    },
    MapInfo {
        id: castle::ID,
        build: castle::build,
    },
    MapInfo {
        id: meadow::ID,
        build: meadow::build,
    },
];

/// 按 id 找地图。
pub fn find(id: &str) -> Option<&'static MapInfo> {
    MAPS.iter().find(|info| info.id == id)
}

/// 所有地图的 id，用逗号隔开（参数写错时写进日志）。
pub fn ids() -> String {
    MAPS.iter()
        .map(|info| info.id)
        .collect::<Vec<_>>()
        .join(", ")
}

/// 测试用：换一个种子的山地（原来很多测试用 `World::new(种子)`）。
#[cfg(test)]
pub fn hills_with_seed(seed: u32) -> Arc<Map> {
    Arc::new(hills::with_seed(seed))
}

/// 测试里看一张地图生成出来是什么样：要哪一格就生成它所在的区块，生成过的记下来不再生成。
#[cfg(test)]
pub struct Probe<'a> {
    map: &'a Map,
    chunks: std::cell::RefCell<std::collections::HashMap<IVec2, Chunk>>,
}

#[cfg(test)]
impl<'a> Probe<'a> {
    pub fn new(map: &'a Map) -> Probe<'a> {
        Probe {
            map,
            chunks: Default::default(),
        }
    }

    /// `pos` 这一格是什么方块（y 不在 0..128 里时是空气）。
    pub fn block(&self, pos: IVec3) -> Block {
        use crate::world::chunk::{CHUNK_HEIGHT, split_block_pos};
        if !(0..CHUNK_HEIGHT).contains(&pos.y) {
            return Block::Air;
        }
        let (chunk_pos, local) = split_block_pos(pos);
        let mut chunks = self.chunks.borrow_mut();
        let chunk = chunks
            .entry(chunk_pos)
            .or_insert_with(|| self.map.generate_chunk(chunk_pos));
        chunk.get(local)
    }

    /// (x, z) 这一列最高的实心方块的 y。
    pub fn top(&self, x: i32, z: i32) -> i32 {
        (0..crate::world::chunk::CHUNK_HEIGHT)
            .rev()
            .find(|&y| self.block(IVec3::new(x, y, z)).is_solid())
            .expect("every column has ground")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal::Goal;

    #[test]
    fn arena_and_castle_have_goals_and_the_others_do_not() {
        let goal = |id| (find(id).unwrap().build)().goal;
        assert_eq!(goal("arena"), Some(Goal::Defeat(30)));
        assert_eq!(goal("castle"), Some(Goal::Survive(300)));
        assert_eq!(goal("hills"), None);
        assert_eq!(goal("meadow"), None);
    }
    use crate::world::block::Block;
    use crate::world::chunk::{CHUNK_HEIGHT, CHUNK_SIZE, split_block_pos};
    use crate::world::terrain;
    use glam::{IVec2, IVec3};

    /// 一张测试用的平地地图：`builder` 里摆好的方块，出生点 `spawn`。
    fn flat_map(builder: Builder, spawn: IVec2) -> Map {
        Map::new(
            "test",
            "Test",
            "A test map.",
            1,
            spawn,
            Monsters::none(),
            builder,
        )
    }

    /// `hills` 就是原来的世界：同样的种子、同样的地形和树、出生点 (0, 0)。
    #[test]
    fn the_hills_map_is_the_old_world() {
        let hills = (find("hills").unwrap().build)();
        assert_eq!(
            (hills.id, hills.seed, hills.spawn),
            ("hills", 2026, IVec2::ZERO)
        );
        for pos in [IVec2::ZERO, IVec2::new(-3, 2), IVec2::new(5, -7)] {
            assert!(
                hills.generate_chunk(pos) == terrain::generate_chunk(2026, pos),
                "{pos}"
            );
        }
    }

    /// 平地：每一列都是 y = 60 的草，下面 3 层土，再往下是石头，上面是空气。
    #[test]
    fn flat_terrain_is_level() {
        let map = flat_map(Builder::new(1, Terrain::Flat { height: 60 }), IVec2::ZERO);
        let chunk = map.generate_chunk(IVec2::new(2, -1));
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let at = |y| chunk.get(IVec3::new(x, y, z));
                assert_eq!(at(61), Block::Air);
                assert_eq!(at(60), Block::Grass);
                assert!((57..=59).all(|y| at(y) == Block::Dirt));
                assert!((0..57).all(|y| at(y) == Block::Stone));
                assert!((61..CHUNK_HEIGHT).all(|y| at(y) == Block::Air));
            }
        }
    }

    /// 摆的方块跨过区块的边：每个区块只拿落在自己里面的那份，先生成哪个都一样。
    #[test]
    fn placed_blocks_cross_chunk_borders() {
        let mut builder = Builder::new(1, Terrain::Flat { height: 60 });
        builder.fill(IVec3::new(-2, 61, 5), IVec3::new(2, 61, 5), Block::Planks);
        let map = flat_map(builder, IVec2::ZERO);
        let left = map.generate_chunk(IVec2::new(-1, 0));
        let right = map.generate_chunk(IVec2::new(0, 0));
        for x in -2..=2 {
            let (chunk_pos, local) = split_block_pos(IVec3::new(x, 61, 5));
            let chunk = if chunk_pos.x == -1 { &left } else { &right };
            assert_eq!(chunk.get(local), Block::Planks, "x = {x}");
        }
        // 区块 (-1, 0) 里 x = -3 那一格没摆。
        assert_eq!(
            left.get(split_block_pos(IVec3::new(-3, 61, 5)).1),
            Block::Air
        );
        // 反过来先生成右边，结果一样。
        assert!(map.generate_chunk(IVec2::new(0, 0)) == right);
        assert!(map.generate_chunk(IVec2::new(-1, 0)) == left);
    }

    /// 摆空气就是挖掉地形。
    #[test]
    fn placed_air_carves_the_terrain() {
        let mut builder = Builder::new(1, Terrain::Flat { height: 60 });
        builder.fill(IVec3::new(3, 58, 3), IVec3::new(4, 60, 4), Block::Air);
        let map = flat_map(builder, IVec2::ZERO);
        let chunk = map.generate_chunk(IVec2::ZERO);
        assert_eq!(chunk.get(IVec3::new(3, 58, 4)), Block::Air);
        assert_eq!(chunk.get(IVec3::new(4, 60, 3)), Block::Air);
        assert_eq!(chunk.get(IVec3::new(3, 57, 3)), Block::Dirt);
        assert_eq!(chunk.get(IVec3::new(5, 60, 3)), Block::Grass);
    }

    /// 菜单上的顺序：原来的世界第一个（不加 `--map` 时用它）。
    #[test]
    fn maps_are_listed_in_menu_order() {
        let ids: Vec<&str> = MAPS.iter().map(|info| info.id).collect();
        assert_eq!(ids, ["hills", "arena", "castle", "meadow"]);
    }

    /// 每张地图都做得出来；出生点那一列最高的是实心方块，上面两格是空的（站得下）。
    #[test]
    fn every_map_builds_and_spawns_on_solid_ground() {
        for info in MAPS {
            let map = (info.build)();
            let probe = Probe::new(&map);
            let (x, z) = (map.spawn.x, map.spawn.y);
            let top = probe.top(x, z);
            for y in [top + 1, top + 2] {
                assert_eq!(probe.block(IVec3::new(x, y, z)), Block::Air, "{}", map.id);
            }
        }
    }

    /// 每一张地图都能按 id 找到；没有的 id 找不到；`ids` 用逗号列出所有的 id。
    #[test]
    fn every_map_id_is_found() {
        for info in MAPS {
            assert!(std::ptr::eq(find(info.id).unwrap(), info), "{}", info.id);
            assert_eq!((info.build)().id, info.id);
        }
        assert!(find("nosuch").is_none());
        let ids: Vec<&str> = MAPS.iter().map(|info| info.id).collect();
        assert_eq!(super::ids(), ids.join(", "));
    }
}
