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

use crate::arrows::ArrowEvent;
use crate::combat::Sword;
use crate::mobs::Event;
use crate::mobs::model::SWING_STRIDE;
use crate::world::block::Block;
use mixer::{CENTER, Command, gains};

/// 写出枚举 `Sound` 和它的清单 `Sound::ALL`：两样东西出自下面同一份名单。
///
/// 为什么不手写 `ALL`：合成好的声音按 `ALL` 的顺序放进一个数组（声音库），放声音时用
/// `self as usize` 当下标（见 `index`）。手写的话，加了新声音却忘了加进 `ALL`，照样能编译，
/// 测试也全过，可一放这个声音，下标就超出声音库，音频线程当场崩溃。
/// 宏（`macro_rules!`）是编译一开始就做的"按模式展开"：名单只写一遍，展开成枚举和 `ALL` 两份，
/// 就不会对不上。读法：
/// - `$(...)*` 是"名单里每一项都照这个样子写一遍"；
/// - `$(#[$doc:meta])*` 接住每一项上面的 `///` 注释：`///` 其实是 `#[doc = "..."]` 这个属性的写法，
///   原样放回枚举的那一项上，文档就跟着过去了；
/// - `ALL` 的类型里又写了一遍名单（`[$(Sound::$name),*].len()`），只是为了让编译器数出一共几个，
///   当数组的长度。
macro_rules! sounds {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        /// 游戏里所有的声音。每个声音在启动时按声卡的采样率合成一次（见 `synth::render`）。
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Sound {
            $($(#[$doc])* $name,)*
        }

        impl Sound {
            /// 所有的声音，按声明的顺序。合成好的声音按这个顺序放在一个数组里（见 `index`）。
            pub const ALL: [Sound; [$(Sound::$name),*].len()] = [$(Sound::$name),*];
        }
    };
}

// 加新声音只在这里加一行，再到 `synth` 里写它怎么合成（那里的 `match` 不写全，编译不过）。
// 加在最后：合成用的随机种子跟着排第几走（见 `synth::render`），插在中间，后面用到噪声的声音
// 会换一段噪声，听起来差不多，但和以前不再一模一样。名单在宏里面，rustfmt 不管它的缩进，要自己对齐。
sounds! {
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
    /// 跳劈砍中（M14b）：比"啪"更脆、更响的"咔啪"，一听就知道这一下更重。
    Crit,
}

impl Sound {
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

/// 有人打中一个怪物（`Event::Struck`）时放的声音：
/// "啪"，打死了（`killed`）再加一声惨叫"啊——"（M10c）。`mine`（我打的）时"啪"在打中的那一刻已经放过了
/// （M11d：加入的一方要等主机说还剩多少血，"啪"不能等），这里只剩惨叫。
fn struck_sounds(mine: bool, killed: bool) -> &'static [Sound] {
    match (mine, killed) {
        (false, false) => &[Sound::Hit],
        (false, true) => &[Sound::Hit, Sound::MobDeath],
        (true, false) => &[],
        (true, true) => &[Sound::MobDeath],
    }
}

/// 怪物那边发生的一件事（`Event`，自己算的和主机发来的一样）在哪儿响哪几个声音：
/// 引信点着"嘶"、吐孢子球"噗"、炸死的惨叫、爆炸"轰"；有人打中怪物按 `struck_sounds`（`me` 是我的编号）。
/// 打在人身上的（`Hurt`）这里不响：挨打的那台电脑按掉了多少血"哎"一声（`hurt_sound`）。
pub fn event_sounds(event: Event, me: u8) -> Option<(&'static [Sound], Vec3)> {
    match event {
        Event::Lit(at) => Some((&[Sound::Fuse], at)),
        Event::Spat(at) => Some((&[Sound::Spit], at)),
        Event::KilledByBlast(at) => Some((&[Sound::MobDeath], at)),
        Event::Exploded(center) => Some((&[Sound::Explosion], center)),
        Event::Struck { by, at, .. } => Some((struck_sounds(by == me, event.is_kill()), at)),
        Event::Hurt { .. } => None,
    }
}

/// 一支箭这一步的事（`ArrowEvent`）在哪儿响什么：插在方块上"笃"，谁的箭都一样；
/// 射中了东西，我的箭（`mine`）马上"啪"（怪物还剩多少血在 `Event::Struck` 里报，和剑一样），
/// 别人的箭不出声：怪物的"啪"跟着 `Event::Struck` 来，我挨的箭跟着 `Event::Hurt` 来。
pub fn arrow_sound(event: ArrowEvent, mine: bool) -> Option<(Sound, Vec3)> {
    match event {
        ArrowEvent::Stuck { at } => Some((Sound::ArrowStick, at)),
        ArrowEvent::Hit { at } if mine => Some((Sound::Hit, at)),
        ArrowEvent::Hit { .. } => None,
    }
}

/// 剑砍中了（怪物或者人）响哪个声音：平常是"啪"；这一下是跳劈（M14b，往下落的时候挥的）时
/// 是更脆、更响的"咔啪"，并记一行日志。
pub fn sword_hit(sword: &Sword) -> Sound {
    if sword.falling() {
        log::info!("Critical hit");
        Sound::Crit
    } else {
        Sound::Hit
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
/// 还要能挨打（`vulnerable`：活着、在行走）：飞的时候走过的距离也在增加，死了也不该有脚步。
/// 这和"能被打"是同一条规则，自己（`Player::vulnerable`）和别人报来的（`PlayerState::vulnerable`）都按它。
pub fn footstep(vulnerable: bool, before: Stride, after: Stride) -> bool {
    let stride = |walked: f32| (walked / SWING_STRIDE - 0.5).floor();
    vulnerable
        && after.on_ground
        && (!before.on_ground || stride(before.walked) != stride(after.walked))
}

/// 血从 `before` 点变成 `now` 点：少了就是受伤（`Hurt`），少到 0 就是死了（`Death`，这一下只放它）。
/// 没变或者回血了（包括复活），不出声。自己的血和别人报来的血（M11e）都按这一条。
pub fn hurt_sound(before: u32, now: u32) -> Option<Sound> {
    if now >= before {
        None
    } else if now == 0 {
        Some(Sound::Death)
    } else {
        Some(Sound::Hurt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::MAX_HEALTH;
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
        assert!(footstep(true, on_ground(0.4), on_ground(0.6)));
        assert!(!footstep(true, on_ground(0.6), on_ground(0.9)));
        assert!(footstep(true, on_ground(1.45), on_ground(1.55)));
    }

    #[test]
    fn no_step_in_the_air_and_one_on_landing() {
        let stride = |walked, on_ground| Stride { walked, on_ground };
        // 在空中走过了 k + 0.5：腿在摆，但脚没踩到东西。
        assert!(!footstep(true, stride(0.4, false), stride(0.6, false)));
        assert!(!footstep(true, stride(0.4, true), stride(0.6, false)));
        // 落地：没走过 k + 0.5 也响一声。
        assert!(footstep(true, stride(0.1, false), stride(0.1, true)));
    }

    #[test]
    fn hurt_or_death_sound_from_the_health_change() {
        assert_eq!(hurt_sound(MAX_HEALTH, 17), Some(Sound::Hurt));
        assert_eq!(hurt_sound(MAX_HEALTH, 0), Some(Sound::Death));
        assert_eq!(hurt_sound(MAX_HEALTH, MAX_HEALTH), None);
        // 回血、复活：血变多了，不出声。
        assert_eq!(hurt_sound(17, 18), None);
        assert_eq!(hurt_sound(0, MAX_HEALTH), None);
    }

    #[test]
    fn someone_else_s_hit_is_a_hit_and_a_death_when_the_mob_has_no_health_left() {
        assert_eq!(struck_sounds(false, false), [Sound::Hit]);
        assert_eq!(struck_sounds(false, true), [Sound::Hit, Sound::MobDeath]);
    }

    #[test]
    fn my_own_hit_was_heard_when_i_hit_so_only_the_death_is_left() {
        assert_eq!(struck_sounds(true, false), []);
        assert_eq!(struck_sounds(true, true), [Sound::MobDeath]);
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

    /// 能挨打（活着、在行走）才有脚步声：飞着、死了，走过的距离再多也不响。自己和别人都按这一条。
    #[test]
    fn no_footsteps_when_flying_or_dead() {
        let on_ground = |walked| Stride {
            walked,
            on_ground: true,
        };
        assert!(footstep(true, on_ground(0.4), on_ground(0.6)));
        assert!(!footstep(false, on_ground(0.4), on_ground(0.6)));
    }

    /// 怪物那边的每件事在哪儿出什么声；打在人身上的不在这里响（挨打的人按掉了多少血"哎"一声）。
    #[test]
    fn each_mob_event_has_its_sound() {
        let at = Vec3::new(1.0, 64.5, -2.0);
        // 0 号听到的：哪几个声音、在哪儿。
        let heard = |event| event_sounds(event, 0).map(|(sounds, at)| (sounds.to_vec(), at));
        assert_eq!(heard(Event::Lit(at)), Some((vec![Sound::Fuse], at)));
        assert_eq!(heard(Event::Spat(at)), Some((vec![Sound::Spit], at)));
        assert_eq!(
            heard(Event::KilledByBlast(at)),
            Some((vec![Sound::MobDeath], at))
        );
        assert_eq!(
            heard(Event::Exploded(at)),
            Some((vec![Sound::Explosion], at))
        );
        let killed = |by| Event::Struck { by, at, health: 0 };
        assert_eq!(
            heard(killed(2)),
            Some((vec![Sound::Hit, Sound::MobDeath], at))
        );
        assert_eq!(heard(killed(0)), Some((vec![Sound::MobDeath], at)));
        let hurt = Event::Hurt {
            id: 0,
            amount: 2,
            push: Vec3::ZERO,
            up: 0.0,
            by_player: false,
        };
        assert_eq!(event_sounds(hurt, 0), None);
    }

    /// 箭插在方块上谁的都"笃"；射中了东西只有我的马上"啪"，别人的不出声。
    #[test]
    fn their_arrow_hits_are_silent_but_sticks_are_heard() {
        let at = Vec3::new(3.0, 65.0, 0.5);
        let hit = ArrowEvent::Hit { at };
        let stuck = ArrowEvent::Stuck { at };
        assert_eq!(arrow_sound(hit, true), Some((Sound::Hit, at)));
        assert_eq!(arrow_sound(hit, false), None);
        assert_eq!(arrow_sound(stuck, true), Some((Sound::ArrowStick, at)));
        assert_eq!(arrow_sound(stuck, false), Some((Sound::ArrowStick, at)));
    }

    /// 剑砍中：平常"啪"，往下落的时候挥的（跳劈，M14b）是"咔啪"。
    #[test]
    fn a_falling_swing_cracks() {
        let mut sword = Sword::default();
        sword.swing(false);
        assert_eq!(sword_hit(&sword), Sound::Hit);
        sword.swing(true);
        assert_eq!(sword_hit(&sword), Sound::Crit);
    }
}
