//! 加入的一方怎么画主机的怪物（M11c，见 spec「怪物（M11c）」）。
//!
//! 怪物只在主机上算。主机每 3 个物理步（每秒 20 次）发一条"怪物的样子"（`MobsFrame`），
//! 加入的一方收到就连同收到的时刻放进 `Remote`，和画别人（track.rs）一样晚 `DELAY`（0.1 秒）画：
//!
//! ```text
//!  收到的样子   a(t0)          b(t0 + 50 ms)
//!               │──────────────│
//!                    ▲ 显示的时刻 = 现在 − 0.1 秒：在 a 和 b 之间，同一个编号的按比例插值
//! ```
//!
//! - 画的是 a 里的怪物、孢子球：b 里也有同一个编号的，往 b 插值（朝向从近的那边转，见 net/track.rs 的 `turn`）；
//!   b 里没有的（死了、消失了）停在 a 的样子，显示的时刻到了 b 就不画了；
//!   b 里才有的（刚生成），到了 b 才画。
//! - 爆炸的立方体画 a 里的，炸了多久按显示的时刻接着往上加，炸完（`BLAST_TIME`）就不画了。
//! - 显示的时刻比最早的还早：画最早的；比最新的还晚（主机停住了，或者网络卡了）：停在最新的上面。
//! - 发生的事（"嘶"、"轰"……）也晚 0.1 秒：显示的时刻走到那条消息收到的时刻才交出去（`take_events`），
//!   每件事只交一次。
//! - 最多留 40 条（2 秒）：窗口看不见时不画、也不取，不然会一直攒着；更旧的丢掉，里面的事也不要了。
//!   比显示的时刻早 0.5 秒以上的事也不交出去：窗口刚回来时，不一下子响一串以前的"轰"、不闪白。

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Instant;

use glam::{FloatExt, Vec3};

use super::track::{Shown, due, shown, turn};
use crate::combat::{Aim, aim_at};
use crate::mobs::{BLAST_TIME, Event, MobState, MobsFrame, pose_of};
use crate::model::{self, EntityVertex};

/// 最多留几条"怪物的样子"：主机每秒发 20 条，40 条是 2 秒。
pub const MAX_FRAMES: usize = 40;

/// 主机发来的"怪物的样子"：(收到的时刻, 样子)，按收到的先后排。
#[derive(Default)]
pub struct Remote {
    frames: VecDeque<(Instant, MobsFrame)>,
}

impl Remote {
    /// 收到一条（`at` 是收到的时刻）。超过 40 条时丢掉最旧的。
    pub fn push(&mut self, at: Instant, frame: MobsFrame) {
        self.frames.push_back((at, frame));
        while self.frames.len() > MAX_FRAMES {
            self.frames.pop_front();
        }
    }

    /// 把这一帧要画的怪物、孢子球、爆炸的立方体加到 `out` 后面（规则见模块注释）。
    /// 和主机画自己的怪物走同一个函数（`model::mobs::vertices`），两边画得一样。
    pub fn vertices(&self, now: Instant, out: &mut Vec<EntityVertex>) {
        let Some(Shown { a, b, u, since }) = shown(&self.frames, now) else {
            return;
        };
        let poses = self.mobs_at(now).map(|(state, step)| pose_of(&state, step));
        let a = &self.frames[a].1;
        let b = b.map(|b| &self.frames[b].1);
        let spores = a.spores.iter().map(move |&(id, position)| {
            let next = b.and_then(|b| b.spores.iter().find(|&&(next, _)| next == id));
            next.map_or(position, |&(_, next)| position.lerp(next, u))
        });
        let blasts = a
            .blasts
            .iter()
            .map(move |&(center, age)| (center, age + since))
            .filter(|&(_, age)| age < BLAST_TIME);
        model::mobs::vertices(poses, blasts, spores, out);
    }

    /// 显示的时刻已经走到的那些条里的事（每件只交一次），再丢掉用不着的旧样子
    /// （显示的时刻前面那条之前的）。每帧调一次。
    pub fn take_events(&mut self, now: Instant) -> Vec<Event> {
        // 前 `stale` 条比显示的时刻早了 0.5 秒以上：里面的事扔掉，不交出去（见 track.rs 的 `due`）。
        let Range {
            start: stale,
            end: after,
        } = due(&self.frames, now);
        let mut events = Vec::new();
        for (i, (_, frame)) in self.frames.range_mut(..after).enumerate() {
            let these = std::mem::take(&mut frame.events);
            if i >= stale {
                events.extend(these);
            }
        }
        self.frames.drain(..after.saturating_sub(1));
        events
    }

    /// 从眼睛 `eye` 沿视线 `look`（单位向量）看，`reach` 格以内对着这一刻画着的哪个怪物
    /// （加入的一方挥剑、箭飞的时候用，M11d）：和一个人玩时找的一样（见 `aim_at`）。
    pub fn aim(&self, now: Instant, eye: Vec3, look: Vec3, reach: f32) -> Option<Aim> {
        let mobs = self
            .mobs_at(now)
            .map(|(mob, _)| (mob.id, mob.aabb(), mob.dying.is_none()));
        aim_at(mobs, eye, look, reach)
    }

    /// 这一刻画着的每个怪物：(样子, 前后两条之间走过的距离)。在前后两条之间的，同一个编号插值；
    /// 后一条里没有的停在前一条的样子（见模块注释）。走过的距离不是 0 就是在走，四肢摆起来。
    fn mobs_at(&self, now: Instant) -> impl Iterator<Item = (MobState, f32)> + '_ {
        shown(&self.frames, now)
            .into_iter()
            .flat_map(move |Shown { a, b, u, .. }| {
                let b = b.map(|b| &self.frames[b].1);
                self.frames[a].1.mobs.iter().map(move |mob| {
                    match b.and_then(|b| b.mobs.iter().find(|next| next.id == mob.id)) {
                        Some(next) => (between(mob, next, u), next.walked - mob.walked),
                        None => (*mob, 0.0),
                    }
                })
            })
    }

    /// 这一帧画了几个怪物（标题栏显示用）。
    pub fn count(&self, now: Instant) -> usize {
        shown(&self.frames, now).map_or(0, |shown| self.frames[shown.a].1.mobs.len())
    }
}

/// 同一个怪物前后两个样子 `a`、`b` 之间、比例 `u`（0..1）处的样子。
/// 红不红用前一个的；倒下了多久、引信烧了多久两边都有才插，否则用前一个的。
fn between(a: &MobState, b: &MobState, u: f32) -> MobState {
    let lerp = |p: Option<f32>, q: Option<f32>| match (p, q) {
        (Some(p), Some(q)) => Some(p.lerp(q, u)),
        _ => p,
    };
    MobState {
        feet: a.feet.lerp(b.feet, u),
        yaw: turn(a.yaw, b.yaw, u),
        walked: a.walked.lerp(b.walked, u),
        dying: lerp(a.dying, b.dying),
        fuse: lerp(a.fuse, b.fuse),
        ..*a
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::{MobKind, Mobs};
    use crate::net::track::DELAY;
    use std::f32::consts::PI;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// 站着不动的泥巴人（走过的距离不变：四肢不摆）。
    fn mudling(id: u32, x: f32) -> MobState {
        MobState {
            id,
            kind: MobKind::Mudling,
            feet: Vec3::new(x, 64.0, 0.5),
            yaw: 0.0,
            walked: 0.0,
            red: false,
            dying: None,
            fuse: None,
        }
    }

    fn frame(mobs: Vec<MobState>) -> MobsFrame {
        MobsFrame {
            mobs,
            ..MobsFrame::default()
        }
    }

    fn drawn(remote: &Remote, now: Instant) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        remote.vertices(now, &mut out);
        out
    }

    /// 主机按这个样子画出来的顶点（`step` 是这一步走了多远，0 是站着）。
    fn host_draws(state: &MobState) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        model::mobs::vertices(
            std::iter::once(pose_of(state, 0.0)),
            std::iter::empty(),
            std::iter::empty(),
            &mut out,
        );
        out
    }

    fn close(a: &[EntityVertex], b: &[EntityVertex]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(p, q)| {
                Vec3::from_array(p.position).abs_diff_eq(Vec3::from_array(q.position), 1e-4)
            })
    }

    #[test]
    fn a_single_frame_draws_what_the_host_draws() {
        let mut mobs = Mobs::new(1, crate::mobs::Monsters::hills());
        mobs.add(MobKind::Mudling, Vec3::new(2.5, 64.0, 0.5));
        mobs.add(MobKind::Mushroom, Vec3::new(-4.5, 64.0, 3.5));
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, mobs.frame(Vec::new()));
        let mut host = Vec::new();
        model::mobs::vertices(mobs.poses(1.0), mobs.blasts(), mobs.spores(1.0), &mut host);
        assert!(close(&drawn(&remote, t0 + DELAY + ms(500)), &host));
        assert_eq!(remote.count(t0 + DELAY), 2);
    }

    #[test]
    fn a_mob_is_drawn_between_two_frames() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, frame(vec![mudling(7, 0.0)]));
        remote.push(t0 + ms(50), frame(vec![mudling(7, 1.0)]));
        // 显示的时刻在两个样子正中间。
        let halfway = drawn(&remote, t0 + DELAY + ms(25));
        assert!(close(&halfway, &host_draws(&mudling(7, 0.5))));
        // 显示的时刻比最新的还晚：停在最新的上面。
        let late = drawn(&remote, t0 + DELAY + ms(400));
        assert!(close(&late, &host_draws(&mudling(7, 1.0))));
    }

    #[test]
    fn turning_takes_the_short_way() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        let turned = |yaw: f32| MobState {
            yaw,
            ..mudling(1, 0.0)
        };
        remote.push(t0, frame(vec![turned(350f32.to_radians())]));
        remote.push(t0 + ms(50), frame(vec![turned(10f32.to_radians())]));
        let halfway = drawn(&remote, t0 + DELAY + ms(25));
        assert!(close(&halfway, &host_draws(&turned(2.0 * PI))));
    }

    #[test]
    fn a_mob_missing_from_the_next_frame_stays_until_then() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, frame(vec![mudling(1, 0.0), mudling(2, 5.0)]));
        remote.push(t0 + ms(50), frame(vec![mudling(1, 0.0)]));
        let before = drawn(&remote, t0 + DELAY + ms(30));
        assert_eq!(before.len(), 2 * host_draws(&mudling(1, 0.0)).len());
        assert_eq!(remote.count(t0 + DELAY + ms(30)), 2);
        let after = drawn(&remote, t0 + DELAY + ms(50));
        assert!(close(&after, &host_draws(&mudling(1, 0.0))));
        assert_eq!(remote.count(t0 + DELAY + ms(50)), 1);
    }

    #[test]
    fn a_new_mob_appears_with_its_frame() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, frame(vec![]));
        remote.push(t0 + ms(50), frame(vec![mudling(3, 2.0)]));
        assert!(drawn(&remote, t0 + DELAY + ms(30)).is_empty());
        assert!(close(
            &drawn(&remote, t0 + DELAY + ms(50)),
            &host_draws(&mudling(3, 2.0))
        ));
    }

    #[test]
    fn a_blast_keeps_growing_between_frames() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        let center = Vec3::new(1.0, 65.0, 1.0);
        remote.push(
            t0,
            MobsFrame {
                blasts: vec![(center, 0.1)],
                ..MobsFrame::default()
            },
        );
        let mut expected = Vec::new();
        model::mobs::vertices(
            std::iter::empty(),
            std::iter::once((center, 0.13)),
            std::iter::empty(),
            &mut expected,
        );
        assert!(close(&drawn(&remote, t0 + DELAY + ms(30)), &expected));
        // 炸完了（0.25 秒）就不画了。
        assert!(drawn(&remote, t0 + DELAY + ms(200)).is_empty());
    }

    /// 加入的人和主机用同一个函数画（`model::mobs::vertices`）：怪物、爆炸、孢子球，先后也一样。
    #[test]
    fn the_guest_draws_through_the_same_function_as_the_host() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        let mob = mudling(1, 0.5);
        let (center, spore) = (Vec3::new(1.0, 65.0, 1.0), Vec3::new(2.0, 66.0, 2.0));
        remote.push(
            t0,
            MobsFrame {
                blasts: vec![(center, 0.1)],
                spores: vec![(7, spore)],
                ..frame(vec![mob])
            },
        );
        let mut expected = Vec::new();
        model::mobs::vertices(
            [pose_of(&mob, 0.0)].into_iter(),
            [(center, 0.1)].into_iter(),
            [spore].into_iter(),
            &mut expected,
        );
        assert!(close(&drawn(&remote, t0 + DELAY), &expected));
    }

    #[test]
    fn events_are_released_once_at_the_display_time() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        let lit = Event::Lit(Vec3::X);
        let spat = Event::Spat(Vec3::Z);
        remote.push(
            t0,
            MobsFrame {
                events: vec![lit],
                ..MobsFrame::default()
            },
        );
        remote.push(
            t0 + ms(50),
            MobsFrame {
                events: vec![spat],
                ..MobsFrame::default()
            },
        );
        assert!(remote.take_events(t0 + DELAY - ms(1)).is_empty());
        assert_eq!(remote.take_events(t0 + DELAY), [lit]);
        assert!(remote.take_events(t0 + DELAY + ms(10)).is_empty());
        // 一下子过了很久（卡了一下）：中间的一条也不丢。
        assert_eq!(remote.take_events(t0 + DELAY + ms(300)), [spat]);
        assert!(remote.take_events(t0 + DELAY + ms(400)).is_empty());
    }

    /// 窗口看不见了一阵子、刚回来（M11c 审查）：攒着的旧事不一下子全响出来、也不闪白，
    /// 只交出显示的时刻前 0.5 秒以内的。
    #[test]
    fn events_more_than_half_a_second_old_are_dropped() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        let old = Event::Exploded(Vec3::X);
        let fresh = Event::Spat(Vec3::Z);
        for (at, event) in [(t0, old), (t0 + ms(1000), fresh)] {
            remote.push(
                at,
                MobsFrame {
                    events: vec![event],
                    ..MobsFrame::default()
                },
            );
        }
        assert_eq!(remote.take_events(t0 + ms(1000) + DELAY), [fresh]);
        assert!(remote.take_events(t0 + ms(1100) + DELAY).is_empty());
    }

    /// 挥剑的眼睛：比怪物的脚高 1.6 格，平视 +X 正对着它们的身体。
    const EYE: Vec3 = Vec3::new(0.5, 65.6, 0.5);

    /// 倒下了 0.1 秒的泥巴人。
    fn toppling(id: u32, x: f32) -> MobState {
        MobState {
            dying: Some(0.1),
            ..mudling(id, x)
        }
    }

    /// 加入的一方挥剑（M11c 审查、M11d）：对着这一刻画着的、没在倒下的怪物，`reach` 以内最先碰到的那个。
    #[test]
    fn a_swing_finds_the_first_standing_mob_within_reach() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, frame(vec![mudling(7, 9.5), mudling(4, 3.5)]));
        let now = t0 + DELAY;
        assert_eq!(remote.aim(now, EYE, Vec3::X, 3.5), Some(Aim::Standing(4)));
        assert_eq!(remote.aim(now, EYE, Vec3::X, 2.0), None);
        assert_eq!(remote.aim(now, EYE, Vec3::Z, 3.5), None);
        assert_eq!(remote.aim(now, EYE, Vec3::X, 20.0), Some(Aim::Standing(4)));
        assert_eq!(Remote::default().aim(now, EYE, Vec3::X, 3.5), None);
    }

    /// 只对着正在倒下的怪物：砍不着它，但也不挖它身后的方块（和一个人玩时的 `Swing::Toppling` 一样）。
    #[test]
    fn a_toppling_mob_alone_on_the_ray_is_toppling() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, frame(vec![toppling(4, 3.5)]));
        let now = t0 + DELAY;
        assert_eq!(remote.aim(now, EYE, Vec3::X, 3.5), Some(Aim::Toppling));
        assert_eq!(remote.aim(now, EYE, Vec3::Z, 3.5), None);
    }

    /// 倒下的怪物不挡住它后面的活怪物。
    #[test]
    fn a_standing_mob_behind_a_toppling_one_is_aimed_at() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        remote.push(t0, frame(vec![toppling(4, 2.5), mudling(7, 3.5)]));
        assert_eq!(
            remote.aim(t0 + DELAY, EYE, Vec3::X, 3.5),
            Some(Aim::Standing(7))
        );
    }

    #[test]
    fn at_most_40_frames_are_kept() {
        let mut remote = Remote::default();
        let t0 = Instant::now();
        for i in 0..100 {
            remote.push(t0 + ms(50 * i), frame(vec![mudling(i as u32, 0.0)]));
        }
        assert_eq!(remote.frames.len(), MAX_FRAMES);
        assert_eq!(MAX_FRAMES, 40);
        // 最早留下的是第 61 个（编号 60）。
        assert_eq!(remote.frames[0].1.mobs[0].id, 60);
    }
}
