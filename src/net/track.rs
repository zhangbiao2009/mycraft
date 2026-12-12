//! 别人的样子：收到的状态，晚 0.1 秒插值着画（M11，见 spec「局域网联机（M11）」的"画别人"）。
//!
//! ## 为什么要晚 0.1 秒
//!
//! 别人的状态每秒只来 20 次（每 50 毫秒一个），画面却每秒 60 帧甚至 120 帧。
//! 收到一个就直接画，别人就会一跳一跳地动：画几帧停在同一个地方，然后一下子跳到下一个位置。
//!
//! 办法和物理步的插值（timestep.rs 的 `alpha`）是同一个道理：在两个状态之间按时间比例补出中间的样子。
//! 不同的是，物理插值的两个状态都在本机，随时都有；网络上的"下一个状态"还没来。
//! 所以故意晚一点显示：显示的是 0.1 秒以前的那一刻，那时前后两个状态通常都已经到了：
//!
//! ```text
//! 收到的状态：   A           B           C           （每 50 毫秒一个，C 是最新的）
//! 时间 ──────────┼───────────┼───────────┼─────┼──────→
//!                                         ↑     现在
//!                                    现在 − 0.1 秒：落在 B 和 C 之间，按比例插值
//! ```
//!
//! 晚 0.1 秒是两个状态的间隔，网络偶尔慢一点、晚到一个，也还有得插。
//! 代价是别人在你屏幕上的动作比他真做的晚 0.1 秒：只是看别人走路，感觉不到。
//!
//! 时刻按收信线程收齐消息的那一刻算（见 link.rs 的 `Received::at`）。
//! 显示的时刻比最新的状态还晚（网络停了一下）：停在最新的状态上，不往前猜他会走到哪儿。
//!
//! ## 重复的样子不算数
//!
//! 加入的人之间互相看，是经过主机转的：主机每 3 个物理步，把每个人"最新的样子"转出去一次。
//! 1 号每 50 毫秒报一次，主机每 50 毫秒转一次，但两边的钟对不齐，WiFi 还会让消息早到晚到几毫秒。
//! 1 号的消息正好卡在主机转发的那一刻前后时，就会有一次转的还是上一个样子（他的新样子晚到了一点点），
//! 下一次一下子跳过一个：
//!
//! ```text
//! 1 号报的：   A     B     C     D
//! 主机转的：   A     B     B     D        （C 被跳过了）
//! ```
//!
//! 照收不误的话，2 号看到 1 号在 B 停 50 毫秒、手脚并拢，然后一下子走两步。
//! 所以和最新的一样、又不到 `DELAY` 就来了的样子不收：B 到 D 隔 100 毫秒，走两步，正好是他走的速度。
//! 站着不动的人样子一直一样，每 `DELAY` 还是收一个：他起步时，前一个样子不会是很久以前的，
//! 不然第一步会从很久以前插起，一下子跳出去。

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::ops::Range;
use std::time::{Duration, Instant};

use glam::{FloatExt, Vec3};

use crate::body::limb_swing;
use crate::combat::Held;
use crate::model::Figure;
use crate::player::PlayerState;
use crate::player::eye_above_feet;
use crate::sound::{self, Sound, Stride};

/// 显示的是多久以前的样子。
pub const DELAY: Duration = Duration::from_millis(100);
/// 比显示的时刻还早这么久的事不做了（窗口看不见了一阵子、刚回来：不一下子响一串以前的"轰""嘶"、
/// 也不为早就炸完的爆炸闪白，不一下子射出一串箭）。卡一下（几十、一两百毫秒）的还照样做。
/// 主机发来的怪物的事（remote.rs）和别人挥剑、射箭（acts.rs）都按它（见 `due`）。
pub(crate) const STALE: Duration = Duration::from_millis(500);
/// 最多留多少个状态（每秒 20 个，1.6 秒）：插值只用得到 0.1 秒以前前后的两个，多留一点就够了。
const MAX_SAMPLES: usize = 32;

/// 一个人收到的状态，按收到的时刻排好。
#[derive(Default)]
pub struct Track {
    samples: VecDeque<(Instant, PlayerState)>,
    /// 上一次 `noises` 时显示的样子（M11e）：这一帧显示的和它比，才知道他这一帧走过了半步、掉了血。
    heard: Option<PlayerState>,
}

impl Track {
    /// 收到一个状态。时刻要不早于前一个（同一条连接上收信线程按顺序记的，总是这样）。
    /// 和最新的一样、又不到 `DELAY` 就来了的不收（见上面"重复的样子不算数"）。
    pub fn push(&mut self, at: Instant, state: PlayerState) {
        if let Some(&(last_at, last)) = self.samples.back()
            && last == state
            && at.duration_since(last_at) < DELAY
        {
            return;
        }
        if self.samples.len() == MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((at, state));
    }

    /// 最新收到的状态（主机转给别人的就是这个）。还没收到过是 `None`。
    pub fn latest(&self) -> Option<PlayerState> {
        self.samples.back().map(|&(_, state)| state)
    }

    /// 这一帧要画的样子：`now − DELAY` 那一刻的，穿 `jacket` 这件外套。还没收到过状态时是 `None`。
    pub fn figure(&self, now: Instant, jacket: [f32; 3]) -> Option<Figure> {
        let (state, step) = self.shown(now)?;
        Some(Figure {
            feet: state.feet,
            yaw: state.yaw,
            pitch: state.pitch,
            swing: limb_swing(state.walked, step),
            held: state.held,
            jacket,
            // 别人的头总是画：只有自己的头才会挡着相机。
            camera_back: f32::INFINITY,
        })
    }

    /// 这一帧画他的脚在哪儿（和 `figure` 同一个时刻）。放方块时别人的身体按它挡路。
    pub fn feet(&self, now: Instant) -> Option<Vec3> {
        self.state(now).map(|state| state.feet)
    }

    /// 这一帧画的他的样子（和 `figure` 同一个时刻）：打他的时候按它找他在哪、能不能挨打（M13）。
    pub fn state(&self, now: Instant) -> Option<PlayerState> {
        self.shown(now).map(|(state, _)| state)
    }

    /// 他这一帧该响的声音和在哪儿响（M11e）：这一帧显示的样子（`now − DELAY` 那一刻）和上一次调用时
    /// 显示的比，规则和自己的一样：
    /// - 脚步：他能挨打（活着、在行走），站在地上，走过了半步或者刚落地（`sound::footstep`），在他脚下；
    /// - 血少了："哎"，少到 0 换成死掉的那声（`sound::hurt_sound`），在他眼睛那里。
    ///
    /// 第一次调用（刚看到他）没有上一帧可比，只记下，不出声。每帧调一次。
    pub fn noises(&mut self, now: Instant) -> Vec<(Sound, Vec3)> {
        let Some((after, _)) = self.shown(now) else {
            return Vec::new();
        };
        let Some(before) = self.heard.replace(after) else {
            return Vec::new();
        };
        let stride = |state: &PlayerState| Stride {
            walked: state.walked,
            on_ground: state.on_ground,
        };
        let mut out = Vec::new();
        if sound::footstep(after.vulnerable, stride(&before), stride(&after)) {
            out.push((Sound::Step, after.feet));
        }
        if let Some(hurt) = sound::hurt_sound(before.health, after.health) {
            out.push((hurt, eye_above_feet(after.feet)));
        }
        out
    }

    /// `now − DELAY` 那一刻的样子，和前后两个状态之间走过的距离
    /// （没在两个状态之间、停在最早或者最新的上面时是 0）。还没收到过状态时是 `None`。
    fn shown(&self, now: Instant) -> Option<(PlayerState, f32)> {
        let Shown { a, b, u, .. } = shown(&self.samples, now)?;
        let (_, a) = self.samples[a];
        Some(match b {
            Some(b) => {
                let (_, b) = self.samples[b];
                (between(&a, &b, u), b.walked - a.walked)
            }
            None => (a, 0.0),
        })
    }
}

/// 显示的时刻（`now − DELAY`）落在哪儿。画别人（`Track`）和画怪物（remote.rs 的 `Remote`）
/// 共用这一套，两边永远是同一个时刻：前一个的下标 `a`，后一个的下标 `b`（显示的时刻比最早的还早、
/// 比最新的还晚时没有，停在 `a` 上），两个之间的比例 `u`（0..1），离 `a` 过了多少秒 `since`
/// （比最早的还早时是 0）。
pub(crate) struct Shown {
    pub a: usize,
    pub b: Option<usize>,
    pub u: f32,
    pub since: f32,
}

/// 显示的时刻：`now − DELAY`。程序刚启动不到 0.1 秒时 `Instant` 减不了，就用 `now`。
fn shown_time(now: Instant) -> Instant {
    now.checked_sub(DELAY).unwrap_or(now)
}

/// `samples`（按收到的时刻排好）里收到的时刻不晚于显示的时刻的有几个：它们排在最前面。
pub(crate) fn passed<T>(samples: &VecDeque<(Instant, T)>, now: Instant) -> usize {
    let shown = shown_time(now);
    samples.partition_point(|&(at, _)| at <= shown)
}

/// `samples`（按收到的时刻排好）里该做的事在哪一段：`start..end`。显示的时刻走到了的（前 `end` 个）
/// 里，比显示的时刻早 `STALE` 以上的（前 `start` 个）太旧了，不做，只扔掉。
pub(crate) fn due<T>(samples: &VecDeque<(Instant, T)>, now: Instant) -> Range<usize> {
    let stale = now
        .checked_sub(STALE)
        .map_or(0, |then| passed(samples, then));
    stale..passed(samples, now)
}

/// 显示的时刻落在 `samples` 的哪两个之间（见 `Shown`）。一个也没有时是 `None`。
pub(crate) fn shown<T>(samples: &VecDeque<(Instant, T)>, now: Instant) -> Option<Shown> {
    // 前一个是 `after − 1`，后一个是 `after`；`after` 是 0（比最早的还早）时停在最早的上面。
    let after = passed(samples, now);
    let a = after.saturating_sub(1);
    let &(a_at, _) = samples.get(a)?;
    let since = shown_time(now)
        .saturating_duration_since(a_at)
        .as_secs_f32();
    let b_at = samples.get(after).filter(|_| after > 0).map(|&(at, _)| at);
    Some(Shown {
        a,
        b: b_at.map(|_| after),
        // a_at ≤ 显示的时刻 < b_at：不会除以 0。
        u: b_at.map_or(0.0, |b_at| since / (b_at - a_at).as_secs_f32()),
        since,
    })
}

/// 朝向从 `a` 转到 `b`，转到比例 `u`（0..1）处：从近的那边转（见 `short_way`）。
pub(crate) fn turn(a: f32, b: f32, u: f32) -> f32 {
    a + short_way(b - a) * u
}

/// `a` 和 `b` 之间、比例 `u`（0..1）处的样子。
fn between(a: &PlayerState, b: &PlayerState, u: f32) -> PlayerState {
    PlayerState {
        feet: a.feet.lerp(b.feet, u),
        yaw: turn(a.yaw, b.yaw, u),
        pitch: a.pitch.lerp(b.pitch, u),
        walked: a.walked.lerp(b.walked, u),
        // 挥剑、拉弓的进度：两边都在挥（拉）、拿的又是同一样东西才插，否则用前一个。
        held: match (a.held, b.held) {
            (Held::Sword(Some(p)), Held::Sword(Some(q))) => Held::Sword(Some(p.lerp(q, u))),
            (Held::Bow(Some(p)), Held::Bow(Some(q))) => Held::Bow(Some(p.lerp(q, u))),
            _ => a.held,
        },
        // 活着没有、能不能挨打、站没站在地上、还剩多少血：插不了，用前一个。
        alive: a.alive,
        vulnerable: a.vulnerable,
        on_ground: a.on_ground,
        health: a.health,
    }
}

/// 把转过的角度换到 −π..π：从 350° 转到 10° 是 +20°，不是 −340°。
fn short_way(turn: f32) -> f32 {
    (turn + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::MAX_HEALTH;
    use crate::model::JACKETS;
    use glam::Vec3;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn at_x(x: f32) -> PlayerState {
        PlayerState {
            feet: Vec3::new(x, 70.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            walked: 0.0,
            held: Held::Sword(None),
            alive: true,
            vulnerable: true,
            on_ground: true,
            health: MAX_HEALTH,
        }
    }

    /// 站在 x = 0、一共走过了 `walked` 格。
    fn walked(walked: f32) -> PlayerState {
        PlayerState {
            walked,
            ..at_x(0.0)
        }
    }

    /// 显示到 `base + shown_ms` 那一刻时，这一帧听到的（现在的时刻要再加上 DELAY）。
    fn heard(track: &mut Track, base: Instant, shown_ms: u64) -> Vec<(Sound, Vec3)> {
        track.noises(base + DELAY + ms(shown_ms))
    }

    /// 一条轨迹：从 `base` 开始，每 50 毫秒收到一个状态。
    fn track(states: &[PlayerState]) -> (Track, Instant) {
        let base = Instant::now();
        let mut track = Track::default();
        for (i, &state) in states.iter().enumerate() {
            track.push(base + ms(50 * i as u64), state);
        }
        (track, base)
    }

    /// 显示的是 `base + shown_ms` 那一刻的样子（现在的时刻要再加上 DELAY）。
    fn shown(track: &Track, base: Instant, shown_ms: u64) -> Figure {
        track
            .figure(base + DELAY + ms(shown_ms), JACKETS[1])
            .unwrap()
    }

    #[test]
    fn the_latest_state_is_the_newest_one() {
        assert_eq!(Track::default().latest(), None);
        let (track, _) = track(&[at_x(0.0), at_x(1.0), at_x(2.0)]);
        assert_eq!(track.latest(), Some(at_x(2.0)));
    }

    /// 放方块时按别人画在哪儿挡路：脚的位置和这一刻画的人形一样。
    #[test]
    fn feet_are_where_the_figure_stands() {
        assert_eq!(Track::default().feet(Instant::now()), None);
        let (track, base) = track(&[at_x(0.0), at_x(1.0)]);
        let now = base + DELAY + ms(25);
        assert_eq!(track.feet(now), Some(shown(&track, base, 25).feet));
    }

    #[test]
    fn an_empty_track_draws_nothing() {
        assert!(
            Track::default()
                .figure(Instant::now(), JACKETS[1])
                .is_none()
        );
    }

    #[test]
    fn halfway_between_two_states_is_halfway() {
        let (track, base) = track(&[
            at_x(0.0),
            PlayerState {
                pitch: 0.2,
                ..at_x(1.0)
            },
        ]);
        let figure = shown(&track, base, 25);
        assert!((figure.feet.x - 0.5).abs() < 1e-4, "{}", figure.feet);
        assert!((figure.pitch - 0.1).abs() < 1e-4);
        assert_eq!(figure.jacket, JACKETS[1]);
        // 别人的头总是画：相机不在他的头里。
        assert!(figure.camera_back.is_infinite());
    }

    #[test]
    fn yaw_turns_the_short_way() {
        let (track, base) = track(&[
            PlayerState {
                yaw: 350f32.to_radians(),
                ..at_x(0.0)
            },
            PlayerState {
                yaw: 10f32.to_radians(),
                ..at_x(0.0)
            },
        ]);
        let yaw = shown(&track, base, 25).yaw.rem_euclid(TAU);
        assert!(yaw < 0.01 || TAU - yaw < 0.01, "yaw {yaw}");
    }

    #[test]
    fn past_the_newest_state_it_stands_still() {
        let (track, base) = track(&[
            at_x(0.0),
            PlayerState {
                walked: 0.5,
                ..at_x(0.5)
            },
        ]);
        let figure = shown(&track, base, 1000);
        assert_eq!(figure.feet, at_x(0.5).feet);
        assert_eq!(figure.swing, 0.0);
    }

    #[test]
    fn before_the_oldest_state_it_uses_the_oldest() {
        let (track, base) = track(&[at_x(3.0), at_x(4.0)]);
        // 显示的时刻是 base − DELAY：比第一个状态还早。
        let figure = track.figure(base, JACKETS[1]).unwrap();
        assert_eq!(figure.feet, at_x(3.0).feet);
    }

    #[test]
    fn walking_swings_the_limbs_standing_does_not() {
        let walking = [0.25, 0.75].map(|walked| PlayerState {
            walked,
            ..at_x(0.0)
        });
        let (track_a, base) = track(&walking);
        // 插值出来走过 0.5 格：腿摆到最前（limb_swing 里 sin(π/2) = 1）。
        assert!(shown(&track_a, base, 25).swing.abs() > 0.5);

        let standing = [0.5, 0.5].map(|walked| PlayerState {
            walked,
            ..at_x(0.0)
        });
        let (track_b, base) = track(&standing);
        assert_eq!(shown(&track_b, base, 25).swing, 0.0);
    }

    #[test]
    fn a_swing_in_progress_is_interpolated() {
        let halfway = |from: Held, to: Held| {
            let states = [from, to].map(|held| PlayerState { held, ..at_x(0.0) });
            let (track, base) = track(&states);
            shown(&track, base, 25).held
        };
        match halfway(Held::Sword(Some(0.2)), Held::Sword(Some(0.6))) {
            Held::Sword(Some(progress)) => assert!((progress - 0.4).abs() < 1e-4),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            halfway(Held::Sword(None), Held::Sword(Some(0.6))),
            Held::Sword(None)
        );
        assert_eq!(
            halfway(Held::Sword(Some(0.2)), Held::Bow(Some(0.6))),
            Held::Sword(Some(0.2))
        );
    }

    #[test]
    fn samples_with_the_same_time_do_not_make_nan() {
        let base = Instant::now();
        let mut track = Track::default();
        track.push(base, at_x(0.0));
        track.push(base, at_x(1.0));
        for shown_at in [base, base + DELAY, base + DELAY + ms(10)] {
            let feet = track.figure(shown_at, JACKETS[1]).unwrap().feet;
            assert!(feet.is_finite(), "{feet}");
        }
        assert_eq!(track.figure(base + DELAY, JACKETS[1]).unwrap().feet.x, 1.0);
    }

    #[test]
    fn a_repeated_state_does_not_stop_the_figure() {
        // 主机按自己的钟转发"最新的样子"：两边的钟一错开，有时连着两次转的是同一个，
        // 下一次又跳过一个（1.0 转了两次，2.0 没转）。他其实一直在走。
        let base = Instant::now();
        let mut track = Track::default();
        track.push(base, at_x(0.0));
        track.push(base + ms(50), at_x(1.0));
        track.push(base + ms(100), at_x(1.0));
        track.push(base + ms(150), at_x(3.0));
        // 50 到 150 毫秒之间一直在走，不在 1.0 上停一下。
        let x = shown(&track, base, 100).feet.x;
        assert!((x - 2.0).abs() < 1e-4, "{x}");
    }

    #[test]
    fn a_standing_player_moves_off_smoothly() {
        // 站着不动时样子一直一样：至少每 DELAY 还留一个，起步时前一个样子不会是很久以前的。
        let base = Instant::now();
        let mut track = Track::default();
        for i in 0..=4 {
            track.push(base + ms(50 * i), at_x(0.0));
        }
        track.push(base + ms(250), at_x(1.0));
        // 200 到 250 毫秒走的这一步，225 毫秒时走了一半。
        let x = shown(&track, base, 225).feet.x;
        assert!((x - 0.5).abs() < 1e-4, "{x}");
    }

    #[test]
    fn only_the_newest_samples_are_kept() {
        let states: Vec<_> = (0..40).map(|i| at_x(i as f32)).collect();
        let (track, base) = track(&states);
        // 比所有状态都早：用留下来的最早的那个，第 8 个（40 − 32）。
        assert_eq!(track.figure(base, JACKETS[1]).unwrap().feet.x, 8.0);
    }

    /// 显示的样子走过了半步（0 → 0.6 格）：脚落地，"嚓"一声，在他脚下。
    #[test]
    fn a_step_sounds_when_the_shown_walk_crosses_a_stride() {
        let (mut track, base) = track(&[walked(0.0), walked(1.0)]);
        assert_eq!(heard(&mut track, base, 0), []);
        assert_eq!(heard(&mut track, base, 30), [(Sound::Step, at_x(0.0).feet)]);
        // 还没走到下一个半步（1.5 格）：不再响。
        assert_eq!(heard(&mut track, base, 50), []);
    }

    /// 飞着的、死了的人（不能挨打）走过半步也不响，和自己的脚步一样。
    #[test]
    fn no_step_while_flying_or_dead() {
        let flying = |w| PlayerState {
            vulnerable: false,
            ..walked(w)
        };
        let (mut track, base) = track(&[flying(0.0), flying(1.0)]);
        assert_eq!(heard(&mut track, base, 0), []);
        assert_eq!(heard(&mut track, base, 30), []);
    }

    #[test]
    fn no_step_in_the_air() {
        let jumping = |w| PlayerState {
            on_ground: false,
            ..walked(w)
        };
        let (mut track, base) = track(&[jumping(0.0), jumping(1.0)]);
        assert_eq!(heard(&mut track, base, 0), []);
        assert_eq!(heard(&mut track, base, 30), []);
    }

    /// 站没站在地上插不了，用前一个：显示的时刻走到落地的那个样子才响。
    #[test]
    fn a_landing_sounds_a_step() {
        let in_the_air = PlayerState {
            on_ground: false,
            ..walked(0.2)
        };
        let (mut track, base) = track(&[in_the_air, walked(0.2)]);
        assert_eq!(heard(&mut track, base, 0), []);
        assert_eq!(heard(&mut track, base, 40), []);
        assert_eq!(heard(&mut track, base, 50), [(Sound::Step, at_x(0.0).feet)]);
    }

    /// 血少了："哎"一声，在他眼睛那里。
    #[test]
    fn losing_health_sounds_hurt_at_the_eye() {
        let hurt = PlayerState {
            health: 15,
            ..at_x(0.0)
        };
        let (mut track, base) = track(&[at_x(0.0), hurt]);
        assert_eq!(heard(&mut track, base, 0), []);
        let eye = eye_above_feet(at_x(0.0).feet);
        assert_eq!(heard(&mut track, base, 50), [(Sound::Hurt, eye)]);
    }

    /// 少到 0：只放死掉的那声，不再放"哎"。
    #[test]
    fn dropping_to_zero_sounds_death_only() {
        let dead = PlayerState {
            health: 0,
            alive: false,
            vulnerable: false,
            ..at_x(0.0)
        };
        let (mut track, base) = track(&[at_x(0.0), dead]);
        assert_eq!(heard(&mut track, base, 0), []);
        let eye = eye_above_feet(at_x(0.0).feet);
        assert_eq!(heard(&mut track, base, 50), [(Sound::Death, eye)]);
    }

    /// 复活：血从 0 回到满、换了个地方站着，不出声。
    #[test]
    fn healing_or_respawning_is_silent() {
        let dead = PlayerState {
            health: 0,
            alive: false,
            vulnerable: false,
            ..at_x(0.0)
        };
        let (mut track, base) = track(&[dead, at_x(30.0)]);
        assert_eq!(heard(&mut track, base, 0), []);
        assert_eq!(heard(&mut track, base, 50), []);
    }

    /// 刚看到他的那一帧没有上一帧可比：只记下，不出声（不然一来就"哎"一声、"嚓"一声）。
    #[test]
    fn the_first_shown_state_is_only_remembered() {
        assert_eq!(Track::default().noises(Instant::now()), []);
        let hurt_mid_stride = PlayerState {
            health: 5,
            ..walked(0.6)
        };
        let (mut track, base) = track(&[hurt_mid_stride]);
        assert_eq!(heard(&mut track, base, 0), []);
    }
}
