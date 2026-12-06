# M1：一个带贴图的方块和飞行相机 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在天蓝色背景里画一个草方块（顶面草、侧面草边、底面土）。贴图由代码生成并带 mipmap，开深度缓冲和背面剔除。点击窗口锁定鼠标后，用鼠标转视角，用 WASD、空格、Shift 自由飞行。

**Architecture:** 先用 TDD 写三块纯逻辑代码，都不依赖 wgpu 和 winit：`camera.rs`（yaw/pitch、view-projection 矩阵、飞行移动），`world/mesher.rs`（顶点结构 `Vertex`，以及往网格里加一个方块面的 `push_face`），`renderer/texture.rs` 里的贴图生成和 mipmap。然后渲染器把它们接到 GPU 上：纹理数组、采样器和相机 uniform 放在同一个 bind group 里，一条渲染管线（`voxel.wgsl`），深度纹理随 surface 一起重建。最后由 `input.rs` 和 `app.rs` 处理鼠标锁定、按键和每帧的移动。

**Tech Stack:** M0 的依赖，加上 glam 0.34.3、bytemuck 1.25.2（derive）

**Spec:** `voxel-game-spec.md`。M1 在 §7，用到的规则在：§4「坐标系」「鼠标锁定」，§6「渲染」「相机」「贴图」，§6 物理参数表里的飞行速度。

## Global Constraints

- 依赖：在 M0 的基础上新增 `glam = "0.34.3"` 和 `bytemuck = { version = "1.25.2", features = ["derive"] }`，两个都在 spec §2 的允许列表里。不加其他依赖。
- M0 的规则照旧：
  - edition 2024；
  - 注释用中文，日志和 panic 信息用英文；
  - 关键的图形学概念要在注释里解释；
  - 渲染、窗口、输入代码不写单元测试，也不做 mock；
  - 纯逻辑代码严格 TDD，并且不能用 wgpu / winit 的类型（spec §3.3）。
- 坐标系：右手系，Y 轴向上；方块 `(x, y, z)` 占据 `[x, x+1) × [y, y+1) × [z, z+1)`；面的方向用 +X、-X、+Y、-Y、+Z、-Z 表示。
- 相机：
  - pitch 限制在 ±89°；
  - 投影矩阵用 `Mat4::perspective_rh`，不要用 `perspective_rh_gl`；
  - 垂直视角 70°，near = 0.1，far = 1000。
- 顶点格式：`position: [f32; 3]`、`uv: [f32; 2]`、`layer: u32`、`shade: f32`。
  - `layer` 从顶点着色器传到片元着色器时标 `@interpolate(flat)`；
  - 索引用 `u32`。
- 面的亮度：+Y 1.0，±Z 0.8，±X 0.65，-Y 0.5。
- 贴图：
  - 每张 16×16，用噪声加小调色板生成；
  - 用 `D2Array` 纹理数组；
  - 在 CPU 上逐级 2×2 取平均生成 mipmap（16 → 8 → 4 → 2 → 1）；
  - 采样器的 mag、min、mipmap 三个过滤都用 Nearest。
- 深度缓冲用 `Depth32Float`；开背面剔除。
- 鼠标锁定（spec §4）：
  - 先试 `Locked`，失败再退回 `Confined`，两种都要隐藏光标；
  - 转视角用 `DeviceEvent::MouseMotion`；
  - Esc 释放鼠标；`Focused(false)` 时自动释放。
- 飞行速度 11 格/秒。
- 分支 `m1`，每个任务提交一次。验收后 squash 合并到 `main`，commit 信息为 `M1: textured cube and fly camera`。
- Task 1–3 写的函数要到 Task 4、5 才会被调用，中间出现 dead_code 警告是正常的，不要加 `#[allow(dead_code)]`。clippy 零警告从 Task 5 开始检查。
- 里程碑结束时：跑 `/simplify`，之后 build / test / clippy / fmt 全部通过。

## 这次做的取舍（请确认）

1. **只生成草方块用到的 3 张贴图**：草顶、草边、土。spec 一共要 9 张，其余 6 张跟着第一次用到它们的里程碑再加：石头在 M2，沙子、树皮、年轮、树叶在 M3，木板在 M4。
2. **飞行移动按每帧的实际时间 dt 计算，dt 上限 0.1 秒**。先不做 spec §5 的 60 Hz 固定步长和插值。固定步长是给物理用的，放到 M5（重力和碰撞）再做；M1 还没有物理，现在做只会多出一套插值代码。
3. **WASD 只在水平面上移动**：方向跟着 yaw 走，不跟着 pitch 抬头低头。上升和下降用空格和 Shift，和 spec 的按键表一致。
4. **mipmap 直接对 sRGB 字节取平均**。严格来说应该先换算到线性空间再平均，否则远处会稍微偏暗，但 16×16 的像素风贴图基本看不出来。这一点写进学习笔记。
5. **`Block` 枚举和 `block.rs` 留到 M2 再建**，也就是第一次出现多种方块的时候。M1 在 `app.rs` 里直接写死草方块每个面用哪张贴图。

## 已核对的 API（读的是 wgpu 31.0.1 / winit 0.30.13 源码）

- **`PipelineLayoutDescriptor`** 的字段是 `{ label, bind_group_layouts: &[Option<&BindGroupLayout>], immediate_size: u32 }`。数组元素是 `Option`；旧版的 `push_constant_ranges` 没有了，改为填 `immediate_size: 0`。
- **`RenderPipelineDescriptor`**：
  - 有 `multiview_mask: Option<NonZeroU32>` 和 `cache` 两个字段，都填 `None`；
  - `VertexState` 和 `FragmentState` 的 `entry_point` 是 `Option<&str>`；
  - 两者都有 `compilation_options` 字段，填 `Default::default()`。
- **`DepthStencilState`**：`depth_write_enabled: Option<bool>`、`depth_compare: Option<CompareFunction>`，两个字段都包了一层 `Option`。
- **`SamplerDescriptor`**：`mipmap_filter` 的类型是 `MipmapFilterMode`，不是 `FilterMode`。
- **`queue.write_texture`** 的签名是 `write_texture(TexelCopyTextureInfo { texture, mip_level, origin: Origin3d { x: 0, y: 0, z: layer }, aspect }, data, TexelCopyBufferLayout { offset, bytes_per_row, rows_per_image }, Extent3d)`。
  - 每层、每个 mip 级别各调用一次；
  - 和从 buffer 拷贝到纹理不同，它不要求每行按 256 字节对齐，16×16 的贴图可以紧密排列。
- **`TextureDescriptor`** 多了一个 `texture_binding_view_dimension: Option<TextureViewDimension>` 字段，填 `Some(D2Array)`。创建 view 时也要显式写 `dimension: Some(TextureViewDimension::D2Array)`。不写的话，wgpu 按层数推断类型，只有 1 层时会当成普通 2D 纹理，和 shader 里的 `texture_2d_array` 对不上。
- `wgpu::util::DeviceExt::create_buffer_init`、`wgpu::vertex_attr_array!`、`wgpu::include_wgsl!` 在这个版本里都有。`RenderPassDepthStencilAttachment` 的字段是 `{ view, depth_ops: Option<Operations<f32>>, stencil_ops }`。
- **winit 鼠标锁定**：
  - `window.set_cursor_grab(mode)` 返回 `Result`。X11 上 `Locked` 一定返回 NotSupported，macOS 上 `Confined` 一定返回 NotSupported。
  - 两种模式都**不会**自动隐藏光标，要另外调用 `window.set_cursor_visible(false)`。
- **winit 原始鼠标位移**：在 `ApplicationHandler::device_event(&mut self, event_loop, device_id, event: DeviceEvent)` 里接收 `DeviceEvent::MouseMotion { delta: (f64, f64) }`。

## Review Focus

按 spec，渲染、窗口和输入代码不写单元测试。所以下面每一条都放进了 Task 4 或 Task 5 的冒烟测试或手动验收步骤：

1. **运行中改变窗口大小。** 深度纹理必须和 surface 一起按新尺寸重建，否则尺寸不一致，wgpu 会报 validation error 直接 panic。宽高比也要跟着更新，方块不能被拉扁。（Task 4）
2. **按住 W 时窗口失去焦点（Alt+Tab、按 Super 键）。** 鼠标要自动释放，相机要停下来，不能一直飞下去。（Task 5）
3. **X11 只支持 Confined。** 要能自动退回 Confined 并隐藏光标；光标到了窗口边缘，视角也要能继续转。鼠标没锁定时，在窗口上移动鼠标，视角不能动。（Task 5）
4. **很久没画帧之后恢复。** 最小化或窗口被挡住时，从 M0 起渲染会暂停。恢复后相机不能一下子瞬移很远，这靠 dt 的 0.1 秒上限保证。（Task 5）
5. **两种锁定方式都失败**，比如在不支持 pointer constraints 的 Wayland 合成器上。只打一条 warn 日志，光标保持可见，不 panic，键盘飞行照常能用。（Task 5）

---

### Task 1: 相机（`camera.rs`）

**Files:**
- Create: `src/camera.rs`（测试写在文件末尾的 `#[cfg(test)] mod tests` 里）
- Modify: `Cargo.toml`（加 glam），`src/main.rs`（加 `mod camera;`）

**Interfaces:**
- Consumes: 无
- Produces:
  - `pub struct Camera { pub position: Vec3, pub yaw: f32, pub pitch: f32 }`。角度单位是弧度。yaw = 0、pitch = 0 时看向 -Z；yaw 增大表示向右转；pitch 为正表示抬头。
  - `pub struct MoveInput { pub forward: f32, pub right: f32, pub up: f32 }`，每个分量取 -1、0 或 1。
  - `Camera::new(position: Vec3, yaw: f32, pitch: f32) -> Camera`
  - `Camera::rotate(&mut self, dx: f32, dy: f32)`：参数是鼠标位移（像素），乘以灵敏度后转动。dx > 0 向右转；dy > 0（鼠标往下）低头；pitch 限制在 ±89°。
  - `Camera::forward(&self) -> Vec3`：单位向量，包含 pitch。
  - `Camera::right(&self) -> Vec3`：水平方向的单位向量。
  - `Camera::fly(&mut self, input: MoveInput, dt: f32)`：水平移动的方向由 yaw 决定，和 pitch 无关；斜着走时先归一化，速度不会变快；速度 `FLY_SPEED`。
  - `Camera::view_proj(&self, aspect: f32) -> Mat4`
  - 常量：`FLY_SPEED = 11.0`、`MOUSE_SENSITIVITY = 0.002`（弧度/像素，手感参数）、`FOV_Y = 70°`、`Z_NEAR = 0.1`、`Z_FAR = 1000.0`、`MAX_PITCH = 89°`

- [ ] **Step 1: 加依赖**：`cargo add glam@0.34.3`，然后在 `main.rs` 里加 `mod camera;`。

- [ ] **Step 2: 写失败的测试**

```rust
use glam::Vec3;
use super::*;

fn ndc(m: glam::Mat4, p: Vec3) -> Vec3 {
    let clip = m * p.extend(1.0);
    clip.truncate() / clip.w
}

#[test]
fn looks_down_negative_z_by_default() {
    let cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
    assert!(cam.forward().abs_diff_eq(Vec3::NEG_Z, 1e-6));
    assert!(cam.right().abs_diff_eq(Vec3::X, 1e-6));
}

#[test]
fn yaw_90_degrees_looks_down_positive_x() {
    let cam = Camera::new(Vec3::ZERO, 90f32.to_radians(), 0.0);
    assert!(cam.forward().abs_diff_eq(Vec3::X, 1e-6));
    assert!(cam.right().abs_diff_eq(Vec3::Z, 1e-6));
}

#[test]
fn mouse_right_turns_right_and_mouse_down_looks_down() {
    let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
    cam.rotate(10.0, 10.0);
    assert!(cam.yaw > 0.0);
    assert!(cam.pitch < 0.0);
}

#[test]
fn pitch_is_clamped_to_89_degrees() {
    let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
    cam.rotate(0.0, -1.0e6);
    assert_eq!(cam.pitch, 89f32.to_radians());
    cam.rotate(0.0, 1.0e6);
    assert_eq!(cam.pitch, -89f32.to_radians());
}

#[test]
fn point_ahead_lands_in_screen_center_with_depth_between_0_and_1() {
    let m = Camera::new(Vec3::new(10.0, 20.0, 30.0), 0.0, 0.0).view_proj(16.0 / 9.0);
    let p = ndc(m, Vec3::new(10.0, 20.0, 25.0));
    assert!(p.x.abs() < 1e-5 && p.y.abs() < 1e-5);
    assert!(p.z > 0.0 && p.z < 1.0);
    // wgpu 的深度范围是 0..1：near 平面映射到 0（OpenGL 式的矩阵会给 -1），far 平面映射到 1
    assert!(ndc(m, Vec3::new(10.0, 20.0, 29.9)).z.abs() < 1e-4);
    assert!((ndc(m, Vec3::new(10.0, 20.0, -970.0)).z - 1.0).abs() < 1e-4);
}

#[test]
fn vertical_field_of_view_is_70_degrees() {
    let m = Camera::new(Vec3::ZERO, 0.0, 0.0).view_proj(1.0);
    let top_edge = Vec3::new(0.0, 35f32.to_radians().tan() * 5.0, -5.0);
    assert!((ndc(m, top_edge).y - 1.0).abs() < 1e-4);
}

#[test]
fn flying_forward_stays_horizontal_even_when_looking_up() {
    let mut cam = Camera::new(Vec3::ZERO, 0.0, 45f32.to_radians());
    cam.fly(MoveInput { forward: 1.0, right: 0.0, up: 0.0 }, 1.0);
    assert!(cam.position.abs_diff_eq(Vec3::new(0.0, 0.0, -FLY_SPEED), 1e-4));
}

#[test]
fn diagonal_flying_is_not_faster() {
    let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
    cam.fly(MoveInput { forward: 1.0, right: 1.0, up: 0.0 }, 1.0);
    assert!((cam.position.length() - FLY_SPEED).abs() < 1e-4);
}

#[test]
fn space_and_shift_fly_straight_up_and_down() {
    let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
    cam.fly(MoveInput { forward: 0.0, right: 0.0, up: 1.0 }, 0.5);
    assert!(cam.position.abs_diff_eq(Vec3::new(0.0, FLY_SPEED * 0.5, 0.0), 1e-4));
    cam.fly(MoveInput { forward: 0.0, right: 0.0, up: -1.0 }, 0.5);
    assert!(cam.position.abs_diff_eq(Vec3::ZERO, 1e-4));
}
```

- [ ] **Step 3: 运行测试，确认失败**
  - Run: `cargo test camera`
  - Expected: 编译失败，报 `Camera` 和 `MoveInput` 未定义。

- [ ] **Step 4: 按上面的 Interfaces 实现 `camera.rs`**
  - 注释里要解释：view 矩阵和 projection 矩阵各做什么；为什么 pitch 要限制在 ±89°（到 90° 时视线和"上"方向平行，`look_to_rh` 算不出左右方向，视角会翻转）；为什么不能用 `_gl` 版本的投影矩阵。

- [ ] **Step 5: 运行测试，确认通过**
  - Run: `cargo test camera`
  - Expected: 9 个测试全部通过。

- [ ] **Step 6: Commit**
  ```bash
  git add Cargo.toml Cargo.lock src/main.rs src/camera.rs
  git commit -m "M1: camera with yaw/pitch, projection and fly movement"
  ```

### Task 2: 方块面的网格（`world/mesher.rs`）

**Files:**
- Create: `src/world/mod.rs`（目前只有一行 `pub mod mesher;`）、`src/world/mesher.rs`
- Modify: `Cargo.toml`（加 bytemuck），`src/main.rs`（加 `mod world;`）

**Interfaces:**
- Consumes: 无
- Produces:
  - `Vertex` 的定义：
    ```rust
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
    pub struct Vertex { pub position: [f32; 3], pub uv: [f32; 2], pub layer: u32, pub shade: f32 }
    ```
    GPU 端的顶点布局在 Task 4 的 `pipeline.rs` 里写，这个文件不碰 wgpu。
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Face { PosX, NegX, PosY, NegY, PosZ, NegZ }`，以及：
    - `Face::ALL: [Face; 6]`
    - `fn normal(self) -> IVec3`
    - `fn shade(self) -> f32`
  - `pub fn push_face(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, block: IVec3, face: Face, layer: u32)`：追加 4 个顶点和 6 个索引，也就是两个三角形，从方块外面看是逆时针。UV 的规则：
    - 从外面看，u 从左往右增大，v 从上往下增大，贴图不能是镜像的；
    - 侧面上 v = 0 的那条边在上方（y 大的一侧）；
    - 顶面和底面的朝向任选，但同样不能是镜像。

- [ ] **Step 1: 加依赖**：`cargo add bytemuck@1.25.2 --features derive`，然后在 `main.rs` 里加 `mod world;`。

- [ ] **Step 2: 写失败的测试**

```rust
use glam::{IVec3, Vec3};
use super::*;

const BLOCK: IVec3 = IVec3::new(2, 3, -4);

fn one_face(face: Face) -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut i) = (Vec::new(), Vec::new());
    push_face(&mut v, &mut i, BLOCK, face, 7);
    (v, i)
}

fn pos(v: &Vertex) -> Vec3 {
    Vec3::from(v.position)
}

fn at_uv(vs: &[Vertex], u: f32, v: f32) -> Vec3 {
    pos(vs.iter().find(|x| x.uv == [u, v]).expect("missing uv corner"))
}

#[test]
fn a_face_is_four_vertices_and_two_triangles() {
    let (v, i) = one_face(Face::PosY);
    assert_eq!(v.len(), 4);
    assert_eq!(i.len(), 6);
    assert!(i.iter().all(|&k| k < 4));
}

#[test]
fn indices_point_at_the_face_just_added() {
    let (mut v, mut i) = (Vec::new(), Vec::new());
    push_face(&mut v, &mut i, BLOCK, Face::PosX, 0);
    push_face(&mut v, &mut i, BLOCK, Face::NegX, 0);
    assert!(i[6..].iter().all(|k| (4..8).contains(k)));
}

#[test]
fn vertices_lie_on_the_matching_side_of_the_block() {
    let center = BLOCK.as_vec3() + Vec3::splat(0.5);
    for face in Face::ALL {
        for v in one_face(face).0 {
            let offset = pos(&v) - BLOCK.as_vec3();
            assert!(offset.to_array().iter().all(|&c| c == 0.0 || c == 1.0), "{face:?}");
            assert_eq!((pos(&v) - center).dot(face.normal().as_vec3()), 0.5, "{face:?}");
        }
    }
}

#[test]
fn triangles_are_counter_clockwise_seen_from_outside() {
    for face in Face::ALL {
        let (v, i) = one_face(face);
        for tri in i.chunks(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|k| pos(&v[k as usize]));
            let n = (b - a).cross(c - a).normalize();
            assert!(n.abs_diff_eq(face.normal().as_vec3(), 1e-6), "{face:?}");
        }
    }
}

#[test]
fn textures_are_not_mirrored() {
    // 从外面看 u 向右、v 向下：u 方向 × v 方向 指向方块里面
    for face in Face::ALL {
        let (v, _) = one_face(face);
        let du = at_uv(&v, 1.0, 0.0) - at_uv(&v, 0.0, 0.0);
        let dv = at_uv(&v, 0.0, 1.0) - at_uv(&v, 0.0, 0.0);
        assert!(du.cross(dv).abs_diff_eq(-face.normal().as_vec3(), 1e-6), "{face:?}");
    }
}

#[test]
fn side_faces_have_the_texture_top_at_the_top() {
    for face in [Face::PosX, Face::NegX, Face::PosZ, Face::NegZ] {
        for v in one_face(face).0 {
            let expected_y = if v.uv[1] == 0.0 { 4.0 } else { 3.0 };
            assert_eq!(v.position[1], expected_y, "{face:?}");
        }
    }
}

#[test]
fn shade_and_layer_follow_the_face() {
    let expected = [
        (Face::PosY, 1.0), (Face::PosZ, 0.8), (Face::NegZ, 0.8),
        (Face::PosX, 0.65), (Face::NegX, 0.65), (Face::NegY, 0.5),
    ];
    for (face, shade) in expected {
        assert!(one_face(face).0.iter().all(|v| v.shade == shade && v.layer == 7), "{face:?}");
    }
}
```

- [ ] **Step 3: 运行测试，确认失败**
  - Run: `cargo test mesher`
  - Expected: 编译失败，报 `Vertex`、`Face`、`push_face` 未定义。

- [ ] **Step 4: 实现 `world/mesher.rs`**
  - 每个面的 4 个角写成一张表：从外面看，按"左下、右下、右上、左上"的顺序排列，对应的 UV 是 (0,1)、(1,1)、(1,0)、(0,0)；索引是 `base+0, base+1, base+2` 和 `base+0, base+2, base+3`。
  - 注释里解释：为什么用索引缓冲（4 个顶点画出 2 个三角形）；绕序和背面剔除是什么关系；为什么亮度按面的方向写死。

- [ ] **Step 5: 运行测试，确认通过**
  - Run: `cargo test`
  - Expected: Task 1 和 Task 2 的测试全部通过，共 16 个。

- [ ] **Step 6: Commit**
  ```bash
  git add Cargo.toml Cargo.lock src/main.rs src/world
  git commit -m "M1: vertex format and block face geometry"
  ```

### Task 3: 程序生成贴图和 mipmap（`renderer/texture.rs` 里的纯函数）

**Files:**
- Create: `src/renderer/texture.rs`
- Modify: `src/renderer/mod.rs`（加 `pub mod texture;`：Task 4 的 `app.rs` 要用 `TextureLayer`）

**Interfaces:**
- Consumes: 无
- Produces:
  - `pub const TEXTURE_SIZE: u32 = 16;`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum TextureLayer { GrassTop = 0, GrassSide = 1, Dirt = 2 }`，以及 `TextureLayer::ALL: [TextureLayer; 3]`。数组的顺序就是纹理数组里的层号。
  - `pub fn generate(layer: TextureLayer) -> Vec<u8>`：
    - 返回 16×16 的 RGBA8 数据，sRGB 编码，alpha 全部为 255；
    - 按行从上往下排，第 0 行是贴图的顶边，对应 v = 0。
  - `pub fn mip_chain(base: Vec<u8>, size: u32) -> Vec<Vec<u8>>`：
    - 返回所有级别，第 0 级就是 `base`；
    - 每一级的边长减半，直到 1×1；
    - 每个像素等于上一级对应 2×2 四个像素逐通道取平均，四舍五入（`(和 + 2) / 4`）。
- 生成方法：
  - 每个像素用 `hash(种子, x, y)` 从这张贴图的小调色板（3–4 种颜色）里挑一种。
  - 调色板写 sRGB 字节值：绿色系的 g > r，棕色系的 r > g。
  - 草边：底子是土；每一列从顶上往下有 3–4 个像素是草色，列与列之间用 hash 错开，形成参差的边。
  - `hash` 是一个私有的整数混合函数，比如乘法加移位的混合。等 M3 地形也要用时，再挪到公共的位置。

- [ ] **Step 1: 写失败的测试**

```rust
use std::collections::HashSet;
use super::*;

fn pixel(img: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * TEXTURE_SIZE + x) * 4) as usize;
    img[i..i + 4].try_into().unwrap()
}

#[test]
fn every_texture_is_16x16_rgba_and_opaque() {
    for layer in TextureLayer::ALL {
        let img = generate(layer);
        assert_eq!(img.len(), 16 * 16 * 4, "{layer:?}");
        assert!(img.chunks(4).all(|p| p[3] == 255), "{layer:?}");
    }
}

#[test]
fn textures_are_deterministic() {
    for layer in TextureLayer::ALL {
        assert_eq!(generate(layer), generate(layer), "{layer:?}");
    }
}

#[test]
fn textures_have_visible_noise() {
    for layer in TextureLayer::ALL {
        let img = generate(layer);
        let colors: HashSet<&[u8]> = img.chunks(4).collect();
        assert!(colors.len() >= 3, "{layer:?}");
    }
}

#[test]
fn grass_side_is_green_on_top_and_brown_at_the_bottom() {
    let img = generate(TextureLayer::GrassSide);
    for x in 0..TEXTURE_SIZE {
        let top = pixel(&img, x, 0);
        let bottom = pixel(&img, x, TEXTURE_SIZE - 1);
        assert!(top[1] > top[0], "column {x}: top should be green");
        assert!(bottom[0] > bottom[1], "column {x}: bottom should be brown");
    }
}

#[test]
fn mip_chain_halves_down_to_1x1() {
    let levels = mip_chain(generate(TextureLayer::Dirt), TEXTURE_SIZE);
    let lens: Vec<usize> = levels.iter().map(Vec::len).collect();
    assert_eq!(lens, [1024, 256, 64, 16, 4]);
}

#[test]
fn each_mip_pixel_is_the_rounded_average_of_four() {
    let base = vec![
        10, 20, 30, 255, 20, 30, 40, 255, //
        30, 40, 50, 255, 42, 50, 61, 255,
    ];
    let levels = mip_chain(base.clone(), 2);
    assert_eq!(levels, vec![base, vec![26, 35, 45, 255]]);
}
```

- [ ] **Step 2: 运行测试，确认失败**
  - Run: `cargo test texture`
  - Expected: 编译失败，报 `TextureLayer`、`generate`、`mip_chain` 未定义。

- [ ] **Step 3: 实现上面三个函数和 `hash`**
  - 注释里解释：为什么调色板写的是 sRGB 字节（见 M0 笔记第 5 节）；mipmap 是什么；为什么这里直接平均 sRGB 字节是近似做法。

- [ ] **Step 4: 运行测试，确认通过**
  - Run: `cargo test`
  - Expected: 共 22 个测试全部通过。

- [ ] **Step 5: Commit**
  ```bash
  git add src/renderer
  git commit -m "M1: procedural block textures and mipmaps"
  ```

### Task 4: 把方块画出来（GPU 部分）

**Files:**
- Create: `src/renderer/pipeline.rs`、`src/renderer/shaders/voxel.wgsl`
- Modify: `src/renderer/texture.rs`（加 GPU 相关的函数）、`src/renderer/mod.rs`、`src/app.rs`、`src/main.rs`

**Interfaces:**
- Consumes:
  - Task 1：`Camera::new`、`Camera::view_proj`
  - Task 2：`Vertex`、`Face`、`push_face`
  - Task 3：`TextureLayer::ALL`、`generate`、`mip_chain`、`TEXTURE_SIZE`
- Produces:
  - `Renderer::set_mesh(&mut self, vertices: &[Vertex], indices: &[u32])`：上传顶点缓冲和索引缓冲，替换掉之前的。
  - `Renderer::render(&mut self, camera: &Camera) -> bool`：返回值的含义和 M0 相同。
  - `texture.rs` 里：
    - `pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;`
    - `pub fn create_block_textures(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView`
    - `pub fn create_block_sampler(device: &wgpu::Device) -> wgpu::Sampler`
    - `pub fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView`
  - `pipeline.rs` 里：`pub fn create_voxel_pipeline(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout)`
  - `app::App::new() -> App`：`App` 有了 `camera` 字段以后不能再 `derive(Default)`，`main.rs` 改为调用 `App::new()`。

- [ ] **Step 1: `texture.rs` 里的 GPU 函数**
  - **方块纹理数组：**
    - 尺寸 16×16×3 层，`mip_level_count` 等于 `mip_chain` 返回的级数（5）；
    - 格式 `Rgba8UnormSrgb`：上传的是 sRGB 字节，采样时 GPU 自动转成线性值；
    - usage 为 `TEXTURE_BINDING | COPY_DST`；
    - 每层、每个 mip 级别各调用一次 `write_texture`；
    - 按「已核对的 API」显式指定 `D2Array`。
  - **采样器**：mag、min 都用 `FilterMode::Nearest`，mipmap_filter 用 `MipmapFilterMode::Nearest`，地址模式用默认的 ClampToEdge。
  - **深度纹理**：格式 `DEPTH_FORMAT`，usage 为 `RENDER_ATTACHMENT`，1 个 mip 级别。

- [ ] **Step 2: `shaders/voxel.wgsl`**
  - bind group 0：
    - binding 0：uniform `view_proj: mat4x4<f32>`，顶点着色器用；
    - binding 1：`texture_2d_array<f32>`，片元着色器用；
    - binding 2：`sampler`，片元着色器用。
  - 顶点输入 location 0–3 依次对应 `Vertex` 的四个字段。`layer` 传给片元着色器时标 `@interpolate(flat)`。
  - 片元着色器输出 `vec4(color.rgb * shade, color.a)`。乘亮度发生在线性空间。

- [ ] **Step 3: `pipeline.rs`**
  - 顶点缓冲布局：`array_stride = size_of::<Vertex>()`，属性用 `vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint32, 3 => Float32]`。
  - 图元：`TriangleList`，`front_face: Ccw`，`cull_mode: Some(Face::Back)`。
  - 深度：格式 `DEPTH_FORMAT`，`depth_write_enabled: Some(true)`，`depth_compare: Some(Less)`。
  - 颜色目标：surface 的格式，`blend: None`，`write_mask: ALL`。
  - 注释里解释：渲染管线是什么（把 shader 和各种固定状态打包成一个对象）；深度测试；背面剔除。

- [ ] **Step 4: `renderer/mod.rs`**
  - **新增字段：**
    - `pipeline`、`bind_group`；
    - `camera_buffer`：64 字节，usage 为 `UNIFORM | COPY_DST`；
    - `depth_view`；
    - `mesh: Option<Mesh>`，其中 `struct Mesh { vertex_buffer, index_buffer, index_count: u32 }`。
  - **深度纹理：** 在 `new` 里先按 config 的尺寸建一个，宽高各取 `max(1)`；之后在 `render()` 开头 configure surface 的同一处，按新尺寸重建（Review Focus 1）。
  - **`render(camera)`：**
    - 把 `camera.view_proj(width / height)` 写进 uniform：`queue.write_buffer(&camera_buffer, 0, bytemuck::cast_slice(&m.to_cols_array()))`；
    - render pass 加上深度附件：`load: Clear(1.0)`，`store: Discard`（这一帧画完就不需要深度了）；
    - 有 mesh 时依次调用 `set_pipeline`、`set_bind_group(0, ..)`、`set_vertex_buffer`、`set_index_buffer(.., IndexFormat::Uint32)`、`draw_indexed(0..index_count, 0, 0..1)`。

- [ ] **Step 5: `app.rs` 和 `main.rs`**
  - 常量：`START_POSITION = Vec3::new(0.5, 1.6, 3.0)`、`START_YAW = 0.0`、`START_PITCH = -15°`。从斜上方看过去，能同时看到方块的正面和顶面。
  - 在 `resumed` 里创建渲染器之后生成方块网格：对 `Face::ALL` 里的每个面调用 `push_face(.., IVec3::ZERO, face, layer)`，贴图层的选法是 `PosY → GrassTop`、`NegY → Dirt`、其他面 → `GrassSide`；然后调用 `renderer.set_mesh(..)`。
  - `RedrawRequested` 里改为调用 `renderer.render(&self.camera)`，连续渲染的逻辑保持不变。

- [ ] **Step 6: 编译和测试**
  - Run: `cargo build && cargo test`
  - Expected: 编译成功，22 个测试通过。只允许出现 Task 5 才会用到的那几个函数的 dead_code 警告。

- [ ] **Step 7: 自动冒烟运行**（输出重定向到文件，原因见 M0 笔记里踩的坑）
  - Run: `timeout 5 cargo run > run.log 2>&1; echo "exit=$?"`，以及 `WAYLAND_DISPLAY= timeout 5 cargo run > run-x11.log 2>&1; echo "exit=$?"`
  - Expected: 两次都是 `exit=124`，日志里没有 `panic`、`wgpu error`、`Validation`。

- [ ] **Step 8: 截图检查**（执行者自己检查）
  - 在 X11 模式下运行，用 `xwd -name mycraft -silent` 截取窗口。在 scratchpad 里写一个小 Python 脚本，用 PIL 把截图转成 PNG（XWD 格式：先是头部，然后是颜色表，最后是 32 位 BGRX 像素），再打开 PNG 查看。
  - Expected: 背景是天蓝色，画面中间有一个方块，能看到正面（草边，绿色在上）和顶面（草）；顶面比正面亮。
  - 改变窗口大小以后再截一张：方块没有被拉扁，日志里没有错误（Review Focus 1）。

- [ ] **Step 9: Commit**
  ```bash
  git add src
  git commit -m "M1: render a textured grass block with depth buffer"
  ```

### Task 5: 鼠标锁定和飞行

**Files:**
- Create: `src/input.rs`
- Modify: `src/app.rs`、`src/main.rs`（加 `mod input;`）

**Interfaces:**
- Consumes: Task 1 的 `Camera::rotate`、`Camera::fly`、`MoveInput`
- Produces（M4、M5 还会继续用）：
  - `#[derive(Default)] pub struct MoveKeys`，内部是 6 个 bool。方法：
    - `pub fn set(&mut self, key: KeyCode, pressed: bool)`：处理 W、S、A、D、Space、ShiftLeft、ShiftRight，其他键忽略；
    - `pub fn move_input(&self) -> MoveInput`。
  - `pub fn grab_cursor(window: &Window) -> bool`：
    - 先试 `Locked`，失败再试 `Confined`；
    - 成功：隐藏光标，用 info 日志写明用的是哪种模式，返回 true；
    - 两种都失败：打 warn 日志并带上错误信息，光标保持可见，返回 false（Review Focus 5）。
  - `pub fn release_cursor(window: &Window)`：设为 `CursorGrabMode::None`，并重新显示光标。

- [ ] **Step 1: 写 `input.rs`**，按上面的 Interfaces 实现。

- [ ] **Step 2: 在 `app.rs` 里接上**
  - 新增字段 `keys: MoveKeys`、`cursor_grabbed: bool`、`last_frame: Option<Instant>`，新增常量 `MAX_FRAME_DT: f32 = 0.1`。
  - **鼠标左键** `MouseInput { state: Pressed, button: Left }`：
    - 未锁定时：`cursor_grabbed = grab_cursor(window)`；
    - 已锁定时：什么都不做。M4 会用它来挖方块，而用来锁定鼠标的那一次点击不算挖。
  - **键盘** `KeyboardInput`：
    - 只处理 `PhysicalKey::Code`，忽略按键自动重复（`event.repeat`）；
    - 按下 Escape 时释放鼠标；
    - 其他键交给 `keys.set(code, pressed)`。
  - **`Focused(false)`**：释放鼠标，`keys = MoveKeys::default()`（Review Focus 2）。
  - **`device_event`** 收到 `DeviceEvent::MouseMotion { delta }`：
    - 已锁定时调用 `camera.rotate(delta.0 as f32, delta.1 as f32)`；未锁定时忽略（Review Focus 3）；
    - 收到就立刻转，不等到下一帧（spec §5：转视角不进固定步长）。
  - **`RedrawRequested`**：
    - dt 取距上一帧的秒数，上限 `MAX_FRAME_DT`，第一帧为 0（Review Focus 4）；
    - 先调用 `camera.fly(keys.move_input(), dt)`，再 `render`。

- [ ] **Step 3: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
  - Expected: 全部通过，没有任何警告，dead_code 警告也应该消失了。

- [ ] **Step 4: 自动冒烟运行**：同 Task 4 Step 7，Expected 相同。

- [ ] **Step 5: 手动验收清单**（交付时由我执行）
  1. 运行 `cargo run`，点一下窗口：光标消失。动鼠标能转视角；WASD 在水平面上飞，空格上升，Shift 下降。
  2. 绕方块飞一圈，再从上面和下面看：顶面是草，底面是土，四个侧面的草边都在上方；没有缺失的面，也没有面画错位置（深度缓冲）。
  3. 飞进方块里面：看不到方块的内壁，因为从里面看是背面，被剔除掉了。
  4. 往后飞到 30–50 格远：方块变小，贴图不闪烁（mipmap）。
  5. 抬头和低头到底：视角停在接近垂直的位置，不会翻过去。
  6. 按 Esc：光标出现，再动鼠标视角不动；再点一下窗口，重新锁定。
  7. 按住 W 的同时 Alt+Tab 切走：光标被释放；切回来后相机没有继续飞（Review Focus 2）。
  8. X11 下运行（`WAYLAND_DISPLAY= cargo run`）：日志显示用的是 Confined；鼠标一直往同一个方向移动，视角能一直转下去（Review Focus 3）。
  9. 拖动窗口边缘改变大小：不 panic，方块不变形（Review Focus 1）。
  10. 按住 W 的同时最小化窗口，几秒后恢复：相机没有瞬移（Review Focus 4）。
  11. Mac 上把以上各项再走一遍，日志应显示 Locked。

- [ ] **Step 6: Commit**
  ```bash
  git add src
  git commit -m "M1: mouse grab and fly controls"
  ```

### Task 6: 学习笔记、简化和收尾

**Files:**
- Create: `docs/notes/M1.md`

**Interfaces:**
- Consumes: Task 1–5 的全部代码
- Produces: 无新接口

- [ ] **Step 1: 写 `docs/notes/M1.md`**（spec §3 第 5 条）
  - **概念**，用通俗的话讲，配 ASCII 示意图：
    - 从顶点到像素：顶点着色器 → 光栅化 → 片元着色器；顶点缓冲和索引缓冲；
    - 坐标变换链：世界坐标 → 视图 → 投影 → 裁剪空间 → 透视除法 → NDC；wgpu 的深度范围是 0..1；
    - yaw 和 pitch；为什么 pitch 要限制在 ±89°；
    - 深度缓冲：为什么需要它；为什么每帧清成 1.0；为什么窗口大小变了要重建；
    - 背面剔除和三角形绕序；为什么飞进方块以后看不到内壁；
    - UV 坐标和纹理数组（为什么不用图集）；`@interpolate(flat)`；
    - mipmap：远处的贴图为什么会闪；2×2 取平均的做法；直接平均 sRGB 字节为什么只是近似；
    - uniform buffer 和 bind group：CPU 怎么把相机矩阵交给 shader；
    - 鼠标锁定：Locked 和 Confined 的区别，各平台支持哪种，为什么要用原始位移；
    - 帧时间 dt，以及为什么要给它设上限。
  - **关键代码位置**：文件 + 函数名。
  - **实际踩到的坑**，以及怎么发现、怎么解决的。

- [ ] **Step 2: 简化**：对 `git diff main...HEAD -- src` 的改动跑 `/simplify`。

- [ ] **Step 3: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
  - Expected: 全部通过。
  - 再跑一次 Task 4 Step 7 的冒烟测试，Expected 相同。

- [ ] **Step 4: Commit**
  ```bash
  git add docs/notes/M1.md src
  git commit -m "M1: learning notes and simplification"
  ```

- [ ] **Step 5: 交付**
  - 告诉我运行命令和应该看到的效果，附上 Task 5 Step 5 的手动验收清单。
  - 等我确认后，把 `m1` squash 合并到 `main`，commit 信息为 `M1: textured cube and fly camera`，然后推送。
