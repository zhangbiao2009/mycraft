//! 开游戏（M12c）：不带 `--map` 时先出选地图的画面，选好了再生成世界、当主机，然后照常玩。
//!
//! ```text
//!  main ──带 --map / --join──→ App::new ──→ Launcher::playing(app) ──→ 事件都交给 App
//!    │
//!    └──都没带──→ Launcher::menu ──→ 开窗口，画菜单（Menu，见 menu.rs）
//!                                       │ 选好了
//!                                       ↓
//!                         begin：当主机（开端口）、读存档 ──→ App::new ──→ app.show(渲染器)
//!                                                                         ↓
//!                                                            之后事件都交给 App
//! ```
//!
//! 为什么窗口要在世界之前：菜单要画在窗口里，可是选好以前不知道生成哪张地图的世界。
//! 所以菜单的这段时间里窗口、渲染器归 `Launcher`，选好以后整个交给 `App`（`App::show`），
//! `App` 的样子和带 `--map` 开的一模一样。
//!
//! 开游戏的整个过程都在这个文件里：看启动参数（`parse_args`），带 `--map`、`--join` 时直接开始
//! （`start_session`），开窗口（`open_window`）。带 `--map` 开的 `App` 也是 `Launcher` 在 `resumed` 里
//! 给它开窗口、交给 `App::show` 的，所以只有这里开窗口。

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

use crate::app::{App, WINDOW_TITLE};
use crate::lines::Line;
use crate::maps::{self, Map, MapInfo};
use crate::menu::{Choice, Menu, Press};
use crate::net::{PORT, Session};
use crate::renderer::{Place, Renderer};
use crate::save::{self, Opened, Saves};
use crate::watchdog::Heartbeat;

/// 启动参数写错时日志里的那一行。
pub const USAGE: &str =
    "usage: mycraft [--map ID [--new]] [--host] | mycraft --join [ADDRESS[:PORT]]";

/// 这台电脑在这一局里是什么角色：一个人玩、当主机、还是加入。启动参数决定。
#[derive(Debug, PartialEq)]
pub enum Role {
    /// 一个人玩，不开任何端口。
    Alone,
    /// 一边玩一边当主机。
    Host,
    /// 加入：没给地址就在局域网里找。
    Join(Option<SocketAddr>),
}

/// 启动参数说的：怎么玩，选了哪张地图（没选是 `None`：先出选地图的画面，M12c；加入的人一定是 `None`），
/// 要不要从头开始（`--new`，M12b：不读存档，原来的存档留成 `.old`；只能和 `--map` 一起）。
pub struct Start {
    pub role: Role,
    map: Option<&'static MapInfo>,
    new: bool,
}

impl Start {
    /// 要不要先出选地图的画面（M12c）：没带 `--map`、又不是加入（加入的人玩主机的地图）。
    pub fn needs_menu(&self) -> bool {
        self.map.is_none() && !matches!(self.role, Role::Join(_))
    }
}

/// 看启动参数（不含程序名）：`--host`、`--join`、`--join 地址[:端口]`，或者什么都不加；
/// 一个人玩和当主机还可以加一个 `--map ID`、一个 `--new`，写在前面、后面都行。
/// 写错了是 `Err`，里面是给日志的一行话。
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Start, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut rest: Vec<&str> = args.iter().map(String::as_str).collect();
    // 先把 `--map ID` 拿出来（只能有一个），剩下的和以前一样看。
    let map = match rest.iter().position(|&arg| arg == "--map") {
        None => None,
        Some(i) => {
            let id = *rest.get(i + 1).ok_or_else(|| USAGE.to_string())?;
            rest.drain(i..=i + 1);
            if rest.contains(&"--map") {
                return Err(USAGE.to_string());
            }
            let info = maps::find(id)
                .ok_or_else(|| format!("no map called {id}; the maps are: {}", maps::ids()))?;
            Some(info)
        }
    };
    // 再把 `--new` 拿出来（也只能有一个）。
    let new = match rest.iter().position(|&arg| arg == "--new") {
        None => false,
        Some(i) => {
            rest.remove(i);
            if rest.contains(&"--new") {
                return Err(USAGE.to_string());
            }
            true
        }
    };
    let role = match rest[..] {
        [] => Role::Alone,
        ["--host"] => Role::Host,
        ["--join"] => Role::Join(None),
        ["--join", address] => parse_address(address)
            .map(|addr| Role::Join(Some(addr)))
            .ok_or_else(|| format!("not an address: {address}; {USAGE}"))?,
        _ => return Err(USAGE.to_string()),
    };
    if map.is_some() && matches!(role, Role::Join(_)) {
        return Err(format!(
            "--map does not go with --join: a guest plays the host's map; {USAGE}"
        ));
    }
    if new && matches!(role, Role::Join(_)) {
        return Err(format!(
            "--new does not go with --join: a guest plays the host's world; {USAGE}"
        ));
    }
    // 不带 `--map` 时先出选地图的画面，那里自己会问接着玩还是从头开始（M12c）。
    if new && map.is_none() {
        return Err(format!(
            "--new goes with --map: it starts that map over (without --map the menu asks); {USAGE}"
        ));
    }
    Ok(Start { role, map, new })
}

/// `192.168.1.5`（用游戏的端口）或者 `192.168.1.5:5000`。
fn parse_address(text: &str) -> Option<SocketAddr> {
    text.parse().ok().or_else(|| {
        text.parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::new(ip, PORT))
    })
}

/// 不用选地图时按启动参数开始：带着 `--map` 一个人玩、当主机（还要读这张地图的存档，M12b，
/// `--new` 时从头开始），或者找到主机加入（玩主机的世界，没有存档：`None`）。
/// 失败时日志写明原因，返回退出码。
pub fn start_session(start: Start) -> Result<(Session, Option<Opened>), i32> {
    match start.role {
        Role::Join(target) => {
            let session = Session::join(target).map_err(|err| {
                log::error!("{err}");
                1
            })?;
            Ok((session, None))
        }
        role => {
            let map = Arc::new((start.map.unwrap_or(&maps::MAPS[0]).build)());
            let (session, opened) = begin(map, role == Role::Host, start.new)?;
            Ok((session, Some(opened)))
        }
    }
}

/// 一个人玩或者当主机，开始玩 `map`：先开端口（当主机时），再读存档（`new`：从头开始）。
/// 开不了端口时日志写明原因，返回退出码 1；这时存档还没动过（见 M12b 的笔记）。
fn begin(map: Arc<Map>, host: bool, new: bool) -> Result<(Session, Opened), i32> {
    let session = if host {
        Session::host(map).map_err(|err| {
            log::error!("Could not host a game on port {PORT}: {err}");
            1
        })?
    } else {
        Session::alone(map)
    };
    let opened = save::open(session.map(), new);
    Ok((session, opened))
}

/// 窗口大小，单位是逻辑像素。在 Retina 或开了缩放的屏幕上，实际像素（物理像素）会更多。
const WINDOW_SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 720.0);

/// 开窗口，建好画它的渲染器。标题先写 mycraft；开始玩时 `show` 再写上地图的名字。
pub fn open_window(event_loop: &ActiveEventLoop) -> Renderer {
    let attributes = Window::default_attributes()
        .with_title(WINDOW_TITLE)
        .with_inner_size(WINDOW_SIZE);
    let window = Arc::new(
        event_loop
            .create_window(attributes)
            .expect("Failed to create window"),
    );
    Renderer::new(window, event_loop.owned_display_handle())
}

/// 最外层的事件处理：先是选地图的画面，选好了就是游戏本身。
pub struct Launcher {
    stage: Stage,
    /// 要用这个退出码结束（当不了主机）。`None`：正常结束。
    exit_code: Option<i32>,
}

enum Stage {
    /// 在选地图。窗口在 `resumed` 里开（之前 `renderer` 是 `None`）。
    Menu {
        menu: Menu,
        /// 渲染器很大，放在堆上（`Stage` 的几种大小差不多，换来换去不用拷一大块）。
        renderer: Option<Box<Renderer>>,
        heartbeat: Arc<Heartbeat>,
    },
    /// 在玩（`App` 很大，也放在堆上）。
    Playing(Box<App>),
    /// 当不了主机，正在退出。
    Failed,
}

impl Launcher {
    /// 先选地图（`host`：选好了当主机）。地图都先做出来（很快），菜单上要写它们的名字和介绍，
    /// 选好的那张直接拿去玩；有没有存档看当前文件夹下的 `saves/`。
    pub fn menu(heartbeat: Arc<Heartbeat>, host: bool) -> Launcher {
        let saves = Saves::here();
        let maps = maps::MAPS
            .iter()
            .map(|info| {
                let map = Arc::new((info.build)());
                let saved = saves.exists(map.id);
                (map, saved)
            })
            .collect();
        log::info!("Showing the map menu");
        Launcher {
            stage: Stage::Menu {
                menu: Menu::new(maps, host),
                renderer: None,
                heartbeat,
            },
            exit_code: None,
        }
    }

    /// 不用选（带了 `--map`，或者加入）：直接玩。
    pub fn playing(app: App) -> Launcher {
        Launcher {
            stage: Stage::Playing(Box::new(app)),
            exit_code: None,
        }
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    /// 选好了：当主机、读存档、生成世界，再把窗口交给游戏。
    fn start(&mut self, event_loop: &ActiveEventLoop, choice: Choice) {
        let Stage::Menu {
            renderer: Some(mut renderer),
            heartbeat,
            ..
        } = std::mem::replace(&mut self.stage, Stage::Failed)
        else {
            unreachable!("only an open menu can be answered");
        };
        let map = &choice.map;
        log::info!(
            "Chose {} ({}){}",
            map.name,
            map.id,
            if choice.new { ", starting over" } else { "" }
        );
        // 生成世界要一会儿（主线程上），先写一句，免得以为卡住了。
        renderer.set_text(
            vec![Line::new(format!("Loading {}...", map.name)).centered()],
            Place::Middle,
        );
        renderer.render_menu(&heartbeat);
        match begin(choice.map, choice.host, choice.new) {
            Ok((session, opened)) => {
                let mut app = App::new(heartbeat, session, Some(opened));
                // 菜单的字不能留到游戏里。
                renderer.set_text(Vec::new(), Place::Middle);
                app.show(*renderer);
                self.stage = Stage::Playing(Box::new(app));
            }
            Err(code) => {
                self.exit_code = Some(code);
                event_loop.exit();
            }
        }
    }
}

impl ApplicationHandler for Launcher {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        match &mut self.stage {
            Stage::Playing(app) => {
                // 有些平台会多次调用 resumed，窗口只创建一次。
                if !app.is_shown() {
                    app.show(open_window(event_loop));
                }
            }
            Stage::Menu { menu, renderer, .. } => {
                // 有些平台会多次调用 resumed，窗口只开一次。
                if renderer.is_none() {
                    let mut opened = open_window(event_loop);
                    opened.set_text(menu.lines(), Place::Middle);
                    opened.window().request_redraw();
                    *renderer = Some(Box::new(opened));
                }
            }
            Stage::Failed => {}
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (menu, renderer, heartbeat) = match &mut self.stage {
            Stage::Playing(app) => return app.window_event(event_loop, event),
            Stage::Menu {
                menu,
                renderer: Some(renderer),
                heartbeat,
                ..
            } => (menu, renderer, heartbeat),
            Stage::Menu { renderer: None, .. } | Stage::Failed => return,
        };
        // 菜单不用一直画：只在画面变了、窗口变了的时候画一次。
        let chosen = match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                None
            }
            WindowEvent::Resized(size) => {
                renderer.resize(size);
                renderer.window().request_redraw();
                None
            }
            WindowEvent::Occluded(false) => {
                renderer.window().request_redraw();
                None
            }
            WindowEvent::RedrawRequested => {
                renderer.render_menu(heartbeat);
                None
            }
            // 只算按下，不算自动重复：按住下箭头不会一直往下跑。
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && !event.repeat =>
            {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                match menu.press(code) {
                    Press::Nothing => None,
                    Press::Changed => {
                        renderer.set_text(menu.lines(), Place::Middle);
                        renderer.window().request_redraw();
                        None
                    }
                    Press::Chosen(choice) => Some(choice),
                }
            }
            _ => None,
        };
        if let Some(choice) = chosen {
            self.start(event_loop, choice);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match &mut self.stage {
            Stage::Playing(app) => app.about_to_wait(event_loop),
            // 菜单：有事件再醒。
            Stage::Menu { .. } | Stage::Failed => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let Stage::Playing(app) = &mut self.stage {
            app.device_event(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 看启动参数，交出怎么玩和选了哪张地图的 id（没选是 `None`）。
    fn args(list: &[&str]) -> Result<(Role, Option<&'static str>), String> {
        parse_args(list.iter().map(|arg| arg.to_string()))
            .map(|start| (start.role, start.map.map(|info| info.id)))
    }

    #[test]
    fn no_arguments_is_alone() {
        assert_eq!(args(&[]), Ok((Role::Alone, None)));
    }

    #[test]
    fn host_and_join() {
        assert_eq!(args(&["--host"]), Ok((Role::Host, None)));
        assert_eq!(args(&["--join"]), Ok((Role::Join(None), None)));
        assert_eq!(
            args(&["--join", "192.168.1.5"]),
            Ok((
                Role::Join(Some(SocketAddr::from(([192, 168, 1, 5], PORT)))),
                None
            ))
        );
        assert_eq!(
            args(&["--join", "192.168.1.5:5000"]),
            Ok((
                Role::Join(Some(SocketAddr::from(([192, 168, 1, 5], 5000)))),
                None
            ))
        );
    }

    /// `--map` 选地图：一个人玩、当主机都行，写在 `--host` 前面、后面都行。
    #[test]
    fn map_chooses_the_map() {
        assert_eq!(args(&["--map", "arena"]), Ok((Role::Alone, Some("arena"))));
        assert_eq!(
            args(&["--host", "--map", "castle"]),
            Ok((Role::Host, Some("castle")))
        );
        assert_eq!(
            args(&["--map", "castle", "--host"]),
            Ok((Role::Host, Some("castle")))
        );
    }

    /// `--new`（M12b）：一个人玩、当主机都能加，写在哪儿都行；不加就是接着玩。
    #[test]
    fn new_starts_over() {
        for list in [
            &["--map", "arena", "--new"][..],
            &["--new", "--map", "castle", "--host"],
            &["--host", "--new", "--map", "meadow"],
        ] {
            let start = parse_args(list.iter().map(|arg| arg.to_string())).unwrap();
            assert!(start.new, "{list:?}");
        }
        assert!(!parse_args(Vec::<String>::new()).unwrap().new);
    }

    /// 加入的人玩的是主机的世界，不能 `--new`；`--new` 写两次也不行。
    #[test]
    fn new_does_not_go_with_join() {
        for wrong in [
            &["--join", "--new"][..],
            &["--new", "--join", "1.2.3.4"],
            &["--new", "--new"],
        ] {
            assert!(args(wrong).is_err(), "{wrong:?}");
        }
    }

    /// 没有 `--map`、不是加入时先选地图（M12c）。
    #[test]
    fn the_menu_shows_without_a_map_and_not_when_joining() {
        let start = |list: &[&str]| parse_args(list.iter().map(|arg| arg.to_string())).unwrap();
        for list in [&[][..], &["--host"]] {
            assert!(start(list).needs_menu(), "{list:?}");
        }
        for list in [
            &["--map", "arena"][..],
            &["--host", "--map", "castle"],
            &["--join"],
            &["--join", "1.2.3.4"],
        ] {
            assert!(!start(list).needs_menu(), "{list:?}");
        }
    }

    /// `--new` 要和 `--map` 一起：不选地图时，菜单自己会问接着玩还是从头开始（M12c）。
    #[test]
    fn new_needs_a_map() {
        for wrong in [&["--new"][..], &["--new", "--host"]] {
            let err = args(wrong).unwrap_err();
            assert!(err.contains("--new goes with --map"), "{err}");
        }
    }

    /// 没有的地图：说清楚有哪些。
    #[test]
    fn an_unknown_map_lists_the_maps() {
        let err = args(&["--map", "nosuch"]).unwrap_err();
        assert!(err.contains("no map called nosuch"), "{err}");
        assert!(err.contains(&crate::maps::ids()), "{err}");
    }

    /// 加入的人玩主机的地图，自己不能选；`--map` 后面没写、写了两次也不行。
    #[test]
    fn map_does_not_go_with_join() {
        for wrong in [
            &["--join", "--map", "arena"][..],
            &["--map", "arena", "--join", "1.2.3.4"],
            &["--map"],
            &["--map", "arena", "--map", "castle"],
        ] {
            assert!(args(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn unknown_arguments_are_an_error() {
        for wrong in [
            &["--hots"][..],
            &["--join", "nonsense"],
            &["--host", "extra"],
            &["--join", "1.2.3.4", "extra"],
        ] {
            assert!(args(wrong).is_err(), "{wrong:?}");
        }
    }
}
