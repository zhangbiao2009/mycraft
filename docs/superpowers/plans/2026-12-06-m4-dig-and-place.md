# M4：挖方块和放方块 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 屏幕中间有准星，瞄准的方块有黑色线框；鼠标左键挖掉方块，右键在瞄准的面外面放一个方块，数字键 1–7 选方块类型；不能把方块放在自己身上；在区块边界处挖和放，两边区块的网格都立刻更新。

**Architecture:** 先用 TDD 写五块纯逻辑代码，都不依赖 wgpu 和 winit：
- `world/block.rs` 加木板和快捷栏（1–7 对应哪种方块），`renderer/texture.rs` 加木板贴图；
- `src/raycast.rs`：体素射线遍历（Amanatides & Woo 的 DDA）；
- `src/player.rs`：玩家 AABB（由相机位置和眼睛高度算出）和"方块与 AABB 是否重叠"；
- `world/mod.rs` 的 `World`：按世界坐标读写方块，改了方块以后告诉调用方哪些区块的网格要重建；
- `renderer/overlay.rs` 的上半部分：准星和选中框的顶点（纯几何）。

然后 `renderer/overlay.rs` 的下半部分和 `overlay.wgsl` 画准星和选中框，`app.rs` 把世界存下来，每帧做射线拾取，处理鼠标和数字键，改完方块同步重建网格。

**Tech Stack:** 和 M3 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3、bytemuck 1.25.2），不加新依赖。

**Spec:** `voxel-game-spec.md`。M4 在 §7，用到的规则在：
- §4「坐标系」「世界边界和未加载区域」「方块类型」「操作」「鼠标锁定」「调试信息」；
- §5 模块划分（`raycast.rs`、`player.rs`、`overlay.wgsl`）；
- §6「准星和选中框」「贴图」「射线拾取」，以及「玩家与碰撞」里的 AABB 尺寸。

## Global Constraints

- 不加新依赖。
- M0–M3 的规则照旧：
  - edition 2024；注释用中文，日志和 panic 信息用英文；关键的图形学概念在注释里解释；
  - 渲染、窗口、输入代码不写单元测试，也不做 mock；
  - 纯逻辑代码严格 TDD，并且不能用 wgpu / winit 的类型（spec §3.3）。
- `Block` 的顺序固定为 spec 的 `Air = 0, Grass, Dirt, Stone, Sand, Wood, Leaves, Planks`，M4 加上 `Planks = 7`。贴图一共 9 张，木板是第 9 张（层号 8）。
- 世界边界（spec §4）：方块的 y 范围是 `0..=127`；不能在 y 范围外放方块；**射线拾取时，y 范围外和未加载的区块当作空气**（打不中）。
- 射线拾取（spec §6）：
  - Amanatides & Woo 的体素 DDA，从相机位置沿视线方向，最远 **6 格**；
  - 返回命中的方块坐标和命中面的法线；
  - **起始格忽略**；视线方向某个分量为 0 时不能出现 NaN，要有单元测试；
  - 挖：把命中的方块设为空气；放：在"命中方块 + 法线"的格子放新方块，**不能和玩家 AABB 重叠**，也不能在 y 范围外。
- 玩家 AABB（spec §6）：宽 0.6、高 1.8，眼睛高度 1.62。M4 由相机位置算出，M5 再用于碰撞。
- 改方块后**在主线程上立即同步重建**所在区块的网格；方块在区块边上时，挨着的邻居区块也要重建（对角区块到 M7 加 AO 时才需要）。
- 准星：屏幕中心的小十字，大小固定为若干像素，按窗口宽高比修正，不被拉伸；**不做深度测试**，永远在最上层。
- 选中框：瞄准方块的线框（`LineList`），放大到 **1.002 倍**防止 z-fighting；**开深度测试**，被挡住的部分不画。
- 鼠标（spec §4）：左键第一次点击窗口时锁定鼠标，**这一次不算挖**；锁定后左键挖、右键放。1–7 选方块类型。
- 标题栏（spec §4「调试信息」）这次加上**玩家坐标**和**当前选中的方块**。已加载 / 绘制的区块数和视锥冻结状态留到 M6。
- 各任务写的代码要到 Task 6、7 才会被主程序调用，中间出现 dead_code 警告是正常的，不要加 `#[allow(dead_code)]`。clippy 零警告从 Task 7 开始检查。
- 分支 `m4`，每个任务提交一次。验收后 squash 合并到 `main`，commit 信息为 `M4: dig and place blocks`。里程碑结束时跑 `/simplify`，之后 build / test / clippy / fmt 全部通过。

## 这次做的取舍（请确认）

1. **木板在这一步加**（M3 留下来的）：方块 id 7，第 9 张贴图是横向的木板，每 4 行一块板，板和板之间有一道深色的缝。
2. **快捷栏**：数字键 1–7 依次是 草、土、石头、沙子、木头、树叶、木板（就是 spec 里除了空气以外的 7 种方块，按 id 顺序）。启动时选中 1（草）。
3. **相机起点改成"站在地上"**：出生点那一列 (0.5, _, 0.5) 的地面以上，眼睛高 1.62，朝向不变（看向 -Z、低头 20°）。这样一启动就能瞄到前面 4–5 格的地面，选中框马上可见；也是 M5 出生点的位置。M3 是在地面以上 12 格俯瞰。
4. **射线只打得中"有网格的区块"**：中间 (2R+1)² = 289 个区块。最外一圈只有数据、不画，当作没加载（打不中、也改不了），否则飞到世界外面会选中看不见的方块。为此 `World` 记住生成时的中心和渲染半径，顺带解决 M3 评审提的"中心和半径在 `load_world` 里写两遍"。
5. **准星**：两个细长的矩形（用三角形画，不用 `LineList`，线宽才可控），长 20、粗 2 个逻辑像素，乘以窗口的缩放比例（Retina 屏上是 40 × 4 个物理像素）。用"反色"混合：准星的颜色是它后面像素颜色的反色，在天空和地面上都看得清。
6. **选中框**：黑色线框，`LineList` 画 12 条棱，深度比较用 `LessEqual`，不写深度。
7. **放方块的规则**：目标格必须是空气，在 y 0..=127 里，在有网格的区块里，并且不和玩家 AABB 重叠。只是贴着（比如正好在脚底下）不算重叠，可以放。放不了时日志说明原因。
8. **只在鼠标锁定时挖和放**。没锁定时右键什么也不做；锁定用的那一次左键不挖（M1 已经是这样）。
9. **日志**：每次挖、放打一行 `Dug Stone at [x, y, z]: remeshed 2 chunks in 0.61 ms`，用来确认"一个区块大约 1 ms"。
10. **不做的**：方块不受重力（挖掉树干，树叶悬在空中；沙子也不会掉）；y = 0 那层能挖，挖穿以后从洞里往下看是天空色（spec 规定 y < 0 当作实心，但那里没有网格），不加基岩。

## Review Focus

按 spec，渲染、窗口和输入代码不写单元测试，所以第 1、2 条放进 Task 7 的冒烟测试和手动验收；第 3、4、5 条由单元测试覆盖：

1. **锁定鼠标的那一次点击。** 用来锁定鼠标的那一次左键不能挖掉方块；没锁定时右键也不能放方块。（Task 7 手动验收）
2. **准星和选中框的显示。** 拉成竖长条的窗口、Retina 屏上，准星不变形、在正中；选中框不闪烁，被前面的方块挡住的部分不画；F1 线框、F2 背面剔除不影响准星和选中框。（Task 5 的测试管准星的尺寸，其余靠 Task 7 手动验收）
3. **视线方向有分量为 0、起点正好在格线上。** 平视、正对着 X 或 Z 轴看是最常见的情况，不能出现 NaN、不能卡死、不能跳过方块。（Task 2 `zero_direction_components_never_move_along_those_axes`）
4. **相机在方块里面。** 飞行模式能飞进地里：射线忽略相机所在的格子；放方块不能放进自己所在的位置。（Task 2 `the_block_the_ray_starts_in_is_ignored`、Task 3 的 AABB 测试）
5. **区块边界和负数坐标。** 出生点在 x = 0、z = 0 两条区块边界的交点上，一半的区块坐标是负数：在边界两侧挖和放，两边网格都要正确更新。（Task 4 `digging_on_a_chunk_border_updates_both_meshes`）

---

## 文件结构

| 文件 | 改动 | 职责 |
|---|---|---|
| `src/world/block.rs` | 改 | 加 `Planks`、`TextureLayer::Planks`、`Block::HOTBAR` |
| `src/renderer/texture.rs` | 改 | 木板贴图 |
| `src/raycast.rs` | 新建 | `RayHit`、`raycast` |
| `src/player.rs` | 新建 | `Aabb`、`player_aabb`、`EYE_HEIGHT` |
| `src/camera.rs` | 改 | `position()`、`forward()` 改成 `pub` |
| `src/world/mod.rs` | 改 | `World` 记住中心和半径；`is_meshed`、`meshed_chunks`、`mesh`、`block`、`set_block` |
| `src/renderer/overlay.rs` | 新建 | 准星和选中框的顶点（纯几何，Task 5）；管线、缓冲和绘制（Task 6） |
| `src/renderer/shaders/overlay.wgsl` | 新建 | 准星和选中框的 shader |
| `src/renderer/mod.rs` | 改 | 持有 `Overlay`；`set_selection`；改窗口大小时更新准星 |
| `src/debug.rs` | 改 | 标题栏加坐标和选中的方块 |
| `src/app.rs` | 改 | 存 `World`；射线拾取、挖、放、选方块；相机起点 |
| `src/main.rs` | 改 | `mod player;`、`mod raycast;` |
| `docs/notes/M4.md` | 新建 | 学习笔记 |

---

### Task 1: 木板和快捷栏

**Files:**
- Modify: `src/world/block.rs`、`src/renderer/texture.rs`

**Interfaces:**
- Produces:
  - `Block::Planks`（id 7），所有面都用 `TextureLayer::Planks`（层号 8），不透明；
  - `TextureLayer::ALL` 变成 9 个；
  - `pub const HOTBAR: [Block; 7]`（`impl Block` 里）：`[Grass, Dirt, Stone, Sand, Wood, Leaves, Planks]`，数字键 1–7 依次对应。

- [ ] **Step 1: 写失败的测试**
  - `block.rs`：
    - `block_ids_follow_the_spec_order` 加上 `Block::Planks`，期望 `[0, 1, 2, 3, 4, 5, 6, 7]`；
    - `single_texture_blocks_look_the_same_on_every_face` 加上 `(Block::Planks, TextureLayer::Planks)`；
    - `only_air_and_leaves_are_transparent` 的不透明列表加上 `Block::Planks`；
    - 新测试：

```rust
#[test]
fn the_hotbar_holds_every_block_except_air_in_id_order() {
    assert_eq!(Block::HOTBAR.map(|b| b as u8), [1, 2, 3, 4, 5, 6, 7]);
}
```

  - `texture.rs` 新测试：

```rust
/// 木板：每 4 行一块板，每块板最下面一行是深色的缝。
#[test]
fn planks_have_dark_seams_between_boards() {
    let img = generate(TextureLayer::Planks);
    let row_brightness = |y: u32| -> u32 {
        (0..TEXTURE_SIZE)
            .map(|x| pixel(&img, x, y))
            .map(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]))
            .sum()
    };
    for board in 0..4 {
        let seam = board * 4 + 3;
        for y in board * 4..seam {
            assert!(row_brightness(seam) < row_brightness(y), "seam {seam} vs row {y}");
        }
    }
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test`
  - Expected: 编译失败，找不到 `Block::Planks`、`TextureLayer::Planks`、`Block::HOTBAR`。

- [ ] **Step 3: 实现**
  - `block.rs`：加 `Planks`、`TextureLayer::Planks = 8`、`HOTBAR`。
  - `texture.rs`：
    - 木板的颜色：调色板 `[[186, 150, 96], [176, 140, 88], [194, 158, 104], [168, 134, 82]]`，按 `(x, y)` 取 hash；
    - `y % 4 == 3` 的那一行是缝，颜色固定为 `[128, 98, 60]`；
    - 新种子 `PLANKS_SEED = 9`。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 80 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M4: planks block, texture and hotbar order"`

---

### Task 2: 射线拾取

**Files:**
- Create: `src/raycast.rs`
- Modify: `src/main.rs`（`mod raycast;`）

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct RayHit { pub block: IVec3, pub normal: IVec3 }`：`normal` 是命中面朝外的方向（射线从哪个面进入方块），`block + normal` 就是放新方块的格子；
  - `pub fn raycast(origin: Vec3, direction: Vec3, max_distance: f32, is_solid: impl Fn(IVec3) -> bool) -> Option<RayHit>`：
    - `direction` 不需要是单位向量，函数里先归一化；长度为 0 时返回 `None`；
    - 距离按归一化以后的方向算：射线**进入**某一格时走过的距离不超过 `max_distance`，才检查这一格；
    - 不检查 `origin` 所在的格子（起始格忽略）。

- [ ] **Step 1: 写失败的测试**

```rust
/// 只有 `cells` 里的格子是实心的。
fn solid_at(cells: &[IVec3]) -> impl Fn(IVec3) -> bool + '_ {
    move |p| cells.contains(&p)
}

#[test]
fn hits_the_floor_below_with_an_upward_normal() {
    let hit = raycast(Vec3::new(0.5, 5.5, 0.5), Vec3::NEG_Y, 6.0, solid_at(&[IVec3::new(0, 2, 0)]));
    assert_eq!(hit, Some(RayHit { block: IVec3::new(0, 2, 0), normal: IVec3::Y }));
}

#[test]
fn hits_a_wall_ahead_with_a_normal_pointing_back() {
    let hit = raycast(Vec3::splat(0.5), Vec3::X, 6.0, solid_at(&[IVec3::new(3, 0, 0)]));
    assert_eq!(hit, Some(RayHit { block: IVec3::new(3, 0, 0), normal: IVec3::NEG_X }));
}

#[test]
fn works_at_negative_coordinates() {
    // 从 (-0.5, 0.5, -0.5) 往 -X 看：经过 x = -2，在 x = -3 命中，是从它的 +X 面进去的。
    let hit = raycast(
        Vec3::new(-0.5, 0.5, -0.5),
        Vec3::NEG_X,
        6.0,
        solid_at(&[IVec3::new(-3, 0, -1)]),
    );
    assert_eq!(hit, Some(RayHit { block: IVec3::new(-3, 0, -1), normal: IVec3::X }));
}

#[test]
fn a_diagonal_ray_reports_the_face_it_entered_through() {
    // 方向 (2, 1, 0)：先跨过 x = 1 进入 (1, 0, 0)，再跨过 y = 1 进入 (1, 1, 0)，是从下面进去的。
    let hit = raycast(Vec3::splat(0.5), Vec3::new(2.0, 1.0, 0.0), 6.0, solid_at(&[IVec3::new(1, 1, 0)]));
    assert_eq!(hit, Some(RayHit { block: IVec3::new(1, 1, 0), normal: IVec3::NEG_Y }));
}

#[test]
fn zero_direction_components_never_move_along_those_axes() {
    // 起点正好在格线上（x = 2.0、y = 5.0），方向只有 z 分量：x、y 轴上不能算出 0 / 0 = NaN。
    let visited = std::cell::RefCell::new(Vec::new());
    let hit = raycast(Vec3::new(2.0, 5.0, 0.5), Vec3::Z, 6.0, |p| {
        visited.borrow_mut().push(p);
        p.z == 3
    });
    assert_eq!(hit, Some(RayHit { block: IVec3::new(2, 5, 3), normal: IVec3::NEG_Z }));
    assert!(visited.borrow().iter().all(|p| p.x == 2 && p.y == 5));
}

#[test]
fn nothing_beyond_the_reach_is_hit() {
    // 起点 x = 0.5：x = 6 那一格在 5.5 处进入，够得着；x = 7 在 6.5 处进入，够不着。
    let start = Vec3::splat(0.5);
    assert!(raycast(start, Vec3::X, 6.0, solid_at(&[IVec3::new(6, 0, 0)])).is_some());
    assert_eq!(raycast(start, Vec3::X, 6.0, solid_at(&[IVec3::new(7, 0, 0)])), None);
}

#[test]
fn the_block_the_ray_starts_in_is_ignored() {
    let inside = IVec3::ZERO;
    assert_eq!(raycast(Vec3::splat(0.5), Vec3::X, 6.0, solid_at(&[inside])), None);
    let hit = raycast(Vec3::splat(0.5), Vec3::X, 6.0, solid_at(&[inside, IVec3::new(2, 0, 0)]));
    assert_eq!(hit, Some(RayHit { block: IVec3::new(2, 0, 0), normal: IVec3::NEG_X }));
}

#[test]
fn a_zero_direction_hits_nothing() {
    assert_eq!(raycast(Vec3::splat(0.5), Vec3::ZERO, 6.0, |_| true), None);
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test raycast`
  - Expected: 编译失败，找不到 `raycast`、`RayHit`。

- [ ] **Step 3: 实现**（Amanatides & Woo）
  - 每个轴各记三个量：
    - `step`：方向分量的符号，±1；分量为 0 时是 0；
    - `t_max`：沿射线走多远会跨过这个轴上的下一条格线；
    - `t_delta`：跨过一整格要走多远，等于 `1 / |方向分量|`。
  - 分量为 0 的轴，`t_max` 和 `t_delta` 都直接设成 `f32::INFINITY`，不做除法：起点正好在格线上时，`0 / 0` 会得到 NaN，而 NaN 和谁比较都是 false，会让"挑最小的 `t_max`"挑错轴。
  - 循环：
    1. 挑 `t_max` 最小的轴；
    2. 如果这个 `t_max` 已经超过 `max_distance`，返回 `None`；
    3. 沿这个轴走一格，法线是 `-step`（射线从这一面进入新格子）；
    4. 检查新格子，是实心就返回；否则这个轴的 `t_max += t_delta`，继续。
  - 起点所在的格子从来不检查，"起始格忽略"就是这么来的。
  - 注释配 ASCII 图讲清楚：为什么不能按固定步长（比如每 0.1 格）采样（会漏掉只擦过一个角的格子，也算不出法线）；`t_max`、`t_delta` 的含义。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 88 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M4: voxel raycast (Amanatides & Woo DDA)"`

---

### Task 3: 玩家 AABB

**Files:**
- Create: `src/player.rs`
- Modify: `src/main.rs`（`mod player;`）、`src/camera.rs`

**Interfaces:**
- Produces（`src/player.rs`）：
  - `pub const EYE_HEIGHT: f32 = 1.62;`，以及私有常量 `PLAYER_WIDTH = 0.6`、`PLAYER_HEIGHT = 1.8`；
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Aabb { pub min: Vec3, pub max: Vec3 }`；
  - `pub fn player_aabb(eye: Vec3) -> Aabb`：脚底在 `eye.y - EYE_HEIGHT`，头顶在脚底 + 1.8，x、z 方向以眼睛为中心各 ±0.3；
  - `Aabb::overlaps_block(&self, block: IVec3) -> bool`：和方块 `[x, x+1) × [y, y+1) × [z, z+1)` 有没有重叠。**只是贴着不算**：三个轴都要 `min < 方块的上界 && 方块的下界 < max`。
- Produces（`src/camera.rs`）：`pub fn position(&self) -> Vec3`；`forward()` 改成 `pub`（射线拾取的方向）。

- [ ] **Step 1: 写失败的测试**

```rust
#[test]
fn the_player_is_0_6_wide_and_1_8_tall_with_eyes_1_62_above_the_feet() {
    let aabb = player_aabb(Vec3::new(0.5, 65.62, 0.5));
    assert!(aabb.min.abs_diff_eq(Vec3::new(0.2, 64.0, 0.2), 1e-4));
    assert!(aabb.max.abs_diff_eq(Vec3::new(0.8, 65.8, 0.8), 1e-4));
}

#[test]
fn blocks_at_the_feet_and_at_the_head_overlap_the_player() {
    let aabb = player_aabb(Vec3::new(0.5, 65.62, 0.5));
    assert!(aabb.overlaps_block(IVec3::new(0, 64, 0)));
    assert!(aabb.overlaps_block(IVec3::new(0, 65, 0)));
}

/// 用二进制能精确表示的数（0.25、0.75……），"正好贴着"才不受浮点误差影响。
#[test]
fn a_block_that_only_touches_the_box_does_not_overlap() {
    let aabb = Aabb { min: Vec3::new(0.25, 64.0, 0.25), max: Vec3::new(0.75, 65.75, 0.75) };
    assert!(!aabb.overlaps_block(IVec3::new(0, 63, 0))); // 脚底下那格，顶面贴着脚底
    assert!(!aabb.overlaps_block(IVec3::new(0, 66, 0))); // 头顶上面那格
    assert!(!aabb.overlaps_block(IVec3::new(1, 64, 0))); // 旁边那格
    assert!(aabb.overlaps_block(IVec3::new(0, 65, 0)));
}

#[test]
fn a_player_on_a_block_corner_overlaps_all_four_columns() {
    // 站在 (0, 0) 这个角上：身体横跨 x = -1、0 和 z = -1、0 四列，包括负数坐标那几列。
    let aabb = player_aabb(Vec3::new(0.0, 65.62, 0.0));
    for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
        assert!(aabb.overlaps_block(IVec3::new(x, 64, z)), "({x}, {z})");
    }
    assert!(!aabb.overlaps_block(IVec3::new(1, 64, 0)));
    assert!(!aabb.overlaps_block(IVec3::new(-2, 64, 0)));
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test player`
  - Expected: 编译失败，找不到 `player_aabb`、`Aabb`。

- [ ] **Step 3: 实现** `player.rs`，加上 `camera.rs` 的 `position()`，再把 `forward()` 改成 `pub`。模块注释说明：M4 只用 AABB 检查"能不能把方块放在这里"，M5 再拿它做碰撞；AABB 是什么（和坐标轴对齐的长方体，判断重叠只要三个轴分别比较区间）。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 92 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M4: player AABB from the camera position"`

---

### Task 4: 在 World 里读写方块

**Files:**
- Modify: `src/world/mod.rs`

**Interfaces:**
- Consumes: M3 的 `chunks_in_radius`、`neighborhood`、`mesher::mesh_chunk`、`chunk::split_block_pos`
- Produces（`World` 的新字段 `center: IVec2`、`render_distance: i32`，由 `generate` 记下来）：
  - `pub fn is_meshed(&self, chunk_pos: IVec2) -> bool`：在以 `center` 为中心、半径 `render_distance` 的正方形里；
  - `pub fn meshed_chunks(&self) -> impl Iterator<Item = IVec2>`：就是 `chunks_in_radius(center, render_distance)`；
  - `pub fn mesh(&self, chunk_pos: IVec2) -> Option<(Vec<Vertex>, Vec<u32>)>`：不是 `is_meshed` 的区块返回 `None`，否则用 `neighborhood` 和 `mesh_chunk` 生成网格；
  - `pub fn block(&self, pos: IVec3) -> Option<Block>`：y 不在 0..128 里、或者所在区块不是 `is_meshed`，返回 `None`（当作"没加载"）；
  - `pub fn set_block(&mut self, pos: IVec3, block: Block) -> Vec<IVec2>`：`block(pos)` 是 `None` 时什么也不改，返回空的；否则改掉这一格，返回网格需要重建的区块：所在区块，以及方块在区块边上（区块内 x 或 z 是 0 或 15）时挨着的、`is_meshed` 的邻居。

- [ ] **Step 1: 写失败的测试**（`world/mod.rs` 的测试模块，复用 M3 的 `brute_force_faces`）

```rust
/// y = 30 在任何地方都是石头：地面最低 40，表面 4 层（草和 3 层土，或 4 层沙）以下全是石头，即 y ≤ 36。
const DEEP: i32 = 30;

#[test]
fn only_chunks_inside_the_render_distance_are_meshed() {
    let world = World::generate(SEED, IVec2::new(3, -2), 1);
    assert_eq!(world.meshed_chunks().count(), 9);
    assert!(world.meshed_chunks().all(|pos| world.is_meshed(pos)));
    assert!(!world.is_meshed(IVec2::new(5, -2))); // 最外一圈：只有数据
    assert!(world.mesh(IVec2::new(5, -2)).is_none());
}

#[test]
fn block_reads_the_right_chunk_even_at_negative_coordinates() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    for pos in [IVec3::new(-1, 60, -1), IVec3::new(-16, 45, 15), IVec3::new(5, 70, -9)] {
        let (chunk, local) = split_block_pos(pos);
        assert_eq!(world.block(pos), Some(world.chunks[&chunk].get(local)), "{pos}");
    }
}

#[test]
fn block_is_none_outside_the_height_range_and_the_meshed_area() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    assert_eq!(world.block(IVec3::new(0, -1, 0)), None);
    assert_eq!(world.block(IVec3::new(0, 128, 0)), None);
    assert_eq!(world.block(IVec3::new(32, 60, 0)), None); // 区块 (2, 0)：最外一圈
    assert_eq!(world.block(IVec3::new(100, 60, 0)), None); // 根本没生成
}

#[test]
fn set_block_changes_the_block_and_reports_its_chunk() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let pos = IVec3::new(5, DEEP, 7);
    assert_eq!(world.block(pos), Some(Block::Stone));
    assert_eq!(world.set_block(pos, Block::Air), [IVec2::ZERO]);
    assert_eq!(world.block(pos), Some(Block::Air));
}

#[test]
fn editing_a_block_on_a_chunk_border_also_reports_the_neighbors() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let edge: HashSet<IVec2> = world.set_block(IVec3::new(0, DEEP, 7), Block::Air).into_iter().collect();
    assert_eq!(edge, HashSet::from([IVec2::ZERO, IVec2::new(-1, 0)]));
    let corner: HashSet<IVec2> = world.set_block(IVec3::new(15, DEEP, 15), Block::Air).into_iter().collect();
    assert_eq!(corner, HashSet::from([IVec2::ZERO, IVec2::new(1, 0), IVec2::new(0, 1)]));
}

#[test]
fn neighbors_without_a_mesh_are_not_reported() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    // 区块 (1, 0) 的最东边一列，东边的区块 (2, 0) 在最外一圈，没有网格。
    assert_eq!(world.set_block(IVec3::new(31, DEEP, 5), Block::Air), [IVec2::new(1, 0)]);
}

#[test]
fn blocks_outside_the_height_range_or_the_meshed_area_cannot_be_set() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    assert!(world.set_block(IVec3::new(0, 128, 0), Block::Stone).is_empty());
    assert!(world.set_block(IVec3::new(0, -1, 0), Block::Stone).is_empty());
    let ring = IVec3::new(32, DEEP, 0);
    assert!(world.set_block(ring, Block::Air).is_empty());
    let (chunk, local) = split_block_pos(ring);
    assert_eq!(world.chunks[&chunk].get(local), Block::Stone);
}

/// spec M4 的验收："在区块边界处挖和放，两边区块的网格都能正确更新"。
#[test]
fn digging_on_a_chunk_border_updates_both_meshes() {
    let mut world = World::generate(SEED, IVec2::ZERO, 1);
    let faces = |world: &World, pos: IVec2| world.mesh(pos).unwrap().1.len() / 6;
    let (center, west) = (IVec2::ZERO, IVec2::new(-1, 0));
    let before = (faces(&world, center), faces(&world, west));
    // 挖掉区块 (0, 0) 最西边一列地下深处的一块石头：自己区块里露出 5 个面（上、下、南、北、东），
    // 西边的邻居露出 1 个面（它朝 +X 的那一面）。
    for pos in world.set_block(IVec3::new(0, DEEP, 7), Block::Air) {
        assert_eq!(faces(&world, pos), brute_force_faces(&world, pos), "{pos}");
    }
    assert_eq!(faces(&world, center), before.0 + 5);
    assert_eq!(faces(&world, west), before.1 + 1);
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test world::tests`
  - Expected: 编译失败，找不到 `meshed_chunks`、`is_meshed`、`mesh`、`block`、`set_block`。

- [ ] **Step 3: 实现。** 注释讲清楚：
  - 为什么最外一圈当作"没加载"：它只是给网格生成器当邻居的数据，不画；能选中、能改的话，飞到世界外面会碰到看不见的方块；
  - 为什么改了边上的方块，邻居也要重建：邻居朝这边的那个面露没露出来，取决于这一格（配 ASCII 图）；
  - 对角邻居现在不用重建，M7 加了 AO 才需要。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 100 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M4: read and edit blocks in the World"`

---

### Task 5: 准星和选中框的几何

**Files:**
- Create: `src/renderer/overlay.rs`（这个任务只写上半部分的纯函数和测试）
- Modify: `src/renderer/mod.rs`（`mod overlay;`）

**Interfaces:**
- Produces:
  - `pub fn crosshair_vertices(width: u32, height: u32, scale: f32) -> [[f32; 2]; 12]`：两个矩形（横条、竖条）、每个 2 个三角形，坐标是 NDC（-1..1，y 向上）。横条长 `2 × CROSSHAIR_HALF_LENGTH`、粗 `2 × CROSSHAIR_HALF_THICKNESS`，竖条相同但转 90°；单位是逻辑像素，乘以 `scale` 得到物理像素，再按窗口的宽、高分别换算成 NDC：`x_ndc = 像素 × 2 / width`，`y_ndc = 像素 × 2 / height`。
  - 常量 `CROSSHAIR_HALF_LENGTH = 10.0`、`CROSSHAIR_HALF_THICKNESS = 1.0`、`SELECTION_SCALE = 1.002`。
  - `pub fn selection_box_vertices(block: IVec3) -> [[f32; 3]; 24]`：12 条棱，每条 2 个端点（`LineList`）。框以方块中心为中心，边长 `SELECTION_SCALE`，也就是从 `block - 0.001` 到 `block + 1.001`。

- [ ] **Step 1: 写失败的测试**

```rust
/// NDC 坐标换回像素（以窗口中心为原点）。
fn to_pixels(v: [f32; 2], width: u32, height: u32) -> Vec2 {
    Vec2::new(v[0] * width as f32 / 2.0, v[1] * height as f32 / 2.0)
}

#[test]
fn the_crosshair_is_a_centered_plus_of_the_same_pixel_size_in_any_window() {
    for (width, height) in [(1280, 720), (500, 800), (1920, 1080)] {
        let pixels = crosshair_vertices(width, height, 1.0).map(|v| to_pixels(v, width, height));
        // 每个顶点要么在横条上（|x| ≤ 10、|y| ≤ 1），要么在竖条上（|x| ≤ 1、|y| ≤ 10）。
        for p in pixels {
            let in_bar = |long: f32, short: f32| long.abs() <= 10.001 && short.abs() <= 1.001;
            assert!(in_bar(p.x, p.y) || in_bar(p.y, p.x), "{p} in {width}x{height}");
        }
        // 四个方向都伸到 10 像素：十字在正中，没有被拉伸。
        let reach = |f: fn(Vec2) -> f32| pixels.iter().map(|&p| f(p)).fold(f32::MIN, f32::max);
        for r in [reach(|p| p.x), reach(|p| -p.x), reach(|p| p.y), reach(|p| -p.y)] {
            assert!((r - 10.0).abs() < 1e-3, "{width}x{height}");
        }
    }
}

#[test]
fn the_crosshair_grows_with_the_display_scale_factor() {
    let pixels = crosshair_vertices(2560, 1440, 2.0).map(|v| to_pixels(v, 2560, 1440));
    let reach = pixels.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    assert!((reach - 20.0).abs() < 1e-3);
}

#[test]
fn the_selection_box_is_slightly_larger_than_the_block() {
    let block = IVec3::new(-3, 64, 5);
    let (lo, hi) = (block.as_vec3() - 0.001, block.as_vec3() + 1.001);
    for v in selection_box_vertices(block) {
        for axis in 0..3 {
            let near = |bound: Vec3| (v[axis] - bound[axis]).abs() < 1e-4;
            assert!(near(lo) || near(hi), "{v:?}");
        }
    }
}

#[test]
fn the_selection_box_is_the_twelve_edges_of_the_cube() {
    // 把每个端点换成"在低的一边还是高的一边"（0 或 1），每条棱就是两个只差一个轴的角。
    let corner = |v: [f32; 3]| IVec3::from_array(v.map(|c| i32::from(c > 0.5)));
    let edges: HashSet<(IVec3, IVec3)> = selection_box_vertices(IVec3::ZERO)
        .chunks(2)
        .map(|pair| {
            let (a, b) = (corner(pair[0]), corner(pair[1]));
            assert_eq!((a - b).abs().element_sum(), 1, "{a} {b} is not an edge");
            if a.to_array() < b.to_array() { (a, b) } else { (b, a) }
        })
        .collect();
    assert_eq!(edges.len(), 12);
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test overlay`
  - Expected: 编译失败，找不到 `crosshair_vertices`、`selection_box_vertices`。

- [ ] **Step 3: 实现两个纯函数和常量。** 注释讲清楚为什么按像素算：NDC 的 x、y 都是 -1..1，但窗口的宽和高不一样，直接在 NDC 里画一个正方形的十字，会被拉成长方形。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 104 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M4: crosshair and selection box geometry"`

---

### Task 6: 画准星和选中框

**Files:**
- Create: `src/renderer/shaders/overlay.wgsl`
- Modify: `src/renderer/overlay.rs`（下半部分：GPU）、`src/renderer/mod.rs`

**Interfaces:**
- Consumes: Task 5 的 `crosshair_vertices`、`selection_box_vertices`
- Produces（`src/renderer/overlay.rs`）：
  - `pub struct Overlay`，持有两个管线（准星、选中框）、两个顶点缓冲（准星 12 个 `[f32; 2]`、选中框 24 个 `[f32; 3]`，都带 `COPY_DST`，用 `queue.write_buffer` 更新）和 `show_selection: bool`；
  - `Overlay::new(device: &wgpu::Device, surface_format: wgpu::TextureFormat, bind_group_layout: &wgpu::BindGroupLayout) -> Overlay`；
  - `Overlay::resize(&self, queue: &wgpu::Queue, width: u32, height: u32, scale: f32)`：重写准星顶点；
  - `Overlay::set_selection(&mut self, queue: &wgpu::Queue, block: Option<IVec3>)`；
  - `Overlay::draw(&self, pass: &mut wgpu::RenderPass)`：先画选中框（有的话），再画准星。
- Produces（`Renderer`）：`pub fn set_selection(&mut self, block: Option<IVec3>)`。

- [ ] **Step 1: shader `overlay.wgsl`**
  - 和方块共用 bind group 0（binding 0 是相机矩阵，1、2 用不到）；
  - `vs_crosshair`：输入 `vec2` 的 NDC 坐标，原样输出（z = 0、w = 1）；`fs_crosshair` 输出白色 `vec4(1.0)`；
  - `vs_selection`：输入世界坐标 `vec3`，乘相机矩阵；`fs_selection` 输出黑色 `vec4(0.0, 0.0, 0.0, 1.0)`。

- [ ] **Step 2: 两个管线**（pipeline layout 用方块那个 bind group layout，这样画完方块以后 bind group 0 不用重新设）
  - 准星：`TriangleList`、不剔除；深度格式 `DEPTH_FORMAT`，`depth_compare: Always`、不写深度（render pass 有深度附件时，管线必须声明同样的深度格式）；颜色混合用反色：`color: BlendComponent { src_factor: OneMinusDst, dst_factor: Zero, operation: Add }`，`alpha: BlendComponent::REPLACE`。
  - 选中框：`LineList`、不剔除；`depth_compare: LessEqual`、不写深度；不混合。
  - 注释讲清楚：
    - 反色混合怎么算：输出白色 1，乘以 `(1 - 背景)`，再加上 `0 × 背景`，结果就是 `1 - 背景`；
    - 为什么准星不做深度测试、选中框要做；
    - 1.002 倍和 z-fighting：线和方块表面一样远时，深度值时大时小，线会一闪一闪。

- [ ] **Step 3: 接进渲染器**
  - `Renderer` 持有 `overlay: overlay::Overlay`；
  - configure surface 的地方（窗口大小变了）调用 `overlay.resize(.., self.window.scale_factor() as f32)`；
  - render pass 里画完所有区块以后调用 `overlay.draw(&mut pass)`；
  - 线框（F1）、背面剔除（F2）只影响方块，不影响准星和选中框。

- [ ] **Step 4: 检查和冒烟测试**
  - Run: `cargo build && cargo test`，Expected：编译通过，104 个测试；
  - X11 截图，Expected：屏幕正中有一个十字，地面上是暗的、天空上是浅的（反色）。这时还没有调用 `set_selection`，没有选中框。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M4: draw the crosshair and selection box"`

---

### Task 7: 挖、放、选方块

**Files:**
- Modify: `src/app.rs`、`src/debug.rs`

**Interfaces:**
- Consumes: Task 1 的 `Block::HOTBAR`；Task 2 的 `raycast`、`RayHit`；Task 3 的 `player_aabb`、`EYE_HEIGHT`、`Camera::position`、`Camera::forward`；Task 4 的 `World` 新方法；Task 6 的 `Renderer::set_selection`
- Produces:
  - `debug::stats_text(report: &FrameReport, position: Vec3, selected: Block, triangles: u32, vsync: bool) -> String`；
  - `App` 新字段 `world: World`（在 `App::new` 里生成，日志打出耗时）、`selected: Block`（启动时 `Block::HOTBAR[0]`）；
  - `const REACH: f32 = 6.0;`

- [ ] **Step 1: 标题栏，先改测试**（`debug.rs`）

```rust
#[test]
fn stats_text_shows_fps_frame_time_position_block_triangles_and_vsync() {
    let report = FrameReport { fps: 64.0, frame_ms: 15.625 };
    assert_eq!(
        stats_text(&report, Vec3::new(0.5, 66.62, -3.27), Block::Planks, 8704, true),
        "64 FPS | 15.6 ms | xyz 0.5 66.6 -3.3 | Planks | 8704 triangles | VSync on"
    );
    assert_eq!(
        stats_text(&report, Vec3::ZERO, Block::Grass, 0, false),
        "64 FPS | 15.6 ms | xyz 0.0 0.0 0.0 | Grass | 0 triangles | VSync off"
    );
}
```

  这个测试替换掉原来的 `stats_text_shows_fps_frame_time_triangles_and_vsync`。

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test debug`
  - Expected: 编译失败，`stats_text` 的参数个数不对。

- [ ] **Step 3: 实现 `stats_text`**：坐标每个分量保留 1 位小数，方块名用 `{:?}`。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 104 个测试全部通过。

- [ ] **Step 5: `app.rs`**
  - **世界**：`App::new` 里 `World::generate(WORLD_SEED, IVec2::ZERO, RENDER_DISTANCE)`，打 `World: generated {n} chunks in {ms} ms`；`resumed` 里对 `world.meshed_chunks()` 逐个 `world.mesh(pos)` 上传，打 `Meshes: ...`（和 M3 一样）。
  - **相机起点**：`(0.5, surface_height(WORLD_SEED, 0, 0) as f32 + 1.0 + EYE_HEIGHT, 0.5)`，删掉 `START_HEIGHT_ABOVE_GROUND`。
  - **瞄准**：自由函数 `fn target(world: &World, camera: &Camera) -> Option<RayHit>`：从 `camera.position()` 沿 `camera.forward()` 做 `raycast`，最远 `REACH`，`world.block(p)` 是 `Some` 并且不是空气就算打中（`None` 当作空气）。每帧（`RedrawRequested`）调用 `renderer.set_selection(target(&self.world, &self.camera).map(|hit| hit.block))`。写成自由函数而不是 `&self` 方法：`window_event` 里 `renderer` 已经可变借用了 `self.renderer`，这时不能再借用整个 `self`。
  - **鼠标**（只在 `cursor_grabbed` 时）：
    - 左键按下：瞄到方块就挖，设成 `Block::Air`；
    - 右键按下：瞄到方块时，目标格是 `hit.block + hit.normal`。目标格的 `world.block` 必须是 `Some(Block::Air)`，并且 `player_aabb(camera.position())` 不和它重叠，才放 `self.selected`；否则打一行 info 日志说明为什么放不了（在玩家身上 / 超出世界）。
  - **数字键**：`Digit1`–`Digit7` 选 `Block::HOTBAR[0..7]`，打日志。
  - **改方块**：同样写成自由函数 `fn edit_block(world: &mut World, renderer: &mut Renderer, pos: IVec3, block: Block)`：
    - `world.set_block`，对返回的每个区块 `world.mesh(pos)` 后 `renderer.set_chunk_mesh`；
    - 计时，打 `Dug Stone at [x, y, z]: remeshed 2 chunks in 0.61 ms` 或 `Placed Planks at ...`（挖的时候写原来是什么方块）。
  - **标题栏**：`stats_text` 传 `camera.position()` 和 `self.selected`。
  - 删掉 `load_world` 里重复的中心和半径：网格只按 `world.meshed_chunks()` 生成。

- [ ] **Step 6: 全部检查和冒烟测试**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
    - Expected: 全部通过，104 个测试。
  - Run: X11 和嵌套 Wayland 冒烟测试，各跑 8 秒。
    - Expected：两边都没有 error、panic、validation；日志有 `generated 361 chunks` 和 `Meshes: 289 chunks`。
  - X11 截图。
    - Expected：站在地面上；屏幕正中有准星；前方 4–5 格的地面上有一个黑色线框的方块；标题栏有 `xyz 0.5 ... 0.5 | Grass`。

- [ ] **Step 7: Commit** — `git add src && git commit -m "M4: dig, place and pick blocks"`

- [ ] **Step 8: 手动验收清单**（交付时由我执行）
  1. `cargo run`：站在出生点的地面上，正中有准星，在天空和地面上都看得清；瞄准地面时，那个方块有黑色线框。
  2. 左键点窗口锁定鼠标：这一下不挖。再按左键：瞄准的方块消失。右键：在瞄准的那个面外面放一个方块。
  3. 1–7 切换方块，标题栏显示方块名；放出来的方块贴图正确（木板是横向的木纹）。
  4. 区块边界：出生点正好在 x = 0、z = 0 两条边界的交点上。在边界两侧挖和放，两边的网格立刻更新，没有缺面、多面；F1 看线框。
  5. 往自己身体所在的位置放方块：放不上，日志说明原因；身体旁边只是贴着的位置能放。
  6. 选中框不闪烁，被前面的方块挡住的部分不画；F1、F2 不影响准星和选中框。
  7. 把窗口拉成竖长条：准星不变形，还在正中。
  8. 日志里每次挖、放都打出重建了几个区块、花了多少毫秒（每个区块大约 1 ms 以内）。

---

### Task 8: 学习笔记、简化和收尾

**Files:**
- Create: `docs/notes/M4.md`

- [ ] **Step 1: 简化**：对 `git diff main...HEAD -- src` 跑 `/simplify`。（笔记里的代码位置表要按简化以后的代码写，所以先做这一步。）

- [ ] **Step 2: 写 `docs/notes/M4.md`**（spec §3 第 5 条）
  - **概念**（通俗的话，配 ASCII 示意图）：
    - 射线拾取：为什么不能按固定步长采样；DDA 的 `t_max`、`t_delta`；法线怎么来；起始格为什么忽略；方向分量为 0 时为什么会出现 NaN；
    - AABB 和"只是贴着不算重叠"；
    - 改了一个方块，为什么邻居区块的网格也要重建；最外一圈为什么当作没加载；
    - 准星：NDC 和像素的换算、宽高比、缩放比例；反色混合；为什么不做深度测试；
    - 选中框：`LineList`、z-fighting 和 1.002 倍、`LessEqual`；
    - 重建网格的实测耗时。
  - **关键代码位置**：文件加函数名。
  - **实际踩到的坑**，以及怎么发现、怎么解决的。

- [ ] **Step 3: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`，Expected 全部通过；
  - 再跑一次 Task 7 Step 6 的冒烟测试，Expected 相同。

- [ ] **Step 4: Commit** — `git add docs/notes/M4.md src && git commit -m "M4: learning notes and simplification"`

- [ ] **Step 5: 交付**
  - 告诉我运行命令和应该看到的效果，附上 Task 7 Step 8 的手动验收清单。
  - 等我确认后，把 `m4` squash 合并到 `main`，commit 信息为 `M4: dig and place blocks`，然后推送。
