//! mycraft：用 Rust + wgpu 从零写的简易体素沙盒游戏。
//!
//! 程序入口：初始化日志和看门狗，看启动参数决定怎么玩（一个人、当主机、加入，M11），
//! 创建 winit 事件循环，然后把控制权交给 `Launcher`（见 launch.rs）：不带 `--map` 时先出选地图的画面
//! （M12c），选好了再交给 `App`；带 `--map`、`--join` 直接是 `App`。

mod app;
mod arrows;
mod body;
mod camera;
mod collision;
mod combat;
mod debug;
mod frustum;
mod goal;
mod hash;
mod health;
mod input;
mod launch;
mod logging;
mod maps;
mod menu;
mod mobs;
mod net;
mod player;
mod projectile;
mod pvp;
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

use crate::launch::Launcher;
use crate::net::{Mode, Session, Start};
use crate::save::Opened;
use crate::watchdog::Heartbeat;

fn main() -> Result<(), winit::error::EventLoopError> {
    // 日志同时写到终端和 mycraft.log（见 logging.rs）。
    let log_file = logging::init();
    // 看门狗：主线程锁着鼠标卡住时结束进程，免得整个桌面跟着卡死（见 watchdog.rs）。
    let heartbeat = Arc::new(Heartbeat::default());
    watchdog::spawn(heartbeat.clone(), log_file);
    // 参数写错退出码是 2，当不了主机、加入不了是 1（原因写在日志里）。
    let start = match net::parse_args(std::env::args().skip(1)) {
        Ok(start) => start,
        Err(usage) => {
            log::error!("{usage}");
            std::process::exit(2);
        }
    };
    // 没带 `--map`、不是加入：先开窗口选地图，选好了才当主机、生成世界（M12c，见 launch.rs）。
    // 带了的话和以前一样：加入的一方要先连上主机、知道玩哪张地图，才能生成世界，所以在打开窗口之前做。
    let mut launcher = if start.needs_menu() {
        Launcher::menu(heartbeat, start.mode == Mode::Host)
    } else {
        match start_session(start) {
            Ok((session, save)) => Launcher::playing(app::App::new(heartbeat, session, save)),
            Err(code) => std::process::exit(code),
        }
    };

    // 事件循环：操作系统把键盘、鼠标、窗口变化等事件放进队列，
    // winit 逐个取出来，调用 `Launcher`（选好地图以后是 `App`）上对应的方法。程序运行期间一直待在这个循环里。
    let event_loop = EventLoop::new()?;
    event_loop.run_app(&mut launcher)?;
    if let Some(code) = launcher.exit_code() {
        std::process::exit(code);
    }
    Ok(())
}

/// 不用选地图时按启动参数开始：带着 `--map` 一个人玩、当主机（还要读这张地图的存档，M12b，
/// `--new` 时从头开始），或者找到主机加入（玩主机的世界，没有存档：`None`）。
/// 失败时日志写明原因，返回退出码。
fn start_session(start: Start) -> Result<(Session, Option<Opened>), i32> {
    match start.mode {
        Mode::Join(target) => {
            let session = Session::join(target).map_err(|err| {
                log::error!("{err}");
                1
            })?;
            Ok((session, None))
        }
        mode => {
            let map = Arc::new((start.map.unwrap_or(&maps::MAPS[0]).build)());
            let (session, opened) = launch::begin(map, mode == Mode::Host, start.new)?;
            Ok((session, Some(opened)))
        }
    }
}
