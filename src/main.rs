//! mycraft：用 Rust + wgpu 从零写的简易体素沙盒游戏。
//!
//! 程序入口：初始化日志和看门狗，创建 winit 事件循环，然后把控制权交给 `App`。

mod app;
mod arrows;
mod body;
mod camera;
mod collision;
mod combat;
mod debug;
mod frustum;
mod hash;
mod health;
mod input;
mod logging;
mod mobs;
mod player;
mod projectile;
mod raycast;
mod renderer;
mod rng;
mod sound;
mod timestep;
mod watchdog;
mod workers;
mod world;

use std::sync::Arc;

use winit::event_loop::EventLoop;

use crate::watchdog::Heartbeat;

fn main() -> Result<(), winit::error::EventLoopError> {
    // 日志同时写到终端和 mycraft.log（见 logging.rs）。
    let log_file = logging::init();
    // 看门狗：主线程锁着鼠标卡住时结束进程，免得整个桌面跟着卡死（见 watchdog.rs）。
    let heartbeat = Arc::new(Heartbeat::default());
    watchdog::spawn(heartbeat.clone(), log_file);

    // 事件循环：操作系统把键盘、鼠标、窗口变化等事件放进队列，
    // winit 逐个取出来，调用 `App` 上对应的方法。程序运行期间一直待在这个循环里。
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut app::App::new(heartbeat))
}
