//! 别人做的事（M11e，见 spec「别人的声音和箭（M11e）」）：挥了一下剑、射了一支箭。
//!
//! ## 为什么是一条消息，不是样子里的一项
//!
//! 样子（`PlayerState`）每 50 毫秒报一次，说的是"这一刻他什么样"；挥剑、射箭是"这一下他做了什么"，
//! 一下就过去了。放进样子里，两次报告之间挥了两下，别的电脑只看得出一下；
//! 射完马上又拉弓，弓从"拉着"到"拉着"，看不出中间射过一箭。
//! 所以一下发一条消息：TCP 按顺序送到，一条也不会丢。
//!
//! ## 为什么晚 0.1 秒才做
//!
//! 别人画的是 0.1 秒以前的样子（见 track.rs）。收到就"嗖"，声音比画面上他挥剑早 0.1 秒；
//! 收到就射箭，箭从他 0.1 秒以后才走到的地方飞出去。所以和画他一样，按收到的时刻晚 0.1 秒才做，
//! 声音、箭和画面对得上。
//!
//! ## 攒多少
//!
//! 窗口看不见时游戏不取（不画、不走物理步），联机照样收：
//! - 比显示的时刻早 0.5 秒以上的不再做（和主机发来的怪物的事一样，见 track.rs 的 `STALE`、`due`）：
//!   窗口刚回来时，不一下子"嗖嗖嗖"、射出一串箭；
//! - 收的时候就把最新的一条往前 0.6 秒（`DELAY` + `STALE`）以前的扔掉：反正到时候也不会做了，
//!   窗口看不见多久都不会一直攒下去。

use std::collections::VecDeque;
use std::time::Instant;

use crate::net::protocol::Act;
use crate::net::track::{DELAY, STALE, due};

/// 收到的"做了什么"：(收到的时刻, (谁, 做了什么))，按收到的时刻排好。
#[derive(Default)]
pub struct Acts {
    queue: VecDeque<(Instant, (u8, Act))>,
}

impl Acts {
    /// `at` 时刻收到 `by` 号做了 `act`，返回检查过、收下的那个（主机拿它转给别人）。
    /// 数不对的不收（`Act::checked`），记一行日志，返回 `None`。
    /// 几个人的收信线程各记各的时刻，不一定按先后来：按时刻排进去。
    pub fn push(&mut self, at: Instant, by: u8, act: Act) -> Option<Act> {
        let Some(act) = act.checked() else {
            log::warn!("Ignored a bad act from player {by}: {act:?}");
            return None;
        };
        let i = self.queue.partition_point(|&(when, _)| when <= at);
        self.queue.insert(i, (at, (by, act)));
        // 最新的往前 0.6 秒以前的，取的时候也已经太旧了（见模块注释"攒多少"）。
        if let Some(newest) = self.queue.back().map(|&(when, _)| when)
            && let Some(oldest) = newest.checked_sub(DELAY + STALE)
        {
            let old = self.queue.partition_point(|&(when, _)| when < oldest);
            self.queue.drain(..old);
        }
        Some(act)
    }

    /// 显示的时刻（`now − DELAY`）已经走到的那些（每条只交一次）；比显示的时刻早 0.5 秒以上的扔掉。
    /// 每帧调一次。
    pub fn take(&mut self, now: Instant) -> Vec<(u8, Act)> {
        let due = due(&self.queue, now);
        self.queue
            .drain(..due.end)
            .skip(due.start)
            .map(|(_, act)| act)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    const EYE: Vec3 = Vec3::new(1.0, 71.6, 2.0);

    fn swing() -> Act {
        Act::Swing { eye: EYE }
    }

    fn shot(look: Vec3, draw: f32) -> Act {
        Act::Shot {
            eye: EYE,
            look,
            draw,
        }
    }

    /// 收到的时刻再晚 0.1 秒（和画他的是同一个时刻）才交出来，只交一次。
    #[test]
    fn an_act_comes_out_at_display_time() {
        let t = Instant::now();
        let mut acts = Acts::default();
        acts.push(t, 1, swing());
        assert_eq!(acts.take(t + DELAY - ms(1)), []);
        assert_eq!(acts.take(t + DELAY), [(1, swing())]);
        assert_eq!(acts.take(t + DELAY + ms(50)), []);
    }

    /// 比显示的时刻早 0.5 秒以上的不再做（窗口刚回来时，不一下子射出一串箭）。
    #[test]
    fn a_stale_act_is_dropped() {
        let t = Instant::now();
        let mut acts = Acts::default();
        acts.push(t, 1, swing());
        assert_eq!(acts.take(t + ms(601)), []);
        // 扔掉了，以后也不会再交出来。
        assert!(acts.queue.is_empty());
    }

    /// 网络上来的数不对：不收，箭不会带着 NaN 飞。
    #[test]
    fn bad_numbers_are_ignored() {
        let t = Instant::now();
        let mut acts = Acts::default();
        acts.push(t, 1, Act::Swing { eye: Vec3::NAN });
        acts.push(
            t,
            1,
            Act::Swing {
                eye: Vec3::new(f32::INFINITY, 70.0, 0.0),
            },
        );
        acts.push(t, 1, shot(Vec3::new(f32::INFINITY, 0.0, 0.0), 0.5));
        acts.push(t, 1, shot(Vec3::ZERO, 0.5));
        acts.push(t, 1, shot(Vec3::X, f32::NAN));
        // 太远的地方（离原点 100 万格以上）也当作坏数据：那里的格子编号装不下，扫方块会出错。
        acts.push(
            t,
            1,
            Act::Swing {
                eye: Vec3::new(3.0e9, 70.0, 0.0),
            },
        );
        assert!(acts.queue.is_empty());
        assert_eq!(acts.take(t + DELAY), []);
    }

    /// 拉得比满还满按拉满算，比 0 还小按 0 算；视线方向换成单位向量（和自己射箭一样）。
    #[test]
    fn an_overfull_draw_is_full() {
        let t = Instant::now();
        let mut acts = Acts::default();
        acts.push(t, 2, shot(Vec3::new(0.0, 0.0, -4.0), 7.0));
        acts.push(t, 2, shot(Vec3::X, -1.0));
        assert_eq!(
            acts.take(t + DELAY),
            [(2, shot(Vec3::NEG_Z, 1.0)), (2, shot(Vec3::X, 0.0)),]
        );
    }

    /// 没人取（窗口看不见）时也不一直攒：只留最新的一条往前 0.6 秒以内的。
    #[test]
    fn old_acts_are_not_kept_while_nobody_takes_them() {
        let t = Instant::now();
        let mut acts = Acts::default();
        for i in 0..100 {
            acts.push(t + ms(50 * i), 1, swing());
        }
        // 最新的在 4950 毫秒；4350 毫秒（正好 0.6 秒以前）及以后的留着：87..=99 号，13 条。
        assert_eq!(acts.queue.len(), 13);
    }

    /// 收到的时刻不一定按先后来（几个人的收信线程各记各的），排进去时按时刻排好。
    #[test]
    fn acts_are_kept_in_time_order() {
        let t = Instant::now();
        let mut acts = Acts::default();
        acts.push(t + ms(20), 2, swing());
        acts.push(t + ms(10), 1, swing());
        assert_eq!(acts.take(t + ms(20) + DELAY), [(1, swing()), (2, swing())]);
    }
}
