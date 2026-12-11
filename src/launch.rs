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

use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::PhysicalKey;
use winit::window::WindowId;

use crate::app::{self, App};
use crate::maps::{self, Map};
use crate::menu::{Choice, Menu, Press};
use crate::net::{self, Session};
use crate::renderer::{Line, Place, Renderer};
use crate::save::{self, Opened, Saves};
use crate::watchdog::Heartbeat;

/// 一个人玩或者当主机，开始玩 `map`：先开端口（当主机时），再读存档（`new`：从头开始）。
/// 开不了端口时日志写明原因，返回退出码 1；这时存档还没动过（见 M12b 的笔记）。
pub fn begin(map: Arc<Map>, host: bool, new: bool) -> Result<(Session, Opened), i32> {
    let session = if host {
        Session::host(map).map_err(|err| {
            log::error!("Could not host a game on port {}: {err}", net::PORT);
            1
        })?
    } else {
        Session::alone(map)
    };
    let opened = save::open(session.map(), new);
    Ok((session, opened))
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
        host: bool,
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
        let maps: Vec<Arc<Map>> = maps::MAPS
            .iter()
            .map(|info| Arc::new((info.build)()))
            .collect();
        let saves = Saves::here();
        let saved = maps.iter().map(|map| saves.exists(map.id)).collect();
        log::info!("Showing the map menu");
        Launcher {
            stage: Stage::Menu {
                menu: Menu::new(maps, saved, host),
                host,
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
            host,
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
        match begin(choice.map, host, choice.new) {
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
            Stage::Playing(app) => app.resumed(event_loop),
            Stage::Menu { menu, renderer, .. } => {
                // 有些平台会多次调用 resumed，窗口只开一次。
                if renderer.is_none() {
                    let mut opened = app::open_window(event_loop, "mycraft");
                    opened.set_text(menu.lines(), Place::Middle);
                    opened.window().request_redraw();
                    *renderer = Some(Box::new(opened));
                }
            }
            Stage::Failed => {}
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let (menu, renderer, heartbeat) = match &mut self.stage {
            Stage::Playing(app) => return app.window_event(event_loop, id, event),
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

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if let Stage::Playing(app) = &mut self.stage {
            app.device_event(event_loop, id, event);
        }
    }
}
