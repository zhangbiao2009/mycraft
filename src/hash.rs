//! 整数哈希：把（种子，x，y）打散成一个看起来随机的整数。
//!
//! 程序里所有"随机"的东西（贴图的噪点、地形的起伏、哪里长树）都从这里来。
//! 它不是一个按顺序吐数字的随机数生成器，而是一个纯函数：输入相同，输出永远相同。
//! 所以不管先生成哪个区块、在哪个线程里生成，同一个位置得到的结果都一样。

/// 把 (种子, x, y) 打散成一个看起来随机的整数。输入相同，输出永远相同。
///
/// 先把三个数各乘一个大奇数再异或，然后反复"右移异或、乘大奇数"，
/// 让输入的每一位都影响到输出的每一位。
///
/// 坐标是 `i32`，因为世界坐标可以是负数。`as u32` 只是按位重新解读，不改变任何一位，
/// 所以 -1 和 1 会得到完全不同的结果。
pub fn hash(seed: u32, x: i32, y: i32) -> u32 {
    let (x, y) = (x as u32, y as u32);
    let mut h =
        seed.wrapping_mul(0x9E37_79B9) ^ x.wrapping_mul(0x85EB_CA6B) ^ y.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_changes_when_any_input_changes() {
        let base = hash(1, 2, 3);
        assert_eq!(hash(1, 2, 3), base);
        assert_ne!(hash(2, 2, 3), base);
        assert_ne!(hash(1, 3, 3), base);
        assert_ne!(hash(1, 2, 4), base);
        assert_ne!(hash(1, -2, 3), base);
    }

    /// 存档（M8）只记"种子 + 改过的方块"，没改过的方块靠重新生成。hash 的结果一变，
    /// 旧存档里所有没改过的地方（地形、树、贴图）都会变样，所以把几个结果钉死。
    #[test]
    fn hash_values_never_change() {
        assert_eq!(hash(2026, 1, -1), 3_306_250_149);
        assert_eq!(hash(7, -123_456, 98_765), 1_305_699_211);
        assert_eq!(hash(u32::MAX, i32::MIN, i32::MAX), 1_802_543_397);
    }
}
