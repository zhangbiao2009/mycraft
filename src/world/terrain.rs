//! 地形生成：用噪声算出每一列地面有多高，按高度一层层填上石头、土、草（低处是沙子），最后种树。
//!
//! ## 为什么所有"随机"都来自 hash(种子, 坐标)
//!
//! 常见的随机数生成器按顺序吐数字：第 1 次调用得到 a，第 2 次得到 b……用它生成地形，
//! 结果就取决于"先生成哪个区块"。现在区块是按固定顺序一个个生成的，看不出问题；
//! 但 M6b 会把区块生成挪到后台线程，顺序每次都不一样，同一个种子就会长出不同的世界。
//! 这里所有随机都由 hash(种子, 坐标) 算出来：同一个位置永远得到同一个结果，和生成顺序无关。
//!
//! ## 为什么树离区块边缘至少 2 格
//!
//! 树冠的半径是 2 格。树干离边缘至少 2 格，整棵树就都在这个区块里：
//! 生成一个区块时不用去改邻居区块，每个区块都能单独生成。

use glam::{IVec2, IVec3};

use crate::hash::hash;
use crate::world::block::Block;
use crate::world::chunk::{CHUNK_SIZE, Chunk, chunk_origin};
use crate::world::noise::fbm;

/// 噪声的"比例尺"：世界坐标先除以它再送进噪声。越大，山丘越宽、越平缓。
const TERRAIN_SCALE: f32 = 80.0;
/// 地面的平均高度。
const BASE_HEIGHT: f32 = 64.0;
/// 噪声值（-1..1）乘以它，就是地面比平均高度高（或低）多少格。
const HEIGHT_AMPLITUDE: f32 = 44.0;
/// fBm 叠几层 Perlin。
const TERRAIN_OCTAVES: u32 = 4;
/// 地面高度最低和最高是多少。最高 90，上面留出空间给树冠。
const MIN_HEIGHT: i32 = 40;
const MAX_HEIGHT: i32 = 90;
/// 草下面有几层土。
const DIRT_LAYERS: i32 = 3;
/// 地面不高于这个高度时，表面 4 层是沙子而不是土和草：低洼的地方像一片沙滩。
const SAND_MAX_HEIGHT: i32 = 54;
/// 平均每多少列草地长一棵树。
const TREE_CHANCE: u32 = 50;
/// 树干离区块边缘至少几格（等于树冠的半径）。
const TREE_MARGIN: i32 = 2;
/// 种树用的 hash 和地形用的错开（这个数是 "tree" 四个字母的 ASCII 码），免得树的位置和地形起伏有关联。
const TREE_SALT: u32 = 0x7472_6565;

/// 世界坐标 (x, z) 这一列最上面那个实心方块（草或沙子）的 y，在 40..=90 之间。
pub fn surface_height(seed: u32, x: i32, z: i32) -> i32 {
    let noise = fbm(
        seed,
        x as f32 / TERRAIN_SCALE,
        z as f32 / TERRAIN_SCALE,
        TERRAIN_OCTAVES,
    );
    ((BASE_HEIGHT + HEIGHT_AMPLITUDE * noise).round() as i32).clamp(MIN_HEIGHT, MAX_HEIGHT)
}

/// 生成一个区块：先按高度填满全部 256 列，再种树。
pub fn generate_chunk(seed: u32, chunk_pos: IVec2) -> Chunk {
    let mut chunk = Chunk::new();
    let origin = chunk_origin(chunk_pos);
    for z in 0..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            let height = surface_height(seed, origin.x + x, origin.z + z);
            fill_column(&mut chunk, x, z, height);
        }
    }
    // 先填完地面再种树：要是边填边种，树叶会被后面填的列盖掉。
    let inner = TREE_MARGIN..CHUNK_SIZE - TREE_MARGIN;
    for z in inner.clone() {
        for x in inner.clone() {
            let (world_x, world_z) = (origin.x + x, origin.z + z);
            // 先用一次 hash 决定长不长树，长才去算地面高度：平均 50 列才有一列长树，
            // 而 surface_height 要算 4 层噪声，比一次 hash 贵得多。
            let Some(trunk_height) = tree_height(seed, world_x, world_z) else {
                continue;
            };
            let ground = IVec3::new(x, surface_height(seed, world_x, world_z), z);
            if chunk.get(ground) == Block::Grass {
                place_tree(&mut chunk, ground, trunk_height);
            }
        }
    }
    chunk
}

/// 填一列（区块内坐标），地面高度是 `height`：
/// 最上面是草，草下面 3 层土，再往下全是石头；低洼处（不高于 `SAND_MAX_HEIGHT`）表面 4 层换成沙子。
fn fill_column(chunk: &mut Chunk, x: i32, z: i32, height: i32) {
    for y in 0..=height {
        let block = if y < height - DIRT_LAYERS {
            Block::Stone
        } else if height <= SAND_MAX_HEIGHT {
            Block::Sand
        } else if y < height {
            Block::Dirt
        } else {
            Block::Grass
        };
        chunk.set(IVec3::new(x, y, z), block);
    }
}

/// 世界坐标 (x, z) 这一列长不长树；长的话树干有几格（4–6）。
fn tree_height(seed: u32, x: i32, z: i32) -> Option<i32> {
    trunk_height(hash(seed ^ TREE_SALT, x, z), TREE_CHANCE)
}

/// 从一列的哈希 `h` 看这一列长不长树：大约每 `chance` 列一棵（`h` 是 `chance` 的倍数）；
/// 长的话树干 4–6 格，也从同一个哈希里取。地形种树和 `meadow` 地图种树都按这一条。
pub(crate) fn trunk_height(h: u32, chance: u32) -> Option<i32> {
    h.is_multiple_of(chance)
        .then(|| 4 + (h / chance % 3) as i32)
}

/// 种一棵树。`ground` 是树下那格草（区块内坐标）。树叶只放进空气，不会盖掉树干和地面。
fn place_tree(chunk: &mut Chunk, ground: IVec3, trunk_height: i32) {
    for (pos, block) in tree_blocks(ground, trunk_height) {
        if block == Block::Wood || chunk.get(pos) == Block::Air {
            chunk.set(pos, block);
        }
    }
}

/// 一棵树的每一格：先是树干（从 `ground` 上面一格往上 `trunk_height` 格），再是树冠。
/// 树冠不包括树干占着的格子。地形种树（`place_tree`）和地图上种树（`maps::Builder::tree`）
/// 都用它，两边的树长得一样。
///
/// ```text
///  顶上一层（十字）      树干顶端和下面一层（5×5 去掉四个角）
///        L                   . L L L .
///      L L L                 L L L L L
///        L                   L L W L L     W = 树干
///                            L L L L L
///                            . L L L .
/// ```
pub(crate) fn tree_blocks(ground: IVec3, trunk_height: i32) -> Vec<(IVec3, Block)> {
    let top = ground.y + trunk_height;
    let mut blocks: Vec<(IVec3, Block)> = (ground.y + 1..=top)
        .map(|y| (IVec3::new(ground.x, y, ground.z), Block::Wood))
        .collect();
    for y in top - 1..=top + 1 {
        for dz in -2..=2_i32 {
            for dx in -2..=2_i32 {
                let in_crown = if y <= top {
                    !(dx.abs() == 2 && dz.abs() == 2)
                } else {
                    dx.abs() + dz.abs() <= 1
                };
                let trunk = dx == 0 && dz == 0 && y <= top;
                if in_crown && !trunk {
                    blocks.push((IVec3::new(ground.x + dx, y, ground.z + dz), Block::Leaves));
                }
            }
        }
    }
    blocks
}

/// 平地（M12a 的 `Terrain::Flat`）的一个区块：每一列的地面都在 `height`，分层和山地一样（见 `fill_column`），不长树。
pub fn flat_chunk(height: i32) -> Chunk {
    let mut chunk = Chunk::new();
    for z in 0..CHUNK_SIZE {
        for x in 0..CHUNK_SIZE {
            fill_column(&mut chunk, x, z, height);
        }
    }
    chunk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{CHUNK_HEIGHT, chunk_origin};
    use glam::IVec2;

    const SEED: u32 = 2026;

    /// 原点周围 304 × 304 格，每隔 2 格取一列。R = 8 时数据区正好这么大。
    fn sample_columns() -> impl Iterator<Item = (i32, i32)> {
        (-152..152)
            .step_by(2)
            .flat_map(|x| (-152..152).step_by(2).map(move |z| (x, z)))
    }

    /// 区块 (-2..=1, -2..=1) 这 16 个，一半坐标是负数。
    fn sample_chunks() -> impl Iterator<Item = IVec2> {
        (-2..=1).flat_map(|cx| (-2..=1).map(move |cz| IVec2::new(cx, cz)))
    }

    /// 整个区块里有多少个 `block`。
    fn count(chunk: &Chunk, block: Block) -> usize {
        (0..CHUNK_HEIGHT)
            .flat_map(|y| {
                (0..CHUNK_SIZE).flat_map(move |z| (0..CHUNK_SIZE).map(move |x| IVec3::new(x, y, z)))
            })
            .filter(|&local| chunk.get(local) == block)
            .count()
    }

    #[test]
    fn surface_height_stays_between_40_and_90() {
        for (x, z) in sample_columns() {
            let h = surface_height(SEED, x, z);
            assert!((40..=90).contains(&h), "{h} at ({x}, {z})");
        }
    }

    #[test]
    fn terrain_has_hills() {
        let heights: Vec<i32> = sample_columns()
            .map(|(x, z)| surface_height(SEED, x, z))
            .collect();
        let (min, max) = (heights.iter().min().unwrap(), heights.iter().max().unwrap());
        assert!(max - min >= 20, "heights only span {min}..={max}");
    }

    #[test]
    fn surface_height_changes_gradually() {
        for (x, z) in sample_columns() {
            let step = (surface_height(SEED, x + 1, z) - surface_height(SEED, x, z)).abs();
            assert!(step <= 3, "a {step}-block cliff at ({x}, {z})");
        }
    }

    #[test]
    fn a_column_is_stone_then_three_dirt_then_grass() {
        let mut chunk = Chunk::new();
        fill_column(&mut chunk, 3, 4, 70);
        let at = |y| chunk.get(IVec3::new(3, y, 4));
        assert!((0..=66).all(|y| at(y) == Block::Stone));
        assert!((67..=69).all(|y| at(y) == Block::Dirt));
        assert_eq!(at(70), Block::Grass);
        assert!((71..CHUNK_HEIGHT).all(|y| at(y) == Block::Air));
        assert_eq!(chunk.get(IVec3::new(4, 70, 4)), Block::Air);
    }

    #[test]
    fn low_ground_is_sand_instead_of_grass_and_dirt() {
        let mut chunk = Chunk::new();
        fill_column(&mut chunk, 3, 4, 54);
        let at = |y| chunk.get(IVec3::new(3, y, 4));
        assert!((0..=50).all(|y| at(y) == Block::Stone));
        assert!((51..=54).all(|y| at(y) == Block::Sand));
        assert_eq!(at(55), Block::Air);
    }

    #[test]
    fn a_tree_is_a_trunk_with_leaves_around_its_top() {
        let mut chunk = Chunk::new();
        place_tree(&mut chunk, IVec3::new(8, 64, 8), 5);
        assert_eq!(count(&chunk, Block::Wood), 5);
        assert_eq!(count(&chunk, Block::Leaves), 45);
        assert!((65..=69).all(|y| chunk.get(IVec3::new(8, y, 8)) == Block::Wood));
        assert_eq!(chunk.get(IVec3::new(8, 70, 8)), Block::Leaves);
        assert_eq!(chunk.get(IVec3::new(10, 69, 8)), Block::Leaves);
        assert_eq!(chunk.get(IVec3::new(10, 69, 10)), Block::Air); // 5×5 的四个角是空的
        assert_eq!(chunk.get(IVec3::new(8, 71, 8)), Block::Air);
    }

    #[test]
    fn trees_grow_only_on_grass_at_least_two_blocks_from_the_chunk_edge() {
        let mut trees = 0;
        for pos in sample_chunks() {
            let chunk = generate_chunk(SEED, pos);
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let wood = |y| chunk.get(IVec3::new(x, y, z)) == Block::Wood;
                    let Some(bottom) = (0..CHUNK_HEIGHT).find(|&y| wood(y)) else {
                        continue;
                    };
                    trees += 1;
                    assert!(
                        (2..=13).contains(&x) && (2..=13).contains(&z),
                        "tree at ({x}, {z}) in {pos}"
                    );
                    assert_eq!(
                        chunk.get(IVec3::new(x, bottom - 1, z)),
                        Block::Grass,
                        "({x}, {z}) in {pos}"
                    );
                    let trunk = (bottom..CHUNK_HEIGHT).take_while(|&y| wood(y)).count();
                    assert!(
                        (4..=6).contains(&trunk),
                        "trunk of {trunk} at ({x}, {z}) in {pos}"
                    );
                }
            }
        }
        assert!(trees >= 10, "only {trees} trees in 16 chunks");
    }

    /// spec §6 要求的确定性测试：先生成 A 再生成 B，和先 B 后 A，结果完全相同。
    #[test]
    fn chunk_generation_does_not_depend_on_order() {
        let (a, b) = (IVec2::new(0, 0), IVec2::new(-1, 2));
        let a_first = generate_chunk(SEED, a);
        let b_second = generate_chunk(SEED, b);
        let b_first = generate_chunk(SEED, b);
        let a_second = generate_chunk(SEED, a);
        assert!(a_first == a_second);
        assert!(b_first == b_second);
    }

    #[test]
    fn a_different_seed_gives_a_different_world() {
        assert!(generate_chunk(1, IVec2::ZERO) != generate_chunk(2, IVec2::ZERO));
    }

    /// 每个区块装的是它自己那块地：每一列的地面高度，等于用这一列的**世界坐标**算出的高度。
    /// 区块坐标用错（比如负数区块取了绝对值，变成正数区块的镜像）时，这里会失败；
    /// 接缝测试抓不到这种错，因为它和网格生成器看的是同一份（错的）数据。
    #[test]
    fn every_column_tops_out_at_the_surface_height_of_its_world_position() {
        for pos in sample_chunks() {
            let chunk = generate_chunk(SEED, pos);
            let origin = chunk_origin(pos);
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let h = surface_height(SEED, origin.x + x, origin.z + z);
                    let top = chunk.get(IVec3::new(x, h, z));
                    let above = chunk.get(IVec3::new(x, h + 1, z));
                    assert!(
                        matches!(top, Block::Grass | Block::Sand),
                        "({x}, {z}) in {pos}"
                    );
                    assert!(
                        matches!(above, Block::Air | Block::Wood | Block::Leaves),
                        "({x}, {z}) in {pos}"
                    );
                }
            }
        }
    }

    /// 树长在哪，由这一列的**世界坐标**决定：不同区块里的树不会排成一模一样的格局。
    #[test]
    fn trees_stand_exactly_where_tree_height_says_on_grass() {
        for pos in sample_chunks() {
            let chunk = generate_chunk(SEED, pos);
            let origin = chunk_origin(pos);
            for z in TREE_MARGIN..CHUNK_SIZE - TREE_MARGIN {
                for x in TREE_MARGIN..CHUNK_SIZE - TREE_MARGIN {
                    let (world_x, world_z) = (origin.x + x, origin.z + z);
                    let h = surface_height(SEED, world_x, world_z);
                    let on_grass = chunk.get(IVec3::new(x, h, z)) == Block::Grass;
                    let expected = on_grass && tree_height(SEED, world_x, world_z).is_some();
                    let has_trunk = chunk.get(IVec3::new(x, h + 1, z)) == Block::Wood;
                    assert_eq!(has_trunk, expected, "({x}, {z}) in {pos}");
                }
            }
        }
    }

    /// 存档（M8）只记"种子 + 改过的方块"，没改过的方块下次启动时用同一个种子重新生成。
    /// 所以同一个种子的地面高度、每一列长不长树（树干多高）不能随着代码修改悄悄变掉：
    /// 这里把一些结果钉死，改了算法这个测试就会失败，那时要想清楚旧存档怎么办。
    /// 钉的是每一列的判定 `tree_height`；离区块边太近的列最后不种树（比如 (30, -31)），
    /// 所以这 80 个不完全等于实际长出来的树。
    #[test]
    fn the_terrain_and_trees_for_a_seed_never_change() {
        for (x, z, height) in [
            (0, 0, 64),
            (100, -37, 56),
            (-250, 999, 71),
            (12345, -6789, 57),
            (-4321, -8765, 60),
        ] {
            assert_eq!(surface_height(SEED, x, z), height, "({x}, {z})");
        }
        let trees: Vec<(i32, i32, i32)> = (-32..32)
            .flat_map(|z| (-32..32).map(move |x| (x, z)))
            .filter_map(|(x, z)| tree_height(SEED, x, z).map(|h| (x, z, h)))
            .collect();
        assert_eq!(trees.len(), 80);
        assert_eq!(
            trees[..8],
            [
                (-3, -31, 6),
                (30, -31, 5),
                (-28, -30, 5),
                (9, -30, 4),
                (12, -30, 6),
                (4, -29, 5),
                (6, -29, 5),
                (15, -28, 4)
            ]
        );
    }

    #[test]
    fn tree_trunks_are_4_5_or_6_blocks_tall_and_all_three_occur() {
        let heights: std::collections::HashSet<i32> = (-100..100)
            .flat_map(|z| (-100..100).map(move |x| (x, z)))
            .filter_map(|(x, z)| tree_height(SEED, x, z))
            .collect();
        assert_eq!(heights, std::collections::HashSet::from([4, 5, 6]));
    }
}
