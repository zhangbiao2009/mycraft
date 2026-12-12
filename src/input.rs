//! 输入：移动键的状态（连按两下 W 跑，M14b），以及鼠标锁定。
//!
//! ## 连按两下 W
//!
//! 记住上一次**按下** W 的时刻；又按下 W 时，离上一次不超过 0.3 秒就开始跑，松开 W 就不跑了。
//! 量的是两次"按下"之间隔多久（不是松开到按下）：人连按两下时，手指按下的节奏最稳。
//! 按住不放时系统会一直发"又按下了"（自动重复），那些在 app/mod.rs 分事件时就扔掉了（`event.repeat`），
//! 到不了这里；这里还多查一下"W 原来是松开的"，所以也不会把按住当成连按。

use std::time::{Duration, Instant};

use winit::keyboard::KeyCode;
use winit::window::{CursorGrabMode, Window};

use crate::player::MoveInput;

/// 连按两下 W：两次按下之间最多隔多久（M14b）。
const DOUBLE_TAP: Duration = Duration::from_millis(300);

/// 哪些移动键正被按着。按下时设为 true，松开时设为 false。
/// 窗口失去焦点时整个换成 `MoveKeys::default()`：键都算松开，也就不跑了。
#[derive(Default)]
pub struct MoveKeys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    /// 上一次按下 W 是什么时候（看是不是连按两下）。
    forward_pressed_at: Option<Instant>,
    /// 连按了两下 W，W 还按着：想跑（真跑不跑由 `Player` 决定，见 `MoveInput::run`）。
    run: bool,
}

impl MoveKeys {
    /// 记录一个键在 `now` 这一刻按下或松开。不是移动键的就忽略。W 还要看是不是连按两下（见模块注释）。
    pub fn set(&mut self, key: KeyCode, pressed: bool, now: Instant) {
        if key == KeyCode::KeyW {
            if pressed && !self.forward {
                self.run = self
                    .forward_pressed_at
                    .is_some_and(|at| now.duration_since(at) <= DOUBLE_TAP);
                self.forward_pressed_at = Some(now);
            } else if !pressed {
                self.run = false;
            }
        }
        let slot = match key {
            KeyCode::KeyW => &mut self.forward,
            KeyCode::KeyS => &mut self.back,
            KeyCode::KeyA => &mut self.left,
            KeyCode::KeyD => &mut self.right,
            KeyCode::Space => &mut self.up,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => &mut self.down,
            _ => return,
        };
        *slot = pressed;
    }

    /// 把按键状态换算成移动方向。相反的两个键同时按着时互相抵消。
    pub fn move_input(&self) -> MoveInput {
        let axis = |positive: bool, negative: bool| f32::from(positive) - f32::from(negative);
        MoveInput {
            forward: axis(self.forward, self.back),
            right: axis(self.right, self.left),
            up: axis(self.up, self.down),
            run: self.run,
        }
    }
}

/// 锁定鼠标并隐藏光标，成功时把 `grabbed` 设为 true。
/// 两种锁定方式都失败时只打一条警告：游戏照样能玩，只是不能用鼠标转视角。
///
/// 两种锁定方式，各平台支持的不一样：
/// - `Locked`：光标固定在原地不动（X11 不支持）；
/// - `Confined`：光标只能在窗口里移动（macOS 不支持）。
///
/// 先试 Locked，不行再退回 Confined。两种方式都不会自动隐藏光标，要另外隐藏。
/// 转视角用的是鼠标的原始位移（`DeviceEvent::MouseMotion`），不是光标位置，
/// 所以在 Confined 模式下光标碰到窗口边缘停住了，视角也照样能转。
pub fn grab_cursor(window: &Window, grabbed: &mut bool) {
    let result = window
        .set_cursor_grab(CursorGrabMode::Locked)
        .map(|()| "Locked")
        .or_else(|_| {
            window
                .set_cursor_grab(CursorGrabMode::Confined)
                .map(|()| "Confined")
        });
    match result {
        Ok(mode) => {
            window.set_cursor_visible(false);
            log::info!("Cursor grabbed ({mode})");
            *grabbed = true;
        }
        Err(err) => log::warn!("Could not grab the cursor: {err}. Mouse look is disabled."),
    }
}

/// 释放鼠标，重新显示光标，并把 `grabbed` 设为 false。本来就没锁定时什么都不做。
pub fn release_cursor(window: &Window, grabbed: &mut bool) {
    // mem::take：取出旧值，同时把它换成默认值 false。
    if !std::mem::take(grabbed) {
        return;
    }
    if let Err(err) = window.set_cursor_grab(CursorGrabMode::None) {
        log::warn!("Could not release the cursor: {err}");
    }
    window.set_cursor_visible(true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 0.3 秒内连按两下 W 就跑，松开 W 就不跑了；隔很久再按一下只是走。
    #[test]
    fn a_double_tap_starts_running_until_w_is_released() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut keys = MoveKeys::default();
        keys.set(KeyCode::KeyW, true, ms(0));
        assert!(!keys.move_input().run);
        keys.set(KeyCode::KeyW, false, ms(100));
        keys.set(KeyCode::KeyW, true, ms(250));
        assert!(keys.move_input().run);
        // 跑的时候按别的键不影响。
        keys.set(KeyCode::KeyD, true, ms(400));
        assert!(keys.move_input().run);
        keys.set(KeyCode::KeyW, false, ms(2000));
        assert!(!keys.move_input().run);
        keys.set(KeyCode::KeyW, true, ms(2100));
        assert!(!keys.move_input().run);
        // 窗口失去焦点时键都算松开（`MoveKeys::default()`）：不跑。
        assert!(!MoveKeys::default().move_input().run);
    }

    /// 两下隔得太久（0.35 秒 > 0.3 秒）：不跑。
    #[test]
    fn a_slow_double_tap_walks() {
        let t0 = Instant::now();
        let mut keys = MoveKeys::default();
        keys.set(KeyCode::KeyW, true, t0);
        keys.set(KeyCode::KeyW, false, t0 + Duration::from_millis(100));
        keys.set(KeyCode::KeyW, true, t0 + Duration::from_millis(350));
        assert!(!keys.move_input().run);
        assert_eq!(keys.move_input().forward, 1.0);
    }
}
