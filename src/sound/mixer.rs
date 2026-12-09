//! 混音（M10）：声音从哪儿发出来 → 左右声道各多大；把正在放的声音一帧一帧加起来。
//!
//! `gains` 在主线程上算；`Mixer` 住在音频线程里（见 output.rs），声卡要数据时一帧一帧地取。
//! 音频线程要在几毫秒里交出数据，等不起：`Mixer` 收到声音、放完声音都不分配内存
//! （放声音的列表一开始就留够 `MAX_VOICES` 个的位置），也不加锁。
//!
//! **左右（等功率声像）**：一个声音在正右边，就全放进右声道；在正前方，两边一样大。
//! 两边一样大时不能各给 0.5：人耳听到的响度跟的是功率（音量的平方），0.5² + 0.5² = 0.5，
//! 声音转到正前方时会突然变小。所以按角度分：左 = cos θ、右 = sin θ，
//! 不管 θ 是多少，cos² θ + sin² θ = 1，声音从左转到右，响度一直一样。
//!
//! ```text
//!   正前方、正上方（p = 0，θ = 45°）：左 0.707，右 0.707
//!                    ↑
//!   正左（p = −1）  眼睛  正右（p = +1）
//!   θ = 0°：左 1，右 0     θ = 90°：左 0，右 1
//! ```

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_4};

use glam::Vec3;

use super::Sound;
use crate::camera::heading;
use crate::rng::Rng;

/// 离眼睛这么近（格）以内的声音都是满音量。
pub const FULL_VOLUME_DISTANCE: f32 = 2.0;
/// 离眼睛这么远（格）以外的声音不放：小到听不见了，也不占一个位置。
pub const HEAR_DISTANCE: f32 = 48.0;
/// 同时最多放几个声音：再来一个就顶掉最早的那个。
pub const MAX_VOICES: usize = 32;

/// 一个声音放进左右声道时各乘多少。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gains {
    pub left: f32,
    pub right: f32,
}

/// 正前方（或者就在自己身上）的满音量：两边各 1/√2，功率加起来是 1。
pub const CENTER: Gains = Gains {
    left: FRAC_1_SQRT_2,
    right: FRAC_1_SQRT_2,
};

/// 在 `source` 发出的声音，眼睛在 `eye`、朝着 `yaw`（水平方向，`camera::heading`）的人听来，
/// 左右声道各多大。`HEAR_DISTANCE` 以外是 `None`（不放）。
///
/// - 音量：`FULL_VOLUME_DISTANCE` 以内是 1，再远是 `FULL_VOLUME_DISTANCE / 距离`
///   （声音传开，能量摊在越来越大的球面上，振幅大约跟距离成反比）；
/// - 左右：声音的方向（单位向量）在右手方向上的分量 `p`：正右边 1，正左边 −1，
///   正前方、正后方、正上方、正下方都是 0（放在正中间）；就在眼睛上的声音也放在正中间。
pub fn gains(eye: Vec3, yaw: f32, source: Vec3) -> Option<Gains> {
    let offset = source - eye;
    let distance = offset.length();
    if distance > HEAR_DISTANCE {
        return None;
    }
    let volume = FULL_VOLUME_DISTANCE / distance.max(FULL_VOLUME_DISTANCE);
    // 朝前的方向叉乘向上，就是右手边。`p` 用三维的方向：脚下偏左一点点的方块几乎在正下方，
    // 只看水平方向的话它会整个跑到左声道去。
    let right = heading(yaw).cross(Vec3::Y);
    let p = offset.normalize_or_zero().dot(right);
    let theta = (p + 1.0) * FRAC_PI_4;
    Some(Gains {
        left: volume * theta.cos(),
        right: volume * theta.sin(),
    })
}

/// 主线程发给音频线程的话。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// 放一个声音，左右声道各乘 `Gains`。
    Play(Sound, Gains),
    /// 正在放的声音马上全停掉（按 M 静音时）。静音期间主线程不再发 `Play`，
    /// 所以音频线程不用记着"现在是不是静音"。
    Stop,
}

/// 一个正在放的声音。
struct Voice {
    /// 放的是哪个声音（`Sound::index`）的第几个版本（见 `synth::takes`）。
    sound: usize,
    take: usize,
    /// 下一帧放第几个采样。
    position: usize,
    gains: Gains,
}

/// 正在放的声音，以及合成好的所有声音（音频线程用）。
pub struct Mixer {
    /// 合成好的声音：`bank[声音][版本]` 是采样（见 `synth::render`）。
    bank: Vec<Vec<Vec<f32>>>,
    /// 正在放的声音，最早的在前面。容量一开始就是 `MAX_VOICES`，之后不再分配。
    voices: Vec<Voice>,
    /// 挑版本用的随机数（xorshift，只是算几个数，不分配内存）。
    rng: Rng,
    /// 每个声音上一次放的是第几个版本：下一次不挑它。
    last_take: [usize; Sound::ALL.len()],
}

impl Mixer {
    /// `bank[s.index()][k]` 是声音 `s` 第 `k` 个版本的采样，每个声音至少一个版本。
    pub fn new(bank: Vec<Vec<Vec<f32>>>) -> Mixer {
        Mixer {
            bank,
            voices: Vec::with_capacity(MAX_VOICES),
            rng: Rng::new(0x7A4E),
            last_take: [0; Sound::ALL.len()],
        }
    }

    /// 这一次放声音 `sound` 的第几个版本：只有一个版本就是它；有好几个时，
    /// 从上一次以外的版本里随便挑一个，不会连着两次一样（脚步一模一样地重复，就成了"哒哒哒"）。
    fn pick_take(&mut self, sound: usize) -> usize {
        let takes = self.bank[sound].len();
        if takes < 2 {
            return 0;
        }
        // 先在 0..takes−1 里挑，挑到的不小于上一次的就往后挪一个：正好跳过上一次那个。
        let mut take = (self.rng.next_u64() % (takes as u64 - 1)) as usize;
        if take >= self.last_take[sound] {
            take += 1;
        }
        self.last_take[sound] = take;
        take
    }

    /// 照主线程说的做。放满了 `MAX_VOICES` 个时，顶掉最早的那个：
    /// 新的声音是刚发生的事，比快放完的那个要紧。`remove(0)` 只是把后面的往前挪，不分配内存。
    pub fn apply(&mut self, command: Command) {
        match command {
            Command::Play(sound, gains) => {
                if self.voices.len() == MAX_VOICES {
                    self.voices.remove(0);
                }
                let take = self.pick_take(sound.index());
                self.voices.push(Voice {
                    sound: sound.index(),
                    take,
                    position: 0,
                    gains,
                });
            }
            Command::Stop => self.voices.clear(),
        }
    }

    /// 下一帧的左、右声道：每个正在放的声音取一个采样，乘上它的左右音量加起来，
    /// 超出 −1..1 的截掉（声卡只认这个范围，超出去会变成刺耳的破音）。放完的声音去掉。
    pub fn next_frame(&mut self) -> (f32, f32) {
        let (mut left, mut right) = (0.0, 0.0);
        let bank = &self.bank;
        // 一遍走完：取这个声音的下一个采样加进去，往后挪一格，放完了就去掉。
        self.voices.retain_mut(|voice| {
            let samples = &bank[voice.sound][voice.take];
            if let Some(&sample) = samples.get(voice.position) {
                left += sample * voice.gains.left;
                right += sample * voice.gains.right;
            }
            voice.position += 1;
            voice.position < samples.len()
        });
        (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))
    }
}

/// 一帧有 `channels` 个声道时，第 `channel` 个声道写什么：单声道写左右的平均；
/// 两个以上的声道（比如 5.1 环绕声）只有前两个是左、右，其余写 0。
pub fn channel_value(channels: usize, channel: usize, left: f32, right: f32) -> f32 {
    match (channels, channel) {
        (1, _) => (left + right) / 2.0,
        (_, 0) => left,
        (_, 1) => right,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Sound;
    use glam::Vec3;
    use std::f32::consts::PI;

    const EYE: Vec3 = Vec3::new(3.0, 70.0, -5.0);

    fn power(g: Gains) -> f32 {
        g.left * g.left + g.right * g.right
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// 每个声音只有一个版本，都是 `len` 个 0，只有 `sound` 是 `len` 个 `value`。
    fn bank_with(sound: Sound, value: f32, len: usize) -> Vec<Vec<Vec<f32>>> {
        let mut bank = vec![vec![vec![0.0; len]]; Sound::ALL.len()];
        bank[sound.index()] = vec![vec![value; len]];
        bank
    }

    #[test]
    fn a_sound_at_the_eye_or_straight_above_is_centred() {
        for source in [EYE, EYE + Vec3::new(0.0, 5.0, 0.0), EYE - Vec3::Y] {
            let g = gains(EYE, 0.7, source).unwrap();
            assert!(g.left.is_finite() && g.right.is_finite(), "{g:?}");
            assert!(close(g.left, g.right), "{source} → {g:?}");
        }
        assert_eq!(gains(EYE, 0.7, EYE), Some(CENTER));
    }

    #[test]
    fn a_sound_almost_straight_below_is_almost_centred() {
        // 脚下那块方块的中心，水平方向偏左 0.4 格：几乎就在正下方，不能整个跑到左声道。
        let g = gains(EYE, 0.0, EYE + Vec3::new(-0.4, -2.1, 0.0)).unwrap();
        assert!(g.left > g.right, "{g:?}");
        assert!(g.left - g.right < 0.3, "{g:?}");
    }

    #[test]
    fn a_sound_on_the_right_is_louder_on_the_right() {
        // yaw 0 朝 −Z，右手边是 +X。
        let source = EYE + Vec3::new(4.0, 0.0, 0.0);
        let g = gains(EYE, 0.0, source).unwrap();
        assert!(close(g.right, 0.5) && close(g.left, 0.0), "{g:?}");
        // 转过身来，它就在左边了。
        let g = gains(EYE, PI, source).unwrap();
        assert!(close(g.left, 0.5) && close(g.right, 0.0), "{g:?}");
    }

    #[test]
    fn volume_falls_as_two_over_distance() {
        let at = |d: f32| power(gains(EYE, 0.0, EYE + Vec3::new(0.0, 0.0, -d)).unwrap());
        assert!(close(at(1.0), 1.0) && close(at(2.0), 1.0));
        // 8 格：音量是 2 格时的 1/4，功率是 1/16。
        assert!(close(at(8.0), 1.0 / 16.0), "{}", at(8.0));
    }

    #[test]
    fn nothing_is_played_beyond_48_blocks() {
        assert_eq!(gains(EYE, 0.0, EYE + Vec3::new(48.5, 0.0, 0.0)), None);
        assert!(gains(EYE, 0.0, EYE + Vec3::new(47.5, 0.0, 0.0)).is_some());
    }

    #[test]
    fn the_mixer_plays_a_sound_with_its_gains() {
        let mut mixer = Mixer::new(bank_with(Sound::Hit, 0.5, 2));
        let g = Gains {
            left: 0.2,
            right: 0.8,
        };
        mixer.apply(Command::Play(Sound::Hit, g));
        assert_eq!(mixer.voices.len(), 1);
        assert_eq!(mixer.next_frame(), (0.1, 0.4));
        assert_eq!(mixer.next_frame(), (0.1, 0.4));
        assert_eq!(mixer.voices.len(), 0);
        assert_eq!(mixer.next_frame(), (0.0, 0.0));
    }

    #[test]
    fn the_mix_is_clamped_to_plus_minus_one() {
        let full = Gains {
            left: 1.0,
            right: 1.0,
        };
        for value in [0.9, -0.9] {
            let mut mixer = Mixer::new(bank_with(Sound::Explosion, value, 4));
            for _ in 0..3 {
                mixer.apply(Command::Play(Sound::Explosion, full));
            }
            assert_eq!(mixer.next_frame(), (value.signum(), value.signum()));
        }
    }

    #[test]
    fn a_33rd_voice_replaces_the_oldest() {
        let mut mixer = Mixer::new(bank_with(Sound::Step, 0.5, 10));
        mixer.apply(Command::Play(Sound::Step, CENTER));
        for _ in 0..MAX_VOICES {
            mixer.apply(Command::Play(Sound::Hit, CENTER));
        }
        assert_eq!(mixer.voices.len(), MAX_VOICES);
        // 最早的那个（唯一不是 0 的）被顶掉了。
        assert_eq!(mixer.next_frame(), (0.0, 0.0));
    }

    #[test]
    fn voices_never_reallocate() {
        let mut mixer = Mixer::new(bank_with(Sound::Step, 0.5, 10));
        let capacity = mixer.voices.capacity();
        assert!(capacity >= MAX_VOICES);
        for _ in 0..100 {
            mixer.apply(Command::Play(Sound::Step, CENTER));
            mixer.next_frame();
        }
        assert_eq!(mixer.voices.capacity(), capacity);
    }

    #[test]
    fn steps_never_repeat_a_take_back_to_back() {
        // 脚步 4 个版本，每个只有一个采样，值是 0.1、0.2、0.3、0.4；"啪"只有一个版本。
        let mut bank = bank_with(Sound::Hit, 0.5, 1);
        bank[Sound::Step.index()] = (1..=4).map(|k| vec![0.1 * k as f32]).collect();
        let mut mixer = Mixer::new(bank);
        let mut played = Vec::new();
        for _ in 0..200 {
            mixer.apply(Command::Play(Sound::Step, CENTER));
            played.push(mixer.next_frame().0 / CENTER.left);
        }
        assert!(played.windows(2).all(|w| (w[0] - w[1]).abs() > 0.05));
        for k in 1..=4 {
            let value = 0.1 * k as f32;
            assert!(played.iter().any(|&v| close(v, value)), "{value}");
        }
        for _ in 0..3 {
            mixer.apply(Command::Play(Sound::Hit, CENTER));
            assert!(close(mixer.next_frame().0, 0.5 * CENTER.left));
        }
    }

    #[test]
    fn stop_clears_the_playing_sounds() {
        let mut mixer = Mixer::new(bank_with(Sound::Step, 0.5, 10));
        mixer.apply(Command::Play(Sound::Step, CENTER));
        mixer.apply(Command::Stop);
        assert_eq!(mixer.voices.len(), 0);
        assert_eq!(mixer.next_frame(), (0.0, 0.0));
        // 停掉的只是正在放的：之后发来的声音照常放。
        mixer.apply(Command::Play(Sound::Step, CENTER));
        assert_eq!(mixer.voices.len(), 1);
    }

    #[test]
    fn channel_values_for_mono_stereo_and_six_channels() {
        let (left, right) = (0.2, 0.6);
        assert!(close(channel_value(1, 0, left, right), 0.4));
        assert_eq!(channel_value(2, 0, left, right), left);
        assert_eq!(channel_value(2, 1, left, right), right);
        let six: Vec<f32> = (0..6).map(|c| channel_value(6, c, left, right)).collect();
        assert_eq!(six, [left, right, 0.0, 0.0, 0.0, 0.0]);
    }
}
