# M0：窗口和清屏 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 打开一个 1280×720、标题为 mycraft 的窗口，每帧清屏为天蓝色，能正常调整大小、最小化和关闭，日志里打印使用的 GPU 后端。

**Architecture:** `main.rs` 初始化日志并运行 winit 事件循环。`app.rs` 实现 winit 0.30 的 `ApplicationHandler`：在 `resumed` 里创建窗口和渲染器，再把窗口事件转给渲染器。`renderer/mod.rs` 持有 wgpu 的 Instance / Surface / Device / Queue，负责配置 surface，每帧执行一个只做清屏的 render pass。M0 不建渲染管线，也没有 shader。

**Tech Stack:** Rust（edition 2024）、wgpu 31.0.1、winit 0.30.13、pollster 1.0.3、log 0.4.35、env_logger 0.11.12

**Spec:** `voxel-game-spec.md`（M0 在 §7；全局规则在 §1–§3）

## Global Constraints

- 依赖只能用 spec §2 表里的 crate。M0 只需要 `wgpu`、`winit`、`pollster`、`log`、`env_logger`；`glam`、`bytemuck` 等用到的时候再加。
- 版本固定：`wgpu = "31.0.1"`、`winit = "0.30.13"`、`pollster = "1.0.3"`、`log = "0.4.35"`、`env_logger = "0.11.12"`。提交 `Cargo.lock`。API 以这两个版本的 docs.rs 和源码为准，下面「已核对的 API」一节已经查过关键点。
- `edition = "2024"`，crate 名 `mycraft`，窗口标题 `mycraft`。
- Cargo profile 照抄 spec §2 的「Cargo 配置」。
- 代码清晰、有注释；关键图形学概念在注释里简要解释。注释用中文；日志和 panic 信息用英文。
- 渲染和窗口代码不写单元测试，也不做 mock（spec §3 第 3 条），靠运行验收。
- 里程碑结束时：跑 `/simplify`，之后 build / test / clippy / fmt 全部通过。
- 在分支 `m0` 上开发，每个任务提交一次；我验收后 squash 合并到 `main`，`main` 上每个里程碑一个 commit。

## 已核对的 API（读的是 wgpu 31.0.1 / winit 0.30.13 源码）

- `wgpu::InstanceDescriptor` **没有** `Default`。用 `InstanceDescriptor::new_with_display_handle(Box::new(event_loop.owned_display_handle()))` 创建，再把 `backends` 字段设为 `wgpu::Backends::PRIMARY`。`PRIMARY` 包括 Vulkan、Metal、DX12，不包括 GL：没有 Vulkan 驱动时会明确报错，而不是悄悄退回 OpenGL。`Instance::new(desc)` 按值传入。
- `instance.request_adapter(&opts)` 和 `adapter.request_device(&desc)` 都返回 `Future<Output = Result<..>>`，用 `pollster::block_on` 等待。`request_device` 只有一个参数。
- `Surface::get_current_texture()` 返回枚举 `wgpu::CurrentSurfaceTexture`，**不是 `Result`**。变体有：`Success(t)`、`Suboptimal(t)`、`Timeout`、`Occluded`、`Outdated`、`Lost`、`Validation`。
- `SurfaceConfiguration` 多了一个 `color_space` 字段。用 `surface.get_default_config(&adapter, w, h)` 拿到默认配置再改字段，不要手写整个结构体。
- `RenderPassColorAttachment` 多了一个 `depth_slice: Option<u32>` 字段，2D 纹理填 `None`。
- winit 0.30：实现 `ApplicationHandler`，窗口在 `resumed` 里用 `event_loop.create_window(attrs)` 创建；入口是 `EventLoop::new()?.run_app(&mut app)`。
- wgpu 和 winit 用的都是 raw-window-handle 0.6，`Arc<Window>` 可以直接传给 `create_surface`，得到 `Surface<'static>`。

## Review Focus

按 spec，渲染代码不写单元测试，所以下面每一条都是 Task 1 的验收步骤（Step 6 自动冒烟，Step 7 手动验收）：

1. **Ubuntu Wayland 下窗口必须真的显示出来。** Wayland 下，没有提交过帧的窗口不会显示。所以创建窗口后要立刻 `request_redraw`，把第一帧画出来。
2. **最小化再恢复。** 最小化时窗口尺寸会变成 0×0，用 0 去 configure surface 会 panic。要求：不 panic，恢复后正常显示天蓝色。
3. **拖动窗口边缘快速改变大小。** 要求：不 panic，日志里没有 wgpu validation error，天蓝色铺满整个窗口。
4. **点关闭按钮。** 要求：进程正常退出，退出码 0，退出过程中不 panic。
5. **没有可用的 GPU 驱动。** 要求：panic 信息说清楚原因和排查方法，而不是一个看不懂的 unwrap 错误。

---

### Task 1: 窗口、wgpu 初始化和清屏

**Files:**
- Create: `Cargo.toml`、`.gitignore`、`src/main.rs`、`src/app.rs`、`src/renderer/mod.rs`
- Generated: `Cargo.lock`（要提交）

**Interfaces:**
- Consumes: 无
- Produces（M1 起继续使用）:
  - `app::App`：`#[derive(Default)] pub struct App { window: Option<Arc<Window>>, renderer: Option<Renderer> }`，实现 `winit::application::ApplicationHandler`
  - `renderer::Renderer`，字段至少有 `instance: wgpu::Instance`、`surface: wgpu::Surface<'static>`、`device: wgpu::Device`、`queue: wgpu::Queue`、`config: wgpu::SurfaceConfiguration`、`window: Arc<Window>`；方法：
    - `pub fn new(window: Arc<Window>, display: winit::event_loop::OwnedDisplayHandle) -> Renderer`
    - `pub fn resize(&mut self, size: winit::dpi::PhysicalSize<u32>)`
    - `pub fn render(&mut self)`

- [ ] **Step 1: 建项目**
  - 在仓库根目录运行 `cargo init --name mycraft`，不要动 `voxel-game-spec.md`。确认 `.gitignore` 里有 `/target`。
  - `Cargo.toml`：`edition = "2024"`，按 Global Constraints 写依赖版本，`[profile.dev.package."*"]` 和 `[profile.dev]` 照抄 spec。
  - Run: `cargo build`；Expected: 编译成功。

- [ ] **Step 2: `src/main.rs`**
  - `fn main() -> Result<(), winit::error::EventLoopError>`。
  - 日志：`env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,mycraft=info")).init()`。默认显示自己的 info 和其他 crate 的 warn；用 `RUST_LOG=info` 可以看到 wgpu 的详细日志。
  - `EventLoop::new()?.run_app(&mut App::default())`。

- [ ] **Step 3: `src/app.rs`**
  - 常量：`WINDOW_TITLE = "mycraft"`；`WINDOW_SIZE = LogicalSize::new(1280.0, 720.0)`。用逻辑像素，Retina 或缩放屏上实际像素会更多。
  - `resumed`：已经有窗口就直接返回（有些平台会多次调用 `resumed`）。否则：创建窗口 → `Renderer::new(window.clone(), event_loop.owned_display_handle())` → `window.request_redraw()`。
  - `window_event`：
    - `CloseRequested` → `event_loop.exit()`
    - `Resized(size)` → `renderer.resize(size)`
    - `RedrawRequested` → `renderer.render()`
  - `about_to_wait` → `window.request_redraw()`：连续渲染，帧率由 VSync 限制。以后的游戏循环就放在这里。

- [ ] **Step 4: `src/renderer/mod.rs`**
  - `const SKY_COLOR: wgpu::Color = wgpu::Color { r: 0.242, g: 0.617, b: 0.831, a: 1.0 }`。这是 sRGB 天蓝色 (135, 206, 235) 换算到线性空间的值。注释要解释：sRGB 格式的 surface 在写入时会把线性值转成 sRGB，所以这里必须给线性值；直接用 135/255 这样的值，颜色会发白。
  - `new()`：
    - 按「已核对的 API」创建 instance，`backends = Backends::PRIMARY`。
    - `instance.create_surface(window.clone())`。
    - adapter：`power_preference: HighPerformance`，`compatible_surface: Some(&surface)`。失败时 panic，信息写成 `"No compatible GPU adapter found. On Linux, check that a Vulkan driver is installed (run `vulkaninfo --summary`)."`（Review Focus 5）。
    - 拿到 adapter 后打印 `log::info!("GPU adapter: {} | backend: {:?} | driver: {} {}", info.name, info.backend, info.driver, info.driver_info)`。
    - device/queue：默认的 `DeviceDescriptor`，label 设为 `"mycraft device"`。
    - config：`surface.get_default_config(&adapter, w.max(1), h.max(1))`；`format` 取 `caps.formats` 里第一个 `is_srgb()` 的格式，没有就用 `formats[0]`，并 `log::warn!`；`present_mode = PresentMode::Fifo`。
    - 只有窗口尺寸不为 0 时才调用 `configure`。
  - `resize(size)`：宽或高为 0 时直接返回（Review Focus 2）；否则更新 `config.width` 和 `config.height`，再 `configure`。
  - `render()`：
    - 窗口的 `inner_size()` 宽或高为 0 时直接返回。
    - `match self.surface.get_current_texture()`：
      - `Success(t)`：画这一帧，然后 present。
      - `Suboptimal(t)`：画这一帧，present，然后按当前窗口尺寸重新 configure。
      - `Timeout` 或 `Occluded`：跳过这一帧。
      - `Outdated`：重新 configure，跳过这一帧。
      - `Lost`：用 `self.instance.create_surface(self.window.clone())` 重建 surface，configure，跳过这一帧。
      - `Validation`：`log::error!`，跳过这一帧。
    - 画一帧的流程：创建 view → 创建 encoder → `begin_render_pass`。color attachment 用 `load: LoadOp::Clear(SKY_COLOR)`、`store: StoreOp::Store`、`depth_slice: None`，没有 depth attachment。结束 pass 后：`queue.submit` → `window.pre_present_notify()` → `present()`。

- [ ] **Step 5: 编译和静态检查**
  - Run: `cargo build && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
  - Expected: 全部通过，没有警告。

- [ ] **Step 6: 自动冒烟运行**（会在屏幕上弹出窗口 5 秒）
  - Run: `timeout 5 cargo run; echo "exit=$?"`
    Expected: 有一行 `GPU adapter: ... | backend: Vulkan ...`，没有 panic，`exit=124`。被 timeout 杀掉，说明程序一直在正常运行。
  - Run: `WAYLAND_DISPLAY= timeout 5 cargo run; echo "exit=$?"`（强制走 X11）
    Expected: 同上。
  - Run: `VK_ICD_FILENAMES=/nonexistent cargo run; echo "exit=$?"`（模拟没有 Vulkan 驱动）
    Expected: panic 信息是 Step 4 写的 `No compatible GPU adapter found...`，`exit=101`（Review Focus 5）。

- [ ] **Step 7: 手动验收清单**（交付时由我执行）
  - `cargo run`：窗口显示出来，标题是 mycraft，整个窗口是天蓝色（Review Focus 1）。
  - 最小化再恢复：不 panic，颜色正常（Review Focus 2）。
  - 拖动窗口边缘快速改变大小：不 panic，没有 validation error，天蓝色铺满（Review Focus 3）。
  - 点关闭按钮：`echo $?` 输出 0（Review Focus 4）。
  - Mac 上：日志显示 `backend: Metal`，窗口大小正常（不会大一倍或小一半）。

- [ ] **Step 8: Commit**
  ```bash
  git add Cargo.toml Cargo.lock .gitignore src
  git commit -m "M0: window, wgpu init and sky-blue clear"
  ```

### Task 2: 学习笔记、简化和收尾

**Files:**
- Create: `docs/notes/M0.md`

**Interfaces:**
- Consumes: Task 1 的全部代码
- Produces: 无新接口

- [ ] **Step 1: 写 `docs/notes/M0.md`**（spec §3 第 5 条）
  - 概念，用通俗的话讲，配 ASCII 图：
    - winit 事件循环和 `ApplicationHandler`：为什么窗口要在 `resumed` 里创建；
    - wgpu 的对象链 Instance → Surface → Adapter → Device + Queue，每个对象是什么；
    - 一帧的流程：取 surface 纹理 → 编码 render pass → submit → present；
    - load op `Clear` 就是"清屏"；VSync 和 `PresentMode::Fifo`；
    - sRGB 和线性颜色：为什么 `SKY_COLOR` 不是 135/255；
    - 为什么最小化时要跳过 configure。
  - 关键代码位置（文件 + 函数名）。
  - 实际踩到的坑，以及怎么发现和解决的；没有就写"无"。

- [ ] **Step 2: 简化**
  - 对 `git diff main...HEAD -- src` 的改动跑 `/simplify`。

- [ ] **Step 3: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
  - Expected: 全部通过。
  - 再跑一遍 Task 1 Step 6 的第一条冒烟命令，Expected 相同。

- [ ] **Step 4: Commit**
  ```bash
  git add docs/notes/M0.md src
  git commit -m "M0: learning notes and simplification"
  ```

- [ ] **Step 5: 交付**
  - 告诉我运行命令和应该看到的效果，附上 Task 1 Step 7 的手动验收清单。
  - 等我确认后，把 `m0` squash 合并到 `main`（commit 信息：`M0: window and sky-blue clear`），然后推送。
