//! 用代码合成每个声音（M10），纯函数：给一个声音和采样率，得到一串 −1..1 的采样（单声道）。
//!
//! 声音就是一串数：每秒 `rate` 个（常见的是 44100 或 48000），每个数是那一刻喇叭纸盆的位置。
//! 合成只用几样基本的东西，拼出所有的声音：
//!
//! - **噪声**：每个采样随便取一个 −1..1 的数，听起来是"沙——"。脚步、挖土、爆炸都从它开始；
//! - **正弦波**：一个纯音。频率可以从一个值滑到另一个值（`glide`），往下滑听起来像"呜—"；
//! - **低通滤波**（`lowpass`）：只让低的频率过去。噪声低通以后是闷的"噗"，截止频率越低越闷；
//!   噪声减去低通的部分就是高通，剩下尖的"嘶"；
//! - **包络**：声音的音量怎么随时间变。大多数是一下子响起来、再按指数衰减（`decay`），
//!   像敲东西；衰减的时间常数越短，声音越"干脆"。脚步开头慢慢升起来（`rise`），软一点；
//! - **版本**：脚步一直在响，合成 4 个略有不同的版本轮着随机放（`takes`），不然就成了机器的"哒哒哒"；
//!   怪物的惨叫也是 4 个版本，音高不一样；
//! - **带通**（`sweep_bandpass`，二阶，状态变量滤波器）：只留下中心频率附近的一段，中心频率还能滑，
//!   射箭的"嗖"用它（M10 时射箭用 Karplus–Strong 拨弦，"当当"的像弹棉花，M10b 换掉了）；
//! - **人声**（`scream`，M10c）：先合成嗓子发出的"嗡"（一串泛音，`throat`），再让它并排过几个带通
//!   （共振峰：嘴的形状让哪几段频率特别响），加起来就是"啊"。怪物死的时候的惨叫用它；
//! - 最后每个声音开头 2 毫秒从 0 升上来、结尾 10 毫秒降到 0（`fade`）：
//!   声音要是从半空中开始、或者在半空中停下，喇叭纸盆会一下子跳过去，听起来"咔哒"一声。

use std::f32::consts::{PI, TAU};

use super::Sound;
use crate::rng::Rng;

/// 每个声音多长（秒）。
pub fn duration(sound: Sound) -> f32 {
    match sound {
        Sound::Step => 0.16,
        Sound::DigSoft => 0.15,
        Sound::DigStone => 0.12,
        Sound::DigWood => 0.14,
        Sound::Place => 0.10,
        Sound::Swing => 0.20,
        Sound::Hit => 0.15,
        Sound::MobDeath => 0.70,
        Sound::Shoot => 0.30,
        Sound::ArrowStick => 0.10,
        Sound::Hurt => 0.20,
        Sound::Death => 0.80,
        Sound::Fuse => 0.40,
        Sound::Explosion => 1.20,
        Sound::Spit => 0.10,
        Sound::Crit => 0.18,
    }
}

/// 每个声音最响的那一下有多响（0..1）。几个声音一起响时还要加起来，所以都留着余量；
/// 脚步一直在响，最轻；爆炸最响。
fn loudness(sound: Sound) -> f32 {
    match sound {
        Sound::Step => 0.2,
        Sound::Fuse => 0.35,
        Sound::Swing => 0.45,
        Sound::Place | Sound::ArrowStick | Sound::Spit | Sound::MobDeath => 0.5,
        Sound::DigSoft | Sound::DigStone | Sound::DigWood | Sound::Shoot | Sound::Hurt => 0.6,
        Sound::Hit | Sound::Death => 0.7,
        Sound::Crit => 0.8,
        Sound::Explosion => 0.9,
    }
}

/// 每个声音合成几个版本（`render` 的 `take` 从 0 数到这个数减 1）。
/// 脚步一直在响：同一段声音一模一样地重复，听起来像机器"哒哒哒"。所以脚步合成 4 个
/// 略有不同的版本，放的时候随机挑一个，不连着两步用同一个（见 `Mixer`）。怪物的惨叫也合成 4 个，
/// 音高不一样（`SCREAM_PITCHES`）：连着打死几只，不会是同一个人叫同一声。其他声音偶尔才响，一个就够了。
pub fn takes(sound: Sound) -> usize {
    match sound {
        Sound::Step => 4,
        Sound::MobDeath => SCREAM_PITCHES.len(),
        _ => 1,
    }
}

/// 合成一个声音的第 `take` 个版本（见 `takes`）：采样率 `rate`，单声道，长 `duration(sound)` 秒，
/// 每个采样在 −1..1。同一个声音、同一个版本、同一个采样率，每次合成出来都一样（噪声的种子是固定的）。
pub fn render(sound: Sound, take: usize, rate: u32) -> Vec<f32> {
    let len = (duration(sound) * rate as f32).round() as usize;
    // 每个声音、每个版本的噪声用不同的种子，听起来才不会是同一段噪声。
    let seed = 0x5EED + sound.index() as u64 + 1_000 * take as u64;
    let mut out = match sound {
        // 踩在草地上的"嚓"（见 `footstep`）。
        Sound::Step => footstep(len, seed, rate),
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
        // 人一样的惨叫"啊——"（见 `scream`）。M10 时是往下滑的"啵—"，不像死了。
        Sound::MobDeath => scream(len, take, seed, rate),
        // 箭飞出去的"嗖—"：噪声只留下一窄段，这一段从 3200 Hz 滑到 900 Hz（箭飞远了，音调往下走），
        // 很快响起来、很快弱下去。没有弦音：M10 时是拨弦的"嘣"，连着射听起来像弹棉花。
        // 带通过两遍：一遍的话两边切得不够陡，高处漏过来很多"嘶"，听起来更像漏气。
        Sound::Shoot => {
            let mut out = noise(len, seed);
            for _ in 0..2 {
                sweep_bandpass(&mut out, 3_200.0, 900.0, 0.5, rate);
            }
            rise(&mut out, rate, 0.012);
            decay(&mut out, rate, 0.08);
            out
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
        // 跳劈的"咔啪"（M14b）：和"啪"一样往下滑，但起得高一点；再加一下更亮的噪声（截止频率高），
        // 听着更脆。
        Sound::Crit => mix(
            tone(220.0, 90.0, len, 0.06, rate),
            [
                (burst(len, seed, 1_500.0, 0.015, rate), 0.8),
                (burst(len, seed + 100, 4_000.0, 0.01, rate), 0.6),
            ],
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

/// 开头 `time` 秒从 0 直线升上来，原地改：声音不是一下子就最响，听起来软一点（比如脚踩下去）。
fn rise(samples: &mut [f32], rate: u32, time: f32) {
    let ramp = (time * rate as f32).max(1.0);
    for (i, x) in samples.iter_mut().enumerate() {
        *x *= (i as f32 / ramp).min(1.0);
    }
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

/// 二阶带通（状态变量滤波器），原地改：只留下中心频率附近的一段，中心频率在这段声音里
/// 从 `from` 按比例（指数）滑到 `to`（Hz）。一阶滤波（`lowpass`）只能切掉一边，留下的还是很宽的一片"沙"；
/// 带通两边都切，留下窄窄的一段，听起来有一点点音调，像风从细的东西旁边擦过去的"嗖"。
///
/// 三个量一起往前走，每个采样：
///
/// ```text
///   low  += f · band              低通：跟着 band 慢慢变
///   high  = x − low − damping · band   高通：剩下的快的部分
///   band += f · high              带通：中间那一段
/// ```
///
/// `f = 2 sin(π · 中心频率 / 采样率)`，`damping` 越小，留下的那一段越窄（0.5 大约是中心频率的一半宽）。
/// 输出是 band。
///
/// 这个滤波器只在 f 不太大时稳：f² + 2 · damping · f < 4，damping 0.5 时 f 要小于 1.56，也就是
/// 中心频率不能超过采样率的大约 1/4.5。超过了每个采样都会被放大，几毫秒就变成无穷大（NaN）。
/// 中心频率超过采样率的 1/6 时音调也开始不准，所以把它卡在采样率的 1/6 以下（`band_limit`）：
/// 44.1 kHz 下是 7350 Hz，比 3200 Hz 高，什么也不改；蓝牙耳机通话模式的 8 kHz 下是 1333 Hz，
/// 嗖声低一点，但不会炸。
fn sweep_bandpass(samples: &mut [f32], from: f32, to: f32, damping: f32, rate: u32) {
    let len = samples.len() as f32;
    let (mut low, mut band) = (0.0, 0.0);
    for (i, x) in samples.iter_mut().enumerate() {
        let hz = (from * (to / from).powf(i as f32 / len)).min(band_limit(rate));
        let f = 2.0 * (PI * hz / rate as f32).sin();
        low += f * band;
        let high = *x - low - damping * band;
        band += f * high;
        *x = band;
    }
}

/// 带通的中心频率最高到多少（Hz）：采样率的 1/6（为什么见 `sweep_bandpass`）。
fn band_limit(rate: u32) -> f32 {
    rate as f32 / 6.0
}

/// 开头 2 毫秒从 0 升上来，结尾 10 毫秒降到 0，原地改。第一个和最后一个采样正好是 0。
fn fade(samples: &mut [f32], rate: u32) {
    rise(samples, rate, 0.002);
    let len = samples.len();
    let fade_out = ((0.010 * rate as f32) as usize).clamp(1, len);
    for (i, x) in samples.iter_mut().enumerate() {
        *x *= ((len - 1 - i) as f32 / fade_out as f32).min(1.0);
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

/// 脚步声里沙沙声有几粒，散在前多少秒里。
const GRAINS: usize = 8;
const GRAIN_SPREAD: f32 = 0.07;

/// 一步脚步声：踩在草地上的"嚓"。
///
/// - 沙沙声：`GRAINS` 粒很短的噪声（每粒 1 毫秒升起来、8 毫秒衰减），第一粒在最开头，
///   其余的大约每 9 毫秒一粒（各自随机早一点、晚一点），散在前 70 毫秒里，越晚的越轻：
///   叠起来像脚底下的草和土被一点一点踩实。完全随机的话，有的版本颗粒全挤在开头，又成了短短的"哒"。
///   再只留 500–3000 Hz（太低发闷，太高发尖）；
/// - 脚跟着地的闷声：一个很短的、从 110 Hz 左右滑到 70 Hz 的低音；
/// - 整个声音开头 10 毫秒慢慢升起来（`rise`），不是"哒"地一下子最响。
///
/// 每个版本（`seed` 不一样）的颗粒落在哪、多响，低音多高，都不一样。
fn footstep(len: usize, seed: u64, rate: u32) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    let per_second = rate as f32;
    let mut grains = vec![0.0; len];
    let spacing = GRAIN_SPREAD / GRAINS as f32;
    for k in 0..GRAINS {
        let onset = if k == 0 {
            rng.range(0.0, 0.003)
        } else {
            k as f32 * spacing + rng.range(-0.4, 0.4) * spacing
        };
        let gain = rng.range(0.5, 1.0) * (-onset / 0.05).exp();
        let start = (onset * per_second) as usize;
        for (i, g) in grains.iter_mut().enumerate().skip(start) {
            let t = (i - start) as f32 / per_second;
            *g += gain * (1.0 - (-t / 0.001).exp()) * (-t / 0.008).exp();
        }
    }
    let mut crunch = noise(len, seed);
    for (x, g) in crunch.iter_mut().zip(&grains) {
        *x *= g;
    }
    highpass(&mut crunch, 500.0, rate);
    lowpass(&mut crunch, 3_000.0, rate);
    let heel = rng.range(100.0, 120.0);
    let mut out = mix(crunch, [(tone(heel, 70.0, len, 0.025, rate), 0.35)]);
    rise(&mut out, rate, 0.010);
    out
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

/// 怪物惨叫的 4 个版本（`takes`），叫得最高时的音高（Hz）。
const SCREAM_PITCHES: [f32; 4] = [520.0, 600.0, 680.0, 560.0];

/// "啊"的三个共振峰：(开头的中心频率, 结尾的中心频率, 宽度, 音量)，都是 Hz（音量除外）。
/// "啊"是嘴张得最大的元音，第一共振峰很高（900 Hz）；叫到最后嘴合上一点，
/// 前两个往下走一点，像"啊——呃"。
///
/// 第二个的音量是负的：带通在中心频率以下，输出比输入"早"（相位超前），以上"晚"（落后）。
/// 两个共振峰中间的频率，下面那个带通已经晚了、上面那个还早着，两份方向相反，直接加起来会互相抵消，
/// 正好消掉落在中间的泛音（第二个泛音常常就在那儿），剩下的几乎只有基频，听起来像"呜"的警报。
/// 每隔一个反一下号，中间就变成相加了。
const FORMANTS: [(f32, f32, f32, f32); 3] = [
    (900.0, 750.0, 130.0, 1.0),
    (1_350.0, 1_200.0, 160.0, -0.7),
    (2_800.0, 2_800.0, 500.0, 0.6),
];

/// 怪物死的时候人一样的惨叫"啊——"（M10c），第 `take` 个版本。
///
/// 人说话、喊叫分两步（叫"源–滤波"）：
/// - 嗓子（声带）一下一下地振动，发出一串"嗡"：每秒振动几下就是基频（音高），再加上它的 2 倍、3 倍……
///   （泛音）。这一步只管音高，见 `throat`；
/// - 这串声音经过喉咙和嘴，嘴的形状让某几段频率特别响（共振峰，`FORMANTS`），
///   听起来才是"啊"而不是"衣"。这里让嗓子的声音并排过三个带通（`sweep_bandpass`），三份加起来。
///   带通的中心频率超过 `band_limit` 会被卡住，几个挤在一起成了一声口哨，所以那样的共振峰不要了
///   （8 kHz 的声卡上只剩第一个，还是"啊"，只是闷一点）。
///
/// 惨叫的样子：
/// - 音高：开头一下从 0.7 倍冲到最高（"啊！"），撑着慢慢降到 0.9 倍，过了一半往下掉到 0.45 倍
///   （没力气了）；再带每秒 5–6.5 下、±2% 的颤音；
/// - 嗓子是粗的（见 `throat`），这是惨叫刺耳的原因；
/// - 带一点气声（噪声），越到后面越多：从 0.1 到 0.3；
/// - 音量：开头 30 毫秒升上来，撑到一半，再顺着半个余弦降到 0。
fn scream(len: usize, take: usize, seed: u64, rate: u32) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    let peak = SCREAM_PITCHES[take];
    let vibrato = rng.range(5.0, 6.5);
    let rough = rng.range(60.0, 80.0);
    let pitch: Vec<f32> = (0..len)
        .map(|i| {
            let u = i as f32 / len as f32;
            let contour = if u < 0.08 {
                0.7 + 0.3 * u / 0.08
            } else if u < 0.5 {
                1.0 - 0.1 * (u - 0.08) / 0.42
            } else {
                0.9 - 0.45 * (u - 0.5) / 0.5
            };
            let t = i as f32 / rate as f32;
            peak * contour * (1.0 + 0.02 * (TAU * vibrato * t).sin())
        })
        .collect();
    let mut source = throat(&pitch, rough, rate);
    let breath = noise(len, seed);
    for (i, (x, n)) in source.iter_mut().zip(&breath).enumerate() {
        *x += (0.1 + 0.2 * i as f32 / len as f32) * n;
    }

    let mut out = vec![0.0; len];
    for (from, to, width, gain) in FORMANTS {
        if from.max(to) > band_limit(rate) {
            continue;
        }
        // 带通在中心频率上把声音放大 1 / damping 倍，乘回去：每个共振峰最响的地方正好是它的音量
        // （的绝对值）。
        let damping = width / from;
        let mut band = source.clone();
        sweep_bandpass(&mut band, from, to, damping, rate);
        out = mix(out, [(band, gain * damping)]);
    }
    for (i, x) in out.iter_mut().enumerate() {
        let u = i as f32 / len as f32;
        if u > 0.5 {
            *x *= 0.5 + 0.5 * (PI * (u - 0.5) / 0.5).cos();
        }
    }
    rise(&mut out, rate, 0.03);
    out
}

/// 嗓子的声音：基频按 `pitch` 走（每个采样一个，Hz），加上它的整数倍（泛音），第 k 个的音量是 1/k，
/// 像锯齿波（声带一下一下拍开又合上，出来的就是这样一串）。
///
/// - 泛音只到 `limit`：5000 Hz，也不超过采样率的 0.45。比采样率一半还高的频率表示不了，
///   会"折回来"变成别的频率，听起来是怪的金属声；
/// - 最后 1000 Hz（`limit` 往下 1000 Hz 以内）的泛音越靠近 `limit` 越轻，到 `limit` 正好是 0：
///   音高往下滑时，新的泛音是慢慢冒出来的，不会"咔"地一下多出一个。再往下的都是原来的 1/k，
///   要是从头就开始变轻，高处的泛音都弱了，声音发闷；
/// - 音量每秒抖 `rough` 下（深 35%）：喊破了嗓子的那种粗。人听到每秒抖几十下的声音会觉得刺耳、
///   吓人，惨叫就是这样的。
fn throat(pitch: &[f32], rough: f32, rate: u32) -> Vec<f32> {
    let limit = (0.45 * rate as f32).min(5_000.0);
    let mut phase = 0.0f32;
    pitch
        .iter()
        .enumerate()
        .map(|(i, &hz)| {
            let mut sample = 0.0;
            let mut k = 1.0;
            while k * hz < limit {
                let taper = ((limit - k * hz) / 1_000.0).min(1.0);
                sample += (k * phase).sin() * taper / k;
                k += 1.0;
            }
            phase = (phase + TAU * hz / rate as f32) % TAU;
            let t = i as f32 / rate as f32;
            sample * (1.0 - 0.35 * (0.5 + 0.5 * (TAU * rough * t).sin()))
        })
        .collect()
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

    /// 过了几次 0（相邻两个采样一正一负）。
    fn crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count()
    }

    /// 每个声音的每个版本。
    fn every_take() -> impl Iterator<Item = (Sound, usize)> {
        Sound::ALL
            .into_iter()
            .flat_map(|sound| (0..takes(sound)).map(move |take| (sound, take)))
    }

    /// 声卡可能报的采样率：蓝牙耳机通话模式低到 8 kHz，好声卡高到 96 kHz。
    const RATES: [u32; 7] = [8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000];

    /// 每 2 毫秒一段（`rate` 下 rate / 500 个采样）的响度（RMS）。
    fn loudness_every_2_ms(samples: &[f32], rate: u32) -> Vec<f32> {
        samples.chunks(rate as usize / 500).map(rms).collect()
    }

    /// 有多少毫秒是"响着的"：每 2 毫秒一段，响度在最响那段的 1/4 以上的加起来。
    fn loud_ms(samples: &[f32], rate: u32) -> usize {
        let windows = loudness_every_2_ms(samples, rate);
        let peak = windows.iter().fold(0.0f32, |m, &x| m.max(x));
        windows.iter().filter(|&&x| x >= 0.25 * peak).count() * 2
    }

    #[test]
    fn every_sound_is_in_range_and_not_silent() {
        for rate in RATES {
            for (sound, take) in every_take() {
                let samples = render(sound, take, rate);
                assert!(
                    samples.iter().all(|x| x.is_finite() && x.abs() <= 1.0),
                    "{sound:?} {take} at {rate}"
                );
                let peak = samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(peak > 0.05, "{sound:?} {take} at {rate}: peak {peak}");
            }
        }
    }

    #[test]
    fn the_shot_lasts_at_every_sample_rate() {
        // 滤波器在低采样率下要是不稳，声音会先炸到很大再缩放：整个"嗖"只剩开头一下"哒"。
        for rate in RATES {
            let ms = loud_ms(&render(Sound::Shoot, 0, rate), rate);
            assert!(ms >= 60, "at {rate}: only {ms} ms");
        }
    }

    #[test]
    fn every_sound_starts_and_ends_quietly() {
        for rate in RATES {
            for (sound, take) in every_take() {
                let samples = render(sound, take, rate);
                let (first, last) = (samples[0], samples[samples.len() - 1]);
                assert!(
                    first.abs() < 0.01,
                    "{sound:?} {take} at {rate}: first {first}"
                );
                assert!(
                    last.abs() < 0.001,
                    "{sound:?} {take} at {rate}: last {last}"
                );
            }
        }
    }

    #[test]
    fn durations_do_not_depend_on_the_sample_rate() {
        for rate in RATES {
            for (sound, take) in every_take() {
                let expected = (duration(sound) * rate as f32).round() as usize;
                let len = render(sound, take, rate).len();
                assert_eq!(len, expected, "{sound:?} {take} at {rate}");
            }
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        for (sound, take) in every_take() {
            let again = render(sound, take, 48_000);
            assert_eq!(render(sound, take, 48_000), again, "{sound:?} {take}");
        }
    }

    #[test]
    fn steps_and_screams_have_four_different_takes() {
        let four = [Sound::Step, Sound::MobDeath];
        for sound in Sound::ALL {
            let expected = if four.contains(&sound) { 4 } else { 1 };
            assert_eq!(takes(sound), expected, "{sound:?}");
        }
        for sound in four {
            let rendered: Vec<_> = (0..takes(sound))
                .map(|take| render(sound, take, 48_000))
                .collect();
            for (i, a) in rendered.iter().enumerate() {
                for b in &rendered[i + 1..] {
                    assert_ne!(a, b, "{sound:?}");
                }
            }
        }
    }

    /// `samples` 和挪开 `lag` 个采样的自己有多像（−1..1，1 是一模一样）。
    fn similarity(samples: &[f32], lag: usize) -> f32 {
        let (a, b) = (&samples[..samples.len() - lag], &samples[lag..]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (a.len() as f32 * rms(a) * rms(b))
    }

    /// 一段声音的音高（Hz）和它有多像"有音高的声音"（`similarity` 的最大值）：
    /// 在 200–1000 Hz 对应的周期里，找挪开多少和自己最像。
    fn pitch(samples: &[f32], rate: u32) -> (f32, f32) {
        let (lag, r) = (rate as usize / 1_000..=rate as usize / 200)
            .map(|lag| (lag, similarity(samples, lag)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        (rate as f32 / lag as f32, r)
    }

    /// `from`..`to` 秒那一段。
    fn part(samples: &[f32], rate: u32, from: f32, to: f32) -> &[f32] {
        &samples[(from * rate as f32) as usize..(to * rate as f32) as usize]
    }

    /// `from`..`to` Hz 里每隔 `step` Hz 取一个频率，加起来的能量（每个频率用 Goertzel 算法：
    /// 一个只对这一个频率有反应的二阶滤波器）。`step` 不能比 1 / 这段的秒数大太多，
    /// 不然一个泛音可能正好落在两个取样的频率中间，量不到。
    fn band_energy(samples: &[f32], rate: u32, from: f32, to: f32, step: f32) -> f32 {
        let mut total = 0.0;
        let mut hz = from;
        while hz <= to {
            let coeff = 2.0 * (TAU * hz / rate as f32).cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &x in samples {
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            total += s1 * s1 + s2 * s2 - coeff * s1 * s2;
            hz += step;
        }
        total
    }

    #[test]
    fn a_scream_lasts_at_every_sample_rate() {
        // M10 的"啵"只响了不到 0.2 秒。人惨叫要"啊——"一声拖长。
        for rate in RATES {
            for take in 0..takes(Sound::MobDeath) {
                let ms = loud_ms(&render(Sound::MobDeath, take, rate), rate);
                assert!(ms >= 400, "take {take} at {rate}: only {ms} ms");
            }
        }
    }

    #[test]
    fn a_scream_is_a_voice_whose_pitch_falls() {
        let rate = 48_000;
        let mut early_pitches = Vec::new();
        for take in 0..takes(Sound::MobDeath) {
            let scream = render(Sound::MobDeath, take, rate);
            assert!(
                scream.len() as f32 >= 0.65 * rate as f32,
                "take {take}: {} samples",
                scream.len()
            );
            // 人的嗓子是一下一下振动的：声音每隔一个周期就重复一遍自己（噪声不会）。
            let (early, voiced) = pitch(part(&scream, rate, 0.10, 0.20), rate);
            assert!(voiced >= 0.6, "take {take}: similarity {voiced}");
            assert!((400.0..=800.0).contains(&early), "take {take}: {early} Hz");
            // 叫到后面没力气了，音高往下掉。
            let (late, _) = pitch(part(&scream, rate, 0.55, 0.65), rate);
            assert!(
                late * 1.3 <= early,
                "take {take}: {early} Hz then {late} Hz"
            );
            early_pitches.push(early);
        }
        // 4 个版本音高不一样：连着打死几只，听起来不是同一个人叫同一声。
        let lowest = early_pitches.iter().fold(f32::MAX, |m, &x| m.min(x));
        let highest = early_pitches.iter().fold(0.0f32, |m, &x| m.max(x));
        assert!(highest >= 1.2 * lowest, "{early_pitches:?}");
    }

    #[test]
    fn a_scream_is_not_one_bare_tone() {
        // 嗓子出来的是一串泛音，嘴让其中几个特别响，才听得出"啊"。要是几乎只剩基频，
        // 就成了一个会抖的纯音，像"呜"的警报，不像人。叫得最响的那段，基频占不到一半。
        let rate = 48_000;
        for take in 0..takes(Sound::MobDeath) {
            let scream = render(Sound::MobDeath, take, rate);
            let loudest = part(&scream, rate, 0.10, 0.20);
            let (hz, _) = pitch(loudest, rate);
            let fundamental = band_energy(loudest, rate, 0.9 * hz, 1.1 * hz, 5.0);
            let total = band_energy(loudest, rate, 100.0, 5_000.0, 5.0);
            assert!(
                fundamental <= 0.5 * total,
                "take {take}: {:.0}% at {hz:.0} Hz",
                100.0 * fundamental / total
            );
        }
    }

    #[test]
    fn a_scream_sounds_like_ah() {
        // "啊"的嘴张得大：最响的是 600–1500 Hz（第一、第二共振峰）；低处没什么，
        // 高处（第三共振峰）有一些，但比中间弱。一个光秃秃的纯音高处什么也没有。
        let rate = 48_000;
        for take in 0..takes(Sound::MobDeath) {
            let scream = render(Sound::MobDeath, take, rate);
            let ah = part(&scream, rate, 0.05, 0.30);
            let low = band_energy(ah, rate, 100.0, 500.0, 25.0);
            let middle = band_energy(ah, rate, 600.0, 1_500.0, 25.0);
            let high = band_energy(ah, rate, 2_000.0, 4_000.0, 25.0);
            assert!(middle > low, "take {take}: {middle} vs low {low}");
            assert!(middle > high, "take {take}: {middle} vs high {high}");
            assert!(high >= 0.01 * middle, "take {take}: {high} vs {middle}");
        }
    }

    #[test]
    fn a_step_rises_softly_instead_of_clicking() {
        // "哒"是一下子就最响：开头 2 毫秒就差不多到顶了。脚踩下去要一小会儿才最响。
        for take in 0..takes(Sound::Step) {
            let windows = loudness_every_2_ms(&render(Sound::Step, take, 48_000), 48_000);
            let (loudest, &peak) = windows
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            assert!(loudest >= 3, "take {take}: loudest at {} ms", loudest * 2);
            assert!(
                windows[0] < 0.5 * peak,
                "take {take}: {} vs {peak}",
                windows[0]
            );
        }
    }

    #[test]
    fn a_step_lasts_longer_than_a_click() {
        for take in 0..takes(Sound::Step) {
            let ms = loud_ms(&render(Sound::Step, take, 48_000), 48_000);
            assert!(ms >= 40, "take {take}: only {ms} ms");
        }
    }

    #[test]
    fn the_shot_is_a_falling_whoosh_not_a_note() {
        let rate = 48_000;
        let shot = render(Sound::Shoot, 0, rate);
        // 有音高的声音（拨弦、"当"）每隔一个周期就重复一遍自己：和挪开一个周期的自己很像。
        // "嗖"是噪声，挪开 2 毫秒以上就不像了。
        let energy: f32 = shot.iter().map(|x| x * x).sum();
        for lag in rate as usize / 500..=rate as usize / 50 {
            let similar: f32 = shot.iter().zip(&shot[lag..]).map(|(a, b)| a * b).sum();
            let r = similar / energy;
            assert!(r.abs() < 0.3, "lag {lag}: {r}");
        }
        // 音调往下滑（箭飞远了）：开头 40 毫秒过 0 比 120–180 毫秒密得多。
        let crossings_per_second = |from: f32, to: f32| {
            let part = part(&shot, rate, from, to);
            crossings(part) as f32 / (to - from)
        };
        let (early, late) = (
            crossings_per_second(0.0, 0.04),
            crossings_per_second(0.12, 0.18),
        );
        assert!(early > 1.4 * late, "{early} vs {late}");
    }

    #[test]
    fn different_sounds_sound_different() {
        let rendered: Vec<_> = Sound::ALL.map(|sound| render(sound, 0, 48_000)).into();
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
        let crossings = crossings(&wave);
        // 平均 300 Hz、1 秒：300 个周期，每个周期过两次 0。
        assert!((crossings as f32 - 600.0).abs() <= 12.0, "{crossings}");
    }

    #[test]
    fn noise_is_bounded_and_centred() {
        let samples = noise(48_000, 1);
        assert!(samples.iter().all(|x| (-1.0..=1.0).contains(x)));
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 0.02, "{mean}");
    }
}
