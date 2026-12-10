//! 区块：世界被切成一根根 16 × 128 × 16 的柱子，每根柱子是一个区块。
//!
//! 为什么要分块：整个世界的方块数据太大，不能一次全部生成和画出来。分成区块以后，
//! 只需要生成、画出玩家附近的那些；改了一个方块，也只需要重建它所在区块的网格。

use glam::{IVec2, IVec3, Vec3};

use crate::world::block::Block;

/// 区块在 X 和 Z 方向上的边长（格）。
pub const CHUNK_SIZE: i32 = 16;
/// 区块的高度（格），也就是整个世界的高度：方块的 y 范围是 0..=127。
pub const CHUNK_HEIGHT: i32 = 128;
/// 一个区块里一共有多少格。
const CHUNK_VOLUME: usize = (CHUNK_SIZE * CHUNK_HEIGHT * CHUNK_SIZE) as usize;

/// 一个区块的方块数据：一个扁平数组，每格 1 个字节，一共 32 KB。
///
/// 用 `Box` 放在堆上：区块会被到处传递，放在栈上的话，每次移动都要复制 32 KB。
///
/// 能用 `==` 比较（测试里检查"同样的种子生成同样的区块"），但不派生 `Debug`：
/// 打印 32768 个方块没法看。
///
/// 能复制（`Clone`）：主线程改方块时，如果后台线程手里还拿着这份数据，
/// `Arc::make_mut` 要先复制一份再改（写时复制，见 `World::set_block`）。
#[derive(Clone, PartialEq)]
pub struct Chunk {
    blocks: Box<[Block; CHUNK_VOLUME]>,
}

impl Chunk {
    /// 全是空气的区块。
    pub fn new() -> Chunk {
        // 先建一个 Vec 再转成定长数组：数组直接在堆上创建，不用先在栈上建一遍再复制过去。
        let blocks = vec![Block::Air; CHUNK_VOLUME]
            .into_boxed_slice()
            .try_into()
            .expect("the Vec has exactly CHUNK_VOLUME elements");
        Chunk { blocks }
    }

    /// 读区块内坐标 `local` 处的方块。`local` 必须在区块范围内。
    pub fn get(&self, local: IVec3) -> Block {
        self.blocks[index(local)]
    }

    /// 写区块内坐标 `local` 处的方块。`local` 必须在区块范围内。
    pub fn set(&mut self, local: IVec3, block: Block) {
        self.blocks[index(local)] = block;
    }
}

/// 区块内坐标 → 数组下标。整个程序只用这一个函数算下标。
///
/// 排列顺序是 x 变化最快，其次 z，最后 y：`(y * 16 + z) * 16 + x`。
/// 按 y、z、x 三层循环遍历区块时，下标正好依次加 1，访问的内存是连续的，对 CPU 缓存最友好。
fn index(local: IVec3) -> usize {
    debug_assert!(
        (0..CHUNK_SIZE).contains(&local.x)
            && (0..CHUNK_HEIGHT).contains(&local.y)
            && (0..CHUNK_SIZE).contains(&local.z),
        "block {local} is outside the chunk"
    );
    ((local.y * CHUNK_SIZE + local.z) * CHUNK_SIZE + local.x) as usize
}

/// 区块 `chunk_pos` 的最小角在世界里的方块坐标（y 为 0）：区块内坐标加上它，就是世界坐标。
/// 和 `split_block_pos` 正好相反。
pub fn chunk_origin(chunk_pos: IVec2) -> IVec3 {
    IVec3::new(chunk_pos.x * CHUNK_SIZE, 0, chunk_pos.y * CHUNK_SIZE)
}

/// 把方块坐标拆成（区块坐标，区块内坐标）。y 原样保留。
///
/// 负数必须用 `div_euclid` / `rem_euclid`，不能用 `/` 和 `%`。以 x = -1 为例：
/// - `-1 / 16 = 0`、`-1 % 16 = -1`：Rust 的 `/` 向 0 取整，会算成区块 0 里的第 -1 格，错了；
/// - `-1.div_euclid(16) = -1`、`-1.rem_euclid(16) = 15`：区块 -1 里的第 15 格，这才对。
pub fn split_block_pos(pos: IVec3) -> (IVec2, IVec3) {
    let chunk = IVec2::new(pos.x.div_euclid(CHUNK_SIZE), pos.z.div_euclid(CHUNK_SIZE));
    let local = IVec3::new(
        pos.x.rem_euclid(CHUNK_SIZE),
        pos.y,
        pos.z.rem_euclid(CHUNK_SIZE),
    );
    (chunk, local)
}

/// 一个位置（比如一个人的脚底）在哪个区块：先取所在的那一格方块，再拆。
pub fn chunk_containing(pos: Vec3) -> IVec2 {
    split_block_pos(pos.floor().as_ivec3()).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::Face;

    #[test]
    fn a_new_chunk_is_all_air() {
        let chunk = Chunk::new();
        for p in [
            IVec3::new(0, 0, 0),
            IVec3::new(15, 127, 15),
            IVec3::new(7, 64, 3),
        ] {
            assert_eq!(chunk.get(p), Block::Air, "{p}");
        }
    }

    #[test]
    fn set_then_get_returns_the_block_without_touching_neighbors() {
        let mut chunk = Chunk::new();
        chunk.set(IVec3::new(1, 2, 3), Block::Stone);
        assert_eq!(chunk.get(IVec3::new(1, 2, 3)), Block::Stone);
        for face in Face::ALL {
            let p = IVec3::new(1, 2, 3) + face.normal();
            assert_eq!(chunk.get(p), Block::Air, "{p}");
        }
    }

    #[test]
    fn index_covers_every_block_exactly_once() {
        let mut seen = vec![false; CHUNK_VOLUME];
        for y in 0..CHUNK_HEIGHT {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let i = index(IVec3::new(x, y, z));
                    assert!(!seen[i], "({x}, {y}, {z})");
                    seen[i] = true;
                }
            }
        }
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn chunk_containing_rounds_down_to_the_block_first() {
        assert_eq!(
            chunk_containing(Vec3::new(-0.5, 70.0, 16.2)),
            IVec2::new(-1, 1)
        );
        assert_eq!(
            chunk_containing(Vec3::new(15.99, -3.0, 0.0)),
            IVec2::new(0, 0)
        );
    }

    #[test]
    fn split_block_pos_handles_negative_coordinates() {
        // (方块坐标, 区块坐标, 区块内坐标)
        let cases = [
            (IVec3::new(0, 5, 0), IVec2::new(0, 0), IVec3::new(0, 5, 0)),
            (
                IVec3::new(15, 5, 15),
                IVec2::new(0, 0),
                IVec3::new(15, 5, 15),
            ),
            (
                IVec3::new(16, 5, -1),
                IVec2::new(1, -1),
                IVec3::new(0, 5, 15),
            ),
            (
                IVec3::new(-1, 5, -16),
                IVec2::new(-1, -1),
                IVec3::new(15, 5, 0),
            ),
            (
                IVec3::new(-17, 5, 33),
                IVec2::new(-2, 2),
                IVec3::new(15, 5, 1),
            ),
        ];
        for (pos, chunk, local) in cases {
            assert_eq!(split_block_pos(pos), (chunk, local), "{pos}");
        }
    }

    #[test]
    fn chunk_origin_is_local_zero_of_that_chunk() {
        assert_eq!(chunk_origin(IVec2::new(-2, 3)), IVec3::new(-32, 0, 48));
        for pos in [IVec2::ZERO, IVec2::new(1, -1), IVec2::new(-5, 7)] {
            assert_eq!(
                split_block_pos(chunk_origin(pos)),
                (pos, IVec3::ZERO),
                "{pos}"
            );
        }
    }
}
