//! 怪物用的小随机数生成器：xorshift64。
//!
//! 怪物生成在哪一列、游荡时往哪走都要随机数。不加 `rand` 依赖，自己写一个最简单的：
//! xorshift64 只有一个 64 位的状态，每取一个数就把状态"左移异或、右移异或、左移异或"各一次：
//!
//! ```text
//! x ^= x << 13;
//! x ^= x >> 7;
//! x ^= x << 17;
//! ```
//!
//! 只要状态不是 0，这三步会把 2⁶⁴ − 1 个非零状态全部走一遍才重复，统计上也够均匀，
//! 对游戏来说绰绰有余（不能用在密码学上）。状态是 0 时它永远是 0，所以种子不能是 0。
//!
//! 同一个种子永远得到同一串数，测试可以重现。怪物只在主线程上更新、按顺序取数，
//! 一个生成器就够了（「地形生成」那条"不要用共享的随机数生成器"是为多线程定的）。

/// 种子是 0 时换成这个数（任何非零数都行；这是 2⁶⁴ 除以黄金分割比，常被用来打散种子）。
const ZERO_SEED_REPLACEMENT: u64 = 0x9E37_79B9_7F4A_7C15;

pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let state = if seed == 0 {
            ZERO_SEED_REPLACEMENT
        } else {
            seed
        };
        Rng { state }
    }

    /// 下一个 64 位随机数。
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// [0, 1) 里的随机小数。f32 的尾数只有 24 位，所以取高 24 位除以 2²⁴：
    /// 结果是 0、1/2²⁴、2/2²⁴……最大 1 − 1/2²⁴，永远不会等于 1。
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    /// low 到 high 之间的随机小数。`next_f32` 小于 1，但乘完加完以后浮点舍入
    /// 偶尔（概率约 2⁻²⁴）会正好得到 `high`；用到它的地方（角度、距离、秒数）都不在乎。
    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_numbers() {
        let (mut a, mut b, mut c) = (Rng::new(7), Rng::new(7), Rng::new(8));
        let first: Vec<u64> = (0..100).map(|_| a.next_u64()).collect();
        let second: Vec<u64> = (0..100).map(|_| b.next_u64()).collect();
        let other: Vec<u64> = (0..100).map(|_| c.next_u64()).collect();
        assert_eq!(first, second);
        assert_ne!(first, other);
    }

    #[test]
    fn seed_zero_still_produces_numbers() {
        let mut rng = Rng::new(0);
        assert!((0..10).all(|_| rng.next_u64() != 0));
    }

    #[test]
    fn floats_are_in_0_to_1_and_spread_evenly() {
        let mut rng = Rng::new(2026);
        let floats: Vec<f32> = (0..10_000).map(|_| rng.next_f32()).collect();
        assert!(floats.iter().all(|&f| (0.0..1.0).contains(&f)));
        let mean = floats.iter().sum::<f32>() / floats.len() as f32;
        assert!((0.48..0.52).contains(&mean), "mean {mean}");
        assert!((0..1000).all(|_| (3.0..6.0).contains(&rng.range(3.0, 6.0))));
    }
}
