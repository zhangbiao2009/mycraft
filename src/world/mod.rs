//! 世界：方块数据和由方块数据生成的网格。
//!
//! `World` 按区块坐标存放所有已经生成的区块，并给网格生成器拼好它要的 3×3 邻居（`snapshot`，也发给后台线程用）；
//! 也负责按世界坐标读写方块，改了方块以后告诉调用方哪些区块的网格要重建。

pub mod block;
pub mod chunk;
mod land;
pub mod loader;
pub mod mesher;
pub mod noise;
pub mod terrain;

pub(crate) use land::Placed;
pub use land::{Land, Terrain};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::world::block::{Block, Face};
use crate::world::chunk::{CHUNK_HEIGHT, Chunk, chunk_origin, split_block_pos};
use crate::world::mesher::{Vertex, mesh_chunk, neighbor_index};

/// 渲染距离 R：以相机所在的区块为中心，画 (2R + 1)² 个区块。R = 8 时是 17 × 17 = 289 个。
pub const RENDER_DISTANCE: i32 = 8;

/// 以 `center` 为中心、边长 2·radius + 1 的正方形里的所有区块坐标。
///
/// 半径按正方形算，不按圆：区块本来就是方格，正方形最简单，spec 里的 (2R + 1)² 说的就是它。
fn chunks_in_radius(center: IVec2, radius: i32) -> impl Iterator<Item = IVec2> {
    (-radius..=radius)
        .flat_map(move |dz| (-radius..=radius).map(move |dx| center + IVec2::new(dx, dz)))
}

/// 两个区块之间的距离，按正方形算：x、z 方向上差得多的那一个。
/// "距离不超过 r" 的区块正好是边长 2r + 1 的正方形，和 `chunks_in_radius` 一致。
pub fn chunk_distance(a: IVec2, b: IVec2) -> i32 {
    (a - b).abs().max_element()
}

/// `column` 这一列的中心，高度是 `y`。出生、复活都站在某一列的中心（M12a 起是地图定的那一列，
/// M13 起是自己的那一列，见 `player::home_column`）；怪物也出生在一列的中心
/// （到处乱出的见 `mobs::spawn::spawn_feet`，刷怪点见 `Mobs::nests`）。
pub fn column_center(column: IVec2, y: f32) -> Vec3 {
    let center = column.as_vec2() + 0.5;
    Vec3::new(center.x, y, center.y)
}

/// 一格方块改成什么（挖掉就是改成空气）。联机时原样发给别人（见 net/protocol.rs）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockChange {
    pub pos: IVec3,
    pub block: Block,
}

/// 改了一格以后（`World::set_block`）：原来是什么。
#[derive(Debug, PartialEq)]
pub struct Edited {
    /// 原来的方块。区块还没有数据（还没生成、或者卸载了）时不知道，是 `None`。
    pub old: Option<Block>,
}

/// 世界：方块数据、哪些区块已经加载了，还有玩家改过的方块。
///
/// 一个区块要走两步才算"加载了"：
/// 1. 方块数据：按地图生成出来（M12a 以前按种子），存进来（`insert_chunk`）；
/// 2. 网格：它和周围 8 个邻居的数据都齐了，才能建网格；建好以后记下来（`mark_meshed`）。
///
/// 只有走完第 2 步的区块算加载了：看得见、选得中、改得了，碰撞时按里面的方块算。
/// 只有数据的区块看不见，当作没加载：碰撞时是实心，拾取时是空气。
///
/// 规矩：**有网格的区块，3×3 的数据一定都在**（挖方块以后重建网格要用）。
/// `mark_meshed` 和 `remove_chunk` 都会检查这一条。
///
/// 方块数据放在 `Arc` 里、带版本号（见 `ChunkEntry`）：建网格的后台线程拿走的是 `snapshot`，
/// 主线程照样能改方块；送回的网格用 `is_current` 检查是不是按最新的数据建的。
pub struct World {
    /// 这个世界是哪张地图的地面（M12a；结构整理第 3 批起只拿地面，不拿整张地图）：区块按它生成，卸载以后再生成也一样。
    land: Arc<Land>,
    /// 已经生成的方块数据和它们的版本号，按区块坐标存放。
    chunks: HashMap<IVec2, ChunkEntry>,
    /// 网格已经建好的区块：只有它们算"加载了"。
    meshed: HashSet<IVec2>,
    /// 玩家改过的方块：区块坐标 → (区块内坐标 → 方块)。区块卸载以后还留着，重新生成时放回去。
    edits: HashMap<IVec2, HashMap<IVec3, Block>>,
    /// 改了方块、网格要重建的区块（见 `take_dirty`）。一个区块改多少格都只记一次。
    dirty: HashSet<IVec2>,
    /// 下一个要发出去的版本号。只增不减，所以一个号永远只代表一份数据。
    next_version: u64,
    /// 一共往改动清单里记过几次（M12b：自动存档拿它和上次存的时候比，就知道有没有新的改动）。
    edit_count: u64,
}

/// 一个区块的方块数据，和它现在的版本号。
///
/// 数据放在 `Arc`（原子引用计数的共享指针）里：发给后台线程建网格时只克隆 `Arc`，
/// 也就是多一个"拥有者"、计数加 1，不复制 32 KB 的数据。主线程改方块时用 `Arc::make_mut`：
/// 如果后台线程手里还拿着这份数据，就先复制一份再改（写时复制），后台线程看到的还是原来那份，
/// 两边不会同时读写同一块内存。
struct ChunkEntry {
    chunk: Arc<Chunk>,
    /// 数据每变一次（新生成、改方块）就换一个新号。后台线程送回网格时带着它用的版本号，
    /// 对不上就说明网格是按旧数据建的（见 `World::is_current`）。
    version: u64,
}

/// 给一个区块建网格要用的全部数据：它和 8 个邻居的方块数据，和拍快照时它们的版本号。
///
/// 发给后台线程用：克隆 `Arc` 不复制数据；之后主线程再改方块是写时复制，这里的数据不会变。
/// 网格送回来时带上 `versions`，主线程用 `World::is_current` 检查这期间 9 个区块有没有变过。
pub struct Snapshot {
    /// 要建网格的区块。
    pub pos: IVec2,
    /// 3×3 个区块的数据，顺序和 `mesher::neighbor_index` 一样。
    chunks: [Arc<Chunk>; 9],
    /// 拍快照时这 9 个区块的版本号，顺序同上。
    versions: [u64; 9],
}

impl Snapshot {
    /// 建网格（面剔除）。纯计算，可以在任何线程上跑。
    pub fn mesh(&self) -> (Vec<Vertex>, Vec<u32>) {
        mesh_chunk(self.pos, self.chunks.each_ref().map(|chunk| chunk.as_ref()))
    }

    /// 拍快照时 9 个区块的版本号。
    pub fn versions(&self) -> [u64; 9] {
        self.versions
    }
}

impl World {
    /// 什么都还没加载的空世界。
    pub fn new(land: Arc<Land>) -> World {
        World {
            land,
            chunks: HashMap::new(),
            meshed: HashSet::new(),
            edits: HashMap::new(),
            dirty: HashSet::new(),
            next_version: 0,
            edit_count: 0,
        }
    }

    /// 生成以 `center` 为中心的世界：半径 `render_distance` 以内的区块全部加载，
    /// 方块数据多生成一圈（半径 `render_distance + 1`）。
    ///
    /// 为什么数据要比网格多一圈：区块边上的面挨着邻居区块里的方块，生成网格时要看邻居。
    /// 最外面那一圈只当邻居用、不画，这样要画的每个区块，3×3 邻居都是齐的。
    ///
    /// 启动时用：在主线程上一次做完，不经过后台线程（出生点要先有地面）。
    /// "记为加载了"在这里先记，网格由调用方紧接着建（见 app/chunks.rs 的 `upload_meshes`，`App::show` 里调）。
    pub fn generate(land: Arc<Land>, center: IVec2, render_distance: i32) -> World {
        let mut world = World::new(land);
        for pos in chunks_in_radius(center, render_distance + 1) {
            let chunk = world.land.generate_chunk(pos);
            world.insert_chunk(pos, chunk);
        }
        for pos in chunks_in_radius(center, render_distance) {
            world.mark_meshed(pos);
        }
        world
    }

    /// 这个世界是哪张地图的地面（M12a，原来这里是世界种子）：区块卸载以后再生成，要用同一份地面才能得到同样的地形。
    pub fn land(&self) -> &Arc<Land> {
        &self.land
    }

    /// 一共有多少个区块的数据。
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// 有多少个区块加载了（网格建好了）。标题栏显示的就是它。
    pub fn meshed_count(&self) -> usize {
        self.meshed.len()
    }

    /// `chunk_pos` 这个区块有没有方块数据。
    pub fn has_data(&self, chunk_pos: IVec2) -> bool {
        self.chunks.contains_key(&chunk_pos)
    }

    /// 所有有方块数据的区块。
    pub fn data_chunks(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.chunks.keys().copied()
    }

    /// 存下刚生成的区块 `chunk`，再把玩家在这个区块里改过的方块放回去：
    /// 区块卸载以后再生成，按地图生成出来的是原来的样子，改动要从清单里补上。
    ///
    /// 它拿到一个新的版本号：哪怕和以前卸载掉的数据一模一样，也算一份新数据，
    /// 按旧数据建的网格送回来时就认得出来。
    pub fn insert_chunk(&mut self, chunk_pos: IVec2, mut chunk: Chunk) {
        if let Some(edits) = self.edits.get(&chunk_pos) {
            for (&local, &block) in edits {
                // 硬石改不了（M12a）：记下这条改动时区块还没有数据，不知道那里是硬石。
                if chunk.get(local).is_changeable() {
                    chunk.set(local, block);
                }
            }
        }
        let version = self.new_version();
        let chunk = Arc::new(chunk);
        self.chunks.insert(chunk_pos, ChunkEntry { chunk, version });
    }

    /// 发一个从没用过的版本号。
    fn new_version(&mut self) -> u64 {
        let version = self.next_version;
        self.next_version += 1;
        version
    }

    /// 删掉 `chunk_pos` 的方块数据（卸载）。改动清单不删：重新生成时还要放回去。
    ///
    /// 它和 8 个邻居都不能有网格，否则就破坏了"有网格的区块，3×3 的数据一定都在"。
    pub fn remove_chunk(&mut self, chunk_pos: IVec2) {
        assert!(
            chunks_in_radius(chunk_pos, 1).all(|pos| !self.is_meshed(pos)),
            "chunk {chunk_pos} is still needed by a meshed chunk"
        );
        self.chunks.remove(&chunk_pos);
    }

    /// `chunk_pos` 的网格建好了：从现在起它算加载了。它和 8 个邻居的数据必须都在。
    pub fn mark_meshed(&mut self, chunk_pos: IVec2) {
        assert!(
            self.neighborhood(chunk_pos).is_some(),
            "chunk {chunk_pos} cannot be meshed without the data of its 3x3 neighborhood"
        );
        self.meshed.insert(chunk_pos);
    }

    /// `chunk_pos` 的网格删掉了：从现在起它算没加载（数据还在）。
    pub fn unmark_meshed(&mut self, chunk_pos: IVec2) {
        self.meshed.remove(&chunk_pos);
    }

    /// 以 `chunk_pos` 为中心的 3×3 个区块，按 `mesher::mesh_chunk` 要求的顺序排好。
    /// 有任何一个还没生成，就返回 `None`。
    fn neighborhood(&self, chunk_pos: IVec2) -> Option<[&ChunkEntry; 9]> {
        // 先全部填成中间的区块，再把 9 个位置（包括中间）逐个换成对应的区块。
        let mut chunks = [self.chunks.get(&chunk_pos)?; 9];
        for offset in chunks_in_radius(IVec2::ZERO, 1) {
            chunks[neighbor_index(offset)] = self.chunks.get(&(chunk_pos + offset))?;
        }
        Some(chunks)
    }

    /// `chunk_pos` 这个区块加载了没有：网格建好了（`mark_meshed`）才算。
    ///
    /// 只有数据、还没有网格的区块（最外一圈，或者还没轮到建网格的）当作"没加载"：
    /// 画面上看不见它。如果它也能选中、能改，就会选中、挖掉看不见的方块。
    ///
    /// 有网格就说明 3×3 的数据都在，所以这也正是 spec 里"玩家所在区块和它的 3×3 邻居加载完了"的条件
    /// （见 `player::update`）。
    pub fn is_meshed(&self, chunk_pos: IVec2) -> bool {
        self.meshed.contains(&chunk_pos)
    }

    /// 这一列最高的实心方块的 y。这一列没加载或者全是空气时返回 `None`。
    pub fn highest_solid(&self, x: i32, z: i32) -> Option<i32> {
        (0..CHUNK_HEIGHT)
            .rev()
            .find(|&y| self.is_solid(IVec3::new(x, y, z)))
    }

    /// 所有加载了（有网格）的区块。
    pub fn meshed_chunks(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.meshed.iter().copied()
    }

    /// 生成 `chunk_pos` 这个区块的网格。它和 8 个邻居的数据不全时返回 `None`。
    pub fn mesh(&self, chunk_pos: IVec2) -> Option<(Vec<Vertex>, Vec<u32>)> {
        self.snapshot(chunk_pos).map(|snapshot| snapshot.mesh())
    }

    /// 给 `chunk_pos` 建网格要用的 3×3 数据和它们现在的版本号。数据不全时返回 `None`。
    pub fn snapshot(&self, chunk_pos: IVec2) -> Option<Snapshot> {
        let entries = self.neighborhood(chunk_pos)?;
        Some(Snapshot {
            pos: chunk_pos,
            chunks: entries.map(|entry| Arc::clone(&entry.chunk)),
            versions: entries.map(|entry| entry.version),
        })
    }

    /// 按 `versions`（`Snapshot::versions`）建的网格现在还算不算数：
    /// `chunk_pos` 的 3×3 数据都在，而且 9 个版本号都没变。
    ///
    /// 要看 9 个而不只是中间那个：区块边上的面画不画，要看邻居区块里挨着的那一格。
    /// 网格还在后台建的时候，玩家挖了邻居边上的方块，这个网格就过期了。
    pub fn is_current(&self, chunk_pos: IVec2, versions: &[u64; 9]) -> bool {
        self.neighborhood(chunk_pos)
            .is_some_and(|entries| entries.map(|entry| entry.version) == *versions)
    }

    /// 世界坐标 `pos` 那一格是什么方块。
    /// y 不在 0..128 里，或者所在的区块没有网格（当作没加载），返回 `None`。
    pub fn block(&self, pos: IVec3) -> Option<Block> {
        let (chunk_pos, local) = self.locate(pos)?;
        Some(self.chunks[&chunk_pos].chunk.get(local))
    }

    /// `pos` 那一格加载了、并且是实心的方块。世界外面（y 超出范围、没加载的区块）都当空气：
    /// 射线拾取、箭都用这个规则（碰撞正好反过来，见 `body::is_solid_for_collision`）。
    pub fn is_solid(&self, pos: IVec3) -> bool {
        self.block(pos).is_some_and(Block::is_solid)
    }

    /// 把 `pos` 那一格改成 `block`，返回原来是什么（见 `Edited`）。
    /// y 不在 0..128 里、那一格本来就是 `block`、或者那一格是改不了的硬石（M12a，见
    /// `Block::is_changeable`）时什么也不改，返回 `None`。
    ///
    /// 区块加没加载都能改（联机时别人可能在很远的地方挖，见 spec「方块（M11b）」）：
    /// - 改动总是记进改动清单：区块卸载以后再生成、或者第一次生成时，按清单放回去；
    /// - 区块有数据（不管有没有网格）就马上改数据，换一个新的版本号；
    /// - 区块没有数据时只记清单，原来是什么不知道（`old` 是 `None`）。
    ///
    /// 网格要重建的区块记下来，由调用方在画之前统一取走（`take_dirty`）。方块在区块边上时，
    /// 挨着的邻居区块也要重建：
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
    pub fn set_block(&mut self, pos: IVec3, block: Block) -> Option<Edited> {
        // 硬石谁也放不了（M12a）：只有地图摆的才有。改动清单里也就永远没有"放硬石"。
        if !block.is_changeable() {
            return None;
        }
        let (chunk_pos, local) = split_in_height(pos)?;
        let version = self.new_version();
        let old = match self.chunks.get_mut(&chunk_pos) {
            Some(entry) => {
                let old = entry.chunk.get(local);
                // 已经是这个方块了，或者是改不了的硬石（M12a）：什么也不改，也不记进清单。
                if old == block || !old.is_changeable() {
                    return None;
                }
                // 写时复制：后台线程手里如果还拿着这份数据（正在用它建网格），先复制一份再改，
                // 它看到的还是改之前的样子；没有别人拿着时直接改，不复制。
                Arc::make_mut(&mut entry.chunk).set(local, block);
                entry.version = version;
                Some(old)
            }
            None => None,
        };
        // 记进改动清单：这个区块卸载以后再生成（或者第一次生成）时，要把这一格改成这样。
        self.edits
            .entry(chunk_pos)
            .or_default()
            .insert(local, block);
        self.edit_count += 1;
        // 这一格的区块，和 6 个面挨着的格子所在的区块（上下两面总在同一个区块里，
        // 区块在 y 方向不分块）。有没有网格等取走时再看（`take_dirty`）。
        self.dirty.insert(chunk_pos);
        for face in Face::ALL {
            self.dirty.insert(split_block_pos(pos + face.normal()).0);
        }
        Some(Edited { old })
    }

    /// 取走改了方块以后、网格要重建的区块（取完就清空）。只给现在有网格的：
    /// 没有网格的（还没加载，或者改完以后卸载了）以后加载时按新数据建网格，不用重建。
    pub fn take_dirty(&mut self) -> Vec<IVec2> {
        let dirty = std::mem::take(&mut self.dirty);
        dirty
            .into_iter()
            .filter(|&pos| self.is_meshed(pos))
            .collect()
    }

    /// 爆炸会炸掉哪些格：方块中心离 `center` 不超过 `radius`、加载了、不是空气也不是硬石（M12a）的格子。
    /// 只是列出来，不改世界：由谁来改要看联机的规矩（见 app/edits.rs 的 `change_blocks`）。
    ///
    /// 距离用方块的**中心**量：格子 `pos` 占 `[pos, pos + 1)`，中心在 `pos + 0.5`。
    /// 用角（`pos` 本身）量的话，坑会往一个方向偏半格。
    /// 已经是空气的格子不列（不然也会记成一次改动）；y 超出范围、没有网格的区块里的格子
    /// `block` 是 `None`，也不列。
    pub fn blast(&self, center: Vec3, radius: f32) -> Vec<IVec3> {
        let lo = (center - radius).floor().as_ivec3();
        let hi = (center + radius).floor().as_ivec3();
        let mut cells = Vec::new();
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    let pos = IVec3::new(x, y, z);
                    // 先看远近，够近了才查这一格是什么方块。
                    let in_reach = (pos.as_vec3() + 0.5).distance(center) <= radius;
                    if in_reach
                        && self
                            .block(pos)
                            .is_some_and(|block| block.is_solid() && block.is_changeable())
                    {
                        cells.push(pos);
                    }
                }
            }
        }
        cells
    }

    /// 一共往改动清单里记过几次（不是清单里有几格：同一格改两次算两次）。
    pub fn edit_count(&self) -> u64 {
        self.edit_count
    }

    /// 改动清单里的每一格（世界坐标，每格是最后一次改成的方块）。后加入的人先收到这些。
    pub fn edits(&self) -> impl Iterator<Item = BlockChange> + '_ {
        self.edits.iter().flat_map(|(&chunk_pos, cells)| {
            cells.iter().map(move |(&local, &block)| BlockChange {
                pos: chunk_origin(chunk_pos) + local,
                block,
            })
        })
    }

    /// 世界坐标拆成（区块坐标，区块内坐标）；y 超出范围或者区块没有网格时返回 `None`。
    fn locate(&self, pos: IVec3) -> Option<(IVec2, IVec3)> {
        split_in_height(pos).filter(|&(chunk_pos, _)| self.is_meshed(chunk_pos))
    }
}

/// 世界坐标拆成（区块坐标，区块内坐标）；y 不在 0..128 里时返回 `None`。
fn split_in_height(pos: IVec3) -> Option<(IVec2, IVec3)> {
    (0..CHUNK_HEIGHT)
        .contains(&pos.y)
        .then(|| split_block_pos(pos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{Block, Face};
    use crate::world::chunk::{CHUNK_HEIGHT, CHUNK_SIZE, chunk_origin, split_block_pos};
    use crate::world::mesher::neighbor_index;
    use crate::world::terrain::generate_chunk;
    use glam::IVec3;
    use std::collections::HashSet;

    const SEED: u32 = 2026;

    #[test]
    fn chunk_distance_is_the_larger_of_the_two_differences() {
        assert_eq!(chunk_distance(IVec2::new(1, -2), IVec2::new(4, 3)), 5);
        assert_eq!(chunk_distance(IVec2::new(-3, 0), IVec2::new(-3, 0)), 0);
        assert!(
            chunks_in_radius(IVec2::new(2, 7), 3)
                .all(|pos| chunk_distance(pos, IVec2::new(2, 7)) <= 3)
        );
    }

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
        let world = World::generate(crate::maps::hills_with_seed(SEED), center, 1);
        assert_eq!(world.chunk_count(), 25);
        for pos in chunks_in_radius(center, 1) {
            assert!(world.neighborhood(pos).is_some(), "{pos}");
        }
        assert!(world.neighborhood(IVec2::new(5, -2)).is_none());
    }

    #[test]
    fn neighborhood_puts_each_neighbor_at_its_documented_index() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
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
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        for pos in chunks_in_radius(IVec2::ZERO, 1) {
            let (_, indices) = world.snapshot(pos).unwrap().mesh();
            assert_eq!(indices.len() / 6, brute_force_faces(&world, pos), "{pos}");
        }
    }

    /// 硬石（M12a）改不了：挖它、放别的方块都什么也不做，改动清单也不记。
    #[test]
    fn hardstone_cannot_be_changed() {
        let pos = IVec3::new(3, DEEP, 4);
        let mut world = hardstone_at(pos);
        world.take_dirty();
        assert_eq!(world.set_block(pos, Block::Air), None);
        assert_eq!(world.set_block(pos, Block::Planks), None);
        assert_eq!(world.block(pos), Some(Block::Hardstone));
        assert_eq!(world.edits().count(), 0);
        assert!(world.take_dirty().is_empty());
    }

    /// 平地（地面 y = 60）上地图在 `pos` 摆了一格硬石，区块 -1..=1 都加载了。
    fn hardstone_at(pos: IVec3) -> World {
        let mut builder = crate::maps::Builder::new(1, crate::world::Terrain::Flat { height: 60 });
        builder.set(pos, Block::Hardstone);
        let map = crate::maps::test_map(builder, IVec2::ZERO);
        World::generate(map.land, IVec2::ZERO, 1)
    }

    /// 谁也放不了硬石（只有地图能摆）：加载了的格子、还没加载的格子都不改，也不记进改动清单。
    /// 不然一个改过的加入的人能发一个"放硬石"，把别人永远封在里面（M12a 复查）。
    #[test]
    fn hardstone_cannot_be_placed() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.take_dirty();
        let loaded = IVec3::new(3, DEEP, 4);
        assert_eq!(world.set_block(loaded, Block::Hardstone), None);
        assert_eq!(world.block(loaded), Some(Block::Stone));
        let unloaded = IVec3::new(500, DEEP, 4);
        assert_eq!(world.set_block(unloaded, Block::Hardstone), None);
        assert_eq!(world.edits().count(), 0);
        assert!(world.take_dirty().is_empty());
    }

    /// 记进改动清单一次，计数加 1（M12b：自动存档看它知道有没有新的改动）；
    /// 没改（已经是这个方块了、放硬石）不算，改在还没加载的区块里也算。
    #[test]
    fn edit_count_counts_recorded_edits() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        assert_eq!(world.edit_count(), 0);
        let pos = IVec3::new(3, DEEP, 4);
        world.set_block(pos, Block::Air).unwrap();
        assert_eq!(world.edit_count(), 1);
        assert_eq!(world.set_block(pos, Block::Air), None);
        assert_eq!(world.set_block(pos, Block::Hardstone), None);
        assert_eq!(world.edit_count(), 1);
        world.set_block(IVec3::new(500, DEEP, 4), Block::Air);
        assert_eq!(world.edit_count(), 2);
    }

    /// 区块还没有数据时记下的改动（比如别人在远处挖的），生成出来那一格是硬石的话不放回去。
    #[test]
    fn an_edit_onto_hardstone_is_not_replayed() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        let pos = IVec3::new(3, DEEP, 4);
        world.set_block(pos, Block::Air);
        let mut chunk = generate_chunk(SEED, IVec2::ZERO);
        chunk.set(pos, Block::Hardstone);
        world.insert_chunk(IVec2::ZERO, chunk);
        assert_eq!(world.chunks[&IVec2::ZERO].chunk.get(pos), Block::Hardstone);
    }

    /// 爆炸不列硬石：炸不掉的格子不算"炸掉了"。
    #[test]
    fn a_blast_does_not_list_hardstone() {
        let center = IVec3::new(8, DEEP, 8);
        let world = hardstone_at(center);
        let cells = world.blast(center.as_vec3() + 0.5, 2.0);
        assert!(!cells.is_empty());
        assert!(!cells.contains(&center));
    }

    /// y = 30 在任何地方都是石头：地面最低 40，表面 4 层（草和 3 层土，或 4 层沙）以下全是石头，即 y ≤ 36。
    const DEEP: i32 = 30;

    #[test]
    fn only_chunks_inside_the_render_distance_are_meshed() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::new(3, -2), 1);
        assert_eq!(world.meshed_chunks().count(), 9);
        assert!(world.meshed_chunks().all(|pos| world.is_meshed(pos)));
        assert!(!world.is_meshed(IVec2::new(5, -2))); // 最外一圈：只有数据
        assert!(world.mesh(IVec2::new(5, -2)).is_none());
    }

    #[test]
    fn block_reads_the_right_chunk_even_at_negative_coordinates() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        for pos in [
            IVec3::new(-1, 60, -1),
            IVec3::new(-16, 45, 15),
            IVec3::new(5, 70, -9),
        ] {
            let (chunk, local) = split_block_pos(pos);
            assert_eq!(
                world.block(pos),
                Some(world.chunks[&chunk].chunk.get(local)),
                "{pos}"
            );
        }
    }

    #[test]
    fn block_is_none_outside_the_height_range_and_the_meshed_area() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        assert_eq!(world.block(IVec3::new(0, -1, 0)), None);
        assert_eq!(world.block(IVec3::new(0, 128, 0)), None);
        assert_eq!(world.block(IVec3::new(32, 60, 0)), None); // 区块 (2, 0)：最外一圈
        assert_eq!(world.block(IVec3::new(100, 60, 0)), None); // 根本没生成
    }

    #[test]
    fn set_block_changes_the_block_and_reports_its_chunk() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let pos = IVec3::new(5, DEEP, 7);
        assert_eq!(world.block(pos), Some(Block::Stone));
        assert_eq!(
            world.set_block(pos, Block::Air),
            Some(Edited {
                old: Some(Block::Stone)
            })
        );
        assert_eq!(world.block(pos), Some(Block::Air));
        assert_eq!(dirty(&mut world), HashSet::from([IVec2::ZERO]));
    }

    /// 要重建网格的区块：取一次就清空；取之前卸载了的不给（以后加载时按新数据建网格）。
    #[test]
    fn taking_the_dirty_chunks_empties_them_and_skips_unloaded_ones() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.set_block(IVec3::new(5, DEEP, 7), Block::Air).unwrap();
        world
            .set_block(IVec3::new(-10, DEEP, 7), Block::Air)
            .unwrap();
        world.unmark_meshed(IVec2::new(-1, 0));
        assert_eq!(dirty(&mut world), HashSet::from([IVec2::ZERO]));
        assert!(world.take_dirty().is_empty());
    }

    #[test]
    fn editing_a_block_on_a_chunk_border_also_reports_the_neighbors() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, DEEP, 7), Block::Air).unwrap();
        let edge = dirty(&mut world);
        assert_eq!(edge, HashSet::from([IVec2::ZERO, IVec2::new(-1, 0)]));
        world
            .set_block(IVec3::new(15, DEEP, 15), Block::Air)
            .unwrap();
        let corner = dirty(&mut world);
        assert_eq!(
            corner,
            HashSet::from([IVec2::ZERO, IVec2::new(1, 0), IVec2::new(0, 1)])
        );
    }

    #[test]
    fn a_blast_lists_the_solid_cells_within_3_of_its_centre() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let center = Vec3::new(8.5, DEEP as f32 + 0.5, 8.5);
        // 离一个方块中心不超过 3 的格点有 123 个，这一带全是石头。
        let cells = world.blast(center, 3.0);
        assert_eq!(cells.len(), 123);
        assert!(cells.contains(&IVec3::new(8, DEEP, 8)));
        // 正好 3 格：算在里面。
        assert!(cells.contains(&IVec3::new(11, DEEP, 8)));
        assert!(!cells.contains(&IVec3::new(12, DEEP, 8)));
        // √12 ≈ 3.46：在外面。
        assert!(!cells.contains(&IVec3::new(10, DEEP + 2, 10)));
        // 只是列出来，不改世界。
        assert_eq!(world.block(IVec3::new(8, DEEP, 8)), Some(Block::Stone));
    }

    #[test]
    fn a_blast_skips_unloaded_chunks_and_rows_outside_the_world() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        // 区块 (1, 0) 的最东边一列：东边的区块 (2, 0) 在最外一圈，没有网格。
        let cells = world.blast(Vec3::new(31.5, DEEP as f32 + 0.5, 8.5), 3.0);
        assert!(cells.contains(&IVec3::new(31, DEEP, 8)));
        assert!(cells.iter().all(|cell| cell.x < 32), "{cells:?}");
        // 贴着世界底部：y < 0 的格子跳过。
        let cells = world.blast(Vec3::new(8.5, 0.5, 8.5), 3.0);
        assert!(cells.contains(&IVec3::new(8, 0, 8)));
        assert!(cells.iter().all(|cell| cell.y >= 0), "{cells:?}");
    }

    #[test]
    fn a_blast_where_everything_is_air_lists_nothing() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        assert!(world.blast(Vec3::new(8.5, 120.5, 8.5), 3.0).is_empty());
    }

    #[test]
    fn neighbors_without_a_mesh_are_not_reported() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        // 区块 (1, 0) 的最东边一列，东边的区块 (2, 0) 在最外一圈，没有网格。
        world
            .set_block(IVec3::new(31, DEEP, 5), Block::Air)
            .unwrap();
        assert_eq!(dirty(&mut world), HashSet::from([IVec2::new(1, 0)]));
    }

    #[test]
    fn blocks_outside_the_height_range_cannot_be_set() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        assert_eq!(world.set_block(IVec3::new(0, 128, 0), Block::Stone), None);
        assert_eq!(world.set_block(IVec3::new(0, -1, 0), Block::Stone), None);
        assert_eq!(world.edits().count(), 0);
    }

    /// 最外一圈的区块有数据、没有网格（联机时别人在那儿挖）：数据马上改，换一个新的版本号；
    /// 它自己没有网格不用重建，挨着的区块 (1, 0) 有网格，要重建。
    #[test]
    fn a_chunk_with_data_but_no_mesh_has_its_data_changed() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let ring = IVec3::new(32, DEEP, 0);
        let (chunk, local) = split_block_pos(ring);
        let before = version(&world, chunk);
        assert_eq!(
            world.set_block(ring, Block::Air),
            Some(Edited {
                old: Some(Block::Stone)
            })
        );
        assert_eq!(dirty(&mut world), HashSet::from([IVec2::new(1, 0)]));
        assert_eq!(world.chunks[&chunk].chunk.get(local), Block::Air);
        assert_ne!(version(&world, chunk), before);
    }

    /// 还没生成的区块（联机时主机没加载加入的人那边）：只记进改动清单，原来是什么不知道；
    /// 以后生成这个区块时放进去。
    #[test]
    fn an_edit_in_a_chunk_without_data_shows_when_it_is_generated() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let far = IVec3::new(100, 60, 0);
        assert_eq!(
            world.set_block(far, Block::Planks),
            Some(Edited { old: None })
        );
        assert!(world.take_dirty().is_empty());
        let (chunk, local) = split_block_pos(far);
        world.insert_chunk(chunk, generate_chunk(SEED, chunk));
        assert_eq!(world.chunks[&chunk].chunk.get(local), Block::Planks);
    }

    #[test]
    fn setting_a_block_to_what_it_already_is_changes_nothing() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let before = version(&world, IVec2::ZERO);
        assert_eq!(world.set_block(IVec3::new(5, DEEP, 5), Block::Stone), None);
        assert_eq!(version(&world, IVec2::ZERO), before);
        assert_eq!(world.edits().count(), 0);
    }

    /// 改动清单按世界坐标列出来（后加入的人要的就是它）：负的坐标也对，同一格只有最后一次。
    #[test]
    fn edits_lists_every_change_in_world_coordinates() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let west = IVec3::new(-3, DEEP, 20);
        world.set_block(west, Block::Air).unwrap();
        world
            .set_block(IVec3::new(6, 120, 6), Block::Stone)
            .unwrap();
        world
            .set_block(IVec3::new(6, 120, 6), Block::Planks)
            .unwrap();
        let edits: HashSet<BlockChange> = world.edits().collect();
        assert_eq!(
            edits,
            HashSet::from([
                BlockChange {
                    pos: west,
                    block: Block::Air
                },
                BlockChange {
                    pos: IVec3::new(6, 120, 6),
                    block: Block::Planks
                },
            ])
        );
    }

    /// spec M4 的验收："在区块边界处挖和放，两边区块的网格都能正确更新"。
    #[test]
    fn digging_on_a_chunk_border_updates_both_meshes() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let (center, west) = (IVec2::ZERO, IVec2::new(-1, 0));
        let before = (faces(&world, center), faces(&world, west));
        // 挖掉区块 (0, 0) 最西边一列地下深处的一块石头：自己区块里露出 5 个面（上、下、南、北、东），
        // 西边的邻居露出 1 个面（它朝 +X 的那一面）。
        world.set_block(IVec3::new(0, DEEP, 7), Block::Air).unwrap();
        for pos in world.take_dirty() {
            assert_eq!(faces(&world, pos), brute_force_faces(&world, pos), "{pos}");
        }
        assert_eq!(faces(&world, center), before.0 + 5);
        assert_eq!(faces(&world, west), before.1 + 1);
    }

    #[test]
    fn the_highest_solid_block_counts_anything_that_is_not_air() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, 120, 0), Block::Planks);
        assert_eq!(world.highest_solid(0, 0), Some(120));
        assert_eq!(world.highest_solid(1000, 0), None);
    }

    /// 加载时按世界自己的地面生成：区块卸载以后再生成，才是原来的地形。
    #[test]
    fn chunks_are_generated_with_the_world_land() {
        let seed = 7;
        let world = World::generate(crate::maps::hills_with_seed(seed), IVec2::ZERO, 1);
        assert_eq!(world.land().seed, seed);
        for pos in chunks_in_radius(IVec2::ZERO, 2) {
            assert!(
                *world.chunks[&pos].chunk == generate_chunk(seed, pos),
                "{pos}"
            );
        }
    }

    #[test]
    fn a_chunk_with_all_its_data_but_no_mesh_is_not_loaded() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        assert_eq!((world.chunk_count(), world.meshed_count()), (0, 0));
        for pos in chunks_in_radius(IVec2::ZERO, 1) {
            world.insert_chunk(pos, generate_chunk(SEED, pos));
        }
        let stone = IVec3::new(5, DEEP, 5);
        assert!(world.has_data(IVec2::ZERO));
        assert!(!world.is_meshed(IVec2::ZERO));
        assert_eq!(world.block(stone), None); // 碰撞时实心、拾取时空气
        world.mark_meshed(IVec2::ZERO);
        assert!(world.is_meshed(IVec2::ZERO));
        assert_eq!(world.block(stone), Some(Block::Stone));
        assert_eq!(world.meshed_count(), 1);
    }

    #[test]
    fn unmarking_a_mesh_unloads_the_chunk_but_keeps_its_data() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.unmark_meshed(IVec2::ZERO);
        assert!(!world.is_meshed(IVec2::ZERO));
        assert_eq!(world.block(IVec3::new(5, DEEP, 5)), None);
        assert_eq!(world.meshed_count(), 8);
        assert!(!world.meshed_chunks().any(|pos| pos == IVec2::ZERO));
        assert!(world.has_data(IVec2::ZERO));
    }

    #[test]
    fn edits_are_put_back_when_a_chunk_is_generated_again() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let dug = IVec3::new(5, DEEP, 5);
        let placed = IVec3::new(6, 120, 6);
        world.set_block(dug, Block::Air).unwrap();
        world.set_block(placed, Block::Stone).unwrap();
        world.set_block(placed, Block::Planks).unwrap(); // 同一格改两次，以最后一次为准
        for pos in chunks_in_radius(IVec2::ZERO, 1) {
            world.unmark_meshed(pos);
        }
        world.remove_chunk(IVec2::ZERO);
        assert!(!world.has_data(IVec2::ZERO));
        world.insert_chunk(IVec2::ZERO, generate_chunk(SEED, IVec2::ZERO));
        world.mark_meshed(IVec2::ZERO);
        assert_eq!(world.block(dug), Some(Block::Air));
        assert_eq!(world.block(placed), Some(Block::Planks));
    }

    #[test]
    #[should_panic]
    fn a_chunk_without_all_its_neighbors_data_cannot_be_meshed() {
        let mut world = World::new(crate::maps::hills_with_seed(SEED));
        world.insert_chunk(IVec2::ZERO, generate_chunk(SEED, IVec2::ZERO));
        world.mark_meshed(IVec2::ZERO);
    }

    #[test]
    #[should_panic]
    fn data_next_to_a_meshed_chunk_cannot_be_removed() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.remove_chunk(IVec2::new(2, 0)); // 区块 (1, 0) 有网格，它要用 (2, 0) 的数据
    }

    /// 区块 (1, 0) 最东边挖一个洞，这时区块 (2, 0) 还没有网格。之后建它的网格，要按挖过以后的数据建：
    /// 洞深埋在地下、四周都是石头，它的东侧壁是区块 (2, 0) 的一个面，比没挖过时正好多 1 个。
    #[test]
    fn a_chunk_meshed_after_an_edit_next_to_it_shows_the_edit() {
        let hole = IVec3::new(31, DEEP, 7); // 区块 (1, 0) 最东边一列
        let east = IVec2::new(2, 0);
        // 有网格的是 x 方向的区块 -1..=1；区块 (2, 0) 只有数据。
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.set_block(hole, Block::Air).unwrap();
        loader::load_now(&mut world, IVec2::new(1, 0), 1);
        assert!(world.is_meshed(east));
        assert_eq!(world.block(hole), Some(Block::Air));
        let untouched = World::generate(crate::maps::hills_with_seed(SEED), IVec2::new(1, 0), 1);
        assert_eq!(faces(&world, east), faces(&untouched, east) + 1);
        assert_eq!(faces(&world, east), brute_force_faces(&world, east));
    }

    #[test]
    fn a_border_edit_still_shows_on_both_sides_after_walking_away_and_back() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let border = IVec3::new(0, DEEP, 7); // 区块 (0, 0) 最西边一列，挨着区块 (-1, 0)
        world.set_block(border, Block::Air).unwrap();
        let sides = [IVec2::ZERO, IVec2::new(-1, 0)];
        let expected = sides.map(|pos| faces(&world, pos));
        loader::load_now(&mut world, IVec2::new(20, 0), 1);
        assert!(sides.iter().all(|&pos| !world.has_data(pos)));
        loader::load_now(&mut world, IVec2::ZERO, 1);
        assert_eq!(world.block(border), Some(Block::Air));
        assert_eq!(sides.map(|pos| faces(&world, pos)), expected);
    }

    /// 取走要重建网格的区块（`take_dirty`），放进集合里比较（顺序不重要）。
    fn dirty(world: &mut World) -> HashSet<IVec2> {
        world.take_dirty().into_iter().collect()
    }

    /// 区块 `pos` 现在的版本号。
    fn version(world: &World, pos: IVec2) -> u64 {
        world.chunks[&pos].version
    }

    #[test]
    fn every_change_to_a_chunk_gets_a_version_never_used_before() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1); // 数据 5 × 5，网格 3 × 3
        let mut seen: HashSet<u64> = world
            .data_chunks()
            .map(|pos| version(&world, pos))
            .collect();
        assert_eq!(seen.len(), 25);
        let untouched = version(&world, IVec2::ZERO);
        world
            .set_block(IVec3::new(20, DEEP, 5), Block::Air)
            .unwrap(); // 区块 (1, 0) 的中间
        assert!(seen.insert(version(&world, IVec2::new(1, 0))));
        assert_eq!(version(&world, IVec2::ZERO), untouched);
        // 卸载以后重新生成：数据一模一样，版本号也是新的
        let edge = IVec2::new(2, 0);
        for z in -1..=1 {
            world.unmark_meshed(IVec2::new(1, z));
        }
        world.remove_chunk(edge);
        world.insert_chunk(edge, generate_chunk(SEED, edge));
        assert!(seen.insert(version(&world, edge)));
    }

    #[test]
    fn a_snapshot_keeps_the_data_it_was_taken_with() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let snapshot = world.snapshot(IVec2::ZERO).unwrap();
        let faces_before = snapshot.mesh().1.len() / 6;
        world.set_block(IVec3::new(5, DEEP, 5), Block::Air).unwrap();
        // 写时复制：世界里换成了改过的副本，快照手里还是原来那一份
        assert_eq!(snapshot.mesh().1.len() / 6, faces_before);
        assert_eq!(faces(&world, IVec2::ZERO), faces_before + 6); // 深埋的石头挖掉，四周 6 个面露出来
    }

    #[test]
    fn a_snapshot_is_current_until_any_of_its_9_chunks_changes() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let center = world.snapshot(IVec2::ZERO).unwrap();
        let corner = world.snapshot(IVec2::new(-1, -1)).unwrap(); // 它的 3 × 3：x、z 都在 -2..=0
        assert!(world.is_current(IVec2::ZERO, &center.versions()));
        assert!(world.is_current(IVec2::new(-1, -1), &corner.versions()));
        world
            .set_block(IVec3::new(20, DEEP, 20), Block::Air)
            .unwrap(); // 区块 (1, 1)：(0, 0) 的对角邻居
        assert!(!world.is_current(IVec2::ZERO, &center.versions()));
        assert!(world.is_current(IVec2::new(-1, -1), &corner.versions()));
    }

    #[test]
    fn a_snapshot_stays_out_of_date_after_a_neighbor_is_removed_and_generated_again() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let east = IVec2::new(1, 0);
        let snapshot = world.snapshot(east).unwrap();
        for z in -1..=1 {
            world.unmark_meshed(IVec2::new(1, z));
        }
        let edge = IVec2::new(2, 0);
        world.remove_chunk(edge);
        assert!(!world.is_current(east, &snapshot.versions())); // 邻居的数据没了
        world.insert_chunk(edge, generate_chunk(SEED, edge));
        assert!(world.snapshot(east).is_some());
        assert!(!world.is_current(east, &snapshot.versions())); // 数据一模一样，版本号是新的
    }

    /// 区块 `pos` 的网格里有几个面（每个面 2 个三角形、6 个索引）。
    fn faces(world: &World, pos: IVec2) -> usize {
        world.mesh(pos).unwrap().1.len() / 6
    }

    /// 数一个区块里看得见的面：每个面挨着的那一格，用世界坐标到 `world.chunks` 里直接查。
    fn brute_force_faces(world: &World, chunk_pos: IVec2) -> usize {
        let chunk = &world.chunks[&chunk_pos].chunk;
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
                            world.chunks[&pos].chunk.get(local).is_transparent()
                        };
                        faces += usize::from(visible);
                    }
                }
            }
        }
        faces
    }
}
