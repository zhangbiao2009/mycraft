//! 地图的目标（M12d）：有的地图带一个目标（`arena` 一起打倒 30 个怪物，`castle` 守住 5 分钟），
//! 一局一局地玩：数进度，到了就赢；所有人都死了就输；结束以后按回车再来一局。
//! 输了以后不用按回车：只要又有人活着（有人复活了、有新的人加入），这一局自己重新开始（M14a）。
//!
//! ## 谁来算
//!
//! 只有主机（一个人玩时是自己）有一局（`Round`）：怪物在主机上（M11c），谁打死了怪物、
//! 每个人死没死，主机都知道。主机每个物理步把这一步的事交给 `Round::step`，进度和结果（`Score`）
//! 变了就发给加入的人（见 `Session::share_goal`），加入的人只照着写字（`lines`）。
//!
//! ## 输：要"变成"所有人都死着
//!
//! `step` 记着上一步是不是所有人都死着，只有"上一步还有人活着、这一步都死了"才算输。
//! 不然主机在死亡画面上按回车再来一局时，大家还死着，下一步马上又输一次。
//! 一开始当作"都死着"：要先看到有人活着，之后都死了才算（刚开始就死着不算输）。
//!
//! ## 守了几秒：数物理步，不加小数
//!
//! 每步 1/60 秒，用 `f32` 一直加下去会有误差（60 个 1/60 加起来不一定正好是 1），
//! "还剩几秒"可能早一步或者晚一步变。所以数走了几步（整数），每 60 步是一整秒。
//! 物理步只在游戏走的时候走：主机的窗口藏起来、游戏停着时，时间也不数。

use serde::{Deserialize, Serialize};

use crate::mobs::Event;
use crate::renderer::{GOLD, Line, RED};

/// 多少个物理步是一秒（物理步长 `PHYSICS_DT` 是 1/60 秒，见 timestep.rs）。
const STEPS_PER_SECOND: u32 = 60;
/// `YOU WIN!`、`YOU LOST` 的字多大：一个点画成 3 × 3 个单位（普通字 1，标题 2）。
const BANNER_SIZE: u32 = 3;

/// 地图带的目标（写在地图里，见 `Map::goal`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// 一起打倒这么多个怪物：剑砍死、箭射死的都算，谁打死的都算；炸死的不算。
    Defeat(u32),
    /// 守住这么多秒（主机的游戏时间）。
    Survive(u32),
}

impl Goal {
    /// 进度到多少就赢了（打倒几个；守几秒）。
    fn target(self) -> u32 {
        match self {
            Goal::Defeat(n) | Goal::Survive(n) => n,
        }
    }
}

/// 一局是怎么结束的。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Won,
    Lost,
}

impl Outcome {
    /// 大字写什么，什么颜色。
    fn banner(self) -> (&'static str, [f32; 4]) {
        match self {
            Outcome::Won => ("YOU WIN!", GOLD),
            Outcome::Lost => ("YOU LOST", RED),
        }
    }
}

/// 进度和结果：屏幕上写的，也是主机发给加入的人的。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    /// 打倒了几个；守了几整秒。
    pub done: u32,
    /// 还没结束是 `None`。
    pub outcome: Option<Outcome>,
}

/// 主机（一个人玩时是自己）这边的一局：数进度、判断输赢（见模块注释）。
pub struct Round {
    goal: Goal,
    score: Score,
    /// 这一局走了几个物理步（`Survive` 用它算整秒）。
    steps: u32,
    /// 上一步是不是所有人都死着（"变成"都死着才算输）。
    all_dead: bool,
}

impl Round {
    /// 新的一局（开始玩时）。日志写一句目标是什么。
    pub fn new(goal: Goal) -> Round {
        match goal {
            Goal::Defeat(n) => log::info!("Goal: defeat {n} monsters"),
            Goal::Survive(seconds) => log::info!("Goal: survive {}", clock(seconds)),
        }
        Round {
            goal,
            score: Score::default(),
            steps: 0,
            all_dead: true,
        }
    }

    pub fn score(&self) -> Score {
        self.score
    }

    /// 走了一个物理步：`events` 是怪物这一步发生的事，`all_dead` 是这一步走完时是不是所有人都死着。
    /// 先数打倒的怪物，再看是不是输了，最后数时间。结束了以后进度不变（`all_dead` 还是记着）。
    ///
    /// 输了以后又有人活着了（有人点左键复活了，或者有新的人加入，M14a）：这一局自己重新开始，
    /// 和按回车一样，返回 `true`，调用的一方把怪物清掉。别的时候返回 `false`。
    /// 赢了不会自己重新开始：赢的时候大家本来就活着，要按回车。
    pub fn step(&mut self, events: &[Event], all_dead: bool) -> bool {
        let became_all_dead = all_dead && !self.all_dead;
        self.all_dead = all_dead;
        if self.score.outcome == Some(Outcome::Lost) && !all_dead {
            return self.restart();
        }
        if self.score.outcome.is_some() {
            return false;
        }
        let target = self.goal.target();
        if let Goal::Defeat(_) = self.goal {
            // 有人打死了怪物：`Struck` 报的剩下的血是 0。剑、箭都走这里；炸死的是 `KilledByBlast`，不算。
            let kills = events
                .iter()
                .filter(|event| matches!(event, Event::Struck { health: 0, .. }))
                .count() as u32;
            self.score.done = (self.score.done + kills).min(target);
        }
        if self.score.done >= target {
            self.end(Outcome::Won);
        } else if became_all_dead {
            self.end(Outcome::Lost);
        } else if let Goal::Survive(_) = self.goal {
            self.steps += 1;
            self.score.done = self.steps / STEPS_PER_SECOND;
            if self.score.done >= target {
                self.end(Outcome::Won);
            }
        }
        false
    }

    /// 再来一局：只有结束了才行（返回 `true`），进度从 0 开始。还没结束时什么也不做（返回 `false`），
    /// 不会一下按错把一局清掉。上一步大家死没死还记着（见模块注释"输"）。
    pub fn restart(&mut self) -> bool {
        if self.score.outcome.is_none() {
            return false;
        }
        self.score = Score::default();
        self.steps = 0;
        log::info!("Goal: started again");
        true
    }

    fn end(&mut self, outcome: Outcome) {
        self.score.outcome = Some(outcome);
        log::info!("Goal: {}", outcome.banner().0);
    }
}

/// 屏幕上方要写的字（放法见 `renderer::Place::Top`）：没有目标时什么也不写；
/// 一行进度，结束了再空一行、大字写输赢、一行小字说怎么再来一局。
/// `decides`：是不是自己说了算（一个人玩、主机）——赢了以后加入的人等主机按回车；
/// 输了以后谁复活都算，每个人看到的都一样。
/// 进度超过目标（比如别的版本的主机发来的）按目标写，"还剩几秒"不会变成负的。
pub fn lines(goal: Option<Goal>, score: Score, decides: bool) -> Vec<Line> {
    let Some(goal) = goal else {
        return Vec::new();
    };
    let done = score.done.min(goal.target());
    let progress = match goal {
        Goal::Defeat(n) => format!("Monsters defeated: {done} / {n}"),
        Goal::Survive(seconds) => format!("Time left: {}", clock(seconds - done)),
    };
    let mut lines = vec![Line::new(progress).centered()];
    if let Some(outcome) = score.outcome {
        let (banner, color) = outcome.banner();
        // 输了：谁点左键复活都重新开始（见 `Round::step`），加入的人也一样；赢了：主机按回车。
        let hint = match outcome {
            Outcome::Lost => "Click to play again",
            Outcome::Won if decides => "Press Enter to play again",
            Outcome::Won => "Waiting for the host",
        };
        lines.push(Line::new(""));
        lines.push(Line {
            size: BANNER_SIZE,
            ..Line::new(banner).centered().color(color)
        });
        lines.push(Line::new(hint).centered());
    }
    lines
}

/// 秒数写成"分:秒"：300 → `5:00`，78 → `1:18`。
fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::{GOLD, RED};
    use crate::timestep::PHYSICS_DT;
    use glam::Vec3;

    /// `by` 号打死了一个怪物。
    fn kill(by: u8) -> Event {
        Event::Struck {
            by,
            at: Vec3::ZERO,
            health: 0,
        }
    }

    #[test]
    fn defeat_counts_kills_by_anyone_and_nothing_else() {
        let mut round = Round::new(Goal::Defeat(30));
        let hit = Event::Struck {
            by: 0,
            at: Vec3::ZERO,
            health: 3,
        };
        let events = [
            kill(0),
            kill(2),
            hit,
            Event::KilledByBlast(Vec3::ZERO),
            Event::Exploded(Vec3::ZERO),
        ];
        round.step(&events, false);
        assert_eq!(
            round.score(),
            Score {
                done: 2,
                outcome: None
            }
        );
    }

    #[test]
    fn defeat_is_won_on_the_last_kill() {
        let mut round = Round::new(Goal::Defeat(2));
        round.step(&[kill(0)], false);
        round.step(&[kill(1)], false);
        assert_eq!(
            round.score(),
            Score {
                done: 2,
                outcome: Some(Outcome::Won)
            }
        );
    }

    #[test]
    fn more_kills_than_needed_count_up_to_the_goal() {
        let mut round = Round::new(Goal::Defeat(2));
        round.step(&[kill(0), kill(1), kill(2)], false);
        assert_eq!(
            round.score(),
            Score {
                done: 2,
                outcome: Some(Outcome::Won)
            }
        );
    }

    #[test]
    fn survive_ticks_once_every_60_steps() {
        let mut round = Round::new(Goal::Survive(300));
        for _ in 0..59 {
            round.step(&[], false);
        }
        assert_eq!(round.score().done, 0);
        round.step(&[], false);
        assert_eq!(round.score().done, 1);
        for _ in 0..60 * 299 - 1 {
            round.step(&[], false);
        }
        assert_eq!(
            round.score(),
            Score {
                done: 299,
                outcome: None
            }
        );
        round.step(&[], false);
        assert_eq!(
            round.score(),
            Score {
                done: 300,
                outcome: Some(Outcome::Won)
            }
        );
    }

    #[test]
    fn steps_per_second_matches_the_physics_step() {
        assert!((STEPS_PER_SECOND as f32 * PHYSICS_DT - 1.0).abs() < 1e-6);
    }

    #[test]
    fn everyone_becoming_dead_loses() {
        let mut round = Round::new(Goal::Survive(300));
        round.step(&[], false);
        round.step(&[], true);
        assert_eq!(round.score().outcome, Some(Outcome::Lost));
    }

    #[test]
    fn an_ended_round_stays_as_it_ended() {
        let mut round = Round::new(Goal::Defeat(1));
        round.step(&[kill(0)], false);
        round.step(&[kill(0)], true);
        assert_eq!(
            round.score(),
            Score {
                done: 1,
                outcome: Some(Outcome::Won)
            }
        );
    }

    #[test]
    fn restart_only_after_the_end() {
        let mut round = Round::new(Goal::Defeat(30));
        round.step(&[kill(0)], false);
        assert!(!round.restart());
        assert_eq!(round.score().done, 1);
        round.step(&[], true);
        assert!(round.restart());
        assert_eq!(round.score(), Score::default());
    }

    #[test]
    fn restart_while_everyone_is_dead_does_not_lose_again() {
        let mut round = Round::new(Goal::Defeat(30));
        round.step(&[], false);
        round.step(&[], true);
        assert!(round.restart());
        round.step(&[], true);
        assert_eq!(round.score().outcome, None);
        round.step(&[], false);
        round.step(&[], true);
        assert_eq!(round.score().outcome, Some(Outcome::Lost));
    }

    #[test]
    fn starting_dead_is_not_a_loss() {
        // 第一步大家就死着（比如加入的人和主机断了，自己接着玩时正死着）：不是"变成"都死了。
        let mut round = Round::new(Goal::Defeat(30));
        round.step(&[], true);
        assert_eq!(round.score().outcome, None);
    }

    #[test]
    fn a_restarted_survive_round_counts_from_zero() {
        let mut round = Round::new(Goal::Survive(300));
        for _ in 0..90 {
            round.step(&[], false);
        }
        round.step(&[], true);
        assert!(round.restart());
        for _ in 0..59 {
            round.step(&[], false);
        }
        assert_eq!(round.score().done, 0);
    }

    #[test]
    fn no_goal_no_lines() {
        assert!(lines(None, Score::default(), true).is_empty());
    }

    /// 没结束时第一行的字。
    fn progress(goal: Goal, done: u32) -> String {
        lines(
            Some(goal),
            Score {
                done,
                outcome: None,
            },
            true,
        )[0]
        .text
        .clone()
    }

    #[test]
    fn progress_lines() {
        assert_eq!(progress(Goal::Defeat(30), 12), "Monsters defeated: 12 / 30");
        assert_eq!(progress(Goal::Survive(300), 0), "Time left: 5:00");
        assert_eq!(progress(Goal::Survive(300), 1), "Time left: 4:59");
        assert_eq!(progress(Goal::Survive(300), 222), "Time left: 1:18");
        assert_eq!(
            lines(Some(Goal::Defeat(30)), Score::default(), true).len(),
            1
        );
    }

    #[test]
    fn lines_clamp_progress_past_the_goal() {
        assert_eq!(progress(Goal::Defeat(30), 31), "Monsters defeated: 30 / 30");
        assert_eq!(progress(Goal::Survive(300), 301), "Time left: 0:00");
    }

    #[test]
    fn the_banner_and_who_can_start_again() {
        let won = lines(
            Some(Goal::Defeat(30)),
            Score {
                done: 30,
                outcome: Some(Outcome::Won),
            },
            true,
        );
        let texts: Vec<&str> = won.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Monsters defeated: 30 / 30",
                "",
                "YOU WIN!",
                "Press Enter to play again"
            ]
        );
        assert_eq!((won[2].color, won[2].size), (GOLD, 3));
        let lost = lines(
            Some(Goal::Survive(300)),
            Score {
                done: 12,
                outcome: Some(Outcome::Lost),
            },
            false,
        );
        assert_eq!(lost[2].text, "YOU LOST");
        assert_eq!(lost[2].color, RED);
        // 输了：谁点左键复活都算（M14a），加入的人也一样，不用等主机。
        assert_eq!(lost[3].text, "Click to play again");
        let lost_here = lines(
            Some(Goal::Survive(300)),
            Score {
                done: 12,
                outcome: Some(Outcome::Lost),
            },
            true,
        );
        assert_eq!(lost_here[3].text, "Click to play again");
    }

    /// 输了以后，又有人活着了（有人复活了、有新的人加入）：这一局自己重新开始（M14a）。
    /// 一个人先当主机、等朋友加入时死了，复活以后不会一直停在 `YOU LOST`、时间也不走。
    #[test]
    fn a_lost_round_starts_again_when_someone_is_alive() {
        let mut round = Round::new(Goal::Survive(300));
        assert!(!round.step(&[], false));
        assert!(!round.step(&[], true));
        assert_eq!(round.score().outcome, Some(Outcome::Lost));
        // 大家还死着：还是输着。
        assert!(!round.step(&[], true));
        assert_eq!(round.score().outcome, Some(Outcome::Lost));
        // 有人活过来了：重新开始，时间又从 5:00 往下数。
        assert!(round.step(&[], false));
        assert_eq!(round.score(), Score::default());
        for _ in 0..STEPS_PER_SECOND {
            assert!(!round.step(&[], false));
        }
        assert_eq!(round.score().done, 1);
        // 新的一局里大家又都死了：又输一次。
        round.step(&[], true);
        assert_eq!(round.score().outcome, Some(Outcome::Lost));
    }

    /// 赢了不会自己重新开始：大家都活着，等按回车。
    #[test]
    fn a_won_round_waits_for_enter() {
        let mut round = Round::new(Goal::Defeat(1));
        round.step(&[kill(0)], false);
        assert_eq!(round.score().outcome, Some(Outcome::Won));
        assert!(!round.step(&[], false));
        assert_eq!(round.score().outcome, Some(Outcome::Won));
    }
}
