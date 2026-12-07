# 卡死安全网和诊断 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 游戏主线程再卡住时，不再把整台电脑锁死，并在重启后还能看到的日志文件里记下卡在哪一步。

**Architecture:** 主线程把"现在在哪一步"、心跳时间、鼠标是否锁定、渲染是否在跑写进 `Heartbeat`（原子变量）；独立的看门狗线程每 0.25 秒读一次，交给纯函数 `Watchdog::check` 判断：锁着鼠标 3 秒没心跳就写日志、强制落盘、`abort`；没锁 10 秒只警告一次。日志通过 env_logger 的 `Target::Pipe` 同时写终端和 `mycraft.log`，启动时把上一份改名成 `mycraft.prev.log`。

**Tech Stack:** Rust 2024，std（`std::sync::atomic`、`std::thread`、`std::fs`），已有的 env_logger 0.11 / log 0.4。

**Spec:** `docs/superpowers/specs/2026-12-06-freeze-safety-net-design.md`

## Global Constraints

- 不加新的依赖：`Cargo.toml` 不变。
- 纯逻辑严格 TDD；渲染、窗口、输入的代码不写单元测试，靠冒烟测试和手动验证。
- `watchdog.rs`、`logging.rs` 不能依赖 wgpu、winit 的类型。
- 讲概念的注释用中文；日志消息用英文（和现有日志一致）。
- 阈值：锁着鼠标 3 秒没心跳 → abort；没锁、渲染没暂停、10 秒没心跳 → 警告一次；每 0.25 秒检查一次。
- 日志文件：当前目录下的 `mycraft.log`；启动时已有的改名成 `mycraft.prev.log`（覆盖更早的）。两个都加进 `.gitignore`。
- F12 只在调试版（`#[cfg(debug_assertions)]`）里有，让主线程睡 15 秒。
- 卡住时用 `std::process::abort()`，不用 `std::process::exit`。
- 工具链：`export PATH="$HOME/.cargo/bin:$PATH"`。

## Review Focus

1. **健康的游戏被误杀。** 锁着鼠标时任何正常的慢帧（改方块后重建、垂直同步下的慢显示器、启动后的第一帧）都远小于 3 秒；启动阶段（还没锁鼠标）不能报警。（Task 3 Step 6：用新版本跑 3 分钟自动复现脚本，日志里没有看门狗的行）
2. **从暂停恢复后立刻误报。** 窗口被挡住、渲染暂停超过 10 秒再恢复时，不能马上报"10 秒没心跳"。（Task 1 `resuming_counts_as_a_beat`，Task 3 在唤醒处调用 `resume`）
3. **卡住那一条日志没落盘。** abort 前必须把"卡在哪"写进文件并 `sync_all`，进程死后文件里能读到。（Task 3 Step 5 场景 A 读 `mycraft.log`）
4. **第二次启动把上次的记录冲掉。** 卡死重启后再开游戏，上一次的日志要在 `mycraft.prev.log` 里。（Task 2 `starting_a_new_log_keeps_the_previous_one`，Task 3 Step 5 场景 B）
5. **日志文件打不开。** 当前目录不可写时游戏照常启动，日志只写终端。（Task 2 `a_missing_directory_is_an_error_not_a_panic`，`init` 失败时回退）

---

### Task 1: 心跳和看门狗（`src/watchdog.rs`）

**Files:**
- Create: `src/watchdog.rs`
- Modify: `src/main.rs`（只加 `mod watchdog;`，让测试能编译）

**Interfaces:**
- Produces:
  - `pub enum Stage { Waiting, Update, Configure, Acquire, Draw, Present, Remesh, SimulatedHang }`，`#[repr(u8)]`，derive `Clone, Copy, Debug, PartialEq, Eq`；`pub const ALL: [Stage; 8]`（顺序同上，下标就是 `as u8` 的值）；`pub fn describe(self) -> &'static str`，英文：`"waiting for window events"`、`"updating the camera and aim"`、`"reconfiguring the surface"`、`"acquiring a swapchain texture"`、`"recording and submitting draw commands"`、`"presenting the frame"`、`"remeshing after a block edit"`、`"simulated hang (F12)"`。
  - `pub struct Heartbeat`（字段私有：`start: Instant`、`last_beat_ms: AtomicU64`、`stage: AtomicU8`、`grabbed: AtomicBool`、`rendering: AtomicBool`），`impl Default`（阶段 `Waiting`、都为 false、心跳 = 现在）。方法都是 `&self`：`enter(stage: Stage)`、`beat()`、`resume()`（= `set_rendering(true)` + `beat()`）、`set_grabbed(bool)`、`set_rendering(bool)`、`snapshot() -> Snapshot`。原子操作用 `Ordering::Relaxed`。
  - `pub struct Snapshot { pub since_beat: Duration, pub stage: Stage, pub grabbed: bool, pub rendering: bool }`，derive `Clone, Copy, Debug`。
  - `pub enum Alarm { Warn, Abort }`，derive `Clone, Copy, Debug, PartialEq, Eq`。
  - `#[derive(Default)] pub struct Watchdog { warned: bool }`，`pub fn check(&mut self, snapshot: &Snapshot) -> Option<Alarm>`。
  - `pub fn spawn(heartbeat: Arc<Heartbeat>, log_file: Option<std::fs::File>)`：起一个名为 `"watchdog"` 的线程。
  - 常量：`ABORT_AFTER = Duration::from_secs(3)`、`WARN_AFTER = Duration::from_secs(10)`、`CHECK_INTERVAL = Duration::from_millis(250)`。

- [ ] **Step 1: 写失败的测试**（`src/watchdog.rs` 末尾的 `mod tests`）

```rust
fn snapshot(since_beat: f32, grabbed: bool, rendering: bool) -> Snapshot {
    Snapshot { since_beat: Duration::from_secs_f32(since_beat), stage: Stage::Acquire, grabbed, rendering }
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

#[test]
fn a_locked_mouse_aborts_after_3_seconds_without_a_frame() {
    let mut dog = Watchdog::default();
    assert_eq!(dog.check(&snapshot(2.9, true, true)), None);
    assert_eq!(dog.check(&snapshot(3.0, true, true)), Some(Alarm::Abort));
    // 锁着鼠标时，渲染暂停也算卡住：窗口有焦点、看得见，本来就该一直画。
    assert_eq!(Watchdog::default().check(&snapshot(3.0, true, false)), Some(Alarm::Abort));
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
    assert_eq!(Watchdog::default().check(&snapshot(600.0, false, false)), None);
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test watchdog`
Expected: 编译失败，找不到 `Heartbeat`、`Watchdog` 等。

- [ ] **Step 3: 实现上面 Interfaces 里的类型和方法**

`snapshot` 里 `since_beat = start.elapsed() - last_beat_ms`（用 `saturating_sub`）；`Stage` 从 `u8` 取回用 `Stage::ALL[value as usize]`。`check`：先看 `grabbed && since_beat >= ABORT_AFTER` → `Abort`；再看 `!grabbed && rendering && since_beat >= WARN_AFTER && !warned` → 记下 `warned`、返回 `Warn`；`since_beat < WARN_AFTER` 时清掉 `warned`。`spawn` 的循环：睡 `CHECK_INTERVAL`，`check`；`Warn` → `log::warn!("Main thread has not finished a frame for {:.1} s while {}", …)`；`Abort` → `log::error!("Main thread stuck for {:.1} s while {} with the mouse locked; aborting so the window system releases the mouse", …)`，然后 `log::logger().flush()`、`log_file.sync_all()`（有文件时，忽略错误）、`std::process::abort()`。中文注释讲清楚：为什么用原子变量、为什么 `Relaxed` 够用、为什么 abort 不用 exit、为什么锁着鼠标时卡住会锁死整个桌面。

- [ ] **Step 4: 跑测试，确认通过**

Run: `cargo test watchdog`
Expected: 7 个测试通过。`cargo clippy --all-targets -- -D warnings` 可能报 `spawn` 未使用（Task 3 才接上）：这一步先给 `spawn` 加 `#[allow(dead_code)]`，Task 3 接上后删掉。

- [ ] **Step 5: 提交**

```bash
git add src/watchdog.rs src/main.rs
git commit -m "Safety net: heartbeat and watchdog"
```

### Task 2: 日志同时写进文件（`src/logging.rs`）

**Files:**
- Create: `src/logging.rs`
- Modify: `src/main.rs`（加 `mod logging;`，把 `env_logger::init_from_env(...)` 换成 `logging::init()`）

**Interfaces:**
- Produces:
  - `pub const LOG_FILE: &str = "mycraft.log"`、`pub const PREVIOUS_LOG_FILE: &str = "mycraft.prev.log"`。
  - `pub fn open_log_file(dir: &Path) -> std::io::Result<File>`：`dir` 里已有 `LOG_FILE` 就先改名成 `PREVIOUS_LOG_FILE`（覆盖），再新建空的 `LOG_FILE`。
  - `pub fn init() -> Option<File>`：过滤规则和现在一样（`Env::default().default_filter_or("warn,mycraft=info")`）；在当前目录 `open_log_file`，成功时用 `env_logger::Target::Pipe(Box::new(Tee { file }))`，返回 `file.try_clone().ok()`；失败时只写终端，初始化后 `log::warn!("Could not open {LOG_FILE}: {err}; logging to the terminal only")`，返回 `None`。
  - 私有 `struct Tee { file: File }`，`impl Write`：每次 `write` 把整段写进 stderr 和文件（`write_all`），返回 `buf.len()`；`flush` 两边都刷。

- [ ] **Step 1: 写失败的测试**

```rust
/// 每个测试用自己的临时目录，测完删掉。
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mycraft-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn starting_a_new_log_keeps_the_previous_one() {
    let dir = temp_dir("log-rotation");
    fs::write(dir.join(LOG_FILE), "old run\n").unwrap();
    fs::write(dir.join(PREVIOUS_LOG_FILE), "older run\n").unwrap();
    let mut file = open_log_file(&dir).unwrap();
    file.write_all(b"new run\n").unwrap();
    assert_eq!(fs::read_to_string(dir.join(PREVIOUS_LOG_FILE)).unwrap(), "old run\n");
    assert_eq!(fs::read_to_string(dir.join(LOG_FILE)).unwrap(), "new run\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_first_run_starts_an_empty_log() {
    let dir = temp_dir("log-first-run");
    open_log_file(&dir).unwrap();
    assert_eq!(fs::read_to_string(dir.join(LOG_FILE)).unwrap(), "");
    assert!(!dir.join(PREVIOUS_LOG_FILE).exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_directory_is_an_error_not_a_panic() {
    let dir = std::env::temp_dir().join(format!("mycraft-no-such-dir-{}", std::process::id()));
    assert!(open_log_file(&dir).is_err());
}
```

- [ ] **Step 2: 跑测试，确认失败**

Run: `cargo test logging`
Expected: 编译失败，找不到 `open_log_file`。

- [ ] **Step 3: 实现 `open_log_file`、`Tee`、`init`，`main.rs` 改用 `logging::init()`**（返回值先用 `let _log_file = …` 接住，Task 3 交给看门狗）。中文注释讲：为什么要写文件（卡死重启后终端没了）、为什么启动时保留上一份。

- [ ] **Step 4: 跑测试，确认通过；手动看一眼**

Run: `cargo test logging`，然后 `cargo run` 几秒后关掉。
Expected: 3 个测试通过；终端照常有日志；项目目录出现 `mycraft.log`，内容和终端一样；再跑一次后出现 `mycraft.prev.log`。

- [ ] **Step 5: `.gitignore` 加上 `/mycraft.log` 和 `/mycraft.prev.log`，提交**

```bash
git add src/logging.rs src/main.rs .gitignore
git commit -m "Safety net: log to a file as well"
```

### Task 3: 把看门狗接进游戏

**Files:**
- Modify: `src/main.rs`、`src/app.rs`、`src/renderer/mod.rs`、`src/watchdog.rs`（删掉 Task 1 的 `#[allow(dead_code)]`）

**Interfaces:**
- Consumes: Task 1 的 `Heartbeat`、`Stage`、`spawn`；Task 2 的 `logging::init() -> Option<File>`。
- Produces:
  - `App::new(heartbeat: Arc<Heartbeat>) -> App`，新字段 `heartbeat: Arc<Heartbeat>`。
  - `Renderer::render(&mut self, camera: &Camera, settings: &DebugSettings, heartbeat: &Heartbeat) -> bool`。
  - `fn edit_block(world: &mut World, renderer: &mut Renderer, heartbeat: &Heartbeat, pos: IVec3, block: Block)`。

- [ ] **Step 1: `main.rs`**：`let log_file = logging::init();` → `let heartbeat = Arc::new(Heartbeat::default());` → `watchdog::spawn(heartbeat.clone(), log_file);` → `App::new(heartbeat)`。

- [ ] **Step 2: `app.rs` 里记录阶段和心跳**
  - `resumed` 里第一次 `request_redraw` 之后：`heartbeat.resume()`（启动算一次心跳）。
  - `Resized`、`Occluded(false)` 里 `request_redraw` 之后：`heartbeat.resume()`。
  - 三处 `grab_cursor` / `release_cursor`（左键锁定、Esc、`Focused(false)`）之后：`heartbeat.set_grabbed(self.cursor_grabbed)`。
  - `RedrawRequested`：开头 `enter(Stage::Update)`；`let keep_going = renderer.render(…, &self.heartbeat)`；之后 `set_rendering(keep_going)`、`beat()`、`enter(Stage::Waiting)`；`keep_going` 时 `request_redraw`。
  - `edit_block` 开头 `enter(Stage::Remesh)`，结尾 `enter(Stage::Waiting)`。
  - 按键里加 `#[cfg(debug_assertions)] KeyCode::F12 => { … }`：`log::warn!("F12: simulating a stuck main thread for 15 s")`、`enter(Stage::SimulatedHang)`、`std::thread::sleep(SIMULATED_HANG)`（`const SIMULATED_HANG: Duration = Duration::from_secs(15)`，也放在 `cfg(debug_assertions)` 下）、`enter(Stage::Waiting)`。

- [ ] **Step 3: `renderer/mod.rs` 的 `render`**：configure 之前 `enter(Stage::Configure)`；`get_current_texture` 之前 `enter(Stage::Acquire)`；取到纹理、开始录命令之前 `enter(Stage::Draw)`；`pre_present_notify` / `present` 之前 `enter(Stage::Present)`。

- [ ] **Step 4: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 手动验证安全网**（X11，用 XTest 脚本驱动；脚本放 scratchpad）
  - 场景 A：启动游戏，点击锁定鼠标（确认别的程序抓不到指针），按 F12。Expected：按下后 3–4 秒内进程退出，退出码是 SIGABRT；之后别的程序能抓到指针（鼠标已释放）；`mycraft.log` 里有 `Main thread stuck for 3.` 和 `simulated hang (F12)`。
  - 场景 B：再启动一次。Expected：`mycraft.prev.log` 里是场景 A 的记录。按 Esc（不锁鼠标）后按 F12：大约 10 秒时日志出现一条 `Main thread has not finished a frame for 10.`，进程没有退出，15 秒后标题栏恢复更新。
  - 场景 C：最小化窗口 15 秒再恢复。Expected：没有看门狗的日志。

- [ ] **Step 6: 没有误报**
  - 用新版本跑 3 分钟自动复现脚本（挖放、切窗口、改大小、F4 等）。Expected：游戏一直正常，`mycraft.log` 里没有 `Main thread` 开头的行。
  - X11、Wayland 各冒烟启动一次。Expected：没有 error/panic/validation，没有看门狗的行。

- [ ] **Step 7: 提交**

```bash
git add src/main.rs src/app.rs src/renderer/mod.rs src/watchdog.rs
git commit -m "Safety net: wire the watchdog into the game"
```

### Task 4: 学习笔记

**Files:**
- Modify: `docs/notes/M4.md`（新加第 13 节）

- [ ] **Step 1: 写第 13 节"一次卡死：排查和安全网"**，内容：
  - 发生了什么、为什么整个桌面都没反应（X 指针抓取：抓着的时候 gnome-shell 抓不到输入，Alt+Tab、Super、关机对话框都打不开；Esc 要游戏自己处理）。
  - 怎么查的：`journalctl -b -1`（内核一直在写日志 → 没死机；电源键没反应 → 桌面不响应）、Xorg 日志里显示器探测的时间对上游戏启动、锁屏和解锁的时间线；Ctrl+Alt+F3 不管用是因为键盘 F 键默认是多媒体键，要按 Fn。
  - 复现：gdb 下运行、`xprop -spy` 当心跳、卡住就让 gdb 打印所有线程的调用栈；10 分钟没复现。
  - 安全网：心跳和阶段放在原子变量里；看门狗线程；为什么 abort 不用 exit；为什么要 `sync_all`；已知局限（卡在内核 `D` 状态时进程结束不了）。
  - 下次再卡住怎么办：Fn+Ctrl+Alt+F3 登录、`pkill -9 mycraft`、Fn+Ctrl+Alt+F2 回来；或者从别的电脑 ssh 进来；然后看 `mycraft.prev.log` 最后几行。
  - 第 11 节"关键代码在哪"的表格里加上 `src/watchdog.rs`、`src/logging.rs`。

- [ ] **Step 2: 全部检查并提交**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

```bash
git add docs/notes/M4.md
git commit -m "Safety net: learning notes"
```
