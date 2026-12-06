# M2：一个区块（面剔除网格）Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 生成一个 16×128×16 的平地区块（下面是石头，往上 3 层土，最上面一层草），只为露在外面的面生成网格并画出来。窗口标题每 0.5 秒显示 FPS、帧时间、三角形数和 VSync 状态。F1 切换线框，F2 开关背面剔除，F4 开关 VSync。

**Architecture:** 先用 TDD 写三块纯逻辑代码，都不依赖 wgpu 和 winit：
- `world/block.rs`：方块类型、方块的面、每个面用哪张贴图；
- `world/chunk.rs` 和 `world/terrain.rs`：区块数据、坐标拆分、平地生成；
- `world/mesher.rs` 里的 `mesh_chunk`：输入 3×3 个区块，输出中间区块的面剔除网格。

然后 `app.rs` 用它们生成区块网格，交给现有的渲染器画出来。`debug.rs` 负责帧时间统计、标题文字和调试开关的状态；渲染器按开关状态选用管线变体（填充或线框 × 剔除或不剔除），并切换 present mode。

**Tech Stack:** 和 M1 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3、bytemuck 1.25.2），不加新依赖。

**Spec:** `voxel-game-spec.md`。M2 在 §7，用到的规则在：
- §4「坐标系」「世界边界和未加载区域」「方块类型」「操作」「调试信息」「调试开关的实现」；
- §6「渲染」「网格生成（面剔除）」「地形生成」里的分层规则。

## Global Constraints

- 不加新依赖。
- M0 和 M1 的规则照旧：
  - edition 2024；注释用中文，日志和 panic 信息用英文；关键的图形学概念在注释里解释；
  - 渲染、窗口、输入代码不写单元测试，也不做 mock；
  - 纯逻辑代码严格 TDD，并且不能用 wgpu / winit 的类型（spec §3.3）。
- 区块是一根 16 × 128 × 16（X × Y × Z）的柱子。区块坐标用 `IVec2 (cx, cz)`，区块内的方块坐标用 `IVec3`。
- 方块坐标换算成区块坐标时，负数用 `div_euclid` / `rem_euclid`，不用 `/` 和 `%`。
- 面的方向用 +X、-X、+Y、-Y、+Z、-Z 表示，不用东南西北。
- 世界边界：方块的 y 范围是 `0..=127`。y < 0 当作实心，所以世界底部不生成底面；y ≥ 128 当作空气。
- `Block` 是 `#[repr(u8)]` 枚举，`Air = 0`，其余按 spec 的顺序排列。
- 区块数据是 `Box<[Block; 16 * 128 * 16]>`，下标只由一个函数计算。
- 每个方块的每个面用哪张贴图，由 `block.rs` 里的一个函数给出。
- 网格生成：
  - 只为"旁边是透明方块"的面生成两个三角形（M2 只有空气是透明的），被埋住的面一律不生成；
  - 网格生成器是纯函数，输入 3×3 个区块的数据，输出 `Vec<Vertex>` 和 `Vec<u32>`；
  - 顶点里直接写世界坐标，不用每个区块的模型矩阵；索引用 `u32`。
- 面的亮度沿用 M1：+Y 1.0，±Z 0.8，±X 0.65，-Y 0.5。
- 调试信息：
  - 显示在窗口标题上，每 0.5 秒更新一次，不做文字渲染；
  - M2 显示 FPS、平均帧时间（ms）、三角形数、VSync 状态。
- 调试开关（spec §4）：
  - **F1 线框**：适配器支持 `POLYGON_MODE_LINE` 时才请求这个 feature；不支持时，按 F1 只打一条日志；
  - **F2 背面剔除**：管线有 `cull_mode` 为 `Back` 和 `None` 两个变体；
  - **F4 VSync**：在 `Fifo` 和 `AutoNoVsync` 之间切换，并重新配置 surface。默认开 VSync。
- Task 1–3 写的代码要到 Task 4 才会被调用，中间出现 dead_code 警告是正常的，不要加 `#[allow(dead_code)]`。clippy 零警告从 Task 4 开始检查。
- 分支 `m2`，每个任务提交一次。验收后 squash 合并到 `main`，commit 信息为 `M2: one chunk with face-culled mesh`。里程碑结束时跑 `/simplify`，之后 build / test / clippy / fmt 全部通过。

## 这次做的取舍（请确认）

1. **方块类型只建 4 种：`Air`、`Grass`、`Dirt`、`Stone`**，贴图只加石头这一张。spec 列了 8 种方块：
   - 沙子、木头、树叶在 M3 加，M3 会生成沙地和树；
   - 木板在 M4 加，M4 要用数字键选方块。
   - 新方块按 spec 的顺序加在后面，已有方块的编号不变。
2. **网格生成器现在就用 spec 规定的 3×3 输入。** M2 只有一个区块，周围 8 个邻居传全是空气的区块。所以区块的四个侧面也会生成面，从侧面能看到草、土、石头的分层，看上去像一块悬空的平地。另一种做法是把缺的邻居当成实心，那样就只看得到顶面。
3. **顶点里直接写世界坐标**，不用每个区块一个模型矩阵。spec §6 允许这两种做法，写世界坐标最简单，shader 也不用改。
4. **平地的分层**：y 0–59 是石头，60–62 是土，63 是草，正好占满下面一半（64 层）。顶面在 y = 64。分层规则和 spec §6 的地形分层一致：最上面 1 层草，往下 3 层土，再往下是石头。
5. **这些推迟到用得上的里程碑：**
   - 管理多个区块的 `World`（M3）和区块版本号（M6b）；
   - 网格缓冲复用（spec §8 的性能目标，M6 区块会反复重建网格时再做）；
   - 标题里的玩家坐标、选中的方块、区块数量、视锥冻结状态（各自所在的里程碑）。

   坐标拆分函数 `split_block_pos` 现在就写，因为网格生成器找邻居区块时就要用到它。
6. **线框模式沿用方块的 shader**，线条的颜色就是采样到的贴图颜色，不另写一个纯色 shader。
7. **调试开关的状态放在 `debug.rs` 的一个普通结构体 `DebugSettings` 里**，由 `App` 持有。渲染器每帧读它，自己决定用哪个管线变体，以及要不要重新配置 surface。

## 已核对的 API（读的是 wgpu-types 31.0.1 / winit 0.30.13 源码）

- **`wgpu::Features::POLYGON_MODE_LINE`**（`wgpu-types/src/features.rs:639`）：支持 DX12、Vulkan、Metal 和桌面 OpenGL，只在原生平台上有。
  - 用 `adapter.features().contains(wgpu::Features::POLYGON_MODE_LINE)` 检查；
  - 支持时放进 `DeviceDescriptor { required_features, .. }`；
  - **请求适配器不支持的 feature，`request_device` 会直接失败**，所以一定要先检查。
- **管线里的线框和剔除**：`PrimitiveState { polygon_mode: wgpu::PolygonMode::Line, cull_mode: None, .. }`。`cull_mode: None` 表示不剔除。管线创建以后就不能改了，所以每种组合各建一个管线。
- **`wgpu::PresentMode::AutoNoVsync`**（`wgpu-types/src/surface.rs:46`）：按 Immediate → Mailbox → Fifo 的顺序选第一个支持的，"supported everywhere"，不用自己检查 capabilities。
- **winit**：`window.set_title(&str)`；按键是 `KeyCode::F1`、`KeyCode::F2`、`KeyCode::F4`。
- **在堆上建大数组**：`vec![Block::Air; N].into_boxed_slice().try_into()` 得到 `Box<[Block; N]>`。标准库实现了 `TryFrom<Box<[T]>> for Box<[T; N]>`，这样数组不用先在栈上建一遍。

## Review Focus

按 spec，渲染、窗口和输入代码不写单元测试。所以下面的第 1、2、4、5 条放进了 Task 5 的手动验收，第 3 条由 Task 6 的单元测试覆盖：

1. **运行中按 F4 切换 VSync，包括快速连按、在拖动窗口大小时按。** surface 在下一帧开始时重新配置，和 resize 走同一条路，不能 panic。关掉 VSync 后，标题显示 VSync off，FPS 明显高于屏幕刷新率；再按一次，回到刷新率。（Task 5）
2. **适配器不支持 `POLYGON_MODE_LINE`。** 启动时不能请求这个 feature，否则在这种机器上会直接启动失败。按 F1 只打一条 warn 日志，线框状态保持关闭，照常渲染。启动日志写明是否支持线框。（Task 5）
3. **很久没画帧之后恢复**（最小化或被挡住几秒）。标题里的统计数字不能出现 inf 或 NaN，下一个 0.5 秒就恢复正常。（Task 6，`a_single_long_frame_reports_finite_numbers`）
4. **几个开关组合使用**：线框加不剔除、不剔除加关 VSync，等等。每种组合都用对应的管线变体，切换顺序不影响结果。（Task 5）
5. **按住 F1、F2、F4 不放。** 系统的自动重复事件不能让开关来回跳，按一次只切换一次。（Task 5）

---

### Task 1: 方块类型、方块的面、贴图层（`world/block.rs`）

**Files:**
- Create: `src/world/block.rs`
- Modify:
  - `src/world/mod.rs`：加 `pub mod block;`
  - `src/world/mesher.rs`：`Face` 挪走，`corners` 和 `shade` 改成私有的自由函数，测试里的 `normal(face)` 改成 `face.normal()`
  - `src/renderer/texture.rs`：`TextureLayer` 挪走，加石头贴图
  - `src/app.rs`：只改 import 路径

**Interfaces:**
- Consumes: M1 的 `mesher::{Vertex, push_face}`、`texture::{generate, mip_chain}`
- Produces（都在 `crate::world::block` 里）：
  - `#[repr(u8)] #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Block { Air = 0, Grass, Dirt, Stone }`
  - `Block::is_transparent(self) -> bool`：M2 里只有 `Air` 是透明的。
  - `Block::face_texture(self, face: Face) -> TextureLayer`：
    - 草：+Y 面 `GrassTop`，-Y 面 `Dirt`，四个侧面 `GrassSide`；
    - 土：所有面都是 `Dirt`；石头：所有面都是 `Stone`；
    - `Air` 永远不会被生成网格，写 `unreachable!("air has no faces")`。
  - `#[derive(Clone, Copy, Debug)] pub enum Face { PosX, NegX, PosY, NegY, PosZ, NegZ }`
  - `Face::ALL: [Face; 6]`，`Face::normal(self) -> IVec3`：朝外的单位方向。M1 只放在测试里，现在挪回来，Task 3 找邻居时会用到。
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum TextureLayer { GrassTop = 0, GrassSide = 1, Dirt = 2, Stone = 3 }`，以及 `TextureLayer::ALL: [TextureLayer; 4]`。
    - 枚举值就是纹理数组的层号；
    - `texture.rs` 改为从 `world::block` 导入它，这样 world 不再反过来依赖 renderer。
  - 石头的调色板：`[[128, 128, 128], [115, 115, 115], [140, 140, 140], [104, 104, 104]]`，种子 `STONE_SEED = 4`。

- [ ] **Step 1: 写失败的测试**（`block.rs` 末尾，以及 `texture.rs` 的测试模块）

```rust
// block.rs
#[test]
fn only_air_is_transparent() {
    assert!(Block::Air.is_transparent());
    for block in [Block::Grass, Block::Dirt, Block::Stone] {
        assert!(!block.is_transparent(), "{block:?}");
    }
}

#[test]
fn grass_has_grass_on_top_dirt_below_and_grass_side_around() {
    assert_eq!(Block::Grass.face_texture(Face::PosY), TextureLayer::GrassTop);
    assert_eq!(Block::Grass.face_texture(Face::NegY), TextureLayer::Dirt);
    for face in [Face::PosX, Face::NegX, Face::PosZ, Face::NegZ] {
        assert_eq!(Block::Grass.face_texture(face), TextureLayer::GrassSide, "{face:?}");
    }
}

#[test]
fn dirt_and_stone_look_the_same_on_every_face() {
    for face in Face::ALL {
        assert_eq!(Block::Dirt.face_texture(face), TextureLayer::Dirt, "{face:?}");
        assert_eq!(Block::Stone.face_texture(face), TextureLayer::Stone, "{face:?}");
    }
}

#[test]
fn face_normals_point_out_along_their_axis() {
    let expected = [
        (Face::PosX, IVec3::X),
        (Face::NegX, IVec3::NEG_X),
        (Face::PosY, IVec3::Y),
        (Face::NegY, IVec3::NEG_Y),
        (Face::PosZ, IVec3::Z),
        (Face::NegZ, IVec3::NEG_Z),
    ];
    for (face, normal) in expected {
        assert_eq!(face.normal(), normal, "{face:?}");
    }
}

// texture.rs
#[test]
fn stone_is_gray() {
    let img = generate(TextureLayer::Stone);
    assert!(img.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]));
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test`
  - Expected: 编译失败，提示找不到 `Block`、`Face::normal`、`TextureLayer::Stone`。

- [ ] **Step 3: 实现**
  - 建 `block.rs`；
  - 把 `Face` 和 `TextureLayer` 挪进 `block.rs`：`Face` 来自 `mesher.rs`，`TextureLayer` 来自 `texture.rs`；
  - 在 `texture::generate` 里加石头那一支；
  - 改好 `mesher.rs`、`texture.rs`、`app.rs` 的 import。`app.rs` 的 `grass_block_mesh` 留到 Task 4 再删。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 全部通过，共 27 个（M1 的 22 个 + 新增 5 个）。M1 的贴图测试遍历 `TextureLayer::ALL`，现在也会覆盖到石头。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M2: block types, faces and stone texture"`

### Task 2: 区块数据和平地生成（`world/chunk.rs`、`world/terrain.rs`）

**Files:**
- Create: `src/world/chunk.rs`、`src/world/terrain.rs`
- Modify: `src/world/mod.rs`：加 `pub mod chunk; pub mod terrain;`

**Interfaces:**
- Consumes: `block::Block`
- Produces:
  - `chunk::CHUNK_SIZE: i32 = 16`（X 和 Z 方向的边长），`chunk::CHUNK_HEIGHT: i32 = 128`，私有的 `CHUNK_VOLUME: usize = 16 * 128 * 16`
  - `pub struct Chunk { blocks: Box<[Block; CHUNK_VOLUME]> }`
  - `Chunk::new() -> Chunk`：全是空气。
  - `Chunk::get(&self, local: IVec3) -> Block`、`Chunk::set(&mut self, local: IVec3, block: Block)`
    - `local` 必须在 `0..16 × 0..128 × 0..16` 里，用 `debug_assert!` 检查；
    - 越界的情况由调用方处理（Task 3 处理 y 越界，M4 的 World 处理放置越界）。
  - 私有的 `fn index(local: IVec3) -> usize`，等于 `(y * 16 + z) * 16 + x`。x 变化最快，所以按 y、z、x 三层循环遍历时，访问的内存是连续的。
  - `chunk::split_block_pos(pos: IVec3) -> (IVec2, IVec3)`：
    - 把方块坐标拆成（区块坐标，区块内坐标）；
    - x 和 z 用 `div_euclid(16)` / `rem_euclid(16)`，y 原样保留。
  - `terrain::flat_chunk() -> Chunk`：y 0–59 石头，60–62 土，63 草，再往上是空气。

- [ ] **Step 1: 写失败的测试**

```rust
// chunk.rs
#[test]
fn a_new_chunk_is_all_air() {
    let chunk = Chunk::new();
    for p in [IVec3::new(0, 0, 0), IVec3::new(15, 127, 15), IVec3::new(7, 64, 3)] {
        assert_eq!(chunk.get(p), Block::Air, "{p}");
    }
}

#[test]
fn set_then_get_returns_the_block_without_touching_neighbors() {
    let mut chunk = Chunk::new();
    chunk.set(IVec3::new(1, 2, 3), Block::Stone);
    assert_eq!(chunk.get(IVec3::new(1, 2, 3)), Block::Stone);
    for offset in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
        let p = IVec3::new(1, 2, 3) + offset;
        assert_eq!(chunk.get(p), Block::Air, "{p}");
    }
}

#[test]
fn index_covers_every_block_exactly_once() {
    let mut seen = vec![false; CHUNK_VOLUME];
    for y in 0..CHUNK_HEIGHT {
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let i = index(IVec3::new(x, y, z));
                assert!(!seen[i], "({x}, {y}, {z})");
                seen[i] = true;
            }
        }
    }
    assert!(seen.iter().all(|&s| s));
}

#[test]
fn split_block_pos_handles_negative_coordinates() {
    // (方块坐标, 区块坐标, 区块内坐标)
    let cases = [
        (IVec3::new(0, 5, 0), IVec2::new(0, 0), IVec3::new(0, 5, 0)),
        (IVec3::new(15, 5, 15), IVec2::new(0, 0), IVec3::new(15, 5, 15)),
        (IVec3::new(16, 5, -1), IVec2::new(1, -1), IVec3::new(0, 5, 15)),
        (IVec3::new(-1, 5, -16), IVec2::new(-1, -1), IVec3::new(15, 5, 0)),
        (IVec3::new(-17, 5, 33), IVec2::new(-2, 2), IVec3::new(15, 5, 1)),
    ];
    for (pos, chunk, local) in cases {
        assert_eq!(split_block_pos(pos), (chunk, local), "{pos}");
    }
}

// terrain.rs
#[test]
fn flat_chunk_is_stone_then_three_dirt_then_one_grass() {
    let chunk = flat_chunk();
    for x in 0..CHUNK_SIZE {
        for z in 0..CHUNK_SIZE {
            for y in 0..CHUNK_HEIGHT {
                let expected = match y {
                    0..=59 => Block::Stone,
                    60..=62 => Block::Dirt,
                    63 => Block::Grass,
                    _ => Block::Air,
                };
                assert_eq!(chunk.get(IVec3::new(x, y, z)), expected, "({x}, {y}, {z})");
            }
        }
    }
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test world::`
  - Expected: 编译失败，提示找不到 `Chunk`、`split_block_pos`、`flat_chunk`。

- [ ] **Step 3: 实现** `chunk.rs` 和 `terrain.rs`。
  - `Chunk::new` 用「已核对的 API」里那种在堆上建数组的写法；
  - `split_block_pos` 的注释里，用一个例子说明为什么负数不能用 `/`：-1 / 16 = 0，-1 `div_euclid` 16 = -1。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 全部通过，共 32 个。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M2: chunk storage, coordinate split and flat terrain"`

### Task 3: 面剔除网格生成（`world/mesher.rs`）

**Files:**
- Modify: `src/world/mesher.rs`

**Interfaces:**
- Consumes:
  - `block::{Block, Face}`，以及 `Block::is_transparent`、`Block::face_texture`、`Face::normal`
  - `chunk::{Chunk, split_block_pos, CHUNK_SIZE, CHUNK_HEIGHT}`
  - 已有的 `push_face`
- Produces: `mesher::mesh_chunk(chunk_pos: IVec2, chunks: [&Chunk; 9]) -> (Vec<Vertex>, Vec<u32>)`
  - `chunks[((dz + 1) * 3 + (dx + 1)) as usize]` 是偏移 `(dx, dz)` 的区块，dx、dz ∈ {-1, 0, 1}；
  - 中间的区块（要生成网格的那个）下标是 4。四个对角邻居 M2 用不到，留给 M7 的 AO。
  - 做法：
    - 遍历中间区块里的每个非空气方块，对它的 6 个面逐一检查：
      - 邻居格子 = 方块坐标 + `face.normal()`；
      - 邻居是透明的，才调用 `push_face` 生成这个面；
    - 顶点坐标 = 区块原点 `(cx * 16, 0, cz * 16)` + 方块的区块内坐标；
    - 贴图层 = `block.face_texture(face) as u32`。
  - 私有的 `fn is_face_visible(chunks: &[&Chunk; 9], neighbor: IVec3) -> bool`：
    - `neighbor` 是相对中间区块原点的坐标；
    - y < 0 返回 false（当作实心），y ≥ 128 返回 true（当作空气）；
    - 其余情况用 `split_block_pos` 找到所在的区块和区块内坐标，返回那个方块的 `is_transparent()`。

- [ ] **Step 1: 写失败的测试**（加在 `mesher.rs` 的测试模块里）

```rust
/// 一个区块，里面只有给出的这些方块。
fn chunk_with(blocks: &[(IVec3, Block)]) -> Chunk {
    let mut chunk = Chunk::new();
    for &(pos, block) in blocks {
        chunk.set(pos, block);
    }
    chunk
}

/// 把 `center` 放在区块 (0, 0)，周围 8 个邻居全是空气，生成网格。
fn mesh_alone(center: &Chunk) -> (Vec<Vertex>, Vec<u32>) {
    let empty = Chunk::new();
    let mut chunks = [&empty; 9];
    chunks[4] = center;
    mesh_chunk(IVec2::ZERO, chunks)
}

/// 每个面是 2 个三角形，6 个索引。
fn faces(indices: &[u32]) -> usize {
    indices.len() / 6
}

#[test]
fn an_empty_chunk_has_no_faces() {
    let (vertices, indices) = mesh_alone(&Chunk::new());
    assert!(vertices.is_empty() && indices.is_empty());
}

#[test]
fn an_isolated_block_has_6_faces() {
    let (vertices, indices) = mesh_alone(&chunk_with(&[(IVec3::new(5, 10, 5), Block::Stone)]));
    assert_eq!(faces(&indices), 6);
    assert_eq!(vertices.len(), 24);
}

#[test]
fn two_adjacent_blocks_have_10_faces() {
    let chunk = chunk_with(&[
        (IVec3::new(5, 10, 5), Block::Stone),
        (IVec3::new(6, 10, 5), Block::Stone),
    ]);
    assert_eq!(faces(&mesh_alone(&chunk).1), 10);
}

#[test]
fn blocks_on_the_bottom_layer_have_no_bottom_face() {
    let chunk = chunk_with(&[(IVec3::new(5, 0, 5), Block::Stone)]);
    assert_eq!(faces(&mesh_alone(&chunk).1), 5);
}

#[test]
fn blocks_on_the_top_layer_keep_their_top_face() {
    let chunk = chunk_with(&[(IVec3::new(5, 127, 5), Block::Stone)]);
    assert_eq!(faces(&mesh_alone(&chunk).1), 6);
}

#[test]
fn faces_against_blocks_in_neighbor_chunks_are_culled() {
    // (中间区块里的方块, 邻居区块的下标, 邻居区块里紧挨着它的方块)
    let cases = [
        (IVec3::new(15, 10, 5), 5, IVec3::new(0, 10, 5)), // +X 邻居
        (IVec3::new(0, 10, 5), 3, IVec3::new(15, 10, 5)), // -X 邻居
        (IVec3::new(5, 10, 15), 7, IVec3::new(5, 10, 0)), // +Z 邻居
        (IVec3::new(5, 10, 0), 1, IVec3::new(5, 10, 15)), // -Z 邻居
    ];
    for (inner, neighbor_index, outer) in cases {
        let center = chunk_with(&[(inner, Block::Stone)]);
        let neighbor = chunk_with(&[(outer, Block::Stone)]);
        let empty = Chunk::new();
        let mut chunks = [&empty; 9];
        chunks[4] = &center;
        chunks[neighbor_index] = &neighbor;
        assert_eq!(faces(&mesh_chunk(IVec2::ZERO, chunks).1), 5, "{inner}");
    }
}

#[test]
fn vertices_are_in_world_coordinates() {
    let center = chunk_with(&[(IVec3::ZERO, Block::Stone)]);
    let empty = Chunk::new();
    let mut chunks = [&empty; 9];
    chunks[4] = &center;
    let (vertices, _) = mesh_chunk(IVec2::new(1, -2), chunks);
    for v in &vertices {
        let [x, y, z] = v.position;
        assert!((16.0..=17.0).contains(&x), "{:?}", v.position);
        assert!((0.0..=1.0).contains(&y), "{:?}", v.position);
        assert!((-32.0..=-31.0).contains(&z), "{:?}", v.position);
    }
}

#[test]
fn each_face_uses_the_texture_of_its_block() {
    let (vertices, _) = mesh_alone(&chunk_with(&[(IVec3::new(5, 10, 5), Block::Grass)]));
    for v in &vertices {
        // 按亮度认出是哪个面：1.0 是 +Y 面，0.5 是 -Y 面，其余是侧面
        let expected = if v.shade == 1.0 {
            TextureLayer::GrassTop
        } else if v.shade == 0.5 {
            TextureLayer::Dirt
        } else {
            TextureLayer::GrassSide
        };
        assert_eq!(v.layer, expected as u32);
    }
}

#[test]
fn a_flat_chunk_only_draws_its_surface() {
    // 顶面 16 × 16 = 256 个；四个侧面各 16 列 × 64 层；底面挨着 y < 0（当作实心），不生成。
    // 如果每个方块都画 6 个面，会是 16 × 16 × 64 × 6 = 98304 个。
    let (_, indices) = mesh_alone(&crate::world::terrain::flat_chunk());
    assert_eq!(faces(&indices), 256 + 4 * 16 * 64);
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test world::mesher`
  - Expected: 编译失败，提示找不到 `mesh_chunk`。

- [ ] **Step 3: 实现** `mesh_chunk` 和 `is_face_visible`。
  - 文件开头的注释补一段面剔除的说明：只画露在外面的面，为什么数据要比网格大一圈（3×3 输入），以及 y < 0 当作实心；
  - `mesh_chunk` 的注释写明 `chunks` 的下标约定。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 全部通过，共 41 个。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M2: face-culled chunk mesher"`

### Task 4: 把区块画出来（`app.rs`）

**Files:**
- Modify: `src/app.rs`、`src/world/mesher.rs`（`push_face` 改成私有）

**Interfaces:**
- Consumes: `terrain::flat_chunk`、`Chunk::new`、`mesher::mesh_chunk`、M1 的 `Renderer::set_mesh`
- Produces:
  - `app.rs` 里的 `fn flat_chunk_mesh() -> (Vec<Vertex>, Vec<u32>)`：中间放 `flat_chunk()`，周围 8 个邻居传同一个空区块，区块坐标是 `(0, 0)`。它替换掉 `grass_block_mesh`。
  - 相机起点：
    - `START_POSITION = Vec3::new(8.0, 72.0, 30.0)`：区块中线上、顶面上方 8 格、+Z 一侧 14 格外；
    - `START_YAW = 0.0`，`START_PITCH = -20°`。

- [ ] **Step 1: 改 `resumed`**：
  - 用 `flat_chunk_mesh()` 生成网格；
  - 打一条 info 日志：`"Chunk mesh: {} vertices, {} triangles"`；
  - 删掉 `grass_block_mesh`，`push_face` 改成私有。

- [ ] **Step 2: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
  - Expected: 全部通过，41 个测试，零警告。

- [ ] **Step 3: 冒烟测试**
  - Run: `RUST_LOG=info timeout 5 cargo run > run.log 2>&1; echo $?`
  - Expected:
    - 退出码 124（被 timeout 结束，说明没有提前崩溃）；
    - 日志里有 GPU 适配器那一行，以及 `Chunk mesh: 17408 vertices, 8704 triangles`；
    - 没有 `error`、`panic`、`validation`。
  - 当前桌面是 Xorg 会话（见 M1 笔记的坑 5），所以再用嵌套的 Wayland 跑一次：
    - 后台启动 `dbus-run-session -- gnome-shell --nested --wayland`；
    - 再运行 `WAYLAND_DISPLAY=wayland-0 RUST_LOG=info timeout 8 cargo run`；
    - Expected 相同，并且日志里有 `sctk_adwaita`，说明确实走了 Wayland；
    - 跑完关掉嵌套的 shell，删掉它留下的 socket 文件。

- [ ] **Step 4: 看画面**（屏幕没锁时用 `xwd` 截图；屏幕锁着就把这一步留给手动验收）
  - Expected：
    - 天蓝色背景上一块 16×16 的平地，顶面是草；
    - 朝向相机的侧面能看到一行草边、3 层土，下面是石头；
    - 没有缺面，也没有面画错位置。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M2: render the flat chunk"`

### Task 5: 调试开关 F1 / F2 / F4（`debug.rs`、渲染器）

**Files:**
- Create: `src/debug.rs`
- Modify: `src/main.rs`（`mod debug;`）、`src/renderer/mod.rs`、`src/renderer/pipeline.rs`、`src/app.rs`

**Interfaces:**
- Consumes: M1 的渲染器、Task 4 的 `app.rs`
- Produces:
  - `debug::DebugSettings`：
    - `#[derive(Clone, Copy, Debug)] pub struct DebugSettings { pub wireframe: bool, pub cull_back_faces: bool, pub vsync: bool }`；
    - 手写 `Default`：`wireframe: false, cull_back_faces: true, vsync: true`。
  - `pipeline.rs`：
    - `pub fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout`：从现在的 `create_voxel_pipeline` 里拆出来；
    - `pub struct VoxelPipelines`，`VoxelPipelines::new(device, surface_format, bind_group_layout: &wgpu::BindGroupLayout, wireframe_supported: bool) -> VoxelPipelines`：
      - 建好"填充 × {剔除, 不剔除}"两个管线；
      - `wireframe_supported` 为 true 时，再建"线框 × {剔除, 不剔除}"两个。
    - `VoxelPipelines::get(&self, wireframe: bool, cull_back_faces: bool) -> &wgpu::RenderPipeline`：没有线框变体时，忽略 `wireframe`。
    - 创建单个管线的函数保持私有，参数是 `polygon_mode` 和 `cull_mode: Option<wgpu::Face>`。
  - `Renderer`：
    - `Renderer::new`：
      - 检查 `adapter.features()`，支持 `POLYGON_MODE_LINE` 时才把它放进 `required_features`；
      - 打一条日志：`"Wireframe (POLYGON_MODE_LINE) supported: {}"`。
    - `Renderer::supports_wireframe(&self) -> bool`
    - `Renderer::render(&mut self, camera: &Camera, settings: &DebugSettings) -> bool`：
      - 在 configure 检查**之前**，算出 present mode：`settings.vsync` 为 true 用 `Fifo`，否则用 `AutoNoVsync`；
      - 和 `config.present_mode` 不一样时，更新它并设 `surface_needs_configure = true`；
      - 画区块时用 `pipelines.get(settings.wireframe, settings.cull_back_faces)`。
  - `App`：
    - 加字段 `debug: DebugSettings`；
    - 在 `KeyboardInput`（已经过滤掉自动重复）里，按下时处理：
      - **F1**：`renderer.supports_wireframe()` 为 true 时切换 `wireframe`；否则 `log::warn!("Wireframe mode is not supported on this GPU backend")`；
      - **F2**：切换 `cull_back_faces`；
      - **F4**：切换 `vsync`；
      - 每次切换打一条 info 日志，写出新状态。
    - Escape 的处理并进同一个按下分支里。

- [ ] **Step 1: 写失败的测试**（`debug.rs`）

```rust
#[test]
fn debug_settings_start_with_culling_and_vsync_on() {
    let settings = DebugSettings::default();
    assert!(!settings.wireframe);
    assert!(settings.cull_back_faces);
    assert!(settings.vsync);
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test debug`
  - Expected: 编译失败，提示找不到 `DebugSettings`。

- [ ] **Step 3: 实现** `DebugSettings`。
  - Run: `cargo test`
  - Expected: 42 个测试全部通过。

- [ ] **Step 4: 实现渲染器和 `App` 的部分**（按上面的 Interfaces）。
  - `pipeline.rs` 的注释说明：
    - 管线创建以后不能改，所以每种组合各建一个；
    - 线框需要 feature，不是所有后端都支持；
  - `render()` 里切换 present mode 的地方注释说明：
    - Fifo 和 AutoNoVsync 的区别；
    - 为什么关掉 VSync 才看得出真实性能。

- [ ] **Step 5: 全部检查和冒烟测试**
  - 跑 Task 4 Step 2 和 Step 3 的命令，Expected 相同；
  - 日志里多了一行 `Wireframe (POLYGON_MODE_LINE) supported: true`（RTX 5090 + Vulkan 支持线框）。

- [ ] **Step 6: Commit** — `git add src && git commit -m "M2: F1 wireframe, F2 back-face culling and F4 VSync toggles"`

- [ ] **Step 7: 手动验收清单**（交付时由我执行，和 Task 6 的一起做）
  1. 按 F1：变成线框。飞到区块侧面看，被埋住的方块之间没有线，只有表面的格子（spec 的 M2 验收）。
  2. F1 打开时再按 F2：背对相机的面也画出来，线明显变多。再按 F2 恢复。
  3. 只按 F2（填充模式）：画面看起来几乎一样，因为区块是封闭的，背面本来就被正面挡住了。
  4. 按 F4：标题显示 VSync off，FPS 明显高于屏幕刷新率；再按一次，回到刷新率（Review Focus 1）。
  5. 线框加不剔除、不剔除加关 VSync 等各种组合，来回切换，画面都对（Review Focus 4）。
  6. 按住 F1、F2、F4 各一秒：每次只切换一次，不会来回闪（Review Focus 5）。
  7. 关着 VSync 拖动窗口大小、快速连按 F4：不 panic（Review Focus 1）。
  8. 看启动日志里线框支持的那一行。如果是 false，按 F1 只打 warn 日志，画面不变（Review Focus 2）。

### Task 6: 标题栏统计（`debug.rs`）

**Files:**
- Modify: `src/debug.rs`、`src/renderer/mod.rs`、`src/app.rs`

**Interfaces:**
- Consumes: Task 5 的 `DebugSettings`、`Renderer`
- Produces:
  - `#[derive(Default)] pub struct FrameStats { frames: u32, elapsed: f32 }`
  - `FrameStats::record(&mut self, dt: f32) -> Option<FrameReport>`：
    - 记一帧；
    - 累计满 `TITLE_UPDATE_INTERVAL = 0.5` 秒时，返回这段时间的统计，然后清零重新累计。
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct FrameReport { pub fps: f32, pub frame_ms: f32 }`
    - `fps = frames / elapsed`，`frame_ms = elapsed * 1000 / frames`。
  - `debug::stats_text(report: &FrameReport, triangles: u32, vsync: bool) -> String`
    - 格式：`"{fps:.0} FPS | {frame_ms:.1} ms | {triangles} triangles | VSync on/off"`。
  - `Renderer::triangle_count(&self) -> u32`：当前网格的索引数 ÷ 3，没有网格时为 0。
  - `App`：
    - 加字段 `frame_stats: FrameStats`；
    - 在 `RedrawRequested` 里，先算出**没加上限**的帧时间 `frame_time`，交给 `frame_stats.record`；移动用的 `dt` 仍然是加了 0.1 秒上限的值；
    - 有报告时：`window.set_title(&format!("{WINDOW_TITLE} | {}", stats_text(...)))`。

- [ ] **Step 1: 写失败的测试**

```rust
/// 1/64 秒在二进制里能精确表示，32 帧正好 0.5 秒，不会有浮点误差。
const FRAME: f32 = 1.0 / 64.0;

#[test]
fn reports_nothing_before_half_a_second() {
    let mut stats = FrameStats::default();
    for _ in 0..31 {
        assert!(stats.record(FRAME).is_none());
    }
}

#[test]
fn reports_fps_and_average_frame_time_every_half_second() {
    let mut stats = FrameStats::default();
    for _ in 0..31 {
        stats.record(FRAME);
    }
    let report = stats.record(FRAME).expect("0.5 s have passed");
    assert_eq!(report, FrameReport { fps: 64.0, frame_ms: 15.625 });
}

#[test]
fn starts_over_after_each_report() {
    let mut stats = FrameStats::default();
    for _ in 0..32 {
        stats.record(FRAME);
    }
    for _ in 0..31 {
        assert!(stats.record(FRAME).is_none());
    }
    assert!(stats.record(FRAME).is_some());
}

#[test]
fn a_single_long_frame_reports_finite_numbers() {
    let mut stats = FrameStats::default();
    let report = stats.record(5.0).expect("5 s have passed");
    assert_eq!(report, FrameReport { fps: 0.2, frame_ms: 5000.0 });
}

#[test]
fn stats_text_shows_fps_frame_time_triangles_and_vsync() {
    let report = FrameReport { fps: 64.0, frame_ms: 15.625 };
    assert_eq!(
        stats_text(&report, 8704, true),
        "64 FPS | 15.6 ms | 8704 triangles | VSync on"
    );
    assert_eq!(
        stats_text(&report, 0, false),
        "64 FPS | 15.6 ms | 0 triangles | VSync off"
    );
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test debug`
  - Expected: 编译失败，提示找不到 `FrameStats`、`stats_text`。

- [ ] **Step 3: 实现** `FrameStats`、`stats_text`、`triangle_count`，并接到 `App` 上。
  - 注释说明为什么帧时间比 FPS 更好用：
    - FPS 从 60 掉到 50，帧时间多了 3.3 ms；
    - FPS 从 30 掉到 20，帧时间多了 16.7 ms；
    - 帧时间才能直接反映"每帧多花了多少时间"。

- [ ] **Step 4: 运行，确认通过，再跑全部检查和冒烟测试**
  - Run: `cargo test`，Expected: 47 个测试全部通过；
  - 再跑 Task 4 Step 2 和 Step 3，Expected 相同。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M2: FPS, frame time and triangle count in the title"`

- [ ] **Step 6: 手动验收清单**（交付时由我执行）
  1. 标题显示 `mycraft | 60 FPS | 16.7 ms | 8704 triangles | VSync on`（数字随屏幕刷新率不同），每 0.5 秒更新一次。
  2. 最小化几秒再恢复：标题可能出现一次很低的 FPS，但下一个 0.5 秒就恢复正常，不会出现 inf 或 NaN（Review Focus 3）。

### Task 7: 学习笔记、简化和收尾

**Files:**
- Create: `docs/notes/M2.md`

- [ ] **Step 1: 写 `docs/notes/M2.md`**（spec §3 第 5 条）
  - **概念**，用通俗的话讲，配 ASCII 示意图：
    - 面剔除：只画旁边是透明方块的面。用平地的数字说明效果：4352 个面，对比每个方块都画 6 个面的 98304 个；
    - 区块的扁平数组和下标函数，以及为什么让 x 变化最快；
    - 负数坐标为什么要用 `div_euclid` / `rem_euclid`；
    - 为什么网格生成器的输入是 3×3 个区块（数据区比网格区大一圈），以及 M2 怎么用空区块充当邻居；
    - 世界边界：y < 0 当作实心，y ≥ 128 当作空气；
    - FPS 和帧时间，为什么每 0.5 秒才更新一次标题；
    - VSync：Fifo 和 AutoNoVsync（Immediate / Mailbox）的区别，什么是画面撕裂；
    - 线框模式和 GPU feature：为什么要先检查再请求；
    - 管线变体：为什么不能在画的过程中改剔除方式。
  - **关键代码位置**：文件加函数名。
  - **实际踩到的坑**，以及怎么发现、怎么解决的。

- [ ] **Step 2: 简化**：对 `git diff main...HEAD -- src` 的改动跑 `/simplify`。

- [ ] **Step 3: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
  - Expected: 全部通过；
  - 再跑一次 Task 4 Step 3 的冒烟测试（X11 和嵌套 Wayland），Expected 相同。

- [ ] **Step 4: Commit** — `git add docs/notes/M2.md src && git commit -m "M2: learning notes and simplification"`

- [ ] **Step 5: 交付**
  - 告诉我运行命令和应该看到的效果，附上 Task 5 Step 7 和 Task 6 Step 6 的手动验收清单。另外加上这几项：
    - 用 `cargo run` 看平地；
    - 飞到区块下面：底面不画，所以从下面往上看，整块地是"透明"的。这是 spec 规定的世界底部行为，不是 bug；
    - Mac 上 F1–F4 要按住 `fn`。
  - 等我确认后，把 `m2` squash 合并到 `main`，commit 信息为 `M2: one chunk with face-culled mesh`，然后推送。
