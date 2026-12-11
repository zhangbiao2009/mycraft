//! 窗口和事件分发。
//!
//! winit 0.30 通过 `ApplicationHandler` trait 把事件交给我们：事件循环每拿到一个事件，
//! 就调用这里对应的方法。窗口和渲染器在 `resumed` 里创建，因为有些平台（如 Android）
//! 只有在应用进入"可见"状态之后，才允许创建窗口和图形 surface。从选地图的画面过来时（M12c），
//! 窗口和渲染器已经有了，由 `Launcher` 交给 `show`。

use std::sync::Arc;
use std::time::Instant;

use glam::{IVec2, IVec3, Vec3};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::arrows::{ArrowEvent, Arrows};
use crate::camera::{Camera, View};
use crate::combat::{self, Bow, Flash, Sword, Weapon};
use crate::debug::{self, DebugSettings, FrameStats, MobStatus, PlayerStatus};
use crate::goal::{self, Round};
use crate::health::{Health, MAX_HEALTH};
use crate::input::{self, MoveKeys};
use crate::maps::Map;
use crate::mobs::{self, Event, Mobs, Strike, Swing, Target, model};
use crate::net::Session;
use crate::net::protocol::{Act, Edits, PlayerState};
use crate::player::{self, Player};
use crate::renderer::{Place, Renderer};
use crate::save::{Autosave, Opened};
use crate::sound::{self, Audio, Sound, Stride};
use crate::timestep::{FixedTimestep, PHYSICS_DT};
use crate::watchdog::{Heartbeat, Stage};
use crate::workers::{Workers, worker_count};
use crate::world::block::Block;
use crate::world::chunk::chunk_containing;
use crate::world::loader::{
    IN_FLIGHT_PER_WORKER, Job, JobResult, Loader, MESHES_PER_FRAME, Received, run_job,
};
use crate::world::{BlockChange, RENDER_DISTANCE, World};

const WINDOW_TITLE: &str = "mycraft";

/// 开局的世界：以地图的出生点为中心把区块一次加载齐（见 `World::generate`），
/// 再放进存档里的改动（M12b）。改不了的（落在硬石上的、高度超出范围的）不算数。
fn start_world(map: Arc<Map>, saved: Vec<BlockChange>) -> World {
    let spawn = map.spawn;
    let start_chunk = chunk_containing(Vec3::new(spawn.x as f32, 0.0, spawn.y as f32));
    let mut world = World::generate(map, start_chunk, RENDER_DISTANCE);
    for change in saved {
        world.set_block(change.pos, change.block);
    }
    world
}

/// 窗口标题的前一半："mycraft · Arena"，一眼看出在玩哪张地图（M12a）；后面跟着帧率那些。
fn window_title(map: &Map) -> String {
    format!("{WINDOW_TITLE} · {}", map.name)
}
/// 窗口大小，单位是逻辑像素。在 Retina 或开了缩放的屏幕上，实际像素（物理像素）会更多。
const WINDOW_SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 720.0);

/// 相机起始时略微低头，能看到前方几格的地面。朝哪个方向由自己的出生位置定（M13，`player::spot`）。
const START_PITCH: f32 = -20f32.to_radians();
/// 数字键 1–7，依次对应 `Block::HOTBAR` 里的方块。长度写成 `HOTBAR.len()`，两边对不上时编译不过。
const HOTBAR_KEYS: [KeyCode; Block::HOTBAR.len()] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
];
/// 调试版按 F12 时主线程故意卡住多久：比看门狗的两个阈值（3 秒、10 秒）都长。
#[cfg(debug_assertions)]
const SIMULATED_HANG: std::time::Duration = std::time::Duration::from_secs(15);

/// 渲染器里持有窗口，所以 App 不用另外保存窗口。
pub struct App {
    renderer: Option<Renderer>,
    /// 方块数据，以及哪些区块加载了。挖、放方块时改它，再按它重建网格；每帧跟着玩家加载、卸载区块。
    world: World,
    /// 加载的调度：记着哪些请求在途，决定发什么请求、收不收送回来的结果（见 `world::loader`）。
    loader: Loader,
    /// 生成区块、建网格的后台线程（见 workers.rs）。`App` 被 drop 时关掉任务队列，等线程都结束。
    workers: Workers<Job, JobResult>,
    /// 玩家的物理状态（位置、速度、行走 / 飞行）。相机每帧跟着玩家的眼睛走。
    player: Player,
    /// 所有怪物（见 mobs/mod.rs）。和玩家一起按固定步长更新。
    mobs: Mobs,
    /// 我一共打死了几个怪物（剑砍死的、箭射死的；炸死的不算）。联机时只数自己打死的（M11d）。
    kills: u32,
    /// 这一局（M12d，见 goal.rs）：地图有目标、并且怪物归我算（一个人玩、主机）时才有。
    /// 第一帧才开始（见每帧收完消息以后那里）；加入的人没有，进度从主机那里收（`Session::goal`）。
    round: Option<Round>,
    /// 右手里的剑：挥砍动画和攻击冷却的计时（见 combat.rs）。每帧更新一次。
    sword: Sword,
    /// 右手拿的是剑还是弓，Q 切换。
    weapon: Weapon,
    /// 弓：拉了多久（见 combat.rs"拉弓"）。每帧更新一次。
    bow: Bow,
    /// 所有射出去的箭（见 arrows.rs）。和玩家、怪物一起按固定步长更新。
    arrows: Arrows,
    /// 别人射的箭（M11e）：在这台电脑上也飞一支，插在方块上；碰到画着的怪物就消失，不扣血
    /// （打没打中是射的那台电脑说了算，见 `Session::arrow_touches`）。
    their_arrows: Arrows,
    /// 第一人称还是第三人称，V 切换（见 camera.rs"第三人称"）。
    view: View,
    /// 爆炸时屏幕闪白（见 combat.rs）。每帧更新一次。
    flash: Flash,
    /// 固定时间步长：这一帧要跑几步物理、渲染时插值到哪里（见 timestep.rs）。
    timestep: FixedTimestep,
    camera: Camera,
    /// 右键要放的方块，数字键 1–7 切换。
    selected: Block,
    keys: MoveKeys,
    cursor_grabbed: bool,
    /// 调试开关（F1 / F2 / F3 / F4）的当前状态。
    debug: DebugSettings,
    /// 帧率和帧时间统计，定期显示在标题栏。
    frame_stats: FrameStats,
    /// 上一帧开始的时间，用来算 dt。
    last_frame: Instant,
    /// 主线程现在在哪一步、上次心跳是什么时候。看门狗线程从另一边读（见 watchdog.rs）。
    heartbeat: Arc<Heartbeat>,
    /// 声音（M10）：发生了什么就叫它放一个；M 静音。没有声卡时什么也不放。
    audio: Audio,
    /// 联机（M11）：一个人玩、当主机或者加入。每个物理步把自己的样子交给它，每帧从它那儿收别人的样子。
    session: Session,
    /// 自动存档（M12b）：一个人玩和主机有，加入的人没有（他玩的是主机的世界）。
    autosave: Option<Autosave>,
}

impl App {
    /// 开局先把以原点为中心的区块在主线程上一次加载齐（见 `World::generate`），再算出生点。
    /// 网格等窗口和 GPU 准备好以后在 `show` 里生成；之后每帧跟着玩家加载、卸载，
    /// 慢的活交给工作线程（见 `load_chunks`）。
    ///
    /// 地图来自 `session`：一个人玩和当主机用自己选的，加入的一方用主机的，地形、建筑才一样。
    /// 加入的一方加入时已经收齐了以前的改动（见 `Session::connect`）：先改进世界再算出生点，
    /// 别人在出生点挖了坑、盖了房子，新来的人站在改过的地面上。存档里的改动也一样（M12b，`save`：
    /// 存档在哪、读出来的改动；加入的人是 `None`）。
    pub fn new(heartbeat: Arc<Heartbeat>, mut session: Session, save: Option<Opened>) -> App {
        let start = Instant::now();
        let map = Arc::clone(session.map());
        log::info!("Map: {} ({})", map.name, map.id);
        let (saves, saved) = save.unzip();
        let mut world = start_world(map, saved.unwrap_or_default());
        log::info!(
            "World: generated {} chunks in {} ms",
            world.chunk_count(),
            start.elapsed().as_millis()
        );
        let mut audio = Audio::start();
        receive(&mut session, &mut world, &mut audio);
        // 网格还一个都没上传（`show` 里一起建），不用重建。
        world.take_dirty();
        // 自动存档在放好存档里的改动以后再建：读进来的不用再存一遍。
        let autosave = saves.map(|saves| Autosave::new(saves, &world, Instant::now()));
        // 每个人在自己的位置出生，朝着大家围成的小圈的中心（M13，`player::spot`）。
        let me = session.me();
        let player = player::arrive(&world, me);
        let start_yaw = player::spot(me).yaw;
        let feet = player.feet();
        log::info!(
            "Starting at ({:.1}, {:.1}, {:.1}), {} mode",
            feet.x,
            feet.y,
            feet.z,
            player.mode().name()
        );
        // 留一个核给主线程（见 `worker_count`）；查不到核数就当只有 1 个
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let workers = Workers::new(worker_count(cores), run_job);
        log::info!("Chunk workers: {}", workers.count());
        audio.set_listener(player.eye(), start_yaw);
        // 怪物怎么出由地图定；随机数用地图的种子：同一张地图，怪物出现的位置每次都一样，方便复现问题。
        let mobs = Mobs::new(world.map().seed as u64, world.map().monsters.clone());
        App {
            renderer: None,
            camera: Camera::new(player.eye(), start_yaw, START_PITCH),
            world,
            loader: Loader::new(RENDER_DISTANCE, IN_FLIGHT_PER_WORKER * workers.count()),
            workers,
            player,
            mobs,
            kills: 0,
            round: None,
            sword: Sword::default(),
            weapon: Weapon::default(),
            bow: Bow::default(),
            arrows: Arrows::default(),
            their_arrows: Arrows::default(),
            view: View::default(),
            flash: Flash::default(),
            timestep: FixedTimestep::default(),
            selected: Block::HOTBAR[0],
            keys: MoveKeys::default(),
            cursor_grabbed: false,
            debug: DebugSettings::default(),
            frame_stats: FrameStats::default(),
            last_frame: Instant::now(),
            heartbeat,
            audio,
            session,
            autosave,
        }
    }
}

impl App {
    /// 开始画：把网格都传到 GPU 上，标题栏写上地图的名字，然后开始连续渲染。
    /// 窗口可能是自己刚开的（`resumed`），也可能是选地图的画面用过的（M12c，见 launch.rs）。
    pub fn show(&mut self, mut renderer: Renderer) {
        upload_meshes(&self.world, &mut renderer);
        let title = window_title(self.world.map());
        self.heartbeat
            .calling_window_system(|| renderer.window().set_title(&title));
        // 请求第一帧，启动下面 RedrawRequested 里的连续渲染。
        renderer.window().request_redraw();
        self.renderer = Some(renderer);
        // 从现在开始计时：上面创建 GPU 设备、编译管线、生成世界要花不少时间，不能算进第一帧的帧时间，
        // 否则标题栏的第一次统计会显示偏低的 FPS。
        self.last_frame = Instant::now();
        // 渲染循环从这里开始：算一次心跳。
        self.heartbeat.resume();
    }
}

/// 开窗口（标题是 `title`），建好画它的渲染器。
pub fn open_window(event_loop: &ActiveEventLoop, title: &str) -> Renderer {
    let attributes = Window::default_attributes()
        .with_title(title)
        .with_inner_size(WINDOW_SIZE);
    let window = Arc::new(
        event_loop
            .create_window(attributes)
            .expect("Failed to create window"),
    );
    Renderer::new(window, event_loop.owned_display_handle())
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // 有些平台会多次调用 resumed，窗口只创建一次。
        if self.renderer.is_some() {
            return;
        }
        let renderer = open_window(event_loop, &window_title(self.world.map()));
        self.show(renderer);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => {
                // 关窗口时在主线程上再存一次，存完再退出（M12b）。
                if let Some(autosave) = &mut self.autosave {
                    autosave.close(&self.world);
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                renderer.resize(size);
                renderer.window().request_redraw();
                // 渲染可能刚从暂停（尺寸为 0）中恢复：重新算心跳，免得把暂停的时间算成卡住。
                self.heartbeat.resume();
            }
            // 窗口重新可见了（之前被挡住或最小化）：重新开始连续渲染。
            WindowEvent::Occluded(false) => {
                renderer.window().request_redraw();
                self.heartbeat.resume();
            }
            // 没锁定时，左键点击窗口只是锁定鼠标，这一次点击不算挖；右键什么也不做。
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if !self.cursor_grabbed => {
                // 先告诉看门狗"锁着"再去锁：X 服务器一抓上，桌面就被锁住了（见 `Heartbeat::grab`）。
                self.heartbeat.grab(|| {
                    input::grab_cursor(renderer.window(), &mut self.cursor_grabbed);
                    self.cursor_grabbed
                });
            }
            // 锁定以后，拿着剑时左键挥剑：对着近处的怪物就砍它，否则挖掉准星对着的方块；
            // 拿着弓时左键按下开始拉弓（松开才射，见下面的 `Released`），不挖、不砍。
            // 右键（拿什么都一样）在准星对着的方块被瞄准的那个面外面放一个方块。
            // 死了的时候不能砍、不能挖也不能放：死亡画面上点左键是复活（死了 1 秒以后才算）。
            // 没锁定时的第一下点击走上面那个分支，只锁定鼠标，不会顺便复活。
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } if self.cursor_grabbed => {
                if self.player.health().is_dead() {
                    if button == MouseButton::Left && self.player.request_respawn() {
                        log::info!("Respawned");
                    }
                    return;
                }
                let (eye, look) = (self.camera.position(), self.camera.forward());
                let hit = player::target(&self.world, eye, look);
                match button {
                    MouseButton::Left if self.weapon == Weapon::Bow => self.bow.start(),
                    MouseButton::Left => {
                        // 每次按下都挥一下剑（"嗖"）；砍不砍得到怪物，看下面。
                        self.sword.swing(self.player.falling());
                        self.audio.play(Sound::Swing);
                        // 别人那里在我眼睛那儿"嗖"一声（M11e）。
                        self.session.act(Act::Swing { eye });
                        // 怪物要在 3.5 格以内，并且比准星对着的方块近（不能隔着方块砍）。
                        let reach = combat::sword_reach(eye, look, hit.map(|hit| hit.block));
                        // 一个人玩、主机对着自己的 `Mobs` 挥剑；加入的一方对着画着的主机的怪物挥剑，
                        // 砍中了告诉主机（M11d，见 `Session::swing`）。
                        let swing = self.session.swing(
                            Instant::now(),
                            &mut self.mobs,
                            eye,
                            look,
                            reach,
                            &mut self.sword,
                        );
                        match swing {
                            // 没对着怪物：和原来一样挖方块（联机时由主机说了算，见 `change_blocks`）。
                            Swing::Miss => {
                                if let Some(hit) = hit {
                                    change_blocks(
                                        &self.session,
                                        &mut self.world,
                                        &mut self.audio,
                                        Edits::one(BlockChange {
                                            pos: hit.block,
                                            block: Block::Air,
                                        }),
                                    );
                                }
                            }
                            // 对着怪物但还在冷却，或者只对着正在倒下的怪物：
                            // 只挥剑，不扣血，也不挖它身后的方块。
                            Swing::Cooldown | Swing::Falling => {}
                            // 砍中了（剑的冷却已经开始了，见 `mobs::swing_on`）："啪"马上响，
                            // 跳劈是"咔啪"（M14b，`sword_hit_sound`）。
                            // 怪物就在 3.5 格以内，声音直接放在玩家身上。还剩多少血、砍没砍死
                            // 在 `Event::Struck` 里报（见下面放怪物的声音那里）。
                            Swing::Hit { .. } => self.audio.play(sword_hit_sound(&self.sword)),
                            // 砍中了别人（M13）："啪"马上响，不挖他身后的方块。他掉没掉血、
                            // "哎"不"哎"，由主机算好、他那台电脑扣（见 `Session::take_hurts`）。
                            Swing::HitPlayer { id } => {
                                log::info!("Hit player {id}");
                                self.audio.play(sword_hit_sound(&self.sword));
                            }
                        }
                    }
                    // 检查会不会放进身体里时，自己用物理上的真实位置，不用插值后的相机位置；
                    // 联机时别人的身体也挡路，按这一刻画他的位置（自己屏幕上看到的）。
                    // 没对着方块时什么也不放。
                    MouseButton::Right => {
                        let Some(hit) = hit else {
                            return;
                        };
                        let mut bodies = vec![self.player.aabb()];
                        bodies.extend(
                            self.session
                                .others_feet(Instant::now())
                                .into_iter()
                                .map(player::aabb_at),
                        );
                        match player::place_target(&self.world, hit, &bodies) {
                            Ok(pos) => change_blocks(
                                &self.session,
                                &mut self.world,
                                &mut self.audio,
                                Edits::one(BlockChange {
                                    pos,
                                    block: self.selected,
                                }),
                            ),
                            Err(reason) => {
                                log::info!("Cannot place {:?}: {reason:?}", self.selected)
                            }
                        }
                    }
                    _ => {}
                }
            }
            // 松开左键：沿视线射出一支箭（只点了一下也射）；没在拉弓时 `release` 返回 `None`，不射。
            // 拉到一半时死了、按了 Esc、窗口失去焦点、按 Q 换了武器，就不能再拉弓了（`can_draw`）：
            // 这一下松开不射，弓在下一帧松掉。
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if can_draw(self.weapon, self.cursor_grabbed, self.player.health()) => {
                if let Some(draw) = self.bow.release() {
                    let (eye, look) = (self.camera.position(), self.camera.forward());
                    self.arrows.shoot(self.session.me(), eye, look, draw);
                    self.audio.play(Sound::Shoot);
                    // 别人那里也飞一支一样的箭（M11e）。
                    self.session.act(Act::Shot { eye, look, draw });
                    log::info!("Shot an arrow (draw {draw:.2})");
                }
            }
            // 按住一个键时系统会不停地发"自动重复"事件。移动只关心按下和松开，
            // 调试开关按一次只切换一次，所以都忽略重复事件。
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let pressed = event.state.is_pressed();
                // 带上按下的时刻：连按两下 W 就跑（M14b，见 input.rs）。
                self.keys.set(code, pressed, Instant::now());
                if !pressed {
                    return;
                }
                match code {
                    KeyCode::Escape => {
                        self.heartbeat.calling_window_system(|| {
                            input::release_cursor(renderer.window(), &mut self.cursor_grabbed)
                        });
                        self.heartbeat.set_grabbed(self.cursor_grabbed);
                    }
                    // 换武器（拉到一半的弓在下一帧松掉，见 `can_draw`）。
                    KeyCode::KeyQ => {
                        self.weapon = self.weapon.toggle();
                        log::info!("Weapon: {}", self.weapon.name());
                    }
                    KeyCode::KeyM => {
                        let state = if self.audio.toggle_mute() {
                            "off"
                        } else {
                            "on"
                        };
                        log::info!("Sound: {state}");
                    }
                    KeyCode::KeyV => {
                        self.view = self.view.toggle();
                        log::info!("View: {}", self.view.name());
                    }
                    // 再来一局（M12d）：只有主机（和一个人玩）说了算，和 F5 一样。
                    KeyCode::Enter | KeyCode::NumpadEnter
                        if self.session.is_guest() && self.world.map().goal.is_some() =>
                    {
                        log::info!("A new round is started by the host");
                    }
                    // 结束了才有用（`restart` 返回 true）：进度清零，怪物也清掉，大家重新开始打。
                    KeyCode::Enter | KeyCode::NumpadEnter => {
                        if let Some(round) = &mut self.round
                            && round.restart()
                        {
                            self.mobs.clear();
                        }
                    }
                    KeyCode::F1 if renderer.supports_wireframe() => {
                        toggle(&mut self.debug.wireframe, "Wireframe");
                    }
                    KeyCode::F1 => {
                        log::warn!("Wireframe mode is not supported on this GPU backend")
                    }
                    KeyCode::F2 => toggle(&mut self.debug.cull_back_faces, "Back-face culling"),
                    KeyCode::F3 => toggle(&mut self.debug.freeze_frustum, "Frozen frustum"),
                    KeyCode::F4 => toggle(&mut self.debug.vsync, "VSync"),
                    // 怪物在主机上算（M11c）：加入的人按 F5 不起作用。
                    KeyCode::F5 if !self.session.runs_mobs() => {
                        log::info!("Monsters are switched on and off by the host");
                    }
                    KeyCode::F5 => {
                        self.mobs.toggle();
                        let state = if self.mobs.enabled() { "on" } else { "off" };
                        log::info!("Mobs: {state}");
                    }
                    // 死了的时候 `toggle_mode` 什么也不做（见 player.rs）。
                    KeyCode::KeyF => {
                        player::toggle_mode(&mut self.player, &self.world);
                        log::info!("Mode: {}", self.player.mode().name());
                    }
                    // 只在调试版里有：故意让主线程卡住，用来检查看门狗（见 watchdog.rs）。
                    #[cfg(debug_assertions)]
                    KeyCode::F12 => {
                        log::warn!(
                            "F12: simulating a stuck main thread for {} s",
                            SIMULATED_HANG.as_secs()
                        );
                        self.heartbeat.enter(Stage::SimulatedHang);
                        std::thread::sleep(SIMULATED_HANG);
                        self.heartbeat.enter(Stage::Waiting);
                    }
                    _ => {
                        if let Some(slot) = HOTBAR_KEYS.iter().position(|&key| key == code) {
                            self.selected = Block::HOTBAR[slot];
                            log::info!("Selected {:?}", self.selected);
                        }
                    }
                }
            }
            // 窗口失去焦点（Alt+Tab 切走等）：释放鼠标，并清空按键状态。
            // 失去焦点以后收不到按键松开的事件，不清空的话玩家会一直走下去。
            WindowEvent::Focused(false) => {
                self.heartbeat.calling_window_system(|| {
                    input::release_cursor(renderer.window(), &mut self.cursor_grabbed)
                });
                self.heartbeat.set_grabbed(self.cursor_grabbed);
                self.keys = MoveKeys::default();
            }
            WindowEvent::RedrawRequested => {
                self.heartbeat.enter(Stage::Update);
                // 帧时间：距离上一帧过了多少秒。统计用真实值，不加上限，否则卡顿就看不出来了。
                let now = Instant::now();
                let frame_time = now.duration_since(self.last_frame).as_secs_f32();
                self.last_frame = now;
                if let Some(report) = self.frame_stats.record(frame_time) {
                    // 标题在这一帧画之前生成，所以"画了几个区块"是上一帧的数。
                    let player = PlayerStatus {
                        position: self.camera.position(),
                        mode: self.player.mode(),
                        health: self.player.health().points(),
                    };
                    let stats = debug::stats_text(
                        &report,
                        player,
                        MobStatus {
                            // 加入的一方数主机发来、这一刻画着的怪物（开没开由主机管，这边不知道）。
                            count: if self.session.runs_mobs() {
                                self.mobs.enabled().then_some(self.mobs.count())
                            } else {
                                Some(self.session.mob_count(now))
                            },
                            kills: self.kills,
                        },
                        self.selected,
                        self.world.meshed_count(),
                        renderer.drawn(),
                        &self.debug,
                    );
                    let title = format!("{} | {stats}", window_title(self.world.map()));
                    self.heartbeat
                        .calling_window_system(|| renderer.window().set_title(&title));
                }

                // 联机：收别人发来的消息（不等网络）。要改的方块马上改进世界，物理这一帧就按新的方块算。
                receive(&mut self.session, &mut self.world, &mut self.audio);
                // 别人最新报来的样子（只有主机有）：这一帧怪物追他们、在他们身边加载区块（M11c）。
                // 收消息只在上面这一处，这一帧里它不会再变，取一次就够了。
                let others = self.session.remote_players();
                // 我的编号（一个人玩时是 0；和主机断了也不变）。
                let me = self.session.me();
                // 这一局（M12d）：一个人玩、主机第一帧开始；加入的人和主机断了以后自己算怪物，
                // 也从这时开始自己的一局（和怪物一样，见 `Session::runs_mobs`）。
                if self.round.is_none() && self.session.runs_mobs() {
                    self.round = self.world.map().goal.map(Round::new);
                }
                // 主机：加入的人说打中了的怪物，按收到的先后检查、算数（M11d）；
                // 结果（`Event::Struck`）下一个物理步交出来，跟着怪物的样子发给大家。
                apply_strikes(&mut self.mobs, self.session.take_strikes(), &others);
                // 别人的脚步、"哎"、死掉的声音（M11e）：按这一帧画他的样子算，在他那里响。
                for (sound, at) in self.session.others_noises(now) {
                    self.audio.play_at(sound, at);
                }
                // 别人挥剑、射箭（M11e）：和画他同一个时刻（晚 0.1 秒），在他眼睛那里"嗖"；
                // 射的箭这里也飞一支，下面和自己的箭一起按物理步走。
                for (by, act) in self.session.take_acts(now) {
                    match act {
                        Act::Swing { eye } => self.audio.play_at(Sound::Swing, eye),
                        Act::Shot { eye, look, draw } => {
                            log::info!("Player {by} shot an arrow (draw {draw:.2})");
                            self.their_arrows.shoot(by, eye, look, draw);
                            self.audio.play_at(Sound::Shoot, eye);
                        }
                    }
                }

                // 物理用固定步长：这一帧的时间攒够几步就跑几步（最多 5 步），每步 1/60 秒。
                // 窗口最小化或被挡住后恢复，第一帧可能隔了好几秒，最多补 5 步，玩家不会一下子瞬移出去。
                let input = self.keys.move_input();
                let before = *self.player.health();
                let was_running = self.player.running();
                let mut mob_events = Vec::new();
                for _ in 0..self.timestep.advance(frame_time) {
                    let stride_before = stride(&self.player);
                    player::update(
                        &mut self.player,
                        &self.world,
                        &input,
                        self.camera.yaw(),
                        PHYSICS_DT,
                    );
                    // 脚步：只在行走模式、活着时响（飞的时候走过的距离也在增加）。
                    // 这和"能被打"是同一条规则，用 `vulnerable`，不另写一遍。
                    if self.player.vulnerable()
                        && sound::footstep(stride_before, stride(&self.player))
                    {
                        self.audio.play(Sound::Step);
                    }
                    // 怪物在玩家之后走：追的是玩家这一步走到的位置。打在我身上的马上打。
                    // 联机时只有主机算怪物（M11c）：追的人里还有别人最新报来的样子；
                    // 加入的一方不算，怪物从主机发来（见下面画的地方）。
                    let events = if self.session.runs_mobs() {
                        let targets = targets(Target::of(me, &self.player), &others);
                        let mut events = self.mobs.update(&self.world, &targets, PHYSICS_DT);
                        // 别人打的（M13）：主机自己打中的、加入的人说的（主机检查过）。和怪物打人放在一起：
                        // 打在我（主机）身上的这里扣，全部跟着"怪物的样子"发给大家（`session.step`）。
                        events.extend(self.session.take_hurts());
                        mobs::apply_hurts(&events, me, &mut self.player);
                        events
                    } else {
                        Vec::new()
                    };
                    // 这一局走一步（M12d）：这一步谁打死了怪物；我和每个加入的人（按他最新报来的样子）
                    // 是不是都死着。只有一个人玩和主机有一局。输了以后有人活过来了，
                    // 这一局自己重新开始（M14a）：和按回车一样把怪物清掉。
                    if let Some(round) = &mut self.round {
                        let all_dead = self.player.health().is_dead()
                            && others.iter().all(|(_, state)| !state.alive);
                        if round.step(&events, all_dead) {
                            self.mobs.clear();
                        }
                    }
                    // 箭在怪物之后走：射的是怪物这一步走到的位置。方块按拾取的规则判断
                    // （没加载的区块当空气，箭飞进去不会插在看不见的墙上）。
                    // 和挥剑一样，加入的一方的箭射的是画着的主机的怪物和画着的别的玩家
                    // （见 `Session::arrow_hit`，射中谁、记日志都在那里）。
                    let hits = self.arrows.update(
                        |pos| self.world.is_solid(pos),
                        |_, from, dir, reach, draw| {
                            self.session
                                .arrow_hit(now, &mut self.mobs, from, dir, reach, draw)
                        },
                        PHYSICS_DT,
                    );
                    for event in hits {
                        match event {
                            // "啪"马上响；怪物还剩多少血在 `Event::Struck` 里报，和剑一样。
                            ArrowEvent::Hit { at } => self.audio.play_at(Sound::Hit, at),
                            ArrowEvent::Stuck { at } => self.audio.play_at(Sound::ArrowStick, at),
                        }
                    }
                    // 别人的箭（M11e）：和自己的一样飞、插在方块上"笃"；碰到这里画着的怪物、
                    // 射箭的人以外的玩家（包括我，M13）就消失，不扣血、不出声
                    // （怪物的"啪"跟着 `Event::Struck` 来，见下面；我挨的箭跟着 `Event::Hurt` 来）。
                    let theirs = self.their_arrows.update(
                        |pos| self.world.is_solid(pos),
                        |by, from, dir, reach, _| {
                            self.session
                                .arrow_touches(now, &self.mobs, by, from, dir, reach)
                        },
                        PHYSICS_DT,
                    );
                    for event in theirs {
                        if let ArrowEvent::Stuck { at } = event {
                            self.audio.play_at(Sound::ArrowStick, at);
                        }
                    }
                    // 联机：我这一步走完的样子，和怪物这一步走完的样子、发生的事
                    // （每 3 步发一次，见 net/mod.rs）。
                    self.session.step(
                        PlayerState {
                            feet: self.player.feet(),
                            yaw: self.camera.yaw(),
                            pitch: self.camera.pitch(),
                            walked: self.player.body().walked(),
                            held: held(self.weapon, &self.sword, &self.bow),
                            alive: !self.player.health().is_dead(),
                            vulnerable: self.player.vulnerable(),
                            on_ground: self.player.body().on_ground(),
                            health: self.player.health().points(),
                        },
                        &self.mobs,
                        &events,
                    );
                    mob_events.extend(events);
                }
                // 加入的一方：主机那边发生的事（晚 0.1 秒，和画的怪物同一个时刻）。打在我身上的在这里打，
                // 和自己算的一样走 `Player::hurt`，下面"哎"一声、记掉血的日志都照常（M11d）。
                let from_host = self.session.mob_events(now);
                // 每 30 秒看一次要不要存档（M12b）：只编码，写文件在后台线程上，不等磁盘。
                if let Some(autosave) = &mut self.autosave {
                    autosave.tick(&self.world, now);
                }
                mobs::apply_hurts(&from_host, me, &mut self.player);
                // 不能再拉弓了（死了、鼠标没锁、换成了剑）：拉到一半的弓直接松掉，不射。
                if !can_draw(self.weapon, self.cursor_grabbed, self.player.health()) {
                    self.bow.cancel();
                }
                log_health_change(&before, self.player.health());
                // 跑（M14b）：开始跑、不跑了各记一行；视野跟着慢慢变宽、变回来。
                if self.player.running() != was_running {
                    log::info!(
                        "{}",
                        if self.player.running() {
                            "Running"
                        } else {
                            "Stopped running"
                        }
                    );
                }
                self.camera.ease_fov(self.player.running(), frame_time);
                // 这一帧受了伤（怪打、摔、炸、孢子球都算）就"哎"一声，死了换成更长的那声。
                if let Some(sound) =
                    sound::hurt_sound(before.points(), self.player.health().points())
                {
                    self.audio.play(sound);
                }
                renderer.set_health(self.player.health());
                // 闪白先按这一帧的时间淡一点，再换上这一帧的爆炸：刚炸的那一帧是最亮的。
                self.flash.update(frame_time);
                // 我这里算的怪物炸了（一个人玩、主机）：炸掉的方块和挖的一样由主机说了算（见 `change_blocks`）。
                // 主机发来的爆炸不在这里面：坑由主机炸好了再发过来（M11c），这边不再炸一遍。
                for &event in &mob_events {
                    if let Event::Exploded(center) = event {
                        let blast = blast_edits(&self.world, center);
                        change_blocks(&self.session, &mut self.world, &mut self.audio, blast);
                    }
                }
                // 主机那边发生的事和自己算的一样放声音、闪白。
                mob_events.extend(from_host);
                for &event in &mob_events {
                    match event {
                        Event::Lit(at) => self.audio.play_at(Sound::Fuse, at),
                        Event::Spat(at) => self.audio.play_at(Sound::Spit, at),
                        Event::KilledByBlast(at) => self.audio.play_at(Sound::MobDeath, at),
                        // 有人砍中、射中了怪物：别人打的"啪"在这里响，打死了都惨叫；我打死的算我一个。
                        Event::Struck { by, at, health } => {
                            let mine = by == me;
                            if !mine {
                                log::info!("Player {by} hit a mob, {health} health left");
                            } else {
                                log::info!("Hit a mob, {health} health left");
                                if health == 0 {
                                    self.kills += 1;
                                    log::info!("Killed a mob ({} kills)", self.kills);
                                }
                            }
                            for &sound in sound::struck_sounds(mine, health) {
                                self.audio.play_at(sound, at);
                            }
                        }
                        // 打在我身上的，物理步里已经打了（"哎"一声按这一帧掉了多少血放，见上面）。
                        Event::Hurt { .. } => {}
                        // 闪白、"轰"每台电脑自己来（坑上面已经炸了）。
                        Event::Exploded(center) => {
                            log::info!("A powder keg exploded at {center:.1}");
                            self.flash
                                .start(center.distance(self.player.aabb().center()));
                            self.audio.play_at(Sound::Explosion, center);
                        }
                    }
                }
                renderer.set_flash(self.flash.opacity());
                // 目标的进度和输赢（M12d）：自己算的发给加入的人；加入的人写主机发来的。
                // 没有目标的地图什么也不写。每帧都给，字没变时 HUD 不重写。
                let score = match &self.round {
                    Some(round) => {
                        self.session.share_goal(round.score());
                        round.score()
                    }
                    None => self.session.goal(),
                };
                renderer.set_text(
                    goal::lines(self.world.map().goal, score, self.session.runs_mobs()),
                    Place::Top,
                );
                // 剑的动画和冷却按这一帧的时间走（不放进物理步：动画才和帧率一样平滑）。
                self.sword.update(frame_time);
                self.bow.update(frame_time);
                // 准星下面的蓄力条跟着这一帧拉了多满走；松手、拉到一半被松掉（上面的 `cancel`）时就不画了。
                renderer.set_charge(self.bow.draw());

                // 跟着玩家加载、卸载区块（物理跑完以后，用玩家这一帧的新位置）。
                load_chunks(
                    &mut self.world,
                    &mut self.loader,
                    &self.workers,
                    renderer,
                    &self.heartbeat,
                    &load_centers(self.player.chunk(), &others),
                );
                // 只画自己周围的区块（主机还给别人加载着，那些不画，M11c）。
                renderer.set_draw_area(self.player.chunk(), self.loader.mesh_limit());
                // 这一帧改了的方块：每个区块重建一次网格，画之前做完。
                remesh_dirty(&mut self.world, renderer, &self.heartbeat);
                // 相机放在上一步和这一步之间（按 alpha 插值），画面才平滑。
                // 第三人称时画面从眼睛后面看过来，身后有墙就拉近（瞄准还是从眼睛，见 camera.rs）。
                let alpha = self.timestep.alpha();
                self.camera
                    .set_position(self.player.interpolated_eye(alpha));
                self.camera
                    .set_view(self.view, |pos| self.world.is_solid(pos));
                // 听声音的人在眼睛那里（第三人称也是），朝着视角的方向。
                self.audio
                    .set_listener(self.camera.position(), self.camera.yaw());
                // 箭和怪物拼进同一个顶点数组，一次画完。加入的一方自己的 `Mobs` 不走、是空的，
                // 画的是主机发来的怪物（M11c，`now − 0.1 秒` 那一刻，和别人同一个时刻）。
                let mut entities = self.mobs.vertices(alpha);
                self.session.mob_vertices(now, &mut entities);
                self.arrows.vertices(alpha, &mut entities);
                self.their_arrows.vertices(alpha, &mut entities);
                // 联机：把别人也画进同一个顶点数组（他们的样子在这一帧开头收的）。
                self.session.figures(now, &mut entities);
                let held = held(self.weapon, &self.sword, &self.bow);
                // 自己的外套：按自己的编号（一个人玩时是 0 号的芥末黄）。
                let jacket = self.session.jacket();
                match self.view {
                    // 第一人称：右下角拿着武器的手，跟着这一帧的相机（插值以后的位置）走。
                    View::First => {
                        renderer.set_hand(&model::hand_vertices(
                            self.camera.to_world(),
                            held,
                            jacket,
                        ));
                    }
                    // 第三人称：整个人和怪物一起画在世界里，右下角什么也不画。
                    View::Third => {
                        let figure = model::Figure {
                            feet: self.player.interpolated_feet(alpha),
                            yaw: self.camera.yaw(),
                            pitch: self.camera.pitch(),
                            swing: {
                                let body = self.player.body();
                                model::limb_swing(body.walked(), body.horizontal_step())
                            },
                            held,
                            camera_back: self.camera.back(),
                            jacket,
                        };
                        model::figure_vertices(&figure, &mut entities);
                        renderer.set_hand(&[]);
                    }
                }
                renderer.set_mobs(&entities);
                // 相机动了，准星对着的方块可能也变了：每帧重新做一次射线拾取。
                let hit =
                    player::target(&self.world, self.camera.position(), self.camera.forward());
                renderer.set_selection(hit.map(|hit| hit.block));
                // 第三人称不画准星（准星总在人的后脑勺上），选中框照样画。
                renderer.set_crosshair(self.view.shows_crosshair());

                // 画完一帧马上请求下一帧，这就是"连续渲染"。开着 VSync 时帧率被限制在屏幕刷新率。
                // 窗口看不见时 render 返回 false，这时先停下，等 `Resized` 或 `Occluded(false)`
                // 事件把它重新唤醒，
                // 免得在没有画面可交的情况下空转、占满 CPU。
                let keep_going = renderer.render(&self.camera, &self.debug, &self.heartbeat);
                // 这一帧处理完了：记一次心跳，并告诉看门狗渲染是继续还是暂停。
                self.heartbeat.set_rendering(keep_going);
                self.heartbeat.beat();
                self.heartbeat.enter(Stage::Waiting);
                if keep_going {
                    renderer.window().request_redraw();
                }
            }
            _ => {}
        }
    }

    /// 一批事件处理完、要睡觉之前。渲染在跑时什么都不用做：每帧都会收消息、`step`。
    /// 窗口看不见、渲染停了的时候，联机还得接着收发（见 `Session::idle`）：收消息、改方块
    /// （网格等窗口重新可见时再重建）、到时候自动存档，再定个闹钟，到时候醒来再收发一次。
    /// 一个人玩就一直睡到有事件来。
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let paused = self.renderer.is_some() && !self.heartbeat.snapshot().rendering;
        let wake = if paused {
            idle_turn(
                &mut self.session,
                &mut self.world,
                &mut self.audio,
                self.autosave.as_mut(),
                Instant::now(),
            )
        } else {
            None
        };
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    /// 设备事件：直接来自鼠标、键盘等硬件，不经过窗口。
    ///
    /// 转视角用这里的原始鼠标位移，而不是光标位置（`CursorMoved`）：
    /// X11 只能用 Confined 锁定，光标碰到窗口边缘就停住了，用光标位置会转不动。
    /// 收到位移就立刻转，不等下一帧，这样视角最跟手。
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.cursor_grabbed
        {
            self.camera.rotate(dx as f32, dy as f32);
        }
    }
}

/// 窗口看不见、渲染停了的时候醒来一次（见 `about_to_wait`）：收消息、改方块，
/// 返回下一次什么时候再醒（见 `Session::idle`）。
///
/// 自动存档也要在这里看一眼（M12b）：主机最小化了，别人还在挖、在盖，改动照样进世界，
/// 不存的话这时候断电、程序被杀掉，最小化以后的改动就全丢了。
fn idle_turn(
    session: &mut Session,
    world: &mut World,
    audio: &mut Audio,
    autosave: Option<&mut Autosave>,
    now: Instant,
) -> Option<Instant> {
    receive(session, world, audio);
    if let Some(autosave) = autosave {
        autosave.tick(world, now);
    }
    session.idle(now)
}

/// 给每个有网格的区块生成网格并上传到 GPU，日志里记下花了多久。
fn upload_meshes(world: &World, renderer: &mut Renderer) {
    let start = Instant::now();
    let vertices: usize = world
        .meshed_chunks()
        .map(|pos| upload_mesh(world, renderer, pos))
        .sum();
    log::info!(
        "Meshes: {} chunks, {vertices} vertices, {} triangles in {} ms",
        world.meshed_count(),
        renderer.triangle_count(),
        start.elapsed().as_millis()
    );
}

/// 怪物要追的人（M11c）：我自己，和别人最新报来的样子（只有主机有别人，见 `Session::remote_players`）。
fn targets(me: Target, others: &[(u8, PlayerState)]) -> Vec<Target> {
    let others = others.iter().map(|&(id, state)| Target {
        id,
        feet: state.feet,
        alive: state.alive,
        vulnerable: state.vulnerable,
    });
    std::iter::once(me).chain(others).collect()
}

/// 主机：加入的人说"我打中了几号"（谁说的, 说了什么），按收到的先后检查、算数（`Mobs::struck_by`）。
/// 剑看他最新报来的眼睛（`others` 里他的脚上面的眼睛）；还没报过样子的不知道在哪，剑不算。
/// 不算的记一行日志。
fn apply_strikes(mobs: &mut Mobs, strikes: Vec<(u8, Strike)>, others: &[(u8, PlayerState)]) {
    for (by, strike) in strikes {
        let eye = others
            .iter()
            .find(|&&(id, _)| id == by)
            .map(|(_, state)| player::eye_above_feet(state.feet));
        if !mobs.struck_by(by, eye, strike) {
            log::info!("Ignored a hit from player {by} on mob {}", strike.id);
        }
    }
}

/// 以谁为中心加载区块（M11c）：我脚下的区块，和别人最新报来的脚下的区块（只有主机有别人）。
/// 怪物在加入的人身边也要能走路、站在地上。
fn load_centers(mine: IVec2, others: &[(u8, PlayerState)]) -> Vec<IVec2> {
    let others = others.iter().map(|(_, state)| chunk_containing(state.feet));
    std::iter::once(mine).chain(others).collect()
}

/// 以 `centers`（玩家脚下的区块；主机还有每个加入的人脚下的）为中心加载、卸载区块
/// （规则见 `world::loader`）。
/// 生成数据、建网格这些慢的活在工作线程上做，主线程每帧只做三件快的事，顺序不能换：
/// 1. 卸载远处的区块，删掉它们的网格（释放显存）。先做这个，下面收结果时用的就是新的范围。
/// 2. 收工作线程送回的结果，交给 `loader` 检查：数据放进世界，网格上传。
///    这一帧最多上传 `MESHES_PER_FRAME` 个，剩下的留在队列里下一帧再收。
/// 3. 发新的请求。放在收结果之后：刚收到的数据，这一帧就能发建网格的请求。
///
/// 这期间 `heartbeat` 的阶段是 `Load`，卡在这里时看门狗的日志能看出来。
/// 写成自由函数：`renderer` 借用着 `self.renderer` 时，只能分别借用别的字段。
fn load_chunks(
    world: &mut World,
    loader: &mut Loader,
    workers: &Workers<Job, JobResult>,
    renderer: &mut Renderer,
    heartbeat: &Heartbeat,
    centers: &[IVec2],
) {
    heartbeat.enter(Stage::Load);
    let start = Instant::now();

    let unloaded = loader.unload(world, centers);
    for &pos in &unloaded {
        renderer.remove_chunk_mesh(pos);
    }

    let (mut uploaded, mut stored, mut stale) = (0, 0, 0);
    while uploaded < MESHES_PER_FRAME
        && let Some(result) = workers.try_recv()
    {
        match loader.receive(world, centers, result) {
            Received::Mesh {
                pos,
                vertices,
                indices,
            } => {
                renderer.set_chunk_mesh(pos, &vertices, &indices);
                uploaded += 1;
            }
            Received::Data => stored += 1,
            Received::Stale(pos) => {
                stale += 1;
                log::trace!("Dropped a stale result for chunk {pos}");
            }
        }
    }

    for job in loader.requests(world, centers) {
        workers.send(job);
    }

    if uploaded + stored + stale + unloaded.len() > 0 {
        log::debug!(
            "Uploaded {uploaded} meshes, stored {stored} chunks, dropped {stale} stale results, unloaded {}, {} in flight in {:.2} ms",
            unloaded.len(),
            loader.in_flight(),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    heartbeat.enter(Stage::Update);
}

/// 生成区块 `pos` 的网格并上传到 GPU，替换掉旧的。返回顶点数。
fn upload_mesh(world: &World, renderer: &mut Renderer, pos: IVec2) -> usize {
    let (vertices, indices) = world
        .mesh(pos)
        .expect("only chunks that have a mesh are uploaded");
    renderer.set_chunk_mesh(pos, &vertices, &indices);
    vertices.len()
}

/// 这一帧改了方块、还有网格的区块（`World::take_dirty`），在主线程上每个重建一次网格并上传：
/// 一帧里改很多格也只重建一次，画之前做完。重建期间 `heartbeat` 的阶段是 `Remesh`，
/// 卡在这里时看门狗的日志能看出来。
fn remesh_dirty(world: &mut World, renderer: &mut Renderer, heartbeat: &Heartbeat) {
    let chunks = world.take_dirty();
    if chunks.is_empty() {
        return;
    }
    let start = Instant::now();
    heartbeat.enter(Stage::Remesh);
    for &pos in &chunks {
        upload_mesh(world, renderer, pos);
    }
    heartbeat.enter(Stage::Update);
    log::debug!(
        "Remeshed {} chunks in {:.2} ms",
        chunks.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );
}

/// 我想改这些方块（挖、放、我这边的火药桶炸了）。我说了算（一个人玩、主机）就马上改进世界、
/// 告诉大家；加入的一方请主机改，主机改了以后从 `receive` 送回来再改（见 net/mod.rs"方块"）。
///
/// 和 `load_chunks` 一样写成自由函数：`window_event` 里 `renderer` 借着 `self.renderer`，
/// 不能再借整个 `self`，只能分别借用要用的字段。
fn change_blocks(session: &Session, world: &mut World, audio: &mut Audio, edits: Edits) {
    if let Some(edits) = session.propose(edits) {
        session.share(&apply_edits(world, audio, edits));
    }
}

/// 收网络上来的消息（不等）。要改的方块（主机收到的请求、加入的一方收到的决定）马上改进世界；
/// 主机改完再告诉大家。
fn receive(session: &mut Session, world: &mut World, audio: &mut Audio) {
    for edits in session.poll(world) {
        session.share(&apply_edits(world, audio, edits));
    }
}

/// 把 `edits` 改进世界：每一格 `set_block`（网格要重建的区块世界记着，这一帧画之前重建）。
/// 一格一格挖的、放的（`noisy`）在那一格出声、写一行日志；一下子改很多格的写一行总数。
/// 返回真的变了的格子：主机 `share` 的就是它们（本来就是这个方块的，不用告诉别人）。
fn apply_edits(world: &mut World, audio: &mut Audio, mut edits: Edits) -> Edits {
    edits.changes.retain(|change| {
        let Some(edited) = world.set_block(change.pos, change.block) else {
            return false;
        };
        if edits.noisy {
            // 挖掉的是什么方块，决定是什么声音：草、石头、木头不一样。
            if let Some(sound) = sound::edit_sound(edited.old, change.block) {
                audio.play_at(sound, block_center(change.pos));
            }
            match (change.block, edited.old) {
                (Block::Air, Some(old)) => log::info!("Dug {old:?} at {}", change.pos),
                (Block::Air, None) => log::info!("Dug an unloaded block at {}", change.pos),
                (block, _) => log::info!("Placed {block:?} at {}", change.pos),
            }
        }
        true
    });
    if !edits.noisy && !edits.changes.is_empty() {
        log::info!("Changed {} blocks at once", edits.changes.len());
    }
    edits
}

/// 火药桶在 `center` 爆炸：半径 `BLAST_RADIUS` 以内的方块变成空气（见 `World::blast`），
/// 不出挖方块的声音（"轰"是另外放的）。炸掉几格，改进世界时（`apply_edits`）记日志。
fn blast_edits(world: &World, center: Vec3) -> Edits {
    log::info!(
        "Explosion at ({:.1}, {:.1}, {:.1})",
        center.x,
        center.y,
        center.z
    );
    Edits::quiet(
        world
            .blast(center, combat::BLAST_RADIUS)
            .into_iter()
            .map(|pos| BlockChange {
                pos,
                block: Block::Air,
            })
            .collect(),
    )
}

/// 手里拿着什么、挥到哪儿或者拉了多少：画自己的手、自己的人形，和报给别人都用它。
fn held(weapon: Weapon, sword: &Sword, bow: &Bow) -> model::Held {
    match weapon {
        Weapon::Sword => model::Held::Sword(sword.progress()),
        Weapon::Bow => model::Held::Bow(bow.draw()),
    }
}

/// 剑砍中了（怪物或者人）响哪个声音：平常是"啪"；这一下是跳劈（M14b，往下落的时候挥的）时
/// 是更脆、更响的"咔啪"，并记一行日志。
fn sword_hit_sound(sword: &Sword) -> Sound {
    if sword.falling() {
        log::info!("Critical hit");
        Sound::Crit
    } else {
        Sound::Hit
    }
}

/// 方块 `pos` 的中心（挖、放方块的声音从这里发出来）。
fn block_center(pos: IVec3) -> Vec3 {
    pos.as_vec3() + Vec3::splat(0.5)
}

/// 玩家这一步走过多少、在不在地上（判断要不要响脚步，见 `sound::footstep`）。
fn stride(player: &Player) -> Stride {
    Stride {
        walked: player.body().walked(),
        on_ground: player.body().on_ground(),
    }
}

/// 现在能不能拉弓：拿着弓、鼠标锁着、活着。不能的时候，拉到一半的弓松掉、松开左键也不射
/// （死了、按 Esc、窗口失去焦点、按 Q 换武器都归这一条管）。
fn can_draw(weapon: Weapon, cursor_grabbed: bool, health: &Health) -> bool {
    weapon == Weapon::Bow && cursor_grabbed && !health.is_dead()
}

/// 这一帧的物理跑完后，生命值和之前比有什么变化，写进日志：掉血、死了。
/// 回血一点一点地加，太频繁，不记。复活是点击触发的，在 `MouseInput` 那里记。
fn log_health_change(before: &Health, now: &Health) {
    if now.points() < before.points() {
        log::info!(
            "Took {} damage, health {}/{MAX_HEALTH}",
            before.points() - now.points(),
            now.points()
        );
    }
    // 复活不在物理循环里发生（是点击触发的，见 `MouseInput`），那里自己打日志。
    if !before.is_dead() && now.is_dead() {
        log::info!("Player died");
    }
}

/// 切换一个调试开关，并在日志里打出新状态。
fn toggle(flag: &mut bool, name: &str) {
    *flag = !*flag;
    log::info!("{name}: {flag}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::model::Held;
    use crate::mobs::{Hit, MobKind};

    /// 一个别人报来的样子：脚在 `feet`。
    fn reported(feet: Vec3, alive: bool, vulnerable: bool) -> PlayerState {
        PlayerState {
            feet,
            yaw: 0.0,
            pitch: 0.0,
            walked: 0.0,
            held: Held::Sword(None),
            alive,
            vulnerable,
            on_ground: true,
            health: MAX_HEALTH,
        }
    }

    /// 主机检查别人的剑，用的是他最新报来的眼睛（M11d）。
    /// 存档里的改动先放进世界，再算出生点（M12b）：存档在出生点那一列盖了两格木板，人站在木板上面。
    #[test]
    fn saved_edits_are_in_the_world_before_the_spawn() {
        let map = crate::maps::Map::new(
            "test",
            "Test",
            "A test map.",
            1,
            glam::IVec2::ZERO,
            crate::maps::Monsters::none(),
            crate::maps::Builder::new(1, crate::maps::Terrain::Flat { height: 60 }),
        );
        let pillar = [61, 62].map(|y| BlockChange {
            pos: IVec3::new(0, y, 0),
            block: Block::Planks,
        });
        let world = start_world(Arc::new(map), pillar.to_vec());
        assert_eq!(player::arrive(&world, 0).feet().y, 63.0);
    }

    /// 存档里落在硬石上的改动（比如地图新的样子在那里盖了墙）不算数。
    #[test]
    fn saved_edits_on_hardstone_are_ignored() {
        let arena = Arc::new((crate::maps::find("arena").unwrap().build)());
        let wall = IVec3::new(25, 62, 0);
        let world = start_world(
            arena,
            vec![BlockChange {
                pos: wall,
                block: Block::Air,
            }],
        );
        assert_eq!(world.block(wall), Some(Block::Hardstone));
    }

    /// 窗口看不见时（主机最小化了，别人还在盖房子）也照样每 30 秒存档（M12b）。
    #[test]
    fn autosave_runs_while_the_window_is_hidden() {
        let dir = std::env::temp_dir().join(format!("mycraft-app-idle-{}", std::process::id()));
        let saves = crate::save::Saves::new(dir.clone());
        let map = Arc::new(crate::maps::Map::new(
            "test",
            "Test",
            "A test map.",
            1,
            glam::IVec2::ZERO,
            crate::maps::Monsters::none(),
            crate::maps::Builder::new(1, crate::maps::Terrain::Flat { height: 60 }),
        ));
        let mut world = start_world(Arc::clone(&map), Vec::new());
        let start = Instant::now();
        let mut autosave = Autosave::new(saves.clone(), &world, start);
        // 别人挖了一格（主机收到以后改进了世界）。
        world.set_block(IVec3::new(0, 60, 0), Block::Air);
        let mut session = Session::alone(map);
        idle_turn(
            &mut session,
            &mut world,
            &mut Audio::default(),
            Some(&mut autosave),
            start + crate::save::AUTOSAVE_EVERY,
        );
        // 写文件在后台线程上：等它写完（最多 5 秒）。
        let waited = Instant::now();
        while !saves.exists("test") && waited.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let saved = saves.exists("test");
        drop(autosave);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(saved, "no save was written while the window was hidden");
    }

    /// 标题上写着地图的名字。
    #[test]
    fn the_title_names_the_map() {
        let arena = (crate::maps::find("arena").unwrap().build)();
        assert_eq!(window_title(&arena), "mycraft · Arena");
    }

    #[test]
    fn strikes_are_checked_from_the_striker_s_latest_eye() {
        let mut mobs = Mobs::new(1, crate::maps::Monsters::hills());
        mobs.add(MobKind::Mudling, Vec3::new(3.0, 64.0, 0.5));
        mobs.add(MobKind::Mudling, Vec3::new(-3.0, 64.0, 0.5));
        // 1 号站在第一只旁边；3 号离两只都有 40 多格；2 号还没报过样子，不知道在哪。
        let others = [
            (1, reported(Vec3::new(1.0, 64.0, 0.5), true, true)),
            (3, reported(Vec3::new(40.0, 64.0, 0.5), true, true)),
        ];
        let sword = |id| Strike {
            id,
            hit: Hit::Sword { crit: false },
            dir: Vec3::X,
        };
        apply_strikes(
            &mut mobs,
            vec![(1, sword(0)), (2, sword(1)), (3, sword(1))],
            &others,
        );
        let red: Vec<bool> = mobs.frame(Vec::new()).mobs.iter().map(|m| m.red).collect();
        assert_eq!(red, [true, false]);
    }

    #[test]
    fn mobs_chase_me_and_everyone_who_reported() {
        let me = Target {
            id: 0,
            feet: Vec3::new(1.0, 70.0, 1.0),
            alive: true,
            vulnerable: true,
        };
        let others = [
            (1, reported(Vec3::new(40.0, 65.0, 2.0), true, true)),
            (3, reported(Vec3::new(-9.0, 80.0, 5.0), false, false)),
        ];
        let got = targets(me, &others);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].id, 0);
        assert_eq!(
            (got[1].id, got[1].feet, got[1].alive, got[1].vulnerable),
            (1, Vec3::new(40.0, 65.0, 2.0), true, true)
        );
        assert_eq!(
            (got[2].id, got[2].feet, got[2].alive, got[2].vulnerable),
            (3, Vec3::new(-9.0, 80.0, 5.0), false, false)
        );
    }

    #[test]
    fn chunks_load_around_me_and_everyone_who_reported() {
        let others = [
            (1, reported(Vec3::new(40.0, 65.0, -2.0), true, true)),
            (2, reported(Vec3::new(-0.5, 65.0, 300.0), false, false)),
        ];
        assert_eq!(
            load_centers(IVec2::new(0, 0), &others),
            [IVec2::new(0, 0), IVec2::new(2, -1), IVec2::new(-1, 18)]
        );
        assert_eq!(load_centers(IVec2::new(5, 6), &[]), [IVec2::new(5, 6)]);
    }
}
