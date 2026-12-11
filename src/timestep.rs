//! 固定时间步长（fixed timestep）。
//!
//! 为什么物理要用固定的步长？
//! 速度、重力是按"每一步过了 dt 秒"一点点加上去的（离散积分），步长不同，结果就不同：
//! 同样按一下空格，60 FPS 和 144 FPS 跳起来的高度会差一点，帧率忽高忽低时，
//! 落地的位置、能不能跳上台阶也跟着变。把物理固定成每步 1/60 秒，不管屏幕刷新多快，
//! 物理每一步都完全一样，结果可以重复（测试也才能写死期望值）。
//!
//! 累加器怎么工作：每帧把这一帧真实经过的时间加进"时间存款"，
//! 存款够一步就跑一步物理、扣掉一步，剩下的零头留到下一帧：
//!
//! ```text
//! 物理步：  |-----1-----|-----2-----|-----3-----|-----4-----|   每格 1/60 s
//! 渲染帧：  |---a---|---b---|---c---|---d---|---e---|          (假设 1/90 s 一帧)
//!           帧 a 结束：存款 0.67 步 → 跑 0 步
//!           帧 b 结束：存款 1.33 步 → 跑 1 步，剩 0.33
//!           帧 c 结束：存款 1.00 步 → 跑 1 步，剩 0.00
//! ```
//!
//! 剩下的零头 `alpha = 存款 / dt`（0 到 1 之间）告诉渲染：现在处在
//! "上一步"和"下一步"之间多远的地方。渲染时按 alpha 在两步的位置之间插值，
//! 画面就是平滑的；不插值的话，高刷新率屏幕上会看到一顿一顿的（有的帧没走、有的帧走一步）。
//!
//! 为什么每帧最多补 5 步：如果某一帧卡了很久（拖动窗口、断点调试），存款会很多，
//! 一口气补完要跑很多步物理，这一帧就更慢，下一帧要补的更多……越补越慢，叫"死亡螺旋"。
//! 所以最多补 5 步，多出来的时间直接丢掉：游戏会"慢一下"，但不会卡死。

/// 一秒走多少个物理步。数时间（M12d 守住几秒）就数走了几步，见 goal.rs。
pub const STEPS_PER_SECOND: u32 = 60;
/// 物理一步的时长：1/60 秒。
pub const PHYSICS_DT: f32 = 1.0 / STEPS_PER_SECOND as f32;

/// 一帧里最多补几步物理（防止死亡螺旋）。
const MAX_STEPS_PER_FRAME: u32 = 5;

/// 固定步长的累加器："时间存款"。
#[derive(Default)]
pub struct FixedTimestep {
    accumulator: f32,
}

impl FixedTimestep {
    /// 加上这一帧的时间（秒），返回这一帧要跑几步物理（最多 `MAX_STEPS_PER_FRAME`）。
    pub fn advance(&mut self, frame_time: f32) -> u32 {
        self.accumulator += frame_time;
        let mut steps = 0;
        while self.accumulator >= PHYSICS_DT && steps < MAX_STEPS_PER_FRAME {
            self.accumulator -= PHYSICS_DT;
            steps += 1;
        }
        // 补不完的整步丢掉，只留不到一步的零头（零头本来就不到一步时，% 不改变它）。
        self.accumulator %= PHYSICS_DT;
        steps
    }

    /// 现在处在上一步和下一步之间的哪里：0 表示正好在刚跑完的那一步，接近 1 表示快到下一步了。
    pub fn alpha(&self) -> f32 {
        self.accumulator / PHYSICS_DT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = PHYSICS_DT;

    #[test]
    fn one_step_worth_of_time_runs_one_step() {
        let mut t = FixedTimestep::default();
        assert_eq!(t.advance(DT), 1);
        assert!(t.alpha().abs() < 1e-4);
    }

    #[test]
    fn short_frames_add_up_and_alpha_says_how_far_into_the_next_step() {
        let mut t = FixedTimestep::default();
        assert_eq!(t.advance(DT * 0.5), 0);
        assert!((t.alpha() - 0.5).abs() < 1e-4);
        assert_eq!(t.advance(DT * 0.5), 1);
        assert!(t.alpha().abs() < 1e-4);
    }

    /// 120 Hz 的屏幕：每两帧跑一步物理。
    #[test]
    fn a_120_hz_display_steps_every_other_frame() {
        let mut t = FixedTimestep::default();
        let steps: Vec<u32> = (0..6).map(|_| t.advance(DT * 0.5)).collect();
        assert_eq!(steps, [0, 1, 0, 1, 0, 1]);
    }

    /// 卡了一秒：最多补 5 步，剩下的时间丢掉，不会越积越多。
    #[test]
    fn a_long_stall_runs_at_most_5_steps_and_drops_the_rest() {
        let mut t = FixedTimestep::default();
        assert_eq!(t.advance(1.0), MAX_STEPS_PER_FRAME);
        assert!((0.0..1.0).contains(&t.alpha()));
        assert_eq!(t.advance(0.0), 0);
    }
}
