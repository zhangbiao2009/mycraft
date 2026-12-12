//! 窗口和事件分发。
//!
//! winit 0.30 通过 `ApplicationHandler` trait 把事件交给 `Launcher`（launch.rs）：事件循环每拿到一个事件，
//! `Launcher` 就转给这里对应的方法。窗口和渲染器在 `resumed` 里创建（`launch::open_window`），因为有些平台（如 Android）
//! 只有在应用进入"可见"状态之后，才允许创建窗口和图形 surface；开好了交给 `show`。从选地图的画面过来时（M12c），
//! 窗口和渲染器已经有了，也由 `Launcher` 交给 `show`。

use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};

use crate::arrows::Arrows;
use crate::camera::{Camera, View};
use crate::combat::{self, Bow, Flash, Sword, Weapon};
use crate::debug::{DebugSettings, FrameStats};
use crate::goal::Rounds;
use crate::input::MoveKeys;
use crate::maps::Map;
use crate::mobs::Mobs;
use crate::net::Session;
use crate::player::{self, Player};
use crate::renderer::Renderer;
use crate::save::{Autosave, Opened};
use crate::sound::Audio;
use crate::timestep::FixedTimestep;
use crate::watchdog::Heartbeat;
use crate::workers::{Workers, worker_count};
use crate::world::block::Block;
use crate::world::chunk::chunk_containing;
use crate::world::loader::{IN_FLIGHT_PER_WORKER, Job, JobResult, Loader, run_job};
use crate::world::{BlockChange, Land, RENDER_DISTANCE, World};

mod chunks;
mod edits;
mod frame;
mod input;

use chunks::upload_meshes;
use edits::receive;

pub const WINDOW_TITLE: &str = "mycraft";

/// 开局的世界：以地面的出生点为中心把区块一次加载齐（见 `World::generate`），
/// 再放进存档里的改动（M12b）。改不了的（落在硬石上的、高度超出范围的）不算数。
fn start_world(land: Arc<Land>, saved: Vec<BlockChange>) -> World {
    let spawn = land.spawn;
    let start_chunk = chunk_containing(Vec3::new(spawn.x as f32, 0.0, spawn.y as f32));
    let mut world = World::generate(land, start_chunk, RENDER_DISTANCE);
    for change in saved {
        world.set_block(change.pos, change.block);
    }
    world
}

/// 窗口标题的前一半："mycraft · Arena"，一眼看出在玩哪张地图（M12a）；后面跟着帧率那些。
fn window_title(map: &Map) -> String {
    format!("{WINDOW_TITLE} · {}", map.name)
}

/// 相机起始时略微低头，能看到前方几格的地面。朝哪个方向由自己的出生位置定（M13，`player::spot`）。
const START_PITCH: f32 = -20f32.to_radians();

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
    /// 一局一局（M12d，见 goal.rs）：地图有目标、并且怪物归我算（一个人玩、主机）时才真有一局，
    /// 第一帧才开始（见 app/frame.rs 的 `network`）；加入的人没有，进度从主机那里收（`Session::goal`）。
    rounds: Rounds,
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
        let mut world = start_world(Arc::clone(&map.land), saved.unwrap_or_default());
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
        let autosave =
            saves.map(|saves| Autosave::new(saves, Arc::clone(&map), &world, Instant::now()));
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
        let mobs = Mobs::new(map.land.seed as u64, map.monsters.clone());
        let rounds = Rounds::new(map.goal);
        App {
            renderer: None,
            camera: Camera::new(player.eye(), start_yaw, START_PITCH),
            world,
            loader: Loader::new(RENDER_DISTANCE, IN_FLIGHT_PER_WORKER * workers.count()),
            workers,
            player,
            mobs,
            kills: 0,
            rounds,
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

    /// 开始画：把网格都传到 GPU 上，标题栏写上地图的名字，然后开始连续渲染。
    /// 窗口可能是 `Launcher::resumed` 刚开的，也可能是选地图的画面用过的（M12c，都见 launch.rs）。
    pub fn show(&mut self, mut renderer: Renderer) {
        upload_meshes(&self.world, &mut renderer);
        let title = window_title(self.session.map());
        self.heartbeat
            .calling_window_system(|| renderer.window().set_title(&title));
        // 请求第一帧，启动连续渲染（每帧画完再请求下一帧，见 app/frame.rs 的 `render_and_beat`）。
        renderer.window().request_redraw();
        self.renderer = Some(renderer);
        // 从现在开始计时：上面创建 GPU 设备、编译管线、生成世界要花不少时间，不能算进第一帧的帧时间，
        // 否则标题栏的第一次统计会显示偏低的 FPS。
        self.last_frame = Instant::now();
        // 渲染循环从这里开始：算一次心跳。
        self.heartbeat.resume();
    }

    /// 窗口开了没有（`show` 过没有）。没开时 `Launcher` 在 `resumed` 里开（见 launch.rs）。
    pub fn is_shown(&self) -> bool {
        self.renderer.is_some()
    }

    /// 窗口送来的事件（`Launcher` 转过来的，见 launch.rs）。窗口还没开（没有渲染器）时不处理。
    ///
    /// 处理事件要一边改 `self` 上的游戏状态，一边用渲染器（拿窗口、画一帧），而渲染器是 `self` 的一个字段：
    /// Rust 不允许同时可变地借整个 `self` 和它的一个字段。所以先把渲染器从 `self.renderer` 里拿出来
    /// （`take`，这时那里是 `None`），处理完再放回去；处理事件的代码就能写成 `App` 的方法，渲染器当参数传进去。
    /// 放回去只在这一处：`dispatch` 里中途 `return` 也丢不了渲染器（丢了的话 `is_shown` 以为窗口没开，
    /// `Launcher` 会再开一个）。
    pub fn window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let Some(mut renderer) = self.renderer.take() else {
            return;
        };
        self.dispatch(&mut renderer, event_loop, event);
        self.renderer = Some(renderer);
    }

    /// 按事件分给各自的方法：键盘、鼠标、焦点在 app/input.rs，画一帧在 app/frame.rs。
    fn dispatch(
        &mut self,
        renderer: &mut Renderer,
        event_loop: &ActiveEventLoop,
        event: WindowEvent,
    ) {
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
            } if !self.cursor_grabbed => self.grab_on_click(renderer),
            // 锁定以后，拿着剑时左键挥剑：对着近处的怪物就砍它，否则挖掉准星对着的方块；
            // 拿着弓时左键按下开始拉弓（松开才射，见下面的 `Released`），不挖、不砍。
            // 右键（拿什么都一样）在准星对着的方块被瞄准的那个面外面放一个方块。
            // 死了的时候不能砍、不能挖也不能放：死亡画面上点左键是复活（死了 1 秒以后才算）。
            // 没锁定时的第一下点击走上面那个分支，只锁定鼠标，不会顺便复活。
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } if self.cursor_grabbed => self.press_button(button),
            // 松开左键：沿视线射出一支箭（只点了一下也射）；没在拉弓时 `release` 返回 `None`，不射。
            // 拉到一半时死了、按了 Esc、窗口失去焦点、按 Q 换了武器，就不能再拉弓了（`can_draw`）：
            // 这一下松开不射，弓在下一帧松掉。
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if combat::can_draw(self.weapon, self.cursor_grabbed, self.player.health()) => {
                self.release_left()
            }
            // 按住一个键时系统会不停地发"自动重复"事件。移动只关心按下和松开，
            // 调试开关按一次只切换一次，所以都忽略重复事件。
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                self.press_key(renderer, event)
            }
            // 窗口失去焦点（Alt+Tab 切走等）：释放鼠标，并清空按键状态。
            // 失去焦点以后收不到按键松开的事件，不清空的话玩家会一直走下去。
            WindowEvent::Focused(false) => self.lose_focus(renderer),
            WindowEvent::RedrawRequested => self.frame(renderer),
            _ => {}
        }
    }

    /// 一批事件处理完、要睡觉之前。渲染在跑时什么都不用做：每帧都会收消息、`step`。
    /// 窗口看不见、渲染停了的时候，联机还得接着收发（见 `Session::idle`）：收消息、改方块
    /// （网格等窗口重新可见时再重建）、到时候自动存档，再定个闹钟，到时候醒来再收发一次。
    /// 一个人玩就一直睡到有事件来。
    pub fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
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
    pub fn device_event(&mut self, event: DeviceEvent) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Held;
    use crate::health::MAX_HEALTH;
    use crate::player::PlayerState;
    use glam::IVec3;

    /// 一个别人报来的样子：脚在 `feet`（这里和 frame.rs、chunks.rs 的测试都用）。
    pub(super) fn reported(feet: Vec3, alive: bool, vulnerable: bool) -> PlayerState {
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

    /// 存档里的改动先放进世界，再算出生点（M12b）：存档在出生点那一列盖了两格木板，人站在木板上面。
    #[test]
    fn saved_edits_are_in_the_world_before_the_spawn() {
        let map = crate::maps::test_map(
            crate::maps::Builder::new(1, crate::world::Terrain::Flat { height: 60 }),
            glam::IVec2::ZERO,
        );
        let pillar = [61, 62].map(|y| BlockChange {
            pos: IVec3::new(0, y, 0),
            block: Block::Planks,
        });
        let world = start_world(map.land, pillar.to_vec());
        assert_eq!(player::arrive(&world, 0).feet().y, 63.0);
    }

    /// 存档里落在硬石上的改动（比如地图新的样子在那里盖了墙）不算数。
    #[test]
    fn saved_edits_on_hardstone_are_ignored() {
        let arena = (crate::maps::find("arena").unwrap().build)();
        let wall = IVec3::new(25, 62, 0);
        let world = start_world(
            arena.land,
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
        let map = Arc::new(crate::maps::test_map(
            crate::maps::Builder::new(1, crate::world::Terrain::Flat { height: 60 }),
            glam::IVec2::ZERO,
        ));
        let mut world = start_world(Arc::clone(&map.land), Vec::new());
        let start = Instant::now();
        let mut autosave = Autosave::new(saves.clone(), Arc::clone(&map), &world, start);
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
}
