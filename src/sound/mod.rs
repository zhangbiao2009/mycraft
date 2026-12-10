//! 声音（M10）：游戏里的每个声音都在启动时用代码合成，不加载音频文件（和贴图一样）。
//!
//! ```text
//!   主线程                                        音频线程（cpal 开的，声卡要数据时叫它）
//!   ──────                                        ─────────────────────────────────────
//!   发生了一件事（挖掉方块、射箭……）
//!   → 哪个声音、从哪儿发出来
//!   → 左右声道各多大（mixer::gains）
//!   → Command::Play ── 有上限的队列 ──→  取出来，加进正在放的声音
//!                                          每一帧：把正在放的声音加起来，截到 −1..1
//!                                          → 写进声卡的缓冲
//! ```
//!
//! - `synth`：合成每个声音（纯函数）；
//! - `mixer`：位置 → 左右音量；把正在放的声音加起来（纯逻辑，音频线程用）；
//! - `output`：用 cpal 打开声卡，在音频线程的回调里跑 `Mixer`；
//! - `Audio`（这个文件）：主线程这一头。游戏里发生了什么就叫它，它算好左右音量发过去。
//!
//! 没有声卡、打不开时，`Audio` 照样能用，只是什么也不发：游戏照常玩，没有声音。

mod mixer;
mod output;
mod synth;

use std::sync::mpsc::SyncSender;

use glam::Vec3;

use crate::health::Health;
use crate::mobs::model::SWING_STRIDE;
use crate::world::block::Block;
use mixer::{CENTER, Command, gains};

/// 游戏里所有的声音。每个声音在启动时按声卡的采样率合成一次（见 `synth::render`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// 脚步：很轻的"沙"一下。
    Step,
    /// 挖掉草、土、沙子、树叶：闷的"噗"。
    DigSoft,
    /// 挖掉石头：脆的"咔"。
    DigStone,
    /// 挖掉木头、木板：敲木头的"咚"。
    DigWood,
    /// 放方块：低沉的"嗒"。
    Place,
    /// 挥剑："嗖"，风声从低滑到高。
    Swing,
    /// 剑或箭打中怪物：闷的"啪"。
    Hit,
    /// 怪物被打死（砍死、射死、炸死）：人一样的惨叫"啊——"（M10c）。
    MobDeath,
    /// 射箭：箭飞出去的"嗖—"（M10b，不再是弓弦的"嘣"）。
    Shoot,
    /// 箭插在方块上："笃"。
    ArrowStick,
    /// 自己受伤：短促的下滑音。
    Hurt,
    /// 自己死掉：更长、更低的下滑音。
    Death,
    /// 火药桶点着引信："嘶"。
    Fuse,
    /// 爆炸：低沉的"轰"。
    Explosion,
    /// 紫蘑菇吐孢子球："噗"。
    Spit,
}

impl Sound {
    /// 所有的声音，按声明的顺序。合成好的声音按这个顺序放在一个数组里（见 `index`）。
    pub const ALL: [Sound; 15] = [
        Sound::Step,
        Sound::DigSoft,
        Sound::DigStone,
        Sound::DigWood,
        Sound::Place,
        Sound::Swing,
        Sound::Hit,
        Sound::MobDeath,
        Sound::Shoot,
        Sound::ArrowStick,
        Sound::Hurt,
        Sound::Death,
        Sound::Fuse,
        Sound::Explosion,
        Sound::Spit,
    ];

    /// 在 `ALL` 里排第几：枚举没有手写数值，按声明的顺序从 0 数，正好和 `ALL` 一样。
    pub fn index(self) -> usize {
        self as usize
    }
}

/// 主线程这一头的声音：听的人在哪、放哪个声音、静音。
/// `Default` 是一个什么也不放的 `Audio`（没有声卡时用）。
#[derive(Default)]
pub struct Audio {
    /// 往音频线程发话的队列；没有声音输出时是 `None`。
    commands: Option<SyncSender<Command>>,
    /// 声卡的输出流：drop 掉它声音就停了，所以要一直拿着（不读它）。
    _stream: Option<cpal::Stream>,
    /// 听的人：眼睛的位置和视角的水平方向（见 `mixer::gains`）。
    eye: Vec3,
    yaw: f32,
    /// 静音只记在这里：静音时什么也不发给音频线程（见 `toggle_mute`）。
    muted: bool,
}

impl Audio {
    /// 打开默认的声音输出。打不开时在日志里说一声，返回一个什么也不放的 `Audio`。
    pub fn start() -> Audio {
        match output::open() {
            Ok(output) => Audio {
                commands: Some(output.commands),
                _stream: Some(output.stream),
                ..Audio::default()
            },
            Err(err) => {
                log::warn!("Sound: no audio output ({err}); playing without sound");
                Audio::default()
            }
        }
    }

    /// 往 `commands` 发话、但没有声卡的 `Audio`（测试用）。
    #[cfg(test)]
    fn with_queue(commands: SyncSender<Command>) -> Audio {
        Audio {
            commands: Some(commands),
            ..Audio::default()
        }
    }

    /// 听的人在哪：每帧相机动完以后调用（第三人称也用眼睛，不用退到身后的相机）。
    pub fn set_listener(&mut self, eye: Vec3, yaw: f32) {
        self.eye = eye;
        self.yaw = yaw;
    }

    /// 在玩家自己身上放一个声音（两边一样大）。静音时不放。
    pub fn play(&self, sound: Sound) {
        if !self.muted {
            self.send(Command::Play(sound, CENTER));
        }
    }

    /// 在 `pos` 放一个声音：按离眼睛多远、在左边还是右边算音量；太远（48 格外）就不放。
    /// 静音时不放。
    pub fn play_at(&self, sound: Sound, pos: Vec3) {
        if self.muted {
            return;
        }
        if let Some(gains) = gains(self.eye, self.yaw, pos) {
            self.send(Command::Play(sound, gains));
        }
    }

    /// 静音 ↔ 取消静音，返回现在是不是静音。静音时让音频线程把正在放的声音停掉，
    /// 之后 `play`、`play_at` 什么也不发；取消静音不用告诉音频线程，接着发就是了。
    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        if self.muted {
            self.send(Command::Stop);
        }
        self.muted
    }

    /// 发给音频线程，不等：队列满了（音频线程没在取，比如设备被拔掉了）或者音频线程没了，
    /// 就丢掉这句话。丢掉一个声音没关系；丢掉一个 `Stop`，正在放的声音放完（最长 1.2 秒）也就停了。
    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.try_send(command);
        }
    }
}

/// 挖掉 `block` 时的声音：软的（草、土、沙子、树叶）"噗"，石头"咔"，木头和木板"咚"。
fn dig_sound(block: Block) -> Sound {
    match block {
        Block::Stone => Sound::DigStone,
        Block::Wood | Block::Planks => Sound::DigWood,
        _ => Sound::DigSoft,
    }
}

/// 一格方块从 `old` 改成 `new` 时的声音：挖掉（改成空气）按原来的方块（`dig_sound`），
/// 放上去是"笃"（`Place`）。原来是什么不知道（区块还没有数据，离得很远，反正听不见）时不出声。
pub fn edit_sound(old: Option<Block>, new: Block) -> Option<Sound> {
    old.map(|old| {
        if new == Block::Air {
            dig_sound(old)
        } else {
            Sound::Place
        }
    })
}

/// 有人打中一个怪物、它还剩 `health` 点血（`Event::Struck`）时放的声音：
/// "啪"，打死了再加一声惨叫"啊——"（M10c）。`mine`（我打的）时"啪"在打中的那一刻已经放过了
/// （M11d：加入的一方要等主机说还剩多少血，"啪"不能等），这里只剩惨叫。
pub fn struck_sounds(mine: bool, health: u32) -> &'static [Sound] {
    match (mine, health == 0) {
        (false, false) => &[Sound::Hit],
        (false, true) => &[Sound::Hit, Sound::MobDeath],
        (true, false) => &[],
        (true, true) => &[Sound::MobDeath],
    }
}

/// 一步物理前后，脚下的情况（见 `footstep`）。
#[derive(Clone, Copy, Debug)]
pub struct Stride {
    /// 一共走过的水平距离（格，`Body::walked`）。
    pub walked: f32,
    pub on_ground: bool,
}

/// 这一步物理要不要响一声脚步：这一步结束时站在地上，并且
/// - 走过的距离越过了 (k + 0.5) 步：这时候腿正好摆到最前（腿按 `sin(走过的距离 · π / 步长)` 摆，
///   见 `model::limb_swing`），脚落地，声音和画面对得上；每走一步长（`SWING_STRIDE`，1 格）响一声；
/// - 或者刚落地（上一步还在空中）。
///
/// 在不在行走模式、是不是活着，由调用方看（飞的时候走过的距离也在增加）。
pub fn footstep(before: Stride, after: Stride) -> bool {
    let stride = |walked: f32| (walked / SWING_STRIDE - 0.5).floor();
    after.on_ground && (!before.on_ground || stride(before.walked) != stride(after.walked))
}

/// 血从 `before` 变成 `now`：少了就是受伤（`Hurt`），少到 0 就是死了（`Death`，这一下只放它）。
/// 没变或者回血了，不出声。
pub fn hurt_sound(before: &Health, now: &Health) -> Option<Sound> {
    if now.points() >= before.points() {
        None
    } else if now.is_dead() {
        Some(Sound::Death)
    } else {
        Some(Sound::Hurt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn a_full_queue_drops_the_sound_without_blocking() {
        let (commands, queue) = sync_channel(1);
        let audio = Audio::with_queue(commands);
        for _ in 0..3 {
            audio.play(Sound::Hit);
        }
        assert_eq!(queue.try_iter().count(), 1);
    }

    #[test]
    fn a_far_sound_is_not_sent() {
        let (commands, queue) = sync_channel(4);
        let mut audio = Audio::with_queue(commands);
        audio.set_listener(Vec3::new(0.0, 70.0, 0.0), 0.0);
        audio.play_at(Sound::Explosion, Vec3::new(100.0, 70.0, 0.0));
        assert_eq!(queue.try_recv().ok(), None);
        audio.play_at(Sound::Explosion, Vec3::new(4.0, 70.0, 0.0));
        assert!(matches!(
            queue.try_recv(),
            Ok(Command::Play(Sound::Explosion, _))
        ));
    }

    #[test]
    fn muting_stops_the_sounds_and_sends_no_new_ones() {
        let (commands, queue) = sync_channel(4);
        let mut audio = Audio::with_queue(commands);
        assert!(audio.toggle_mute());
        assert_eq!(queue.try_recv().ok(), Some(Command::Stop));
        audio.play(Sound::Hit);
        audio.play_at(Sound::Hit, Vec3::ZERO);
        assert_eq!(queue.try_recv().ok(), None);
        // 取消静音不用告诉音频线程：之后的声音照常发过去。
        assert!(!audio.toggle_mute());
        audio.play(Sound::Hit);
        assert!(matches!(queue.try_recv(), Ok(Command::Play(Sound::Hit, _))));
        assert_eq!(queue.try_recv().ok(), None);
    }

    #[test]
    fn index_is_the_position_in_all() {
        for (i, sound) in Sound::ALL.into_iter().enumerate() {
            assert_eq!(sound.index(), i, "{sound:?}");
        }
    }

    #[test]
    fn a_step_each_block_walked_when_the_leg_is_forward() {
        let on_ground = |walked| Stride {
            walked,
            on_ground: true,
        };
        assert!(footstep(on_ground(0.4), on_ground(0.6)));
        assert!(!footstep(on_ground(0.6), on_ground(0.9)));
        assert!(footstep(on_ground(1.45), on_ground(1.55)));
    }

    #[test]
    fn no_step_in_the_air_and_one_on_landing() {
        let stride = |walked, on_ground| Stride { walked, on_ground };
        // 在空中走过了 k + 0.5：腿在摆，但脚没踩到东西。
        assert!(!footstep(stride(0.4, false), stride(0.6, false)));
        assert!(!footstep(stride(0.4, true), stride(0.6, false)));
        // 落地：没走过 k + 0.5 也响一声。
        assert!(footstep(stride(0.1, false), stride(0.1, true)));
    }

    #[test]
    fn hurt_or_death_sound_from_the_health_change() {
        let full = Health::default();
        let mut hurt = full;
        assert!(hurt.damage(3));
        assert_eq!(hurt_sound(&full, &hurt), Some(Sound::Hurt));

        let mut dead = full;
        assert!(dead.damage(100));
        assert_eq!(hurt_sound(&full, &dead), Some(Sound::Death));

        assert_eq!(hurt_sound(&full, &full), None);
        // 回血：血变多了，不出声。
        let mut healed = hurt;
        for _ in 0..60 * 10 {
            healed.tick(1.0 / 60.0);
        }
        assert!(healed.points() > hurt.points());
        assert_eq!(hurt_sound(&hurt, &healed), None);
    }

    #[test]
    fn someone_else_s_hit_is_a_hit_and_a_death_when_the_mob_has_no_health_left() {
        assert_eq!(struck_sounds(false, 5), [Sound::Hit]);
        assert_eq!(struck_sounds(false, 0), [Sound::Hit, Sound::MobDeath]);
    }

    #[test]
    fn my_own_hit_was_heard_when_i_hit_so_only_the_death_is_left() {
        assert_eq!(struck_sounds(true, 5), []);
        assert_eq!(struck_sounds(true, 0), [Sound::MobDeath]);
    }

    #[test]
    fn edit_sound_digs_by_material_places_with_a_thud_and_is_silent_without_data() {
        assert_eq!(
            edit_sound(Some(Block::Stone), Block::Air),
            Some(Sound::DigStone)
        );
        assert_eq!(
            edit_sound(Some(Block::Air), Block::Planks),
            Some(Sound::Place)
        );
        // 区块还没有数据（离得很远）：挖、放都不出声。
        assert_eq!(edit_sound(None, Block::Air), None);
        assert_eq!(edit_sound(None, Block::Stone), None);
    }

    #[test]
    fn dig_sound_by_material() {
        for block in [Block::Grass, Block::Dirt, Block::Sand, Block::Leaves] {
            assert_eq!(dig_sound(block), Sound::DigSoft, "{block:?}");
        }
        assert_eq!(dig_sound(Block::Stone), Sound::DigStone);
        for block in [Block::Wood, Block::Planks] {
            assert_eq!(dig_sound(block), Sound::DigWood, "{block:?}");
        }
    }
}
