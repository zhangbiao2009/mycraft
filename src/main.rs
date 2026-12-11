//! mycraft：用 Rust + wgpu 从零写的简易体素沙盒游戏。
//!
//! 程序入口：初始化日志和看门狗，看启动参数决定怎么玩（一个人、当主机、加入，M11），
//! 创建 winit 事件循环，然后把控制权交给 `App`。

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
mod maps;
mod mobs;
mod net;
mod player;
mod projectile;
mod raycast;
mod renderer;
mod rng;
mod save;
mod sound;
mod timestep;
mod watchdog;
mod workers;
mod world;

use std::sync::Arc;

use winit::event_loop::EventLoop;

use crate::net::{Mode, Session};
use crate::save::Opened;
use crate::watchdog::Heartbeat;

fn main() -> Result<(), winit::error::EventLoopError> {
    // 日志同时写到终端和 mycraft.log（见 logging.rs）。
    let log_file = logging::init();
    // 看门狗：主线程锁着鼠标卡住时结束进程，免得整个桌面跟着卡死（见 watchdog.rs）。
    let heartbeat = Arc::new(Heartbeat::default());
    watchdog::spawn(heartbeat.clone(), log_file);
    // 联机（M11）：加入的一方要先连上主机、知道玩哪张地图，才能生成世界，所以在打开窗口之前做。
    // 参数写错退出码是 2，当不了主机、加入不了是 1（原因写在日志里）。
    let (session, save) = match start_session() {
        Ok(started) => started,
        Err(code) => std::process::exit(code),
    };

    // 事件循环：操作系统把键盘、鼠标、窗口变化等事件放进队列，
    // winit 逐个取出来，调用 `App` 上对应的方法。程序运行期间一直待在这个循环里。
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut app::App::new(heartbeat, session, save))
}

/// 按启动参数开始：一个人玩、当主机，或者找到主机加入。失败时日志写明原因，返回退出码。
/// 一个人玩和当主机用 `--map` 选的地图，没选就是清单里的第一张（`hills`，原来的世界），
/// 还要读这张地图的存档（M12b，`--new` 时从头开始）；加入的人玩主机的世界，没有存档（`None`）。
fn start_session() -> Result<(Session, Option<Opened>), i32> {
    let start = net::parse_args(std::env::args().skip(1)).map_err(|usage| {
        log::error!("{usage}");
        2
    })?;
    let map = || Arc::new((start.map.unwrap_or(&maps::MAPS[0]).build)());
    let session = match start.mode {
        Mode::Alone => Session::alone(map()),
        Mode::Host => Session::host(map()).map_err(|err| {
            log::error!("Could not host a game on port {}: {err}", net::PORT);
            1
        })?,
        Mode::Join(target) => Session::join(target).map_err(|err| {
            log::error!("{err}");
            1
        })?,
    };
    let save = (!session.is_guest()).then(|| save::open(session.map(), start.new));
    Ok((session, save))
}
