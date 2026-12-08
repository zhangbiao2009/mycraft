# M6c：视锥剔除 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 不在视野里的区块不画，F3 冻结视锥：标题栏里画了的区块数明显少于加载了的区块数；冻结视锥后飞出去，能看到视野外的区块没有被画。

**Architecture:**
- 新文件 `src/frustum.rs`（纯逻辑，只用 glam）：
  - `Frustum`：从 view-projection 矩阵取出 6 个平面（Gribb–Hartmann），判断一个 `Aabb` 在不在视锥里；
  - `Aabb`：从一组点（网格的顶点）算出包围盒；
  - `FrustumFreeze`：F3 冻结时记住冻结那一刻的视锥。
- `src/debug.rs`：`DebugSettings` 加 `freeze_frustum`；新增 `DrawCounts`（这一帧画了几个区块、多少三角形）；标题文字加上画了几个区块和视锥状态。
- `src/renderer/mod.rs`：上传网格时算好包围盒；画的时候跳过视锥外的网格，记下 `DrawCounts`。
- `src/app.rs`：F3 切换冻结；标题用新的统计。

**Tech Stack:** 和 M6b 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3）。不加新依赖。

**Spec:** `voxel-game-spec.md`。M6c 在 §7；规则在 §6「区块加载」的"视锥剔除"、§4「调试信息」「调试开关的实现」里的 F3。对话里确认的做法记在下面 Global Constraints 的「已确认」里。

## Global Constraints

- 不加新依赖。edition 2024；注释用中文，日志和 panic 信息用英文；关键概念（平面方程、Gribb–Hartmann、包围盒和视锥的测试方法）在注释里解释。
- 纯逻辑代码（`frustum.rs`、`debug.rs`）严格 TDD，不能用 wgpu / winit 的类型。渲染器和 `app.rs` 不写单元测试，靠运行目测。
- spec §6「视锥剔除」：
  - 从 view-projection 矩阵中提取视锥的 6 个平面（Gribb–Hartmann 方法）；
  - 每个区块用 AABB 和视锥做测试，不在视野内的区块不画；
  - 区块 AABB 的 y 范围用网格实际的最低点和最高点。
- spec §4：F3 冻结 / 解冻视锥。冻结后，视锥剔除一直用冻结那一刻的视锥，相机可以自由飞出去。标题栏显示已加载区块数、本帧实际绘制的区块数、三角形数、VSync 状态、视锥是否冻结，仍是每 0.5 秒更新一次。
- **已确认**（对话里定下的）：
  - wgpu 的深度范围是 0..1（相机用 `directx` 投影），所以**近平面只取矩阵的第 3 行**（`row(2)`），不是 OpenGL 教程里的"第 4 行 + 第 3 行"。
  - 包围盒直接从网格顶点算：顶点已经是世界坐标，x、y、z 都取顶点的最小值和最大值。在 `set_chunk_mesh` 里算，所以挖、放方块后重建网格时也会更新。
  - 剔除用的矩阵和这一帧交给 GPU 的 `view_proj` 是同一个（同一个相机、同一个宽高比）。
  - 标题格式：`… | Planks | 289 chunks, 97 drawn | 31200 triangles | VSync on | Frustum live`，冻结时最后一段是 `Frustum frozen`。三角形数只算这一帧画了的网格。
  - 加载、卸载完全不受剔除和 F3 影响（照旧按距离）。
  - 不做：画出视锥的轮廓线、遮挡剔除、把区块竖着切成小段。
- 每个里程碑：`/simplify`；`cargo build`、`cargo test`、`cargo clippy --all-targets -- -D warnings`、`cargo fmt --check` 全过；学习笔记 `docs/notes/M6c.md`。命令里有管道时先 `set -o pipefail`。
- 一个任务里新加的公开条目，要到后面的任务才被用到时，先加 `#[allow(dead_code)]`，并在用到它的任务里删掉（那个任务的提交清单里写明这个文件）。

## Review Focus

1. **相机所在的区块、脚下的区块。** 相机在包围盒里面时，盒子一定算在视锥里，不能把身边的地面剔掉。（Task 1 `the_box_the_camera_is_in_is_inside`）
2. **只露出一角的区块。** 包围盒跨过视野边缘时要画，屏幕边上的地形不能整块消失。（Task 1 `a_box_crossing_an_edge_of_the_view_is_inside`）
3. **挖、放方块改变了网格的高度。** 比如在区块最高点上再放一块：包围盒要跟着变，不然这块方块在屏幕边缘时会被错剔。（没有单元测试：审查时确认 `edit_block` 和加载都经过 `set_chunk_mesh`，包围盒在那里重算）
4. **F3 解冻、再冻结。** 解冻后剔除马上跟着相机；再冻结时用新的视野，不是第一次冻结时的。（Task 1 `unfreezing_follows_the_camera_again_and_freezing_again_takes_the_new_view`）
5. **窗口改了大小。** 剔除要用新的宽高比，否则宽窗口两边的区块会被剔掉。（没有单元测试：审查时确认剔除用的 `Frustum` 来自 `render` 里交给 GPU 的那个 `view_proj`）

---

### Task 1: 视锥和包围盒（`src/frustum.rs`）

**Files:**
- Create: `src/frustum.rs`
- Modify: `src/main.rs`（加 `mod frustum;`，按字母顺序放在 `debug` 和 `hash` 之间）

**Interfaces:**
- Produces（Task 2 用）：
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Aabb { pub min: Vec3, pub max: Vec3 }`
    - `pub fn enclosing(points: impl IntoIterator<Item = Vec3>) -> Option<Aabb>`：包住所有点的最小的盒子；没有点时 `None`。
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Frustum { planes: [Vec4; 6] }`
    - `pub fn from_view_proj(view_proj: Mat4) -> Frustum`
    - `pub fn intersects(&self, aabb: &Aabb) -> bool`：盒子有一部分可能在视锥里就返回 true。
  - `#[derive(Default)] pub struct FrustumFreeze { frozen: Option<Frustum> }`
    - `pub fn frustum(&mut self, freeze: bool, current: Frustum) -> Frustum`：这一帧剔除用的视锥。

- [ ] **Step 1: 写失败的测试**

新建 `src/frustum.rs`，先只写模块注释和测试；在 `main.rs` 加 `mod frustum;`。测试用真的相机矩阵（`crate::camera::Camera`，纯逻辑，可以在测试里用）：垂直视角 70°、近平面 0.1、远平面 1000。宽高比取 1.0，这样在距离 d 处，视野的半宽和半高都是 tan 35° × d ≈ 0.7 d。

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;

    /// 相机在原点，看向 -Z，宽高比 1。
    fn looking_down_negative_z() -> Frustum {
        Frustum::from_view_proj(Camera::new(Vec3::ZERO, 0.0, 0.0).view_proj(1.0))
    }

    fn aabb(min: [f32; 3], max: [f32; 3]) -> Aabb {
        Aabb { min: Vec3::from(min), max: Vec3::from(max) }
    }

    #[test]
    fn the_box_around_points_spans_their_lowest_and_highest_coordinates() {
        let points = [Vec3::new(1.0, 5.0, 2.0), Vec3::new(3.0, -1.0, 0.0), Vec3::new(2.0, 7.0, 9.0)];
        assert_eq!(Aabb::enclosing(points), Some(aabb([1.0, -1.0, 0.0], [3.0, 7.0, 9.0])));
    }

    #[test]
    fn no_points_have_no_box() {
        assert_eq!(Aabb::enclosing([]), None);
    }

    #[test]
    fn a_box_straight_ahead_is_inside() {
        assert!(looking_down_negative_z().intersects(&aabb([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0])));
    }

    #[test]
    fn a_box_behind_the_camera_is_outside() {
        assert!(!looking_down_negative_z().intersects(&aabb([-1.0, -1.0, 9.0], [1.0, 1.0, 11.0])));
    }

    #[test]
    fn boxes_past_the_left_right_top_and_bottom_edges_are_outside() {
        let frustum = looking_down_negative_z();
        // 距离 9–11 处视野的半宽最多 7.7，这 4 个盒子都在 20 以外
        assert!(!frustum.intersects(&aabb([20.0, -1.0, -11.0], [22.0, 1.0, -9.0])));
        assert!(!frustum.intersects(&aabb([-22.0, -1.0, -11.0], [-20.0, 1.0, -9.0])));
        assert!(!frustum.intersects(&aabb([-1.0, 20.0, -11.0], [1.0, 22.0, -9.0])));
        assert!(!frustum.intersects(&aabb([-1.0, -22.0, -11.0], [1.0, -20.0, -9.0])));
        // 同样距离、离中心 5–6 的在视野里
        assert!(frustum.intersects(&aabb([5.0, -1.0, -11.0], [6.0, 1.0, -9.0])));
        assert!(frustum.intersects(&aabb([-1.0, -6.0, -11.0], [1.0, -5.0, -9.0])));
    }

    #[test]
    fn a_box_beyond_the_far_plane_is_outside() {
        let frustum = looking_down_negative_z();
        assert!(!frustum.intersects(&aabb([-1.0, -1.0, -1100.0], [1.0, 1.0, -1050.0])));
        assert!(frustum.intersects(&aabb([-1.0, -1.0, -990.0], [1.0, 1.0, -980.0])));
    }

    #[test]
    fn a_box_between_the_camera_and_the_near_plane_is_outside() {
        // wgpu 的深度是 0..1：近平面在 z = -0.1。按 OpenGL 的公式（第 4 行 + 第 3 行）取近平面，
        // 它会落在 z = -0.05，这个盒子就被当成在里面了。
        let frustum = looking_down_negative_z();
        assert!(!frustum.intersects(&aabb([-0.01, -0.01, -0.09], [0.01, 0.01, -0.06])));
        assert!(frustum.intersects(&aabb([-0.01, -0.01, -0.2], [0.01, 0.01, -0.15])));
    }

    #[test]
    fn a_box_crossing_an_edge_of_the_view_is_inside() {
        assert!(looking_down_negative_z().intersects(&aabb([-100.0, -1.0, -11.0], [100.0, 1.0, -9.0])));
    }

    #[test]
    fn the_box_the_camera_is_in_is_inside() {
        assert!(looking_down_negative_z().intersects(&aabb([-8.0, -8.0, -8.0], [8.0, 8.0, 8.0])));
    }

    #[test]
    fn follows_where_the_camera_is_and_where_it_looks() {
        // 在 (100, 70, 100)，yaw 90° 看向 +X：正前方的在，原来"前方"（-Z）的那边现在在左手边，不在
        let east = Frustum::from_view_proj(Camera::new(Vec3::new(100.0, 70.0, 100.0), 90f32.to_radians(), 0.0).view_proj(1.0));
        assert!(east.intersects(&aabb([109.0, 69.0, 99.0], [111.0, 71.0, 101.0])));
        assert!(!east.intersects(&aabb([99.0, 69.0, 89.0], [101.0, 71.0, 91.0])));
        // 在 (0, 100, 0) 低头 60°：斜下方 50 格处的在，正前方水平 50 格处的不在（偏了 60°，视野半角只有 35°）
        let down = Frustum::from_view_proj(Camera::new(Vec3::new(0.0, 100.0, 0.0), 0.0, -60f32.to_radians()).view_proj(1.0));
        assert!(down.intersects(&aabb([-1.0, 56.0, -26.0], [1.0, 58.0, -24.0])));
        assert!(!down.intersects(&aabb([-1.0, 99.0, -51.0], [1.0, 101.0, -49.0])));
    }

    #[test]
    fn a_frozen_frustum_stays_where_it_was_frozen() {
        let first = looking_down_negative_z();
        let later = Frustum::from_view_proj(Camera::new(Vec3::new(50.0, 0.0, 0.0), 1.0, 0.0).view_proj(1.0));
        let mut freeze = FrustumFreeze::default();
        assert_eq!(freeze.frustum(true, first), first);
        assert_eq!(freeze.frustum(true, later), first);
    }

    #[test]
    fn unfreezing_follows_the_camera_again_and_freezing_again_takes_the_new_view() {
        let first = looking_down_negative_z();
        let second = Frustum::from_view_proj(Camera::new(Vec3::new(50.0, 0.0, 0.0), 1.0, 0.0).view_proj(1.0));
        let third = Frustum::from_view_proj(Camera::new(Vec3::new(0.0, 0.0, 50.0), 2.0, 0.0).view_proj(1.0));
        let mut freeze = FrustumFreeze::default();
        freeze.frustum(true, first);
        assert_eq!(freeze.frustum(false, second), second);
        assert_eq!(freeze.frustum(true, third), third);
        assert_eq!(freeze.frustum(true, first), third);
    }
}
```

- [ ] **Step 2: 运行，确认失败**

Run: `cargo test frustum::`
Expected: 编译失败，找不到 `Frustum`、`Aabb`、`FrustumFreeze`。

- [ ] **Step 3: 实现**

模块注释讲清楚（可以配 ASCII 图）：
- 视锥是什么；
- 平面方程 `n·p + d`，≥ 0 在里面；
- Gribb–Hartmann 的推导：点在裁剪空间里满足 `-w ≤ x ≤ w`、`-w ≤ y ≤ w`、`0 ≤ z ≤ w` 才看得见，而 `x = row0·(p, 1)`、`w = row3·(p, 1)`，所以 `x ≥ -w` 就是 `(row3 + row0)·(p, 1) ≥ 0`，正好是世界空间里的一个平面；
- 为什么近平面是 `row2` 而不是 `row3 + row2`；
- 平面不用归一化（只看正负号，不算距离）；
- 包围盒的测法，以及它"宁可多画、不会少画"的性质：盒子在角落外侧时可能被判成在里面，多画一个区块，没关系。

各项实现：
- `Frustum::from_view_proj`：用 `Mat4::row` 取行。6 个平面依次是：
  - `row3 + row0`（左）、`row3 - row0`（右）；
  - `row3 + row1`（下）、`row3 - row1`（上）；
  - `row2`（近）、`row3 - row2`（远）。

  `Vec4` 的 xyz 是法线，w 是 d。
- `Frustum::intersects`：对每个平面，取盒子在法线方向上最远的那个角（法线某个分量 ≥ 0 就取 `max` 的那一维，否则取 `min`）。这个角都在平面外侧（`n·p + d < 0`），整个盒子就在外面，返回 false。6 个平面都过了返回 true。
- `Aabb::enclosing`：逐点取 `min` / `max`。
- `FrustumFreeze::frustum`：`freeze` 为 true 时返回记住的视锥（第一次就记下 `current`）；为 false 时忘掉记住的，返回 `current`。

在 `Aabb`、`Frustum`、`FrustumFreeze` 上加 `#[allow(dead_code)]`（Task 2 删掉）。

- [ ] **Step 4: 运行，确认通过**

Run: `cargo test frustum::`
Expected: 12 个测试全部通过。

Run: `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 5: 提交**

```bash
git add src/frustum.rs src/main.rs
git commit -m "M6c: frustum planes and bounding boxes"
```

---

### Task 2: 只画视锥里的区块，F3 冻结视锥（`src/debug.rs`、`src/renderer/mod.rs`、`src/app.rs`）

**Files:**
- Modify: `src/debug.rs`
- Modify: `src/renderer/mod.rs`
- Modify: `src/app.rs`
- Modify: `src/frustum.rs`（删掉 Task 1 加的 `#[allow(dead_code)]`）

**Interfaces:**
- Consumes（Task 1）：`Aabb::enclosing`、`Frustum::from_view_proj`、`Frustum::intersects`、`FrustumFreeze::frustum`。
- Produces：
  - `DebugSettings` 新字段 `pub freeze_frustum: bool`，默认 false。
  - `#[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct DrawCounts { pub chunks: usize, pub triangles: u32 }`（`debug.rs`）。
  - `pub fn stats_text(report: &FrameReport, position: Vec3, mode: Mode, selected: Block, loaded: usize, drawn: DrawCounts, settings: &DebugSettings) -> String`。原来的 `vsync: bool` 换成 `settings`，参数正好 7 个，不触发 clippy 的 `too_many_arguments`。
  - `Renderer::drawn(&self) -> DrawCounts`：上一次 `render` 画了多少。

- [ ] **Step 1: 写失败的测试**

`debug.rs` 里：

把 `debug_settings_start_with_culling_and_vsync_on` 改名为 `debug_settings_start_with_culling_and_vsync_on_and_the_frustum_live`，加一句 `assert!(!settings.freeze_frustum);`。

把 `stats_text_shows_fps_frame_time_position_mode_block_chunks_triangles_and_vsync` 换成：

```rust
#[test]
fn stats_text_shows_loaded_and_drawn_chunks_drawn_triangles_vsync_and_the_frustum() {
    let report = FrameReport { fps: 64.0, frame_ms: 15.625 };
    let drawn = DrawCounts { chunks: 97, triangles: 31200 };
    assert_eq!(
        stats_text(&report, Vec3::new(0.5, 66.62, -3.27), Mode::Walk, Block::Planks, 289, drawn, &DebugSettings::default()),
        "64 FPS | 15.6 ms | xyz 0.5 66.6 -3.3 | walk | Planks | 289 chunks, 97 drawn | 31200 triangles | VSync on | Frustum live"
    );
    let settings = DebugSettings { vsync: false, freeze_frustum: true, ..DebugSettings::default() };
    assert_eq!(
        stats_text(&report, Vec3::ZERO, Mode::Fly, Block::Grass, 0, DrawCounts::default(), &settings),
        "64 FPS | 15.6 ms | xyz 0.0 0.0 0.0 | fly | Grass | 0 chunks, 0 drawn | 0 triangles | VSync off | Frustum frozen"
    );
}
```

- [ ] **Step 2: 运行，确认失败**

Run: `cargo test debug::`
Expected: 编译失败，没有 `freeze_frustum` 字段、找不到 `DrawCounts`。

- [ ] **Step 3: 实现 `debug.rs`**

- 加 `freeze_frustum`，注释：F3，冻结后剔除一直用冻结那一刻的视锥，飞出去能从外面看到哪些区块没画。
- 加 `DrawCounts` 和新的 `stats_text`。
- `DebugSettings` 和 `stats_text` 的文档注释改成 F1–F4、新的标题例子。

- [ ] **Step 4: 渲染器**

- `Mesh` 加 `bounds: Aabb`，在 `set_chunk_mesh` 里用 `Aabb::enclosing(vertices.iter().map(|v| Vec3::from(v.position)))` 算。这时 `indices` 不空，顶点也一定不空，用 `expect`。
- `Renderer` 加 `frozen_frustum: FrustumFreeze` 和 `drawn: DrawCounts`。
- `render` 里：
  - 用已经算好的 `view_proj` 得到 `Frustum::from_view_proj(view_proj)`；
  - 经 `self.frozen_frustum.frustum(settings.freeze_frustum, …)` 得到这一帧剔除用的视锥；
  - 画区块的循环只画 `intersects` 的网格，同时数区块数和三角形数（`index_count / 3`），循环结束后存进 `self.drawn`。
- 加 `pub fn drawn(&self) -> DrawCounts`。`triangle_count` 留着，启动日志里的总三角形数还要用。
- `meshes` 字段上"每个区块一次 draw call"的注释补一句：M6c 起只有视锥里的区块才画。

- [ ] **Step 5: `app.rs`**

- 按键里加 `KeyCode::F3 => toggle(&mut self.debug.freeze_frustum, "Frozen frustum")`，放在 F2 和 F4 之间。
- 标题改成 `debug::stats_text(&report, …, self.world.meshed_count(), renderer.drawn(), &self.debug)`。标题在 `render` 之前生成，所以显示的是上一帧的数，注释里写一句。
- `debug` 字段的注释改成 F1 / F2 / F3 / F4。
- 删掉 `frustum.rs` 里 Task 1 加的 `#[allow(dead_code)]`。

- [ ] **Step 6: 运行，确认通过**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过，没有 dead_code 警告。

- [ ] **Step 7: 运行游戏看一眼**

Run: `RUST_LOG=warn,mycraft=info cargo run`。桌面锁着或用户在用时，放在 Xephyr `:5` 里跑。
Expected：
- 标题栏显示 `289 chunks, N drawn`，N 明显小于 289；
- 按 F3，日志出现 `Frozen frustum: true`，标题变成 `Frustum frozen`；
- 再按一次，标题变回 `Frustum live`。

- [ ] **Step 8: 提交**

```bash
git add src/debug.rs src/renderer/mod.rs src/app.rs src/frustum.rs
git commit -m "M6c: draw only the chunks in view, F3 freezes the frustum"
```

---

### Task 3: 冒烟测试、简化、变异测试和学习笔记

**Files:**
- Create: `docs/notes/M6c.md`
- Modify: `/simplify` 和变异测试改到的文件

- [ ] **Step 1: 冒烟测试**

照 M6b 的冒烟脚本改一份，在 Xephyr `:5` 里跑，不碰用户的桌面。检查：
- 启动后标题里的 `drawn` 在已加载区块数的一半左右或更少（视野横向约 100°，再加上身边的区块）；
- 原地转一圈（鼠标横移），每个方向 `drawn` 都明显小于已加载数，截图上看不到缺块；
- 按 F3，标题出现 `Frustum frozen`；然后转身 180°、往后飞出去，截图能看到冻结那一刻视野里的一块扇形地形，其余地方是天空；
- 再按 F3，标题回到 `Frustum live`，画面恢复完整；
- 关窗口正常退出，退出码 0；日志里没有 panic、ERROR、看门狗的输出。

记下开关 F3 前后的 `drawn` 和三角形数，写进笔记。

- [ ] **Step 2: `/simplify`**

范围是 `git diff main...HEAD -- src`。说明以下几点：
- 这是学习项目，中文注释必须保留；
- 不加 M6c 以外的功能：不画视锥轮廓线、不做遮挡剔除、不把区块竖着切；雾是 M7、存档是 M8；
- 纯逻辑模块不能依赖 wgpu / winit；
- 不加依赖。

按结果修改，跳过的写明原因。

- [ ] **Step 3: 变异测试**

```sh
cargo mutants -f src/frustum.rs -f src/debug.rs
```

存活的变异逐个看：
- 真的漏了就补测试：新测试在变异后的代码上失败、在原来的代码上通过。
- 等价变异在笔记里说明。例如法线分量正好是 0 时，`>= 0` 改成 `> 0` 选到的角不同，但点乘结果一样。

cargo-mutants 不删语句，所以手动改一下这几处，确认有测试失败：
- 6 个平面里任意一个去掉（循环少检查一个）；
- 近平面换成 `row3 + row2`；
- `FrustumFreeze` 解冻时不忘掉记住的视锥。

- [ ] **Step 4: 写 `docs/notes/M6c.md`**，和前几份笔记一样的结构：
  1. 为什么要视锥剔除：开 F3 前后画了几个区块、多少三角形（冒烟测试的数字）；
  2. 平面方程：一个平面怎么用 4 个数表示，正负号表示在哪一边；
  3. Gribb–Hartmann：从裁剪空间的不等式推出 6 个平面（配 ASCII 图），为什么 wgpu 的近平面只取第 3 行；
  4. 包围盒和视锥的测试：取法线方向最远的角，"宁可多画、不会少画"，为什么 y 用网格实际的高度；
  5. F3 冻结视锥：画面跟着相机、剔除停在原地，飞出去看到的是什么；
  6. 变异测试的结果；
  7. 关键代码在哪（表格）；
  8. 踩到的坑。

- [ ] **Step 5: 全部检查**

Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 全部通过。

- [ ] **Step 6: 提交**

```bash
git add -A src docs/notes/M6c.md
git commit -m "M6c: notes, cleanup and mutation tests"
```
