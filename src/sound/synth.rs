//! 用代码合成每个声音（M10），纯函数：给一个声音和采样率，得到一串 −1..1 的采样（单声道）。
//!
//! 声音就是一串数：每秒 `rate` 个（常见的是 44100 或 48000），每个数是那一刻喇叭纸盆的位置。
//! 合成只用几样基本的东西，拼出所有的声音：
//!
//! - **噪声**：每个采样随便取一个 −1..1 的数，听起来是"沙——"。脚步、挖土、爆炸都从它开始；
//! - **正弦波**：一个纯音。频率可以从一个值滑到另一个值（`glide`），往下滑听起来像"呜—"；
//! - **低通滤波**（`lowpass`）：只让低的频率过去。噪声低通以后是闷的"噗"，截止频率越低越闷；
//!   噪声减去低通的部分就是高通，剩下尖的"嘶"；
//! - **包络**：声音的音量怎么随时间变。这里都是一下子响起来、再按指数衰减（`decay`），
//!   像敲东西；衰减的时间常数越短，声音越"干脆"；
//! - **拨弦**（`pluck`，Karplus–Strong）：见那个函数的注释；
//! - 最后每个声音开头 2 毫秒从 0 升上来、结尾 10 毫秒降到 0（`fade`）：
//!   声音要是从半空中开始、或者在半空中停下，喇叭纸盆会一下子跳过去，听起来"咔哒"一声。

use std::f32::consts::{PI, TAU};

use super::Sound;
use crate::rng::Rng;

/// 每个声音多长（秒）。
pub fn duration(sound: Sound) -> f32 {
    match sound {
        Sound::Step => 0.08,
        Sound::DigSoft => 0.15,
        Sound::DigStone => 0.12,
        Sound::DigWood => 0.14,
        Sound::Place => 0.10,
        Sound::Swing => 0.20,
        Sound::Hit => 0.15,
        Sound::MobDeath => 0.30,
        Sound::Shoot => 0.35,
        Sound::ArrowStick => 0.10,
        Sound::Hurt => 0.20,
        Sound::Death => 0.80,
        Sound::Fuse => 0.40,
        Sound::Explosion => 1.20,
        Sound::Spit => 0.10,
    }
}

/// 每个声音最响的那一下有多响（0..1）。几个声音一起响时还要加起来，所以都留着余量；
/// 脚步一直在响，最轻；爆炸最响。
fn loudness(sound: Sound) -> f32 {
    match sound {
        Sound::Step => 0.25,
        Sound::Fuse => 0.35,
        Sound::Swing => 0.45,
        Sound::Place | Sound::ArrowStick | Sound::Spit | Sound::MobDeath => 0.5,
        Sound::DigSoft | Sound::DigStone | Sound::DigWood | Sound::Shoot | Sound::Hurt => 0.6,
        Sound::Hit | Sound::Death => 0.7,
        Sound::Explosion => 0.9,
    }
}

/// 合成一个声音：采样率 `rate`，单声道，长 `duration(sound)` 秒，每个采样在 −1..1。
/// 同一个声音、同一个采样率，每次合成出来都一样（噪声的种子是固定的）。
pub fn render(sound: Sound, rate: u32) -> Vec<f32> {
    let len = (duration(sound) * rate as f32).round() as usize;
    // 每个声音的噪声用不同的种子，听起来才不会是同一段噪声。
    let seed = 0x5EED + sound.index() as u64;
    let mut out = match sound {
        // 很轻的"沙"：闷一点的噪声，很快就没了。
        Sound::Step => burst(len, seed, 900.0, 0.02, rate),
        // 闷的"噗"：低通的噪声，再垫一个往下滑的低音，像土被铲开。
        Sound::DigSoft => mix(
            burst(len, seed, 600.0, 0.04, rate),
            [(tone(140.0, 80.0, len, 0.03, rate), 0.6)],
        ),
        // 脆的"咔"：高通的噪声（只剩尖的部分），加一点短的高音。
        Sound::DigStone => mix(
            hiss(len, seed, 2_000.0, 0.025, rate),
            [(tone(900.0, 700.0, len, 0.015, rate), 0.4)],
        ),
        // 敲木头的"咚"：一个短的中音带一个高八度的泛音，开头一点点噪声当敲击声。
        Sound::DigWood => mix(
            tone(420.0, 380.0, len, 0.035, rate),
            [
                (tone(840.0, 760.0, len, 0.025, rate), 0.3),
                (burst(len, seed, 2_500.0, 0.01, rate), 0.5),
            ],
        ),
        // 低沉的"嗒"：往下滑的低音，开头一点噪声。
        Sound::Place => mix(
            tone(180.0, 110.0, len, 0.03, rate),
            [(burst(len, seed, 1_200.0, 0.008, rate), 0.4)],
        ),
        Sound::Swing => whoosh(len, seed, rate),
        // 闷的"啪"：往下滑的低音加一下噪声。
        Sound::Hit => mix(
            tone(120.0, 70.0, len, 0.05, rate),
            [(burst(len, seed, 1_500.0, 0.015, rate), 0.8)],
        ),
        // 往下滑的"啵—"：从高滑到低，带一点泛音。
        Sound::MobDeath => mix(
            tone(520.0, 160.0, len, 0.12, rate),
            [(tone(1_040.0, 320.0, len, 0.08, rate), 0.3)],
        ),
        // 弓弦"嘣"：拨弦，开头加一下尖的噪声当弦被放开的声音。
        Sound::Shoot => {
            let mut string = pluck(196.0, len, rate, seed);
            decay(&mut string, rate, 0.12);
            mix(string, [(hiss(len, seed + 100, 3_000.0, 0.005, rate), 0.3)])
        }
        // "笃"：短的往下滑的音加一下很短的噪声。
        Sound::ArrowStick => mix(
            tone(320.0, 180.0, len, 0.02, rate),
            [(burst(len, seed, 3_000.0, 0.004, rate), 0.6)],
        ),
        // 短促的下滑音，带两个泛音（听起来粗一点，不像纯音那么"干净"）。
        Sound::Hurt => rough(330.0, 200.0, len, 0.08, rate),
        // 更长、更低的下滑音。
        Sound::Death => rough(300.0, 80.0, len, 0.35, rate),
        // "嘶"：高通的噪声，慢慢减弱。
        Sound::Fuse => hiss(len, seed, 3_000.0, 0.3, rate),
        // "轰"：很低的噪声慢慢散掉，垫一个更低的滑音，开头一下脆的噪声当炸开的那一下。
        Sound::Explosion => mix(
            burst(len, seed, 350.0, 0.35, rate),
            [
                (tone(60.0, 35.0, len, 0.25, rate), 0.8),
                (burst(len, seed + 100, 3_000.0, 0.02, rate), 0.5),
            ],
        ),
        // "噗"：短的往下滑的音，加一点噪声。
        Sound::Spit => mix(
            tone(700.0, 350.0, len, 0.03, rate),
            [(burst(len, seed, 2_000.0, 0.01, rate), 0.5)],
        ),
    };
    scale_to(&mut out, loudness(sound));
    fade(&mut out, rate);
    out
}

/// `len` 个采样的白噪声，每个都在 −1..1。用 rng.rs 的 xorshift：同一个种子永远是同一段。
fn noise(len: usize, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..len).map(|_| rng.range(-1.0, 1.0)).collect()
}

/// 一阶滤波每一步跟多少（见 `lowpass`）：`a = 1 − e^(−2π · 截止频率 / 采样率)`。
fn smoothing(cutoff: f32, rate: u32) -> f32 {
    1.0 - (-TAU * cutoff / rate as f32).exp()
}

/// 一阶低通滤波，原地改：`y += a · (x − y)`，`a` 见 `smoothing`。
///
/// `y` 每一步只往 `x` 挪一点点：`x` 变得慢（低频），`y` 跟得上；`x` 变得快（高频），
/// 还没跟上 `x` 就又变回去了，所以高频被抹平了。截止频率越低，`a` 越小，跟得越慢。
fn lowpass(samples: &mut [f32], cutoff: f32, rate: u32) {
    let a = smoothing(cutoff, rate);
    let mut y = 0.0;
    for x in samples {
        y += a * (*x - y);
        *x = y;
    }
}

/// 一阶高通滤波，原地改：原来的减去低通的部分，剩下的就是高频。
fn highpass(samples: &mut [f32], cutoff: f32, rate: u32) {
    let a = smoothing(cutoff, rate);
    let mut low = 0.0;
    for x in samples {
        low += a * (*x - low);
        *x -= low;
    }
}

/// 正弦波，频率在 `len` 个采样里从 `from` 直线滑到 `to`（Hz）。
///
/// 不能直接写 `sin(2π · f(t) · t)`：频率在变的时候，那样算出来的音高不对（会滑过头）。
/// 要一步一步累加相位：每个采样相位走 `2π · 这一刻的频率 / 采样率`。
fn glide(from: f32, to: f32, len: usize, rate: u32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..len)
        .map(|i| {
            let hz = from + (to - from) * i as f32 / len as f32;
            let sample = phase.sin();
            phase = (phase + TAU * hz / rate as f32) % TAU;
            sample
        })
        .collect()
}

/// 指数衰减，原地改：第 t 秒乘以 `e^(−t / time)`。`time` 秒以后剩 37%，3 倍以后剩 5%。
fn decay(samples: &mut [f32], rate: u32, time: f32) {
    for (i, x) in samples.iter_mut().enumerate() {
        *x *= (-(i as f32 / rate as f32) / time).exp();
    }
}

/// 拨弦（Karplus–Strong）：一根弦被拨了一下。
///
/// 准备一段长度正好是一个周期（`采样率 / 频率` 个采样）的噪声，当成弦刚被拨乱的样子，
/// 然后一圈一圈地把它播出来；每播一个采样，就把它换成"它和下一个采样的平均值"再乘一点衰减。
/// 每转一圈噪声都被平均（低通）一次：尖的高频先没了，剩下一个有音高的、慢慢变闷变小的音，
/// 很像真的弦。频率由这一段的长度决定。
fn pluck(hz: f32, len: usize, rate: u32, seed: u64) -> Vec<f32> {
    /// 每转一圈损失多少：越接近 1，弦响得越久。
    const DAMPING: f32 = 0.996;
    let period = ((rate as f32 / hz).round() as usize).max(2);
    let mut line = noise(period, seed);
    (0..len)
        .map(|i| {
            let j = i % period;
            let sample = line[j];
            line[j] = DAMPING * 0.5 * (sample + line[(j + 1) % period]);
            sample
        })
        .collect()
}

/// 开头 2 毫秒从 0 升上来，结尾 10 毫秒降到 0，原地改。第一个和最后一个采样正好是 0。
fn fade(samples: &mut [f32], rate: u32) {
    let len = samples.len();
    let fade_in = ((0.002 * rate as f32) as usize).clamp(1, len);
    let fade_out = ((0.010 * rate as f32) as usize).clamp(1, len);
    for (i, x) in samples.iter_mut().enumerate() {
        let rise = (i as f32 / fade_in as f32).min(1.0);
        let fall = ((len - 1 - i) as f32 / fade_out as f32).min(1.0);
        *x *= rise * fall;
    }
}

/// 把最响的那个采样缩放到 `peak`（整段一起乘同一个数）。
fn scale_to(samples: &mut [f32], peak: f32) {
    let max = samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if max > 0.0 {
        for x in samples {
            *x *= peak / max;
        }
    }
}

/// 把每一层乘上它的音量，按顺序加到 `out` 上（每段一样长），返回加好的 `out`。
fn mix<const N: usize>(mut out: Vec<f32>, layers: [(Vec<f32>, f32); N]) -> Vec<f32> {
    for (layer, gain) in layers {
        for (x, y) in out.iter_mut().zip(&layer) {
            *x += gain * y;
        }
    }
    out
}

/// 一下噪声：低通到 `cutoff`，按 `time` 衰减。
fn burst(len: usize, seed: u64, cutoff: f32, time: f32, rate: u32) -> Vec<f32> {
    let mut out = noise(len, seed);
    lowpass(&mut out, cutoff, rate);
    decay(&mut out, rate, time);
    out
}

/// 一下尖的噪声：高通到 `cutoff`（只剩"嘶"的部分），按 `time` 衰减。
fn hiss(len: usize, seed: u64, cutoff: f32, time: f32, rate: u32) -> Vec<f32> {
    let mut out = noise(len, seed);
    highpass(&mut out, cutoff, rate);
    decay(&mut out, rate, time);
    out
}

/// 一个从 `from` 滑到 `to` 的音，按 `time` 衰减。
fn tone(from: f32, to: f32, len: usize, time: f32, rate: u32) -> Vec<f32> {
    let mut out = glide(from, to, len, rate);
    decay(&mut out, rate, time);
    out
}

/// 带两个泛音（2 倍、3 倍频）的下滑音：比纯音粗，像嗓子里出来的。
fn rough(from: f32, to: f32, len: usize, time: f32, rate: u32) -> Vec<f32> {
    mix(
        tone(from, to, len, time, rate),
        [
            (tone(2.0 * from, 2.0 * to, len, time, rate), 0.5),
            (tone(3.0 * from, 3.0 * to, len, time, rate), 0.25),
        ],
    )
}

/// 挥剑的"嗖"：噪声通过一个截止频率从 300 Hz 升到 3000 Hz 的低通（风声越来越尖），
/// 音量是半个正弦：从 0 鼓起来再落回 0，像东西从身边扫过去。
fn whoosh(len: usize, seed: u64, rate: u32) -> Vec<f32> {
    let mut out = noise(len, seed);
    let mut y = 0.0;
    for (i, x) in out.iter_mut().enumerate() {
        let t = i as f32 / len as f32;
        let cutoff = 300.0 + 2_700.0 * t;
        y += smoothing(cutoff, rate) * (*x - y);
        *x = y * (PI * t).sin();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Sound;

    fn sine(hz: f32, seconds: f32, rate: u32) -> Vec<f32> {
        let len = (seconds * rate as f32) as usize;
        (0..len)
            .map(|i| (TAU * hz * i as f32 / rate as f32).sin())
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn every_sound_is_in_range_and_not_silent() {
        for sound in Sound::ALL {
            let samples = render(sound, 48_000);
            assert!(
                samples.iter().all(|x| x.is_finite() && x.abs() <= 1.0),
                "{sound:?}"
            );
            let peak = samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.05, "{sound:?} peak {peak}");
        }
    }

    #[test]
    fn every_sound_starts_and_ends_quietly() {
        for rate in [44_100, 48_000] {
            for sound in Sound::ALL {
                let samples = render(sound, rate);
                let (first, last) = (samples[0], samples[samples.len() - 1]);
                assert!(first.abs() < 0.01, "{sound:?} at {rate}: first {first}");
                assert!(last.abs() < 0.001, "{sound:?} at {rate}: last {last}");
            }
        }
    }

    #[test]
    fn durations_do_not_depend_on_the_sample_rate() {
        for rate in [22_050, 44_100, 48_000] {
            for sound in Sound::ALL {
                let expected = (duration(sound) * rate as f32).round() as usize;
                assert_eq!(render(sound, rate).len(), expected, "{sound:?} at {rate}");
            }
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        for sound in Sound::ALL {
            assert_eq!(render(sound, 48_000), render(sound, 48_000), "{sound:?}");
        }
    }

    #[test]
    fn different_sounds_sound_different() {
        let rendered: Vec<_> = Sound::ALL.map(|sound| render(sound, 48_000)).into();
        for (i, a) in rendered.iter().enumerate() {
            for (j, b) in rendered.iter().enumerate().skip(i + 1) {
                let n = a.len().min(b.len());
                assert_ne!(a[..n], b[..n], "{:?} vs {:?}", Sound::ALL[i], Sound::ALL[j]);
            }
        }
    }

    #[test]
    fn lowpass_cuts_high_more_than_low() {
        let rate = 48_000;
        // 跳过开头 10 毫秒：滤波器从 0 起步，要一小会儿才跟上。
        let skip = 480;
        let mut low = sine(100.0, 0.2, rate);
        let low_before = rms(&low[skip..]);
        lowpass(&mut low, 500.0, rate);
        assert!(rms(&low[skip..]) > 0.9 * low_before);

        let mut high = sine(8_000.0, 0.2, rate);
        let high_before = rms(&high[skip..]);
        lowpass(&mut high, 500.0, rate);
        assert!(rms(&high[skip..]) < 0.3 * high_before);
    }

    #[test]
    fn glide_crosses_zero_at_the_average_frequency() {
        let rate = 48_000;
        let wave = glide(200.0, 400.0, rate as usize, rate);
        let crossings = wave
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        // 平均 300 Hz、1 秒：300 个周期，每个周期过两次 0。
        assert!((crossings as f32 - 600.0).abs() <= 12.0, "{crossings}");
    }

    #[test]
    fn pluck_repeats_every_period() {
        let rate = 48_000;
        let period = 240; // 48000 / 200
        let wave = pluck(200.0, rate as usize / 10 + period, rate, 7);
        let n = rate as usize / 10;
        let (a, b) = (&wave[..n], &wave[period..period + n]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        let norm =
            (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|y| y * y).sum::<f32>()).sqrt();
        assert!(dot / norm > 0.8, "{}", dot / norm);
    }

    #[test]
    fn noise_is_bounded_and_centred() {
        let samples = noise(48_000, 1);
        assert!(samples.iter().all(|x| (-1.0..=1.0).contains(x)));
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 0.02, "{mean}");
    }
}
