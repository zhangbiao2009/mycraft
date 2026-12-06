//! 噪声：让地形既"随机"又"连续"。
//!
//! ## 为什么不能直接用随机数
//!
//! 给每一列一个随机高度（直接用 hash），相邻两列毫无关系，地面会变成满屏的尖刺。
//! 地形需要的是"大范围看是随机的，挨着的地方是平滑的"：
//!
//! ```text
//!  每列一个随机数：  ▂█▁▇▃▁█▂▆▁▄█▁       Perlin 噪声：  ▂▃▄▅▆▆▅▄▃▃▃▄▅
//! ```
//!
//! ## Perlin 噪声
//!
//! 把平面切成边长为 1 的格子。每个格点上用 hash 随机放一个"梯度"（一个方向），
//! 可以想象成格点上立着一块朝这个方向倾斜的坡，坡在格点正上方的高度是 0。
//! 格子里的一个点 p，分别算出四个角的坡在 p 处有多高，再把四个高度平滑地混在一起：
//!
//! ```text
//!   (0,1) ↖ ─────────── ↗ (1,1)
//!         │             │
//!         │        • p  │      每个角：梯度 · (p - 角) = 这个角的坡在 p 处的高度
//!         │             │      四个高度按 p 在格子里的位置做插值
//!   (0,0) ↙ ─────────── ↘ (1,0)
//! ```
//!
//! - 格点上的值永远是 0（离格点的距离是 0），格点之间才有起伏；
//! - 插值的权重不是直接用 p 在格子里的位置 t，而是 fade 曲线 6t⁵ − 15t⁴ + 10t³。
//!   它在 t = 0 和 t = 1 处的斜率和弯曲程度都是 0，所以跨过格子边界时坡度是连续的，
//!   看不到一道道折痕。
//!
//! ## fBm（分形布朗运动）
//!
//! 一层 Perlin 只有一种大小的起伏。把几层叠起来，每一层频率翻倍（起伏更密）、
//! 振幅减半（更矮）：第 0 层是大山丘，后面几层是越来越小的坑洼。
//!
//! ```text
//!  第 0 层  ▁▂▃▄▅▆▆▅▄▃▂▁▁▂▃     大山丘
//!  第 1 层  ▃▅▃▂▃▅▃▂▃▅▃▂▃▅▃     半高、两倍密
//!  第 2 层  ▄▃▄▅▄▃▄▅▄▃▄▅▄▃▄     更矮、更密
//!  相加     有大起伏、也有细节的地形
//! ```

use crate::hash::hash;

/// 格点上的 8 个梯度方向：4 个斜向、4 个沿坐标轴。
/// 斜向的长度是 √2，这样算出来的噪声正好落在 [-1, 1] 里。
const GRADIENTS: [(f32, f32); 8] = [
    (1.0, 1.0),
    (-1.0, 1.0),
    (1.0, -1.0),
    (-1.0, -1.0),
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
];

/// 2D Perlin 噪声，结果在 [-1, 1] 里。同样的 seed 和坐标永远得到同样的值，在整数格点上为 0。
pub fn perlin(seed: u32, x: f32, z: f32) -> f32 {
    // 点所在格子的左下角。用 floor 而不是 `as i32`：`as` 是向零取整，-0.5 会变成 0，
    // 负数坐标就落到了错误的格子里。
    let (x0, z0) = (x.floor(), z.floor());
    let (cell_x, cell_z) = (x0 as i32, z0 as i32);
    // 点在格子里的位置，0..1。
    let (fx, fz) = (x - x0, z - z0);

    // 格点 (cell_x + dx, cell_z + dz) 的坡在点 p 处的高度：梯度 · (p - 格点)。
    let corner = |dx: i32, dz: i32| {
        let (gx, gz) = GRADIENTS[(hash(seed, cell_x + dx, cell_z + dz) % 8) as usize];
        gx * (fx - dx as f32) + gz * (fz - dz as f32)
    };

    let (u, v) = (fade(fx), fade(fz));
    let near = lerp(corner(0, 0), corner(1, 0), u);
    let far = lerp(corner(0, 1), corner(1, 1), u);
    lerp(near, far, v)
}

/// 把几层 Perlin 叠起来（fBm）。第 `o` 层（从 0 开始）频率是 2^o、振幅是 0.5^o，
/// 每层用不同的种子，免得各层的起伏对在一起。最后除以振幅之和，结果仍在 [-1, 1] 里。
pub fn fbm(seed: u32, x: f32, z: f32, octaves: u32) -> f32 {
    let (mut sum, mut total_amplitude) = (0.0, 0.0);
    let (mut amplitude, mut frequency) = (1.0, 1.0);
    for octave in 0..octaves {
        sum += amplitude * perlin(seed.wrapping_add(octave), x * frequency, z * frequency);
        total_amplitude += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    sum / total_amplitude
}

/// fade 曲线 6t⁵ − 15t⁴ + 10t³：0 → 0，1 → 1，两头又平又缓。
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// 线性插值：t = 0 得到 a，t = 1 得到 b。
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u32 = 2026;

    /// 在 [-20, 20)² 里按 0.37 的步长取样。步长不是整数，取样点会落在格子里的各种位置。
    fn samples() -> impl Iterator<Item = (f32, f32)> {
        (0..108)
            .flat_map(|i| (0..108).map(move |j| (-20.0 + i as f32 * 0.37, -20.0 + j as f32 * 0.37)))
    }

    #[test]
    fn perlin_is_zero_on_lattice_points() {
        for x in -3..=3 {
            for z in -3..=3 {
                assert_eq!(perlin(SEED, x as f32, z as f32), 0.0, "({x}, {z})");
            }
        }
    }

    #[test]
    fn perlin_stays_between_minus_one_and_one() {
        for (x, z) in samples() {
            let v = perlin(SEED, x, z);
            assert!((-1.0..=1.0).contains(&v), "{v} at ({x}, {z})");
        }
    }

    #[test]
    fn perlin_is_continuous() {
        for (x, z) in samples() {
            let step = (perlin(SEED, x + 0.01, z) - perlin(SEED, x, z)).abs();
            assert!(step < 0.05, "jump of {step} at ({x}, {z})");
        }
    }

    #[test]
    fn perlin_depends_on_the_seed() {
        assert!(samples().any(|(x, z)| perlin(1, x, z) != perlin(2, x, z)));
    }

    #[test]
    fn fbm_with_one_octave_is_plain_perlin() {
        for (x, z) in samples() {
            assert_eq!(fbm(SEED, x, z, 1), perlin(SEED, x, z));
        }
    }

    #[test]
    fn fbm_stays_between_minus_one_and_one() {
        for (x, z) in samples() {
            let v = fbm(SEED, x, z, 4);
            assert!((-1.0..=1.0).contains(&v), "{v} at ({x}, {z})");
        }
    }

    /// 见 terrain.rs 的 `the_terrain_and_trees_for_a_seed_never_change`：
    /// 存档靠同一个种子重新生成没改过的方块，噪声的结果不能悄悄变掉。
    #[test]
    fn noise_values_for_a_seed_never_change() {
        for ((x, z), expected_perlin, expected_fbm) in [
            ((0.3, 0.7), -0.341_647_4, -0.187_768_6),
            ((-12.25, 3.5), 0.737_060_55, 0.259_765_63),
            ((101.9, -47.1), -0.000_848_591_3, -0.040_734_164),
        ] {
            assert!(
                (perlin(SEED, x, z) - expected_perlin).abs() < 1e-6,
                "perlin ({x}, {z})"
            );
            assert!(
                (fbm(SEED, x, z, 4) - expected_fbm).abs() < 1e-6,
                "fbm ({x}, {z})"
            );
        }
    }
}
