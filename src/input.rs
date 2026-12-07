//! 输入：移动键的状态，以及鼠标锁定。

use winit::keyboard::KeyCode;
use winit::window::{CursorGrabMode, Window};

use crate::player::MoveInput;

/// 哪些移动键正被按着。按下时设为 true，松开时设为 false。
#[derive(Default)]
pub struct MoveKeys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
}

impl MoveKeys {
    /// 记录一个键的按下或松开。不是移动键的就忽略。
    pub fn set(&mut self, key: KeyCode, pressed: bool) {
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
