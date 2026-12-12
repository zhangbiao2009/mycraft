//! 看门狗：主线程卡住时，别让它把整个桌面一起锁死。
//!
//! 为什么主线程卡住会锁死整个桌面：在 X11 上，游戏锁鼠标用的是"指针抓取"（XGrabPointer）。
//! 抓着的时候，所有鼠标事件都只发给游戏，光标出不了窗口；桌面（gnome-shell）想弹出
//! Alt+Tab 切换器、活动视图、关机对话框，都要先抓住鼠标，抓不到就打不开。平时按 Esc
//! 就能放开，但 Esc 是游戏的主线程处理的：主线程卡住了，就没人放开鼠标。
//!
//! 进程结束时，X 服务器会收回这个进程的所有抓取。所以办法是另开一个线程盯着主线程：
//!
//! ```text
//!   主线程（事件循环）                       看门狗线程（每 0.25 秒看一眼）
//!   ──────────────────                       ─────────────────────────────
//!   enter(Game)                              snapshot()：离上次心跳多久？
//!   enter(Acquire)    ── 写进原子变量 ──→     现在在哪一步？鼠标锁着吗？
//!   enter(Present)                              │
//!   beat()   ← 每画完一帧                       ▼
//!   enter(Waiting)                           check()：锁着鼠标、3 秒没心跳
//!                                                → 写日志、落盘、abort
//! ```

use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// 锁着鼠标时，多久没有心跳就结束进程。正常一帧只要十几毫秒，3 秒已经是卡死了。
pub const ABORT_AFTER: Duration = Duration::from_secs(3);
/// 没锁鼠标、渲染在跑时，多久没有心跳就写一条警告。这时桌面还能用，所以只记录、不退出。
pub const WARN_AFTER: Duration = Duration::from_secs(10);
/// 结束进程前，最多花多久写最后一条记录。写不完也照样结束：放开鼠标比留下记录更要紧。
pub const RECORD_TIMEOUT: Duration = Duration::from_secs(1);
/// 看门狗多久检查一次。
pub const CHECK_INTERVAL: Duration = Duration::from_millis(250);

/// 主线程现在在做哪一步。卡住时日志里写的就是这个，用来找出到底卡在哪。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// 在 winit 的事件循环里等下一个事件，也包括 winit 自己和窗口系统打交道的时间。
    Waiting,
    /// 走一步游戏：收网络消息、物理、怪物、相机、拼这一帧要画的东西（见 app/frame.rs）。
    /// 区块加载（`Load`）、重建网格（`Remesh`）做完也回到这一步。
    Game,
    /// 窗口大小或 VSync 变了，重新配置 surface。
    Configure,
    /// 向显卡驱动要一张交换链纹理来画。
    Acquire,
    /// 录制绘制命令并提交给 GPU。
    Draw,
    /// 把画好的一帧交给窗口系统显示。
    Present,
    /// 挖、放方块以后重建网格。
    Remesh,
    /// 按玩家的位置加载、卸载区块：收工作线程送回的区块、上传网格、发新请求、卸载远处的区块。
    Load,
    /// 调用窗口系统：改标题、锁定或放开鼠标。这几步要和 X 服务器来回通信，服务器不回话就会卡住。
    WindowSystem,
    /// 调试版按 F12 故意卡住，用来检查看门狗。
    SimulatedHang,
}

impl Stage {
    /// 所有阶段，下标就是 `stage as u8` 的值：原子变量里存的是这个数，读回来时用它查表。
    pub const ALL: [Stage; 10] = [
        Stage::Waiting,
        Stage::Game,
        Stage::Configure,
        Stage::Acquire,
        Stage::Draw,
        Stage::Present,
        Stage::Remesh,
        Stage::Load,
        Stage::WindowSystem,
        Stage::SimulatedHang,
    ];

    /// 写进日志的说法。
    pub fn describe(self) -> &'static str {
        match self {
            Stage::Waiting => "waiting for window events",
            Stage::Game => "running the game step (network, physics, mobs, camera, scene)",
            Stage::Configure => "reconfiguring the surface",
            Stage::Acquire => "acquiring a swapchain texture",
            Stage::Draw => "recording and submitting draw commands",
            Stage::Present => "presenting the frame",
            Stage::Remesh => "remeshing after a block edit",
            Stage::Load => {
                "receiving chunks from the workers, uploading meshes, sending requests and unloading far chunks"
            }
            Stage::WindowSystem => "calling the window system (title or mouse grab)",
            Stage::SimulatedHang => "simulated hang (F12)",
        }
    }
}

/// 主线程写、看门狗线程读的状态。
///
/// 两个线程同时读写同一块内存，普通变量不行（Rust 编译器也不允许）；加锁又要主线程每帧
/// 拿好几次锁。原子变量（atomic）的每次读写本身就不可分割：另一个线程要么读到旧值、
/// 要么读到新值，不会读到写了一半的值，也不用锁。
///
/// 内存顺序大多用 `Relaxed`：它只保证每个变量自己的读写是原子的，不保证几个变量之间谁先谁后。
/// 看门狗只要"大概最新"的值，晚 0.25 秒看到也没关系。只有一处例外：锁鼠标时先记心跳、
/// 再改 grabbed，看门狗必须按这个先后看到，所以那一对用 `Release` / `Acquire`（见 `set_grabbed`）。
pub struct Heartbeat {
    /// 计时的起点。`Instant` 放不进原子变量，所以心跳存成"从起点算起过了多少毫秒"。
    start: Instant,
    last_beat_ms: AtomicU64,
    stage: AtomicU8,
    grabbed: AtomicBool,
    rendering: AtomicBool,
}

impl Default for Heartbeat {
    /// 刚创建时算一次心跳：在等事件，鼠标没锁，还没开始渲染。
    fn default() -> Self {
        Heartbeat {
            start: Instant::now(),
            last_beat_ms: AtomicU64::new(0),
            stage: AtomicU8::new(Stage::Waiting as u8),
            grabbed: AtomicBool::new(false),
            rendering: AtomicBool::new(false),
        }
    }
}

impl Heartbeat {
    /// 主线程进入了 `stage` 这一步。
    pub fn enter(&self, stage: Stage) {
        self.stage.store(stage as u8, Ordering::Relaxed);
    }

    /// 主线程完成了一帧（或者别的证明它还活着的事）：重新开始计时。
    pub fn beat(&self) {
        let now_ms = self.start.elapsed().as_millis() as u64;
        self.last_beat_ms.store(now_ms, Ordering::Relaxed);
    }

    /// 渲染从暂停中恢复（窗口重新可见、改了大小）。暂停期间本来就没有心跳，
    /// 恢复时要算一次，否则看门狗会马上以为"已经很久没心跳了"。
    pub fn resume(&self) {
        self.set_rendering(true);
        self.beat();
    }

    /// 鼠标是不是锁在游戏窗口里。
    ///
    /// 只在主线程处理锁定、放开鼠标的事件时调用，所以也算一次心跳：主线程显然还活着。
    /// 否则从一次没锁鼠标的长卡顿里恢复时，先锁上鼠标、下一帧还没画完，看门狗看到的是
    /// "锁着鼠标、很久没心跳"，会把刚恢复的游戏结束掉。
    pub fn set_grabbed(&self, grabbed: bool) {
        self.beat();
        // Release：保证看门狗读到这个新值时，也一定能读到上面刚记的心跳（见 `snapshot`）。
        self.grabbed.store(grabbed, Ordering::Release);
    }

    /// 锁定鼠标：`grab` 去调用窗口系统，返回最后锁上了没有。
    ///
    /// 调用之前就记成"锁着"：X 服务器那边一抓上，桌面就被锁住了，而 `grab` 在那之后还要再和
    /// 服务器通信、写日志，这期间卡住也得按"锁着"处理，3 秒就结束进程。没锁上的话再改回来。
    pub fn grab(&self, grab: impl FnOnce() -> bool) {
        self.set_grabbed(true);
        let grabbed = self.calling_window_system(grab);
        self.set_grabbed(grabbed);
    }

    /// 调用窗口系统（改标题、锁定或放开鼠标）：这期间阶段记成 `WindowSystem`，调用完恢复原来的阶段。
    pub fn calling_window_system<T>(&self, call: impl FnOnce() -> T) -> T {
        let previous = self.stage.load(Ordering::Relaxed);
        self.enter(Stage::WindowSystem);
        let result = call();
        self.stage.store(previous, Ordering::Relaxed);
        result
    }

    /// 渲染循环是不是在跑（`render` 返回 false 时会暂停，等窗口重新可见）。
    pub fn set_rendering(&self, rendering: bool) {
        self.rendering.store(rendering, Ordering::Relaxed);
    }

    /// 读出现在的状态。
    pub fn snapshot(&self) -> Snapshot {
        // 先读 grabbed、再读心跳，顺序不能反：反过来的话，可能先读到锁鼠标之前的旧心跳，
        // 再读到刚锁上的新 grabbed，拼出一个"锁着鼠标、很久没心跳"的假象。
        // Acquire 和 `set_grabbed` 里的 Release 配对：读到新 grabbed，就一定读得到它之前记的心跳。
        let grabbed = self.grabbed.load(Ordering::Acquire);
        let last_beat = Duration::from_millis(self.last_beat_ms.load(Ordering::Relaxed));
        Snapshot {
            since_beat: self.start.elapsed().saturating_sub(last_beat),
            stage: Stage::ALL[self.stage.load(Ordering::Relaxed) as usize],
            grabbed,
            rendering: self.rendering.load(Ordering::Relaxed),
        }
    }
}

/// 某一时刻的 `Heartbeat`。
#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    /// 离上次心跳过了多久。
    pub since_beat: Duration,
    pub stage: Stage,
    pub grabbed: bool,
    pub rendering: bool,
}

/// 看门狗要做什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alarm {
    /// 写一条警告，游戏继续。
    Warn,
    /// 写日志、落盘，然后结束进程。
    Abort,
}

/// 判断主线程是不是卡住了。只看 `Snapshot`，不碰时钟和线程，所以能直接写测试。
#[derive(Default)]
pub struct Watchdog {
    /// 这一次卡住是不是已经警告过了：同一次卡住只警告一次，心跳恢复后重新计算。
    warned: bool,
}

impl Watchdog {
    /// - 鼠标锁着、`ABORT_AFTER` 没有心跳：`Abort`。这时窗口有焦点、看得见，本来就该一直画；
    ///   不结束进程的话，整个桌面都用不了。
    /// - 鼠标没锁、渲染在跑、`WARN_AFTER` 没有心跳：`Warn`，每次卡住只警告一次。
    /// - 鼠标没锁、渲染暂停（窗口看不见）：没有心跳是正常的。
    pub fn check(&mut self, snapshot: &Snapshot) -> Option<Alarm> {
        if snapshot.grabbed && snapshot.since_beat >= ABORT_AFTER {
            return Some(Alarm::Abort);
        }
        if snapshot.since_beat < WARN_AFTER {
            self.warned = false;
            return None;
        }
        if !snapshot.grabbed && snapshot.rendering && !self.warned {
            self.warned = true;
            return Some(Alarm::Warn);
        }
        None
    }
}

/// 启动看门狗线程。`log_file` 是日志文件的另一个句柄，结束进程前用它把日志强制写到磁盘。
pub fn spawn(heartbeat: Arc<Heartbeat>, log_file: Option<File>) {
    let spawned = std::thread::Builder::new()
        .name("watchdog".into())
        .spawn(move || {
            let mut watchdog = Watchdog::default();
            loop {
                std::thread::sleep(CHECK_INTERVAL);
                let snapshot = heartbeat.snapshot();
                match watchdog.check(&snapshot) {
                    None => {}
                    Some(Alarm::Warn) => log::warn!(
                        "Main thread has not finished a frame for {:.1} s while {}",
                        snapshot.since_beat.as_secs_f32(),
                        snapshot.stage.describe()
                    ),
                    Some(Alarm::Abort) => record_and_abort(
                        format!(
                            "Main thread stuck for {:.1} s while {} with the mouse locked; \
                             aborting so the window system releases the mouse",
                            snapshot.since_beat.as_secs_f32(),
                            snapshot.stage.describe()
                        ),
                        log_file,
                    ),
                }
            }
        });
    if let Err(err) = spawned {
        log::warn!("Could not start the watchdog thread: {err}");
    }
}

/// 写下最后一条记录，然后结束进程。
///
/// 写记录放在另一个线程里，最多等 `RECORD_TIMEOUT`：万一写文件、写终端也卡住了，照样结束进程。
///
/// 用 abort 而不是 std::process::exit：exit 会先跑各个库注册的收尾函数，主线程正卡在显卡驱动里时，
/// 收尾可能要等同一把锁，退出也跟着卡住。abort 让内核直接结束进程；进程一结束，它和 X 服务器的
/// 连接就断了，X 服务器会收回它抓着的鼠标。
fn record_and_abort(message: String, log_file: Option<File>) -> ! {
    let (done, finished) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("watchdog-record".into())
        .spawn(move || {
            // 先写文件并落盘：重启以后能看到的只有它。
            if let Some(file) = &log_file {
                let _ = write_last_record(file, &message);
            }
            // 再写终端。主线程要是正卡在写终端的半中间，它拿着终端的锁，这里会一直等，
            // 不过文件已经写好了，看门狗等到 RECORD_TIMEOUT 就结束进程。
            log_error(last_words_logger(env_logger::Target::Stderr), &message);
            let _ = done.send(());
        });
    if spawned.is_ok() {
        let _ = finished.recv_timeout(RECORD_TIMEOUT);
    }
    std::process::abort();
}

/// 把最后一条记录写进日志文件并强制落盘，格式和平时的日志一样。
///
/// 不经过全局日志器（`log::error!`）：全局日志器写之前要拿一把锁，主线程如果正好卡在写日志的
/// 半中间（比如终端输出被堵住了），这把锁就一直被它拿着，看门狗也会跟着卡住，进程永远结束不了，
/// 鼠标也就一直锁着。这里另建一个只属于看门狗的日志器，直接写看门狗自己的文件句柄，
/// 不和主线程抢任何锁；它也不读 `RUST_LOG`，这一条不会被过滤掉。
///
/// 写进文件的内容先放在内存里（页缓存），过一会儿才真正写到磁盘。万一之后还是得强制关机，
/// 这条最要紧的记录可能丢；`sync_all` 等它落盘才返回。
fn write_last_record(file: &File, message: &str) -> io::Result<()> {
    let pipe = env_logger::Target::Pipe(Box::new(file.try_clone()?));
    log_error(last_words_logger(pipe), message);
    file.sync_all()
}

/// 只写 error 一级、写到 `target` 的日志器，不读 `RUST_LOG`。
fn last_words_logger(target: env_logger::Target) -> env_logger::Logger {
    env_logger::Builder::new()
        .filter_level(log::LevelFilter::Error)
        .target(target)
        .build()
}

/// 用 `logger` 写一条 error：和 `log::error!` 写出来的一样，只是不经过全局日志器。
fn log_error(logger: env_logger::Logger, message: &str) {
    use log::Log;
    logger.log(
        &log::Record::builder()
            .level(log::Level::Error)
            .target(module_path!())
            .module_path(Some(module_path!()))
            .args(format_args!("{message}"))
            .build(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(since_beat: f32, grabbed: bool, rendering: bool) -> Snapshot {
        Snapshot {
            since_beat: Duration::from_secs_f32(since_beat),
            stage: Stage::Acquire,
            grabbed,
            rendering,
        }
    }

    #[test]
    fn every_stage_survives_the_round_trip_through_the_heartbeat() {
        let heartbeat = Heartbeat::default();
        for stage in Stage::ALL {
            heartbeat.enter(stage);
            assert_eq!(heartbeat.snapshot().stage, stage);
        }
    }

    #[test]
    fn a_beat_restarts_the_clock() {
        let heartbeat = Heartbeat::default();
        std::thread::sleep(Duration::from_millis(30));
        assert!(heartbeat.snapshot().since_beat >= Duration::from_millis(30));
        heartbeat.beat();
        assert!(heartbeat.snapshot().since_beat < Duration::from_millis(30));
    }

    #[test]
    fn resuming_counts_as_a_beat() {
        let heartbeat = Heartbeat::default();
        std::thread::sleep(Duration::from_millis(30));
        heartbeat.resume();
        let s = heartbeat.snapshot();
        assert!(s.rendering);
        assert!(s.since_beat < Duration::from_millis(30));
    }

    #[test]
    fn the_heartbeat_remembers_the_mouse_and_the_render_loop() {
        let heartbeat = Heartbeat::default();
        assert!(!heartbeat.snapshot().grabbed && !heartbeat.snapshot().rendering);
        heartbeat.set_grabbed(true);
        heartbeat.set_rendering(true);
        assert!(heartbeat.snapshot().grabbed && heartbeat.snapshot().rendering);
    }

    /// 主线程从一次没锁鼠标的长卡顿里恢复过来，先处理积压的点击、锁上鼠标，下一帧还没画完：
    /// 这时心跳还是卡顿前的，看门狗不能把刚恢复的游戏当成"锁着鼠标卡了很久"结束掉。
    #[test]
    fn locking_the_mouse_counts_as_a_beat() {
        let heartbeat = Heartbeat::default();
        std::thread::sleep(Duration::from_millis(30));
        heartbeat.set_grabbed(true);
        assert!(heartbeat.snapshot().since_beat < Duration::from_millis(30));
    }

    /// 锁鼠标要调用 X 服务器：服务器那边一抓上，桌面就被锁住了，之后哪一步卡住都得按"锁着"处理，
    /// 所以调用之前就要记成锁着。
    #[test]
    fn the_mouse_counts_as_locked_while_it_is_being_locked() {
        let heartbeat = Heartbeat::default();
        heartbeat.grab(|| {
            assert!(heartbeat.snapshot().grabbed);
            true
        });
        assert!(heartbeat.snapshot().grabbed);
    }

    #[test]
    fn a_failed_lock_leaves_the_mouse_free() {
        let heartbeat = Heartbeat::default();
        heartbeat.grab(|| false);
        assert!(!heartbeat.snapshot().grabbed);
    }

    #[test]
    fn calls_into_the_window_system_have_their_own_stage() {
        let heartbeat = Heartbeat::default();
        heartbeat.enter(Stage::Game);
        let during = heartbeat.calling_window_system(|| heartbeat.snapshot().stage);
        assert_eq!(during, Stage::WindowSystem);
        assert_eq!(heartbeat.snapshot().stage, Stage::Game);
    }

    /// 最后一条记录不经过全局日志器（测试里根本没装），自己就能写进文件，格式和平时的日志一样。
    #[test]
    fn the_last_record_reaches_the_file_on_its_own() {
        let dir = std::env::temp_dir().join(format!("mycraft-last-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mycraft.log");
        let file = File::create(&path).unwrap();
        write_last_record(
            &file,
            "Main thread stuck for 3.0 s while presenting the frame",
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("[20"), "{text}");
        assert!(
            text.ends_with(
                " ERROR mycraft::watchdog] Main thread stuck for 3.0 s while presenting the frame\n"
            ),
            "{text}"
        );
        assert_eq!(text.lines().count(), 1, "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_locked_mouse_aborts_after_3_seconds_without_a_frame() {
        let mut dog = Watchdog::default();
        assert_eq!(dog.check(&snapshot(2.9, true, true)), None);
        assert_eq!(dog.check(&snapshot(3.0, true, true)), Some(Alarm::Abort));
        // 锁着鼠标时，渲染暂停也算卡住：窗口有焦点、看得见，本来就该一直画。
        assert_eq!(
            Watchdog::default().check(&snapshot(3.0, true, false)),
            Some(Alarm::Abort)
        );
    }

    #[test]
    fn an_unlocked_mouse_warns_once_per_stall_after_10_seconds() {
        let mut dog = Watchdog::default();
        assert_eq!(dog.check(&snapshot(9.9, false, true)), None);
        assert_eq!(dog.check(&snapshot(10.0, false, true)), Some(Alarm::Warn));
        assert_eq!(dog.check(&snapshot(60.0, false, true)), None);
        // 心跳恢复以后重新计算。
        assert_eq!(dog.check(&snapshot(0.1, false, true)), None);
        assert_eq!(dog.check(&snapshot(10.0, false, true)), Some(Alarm::Warn));
    }

    #[test]
    fn a_paused_render_loop_without_a_locked_mouse_is_not_a_stall() {
        assert_eq!(
            Watchdog::default().check(&snapshot(600.0, false, false)),
            None
        );
    }
}
