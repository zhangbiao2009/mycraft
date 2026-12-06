//! mycraft：用 Rust + wgpu 从零写的简易体素沙盒游戏。
//!
//! 程序入口：初始化日志，创建 winit 事件循环，然后把控制权交给 `App`。

mod app;
mod camera;
mod debug;
mod hash;
mod input;
mod player;
mod raycast;
mod renderer;
mod world;

use winit::event_loop::EventLoop;

fn main() -> Result<(), winit::error::EventLoopError> {
    // 默认只显示本程序的 info 日志和其他 crate 的 warn 日志。
    // 想看 wgpu 的详细日志时，运行 `RUST_LOG=info cargo run`。
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("warn,mycraft=info"));

    // 事件循环：操作系统把键盘、鼠标、窗口变化等事件放进队列，
    // winit 逐个取出来，调用 `App` 上对应的方法。程序运行期间一直待在这个循环里。
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut app::App::new())
}
