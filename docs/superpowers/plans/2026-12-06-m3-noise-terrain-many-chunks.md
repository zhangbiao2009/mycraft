# M3：噪声地形和多个区块 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 用 Perlin 噪声生成有山丘、沙地和树的地形。以出生点所在区块为中心，启动时一次性生成 (2R+3)² = 361 个区块的数据，为中间 (2R+1)² = 289 个区块生成网格并画出来（R = 8，先不做动态加载）。

**Architecture:** 先用 TDD 写四块纯逻辑代码，都不依赖 wgpu 和 winit：
- `src/hash.rs`：从 `texture.rs` 挪出来的 hash 函数，贴图和地形共用；
- `world/noise.rs`：2D Perlin 噪声和 fBm；
- `world/block.rs` 和 `world/terrain.rs`：新方块类型（沙子、木头、树叶），以及高度图、分层、树和整个区块的生成；
- `world/mod.rs` 里的 `World`：按区块坐标存所有区块，给网格生成器拼出 3×3 的邻居。

然后渲染器改成每个区块一个顶点缓冲、一个索引缓冲、一次 draw call，shader 用 alpha 裁剪画树叶的镂空。`app.rs` 启动时生成世界、生成所有网格、上传。

**Tech Stack:** 和 M2 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3、bytemuck 1.25.2），不加新依赖。

**Spec:** `voxel-game-spec.md`。M3 在 §7，用到的规则在：
- §4「坐标系」「世界边界和未加载区域」「方块类型」；
- §6「渲染」「贴图」「网格生成（面剔除）」「地形生成」，以及「区块加载」第一条（渲染距离）。

## Global Constraints

- 不加新依赖。spec 允许用 `noise` crate，这次自己写（见取舍 1）。
- M0–M2 的规则照旧：
  - edition 2024；注释用中文，日志和 panic 信息用英文；关键的图形学概念在注释里解释；
  - 渲染、窗口、输入代码不写单元测试，也不做 mock；
  - 纯逻辑代码严格 TDD，并且不能用 wgpu / winit 的类型（spec §3.3）。
- 区块 16 × 128 × 16，区块坐标 `IVec2 (cx, cz)`；负数坐标用 `div_euclid` / `rem_euclid`。
- `Block` 是 `#[repr(u8)]` 枚举，顺序固定为 spec 的 `Air = 0, Grass, Dirt, Stone, Sand, Wood, Leaves, Planks`。M3 加到 `Leaves`，`Planks` 在 M4 加。
- 透明方块是空气和树叶。只为"旁边是透明方块"的面生成网格；**树叶挨着树叶也生成面**。网格生成器只跳过空气，不跳过树叶。
- 地形（spec §6）：
  - 世界有一个固定的 seed，同一个 seed 生成的地形完全相同；
  - **所有随机数都由 seed 和坐标哈希得到**，不用按顺序取值的随机数生成器；
  - 高度图是 2D 噪声叠加几层（fBm），高度在 40–90 之间；
  - 最上面 1 层草，往下 3 层土，再往下是石头；低于某个高度的地面是沙子；
  - 树只长在草地上，树干 4–6 格木头，顶上一团树叶；树离区块边缘至少 2 格，不跨区块。
- 渲染距离 R 默认 8，做成常量。地形数据生成到半径 R+1，网格只生成到半径 R（"数据区比网格区大一圈"）。半径按正方形算：半径 r 覆盖 (2r+1)² 个区块。
- 每个区块一个顶点缓冲、一个索引缓冲、一次 draw call；索引用 `u32`；顶点里写世界坐标。
- 树叶在 shader 里用 alpha 裁剪（`discard`），不做半透明混合和排序。
- 贴图都由代码生成，每张 16×16，带 CPU 生成的 mipmap，采样器全用 Nearest。
- Task 1–4 写的代码要到 Task 5 才会被主程序调用，中间出现 dead_code 警告是正常的，不要加 `#[allow(dead_code)]`。clippy 零警告从 Task 5 开始检查。
- 分支 `m3`，每个任务提交一次。验收后 squash 合并到 `main`，commit 信息为 `M3: noise terrain and many chunks`。里程碑结束时跑 `/simplify`，之后 build / test / clippy / fmt 全部通过。

## 这次做的取舍（请确认）

1. **噪声自己写，不用 `noise` crate。** 2D Perlin 加 fBm 大约 60 行，正好是这一步要学的东西；随机性全部来自已有的 hash 函数，确定性完全由我们控制。
2. **方块只加沙子、木头、树叶，贴图加 4 张**：沙子、树皮（木头侧面）、年轮（木头上下面）、树叶。木板方块和它的贴图在 M4 加，那时才能用数字键放它。
3. **地形参数**（用 Python 照 Rust 的写法做了原型，按 seed 2026 在 304 × 304 格的范围里统计过）：

   | 参数 | 值 | 原型统计结果 |
   |---|---|---|
   | seed | 2026 | |
   | 噪声缩放 | 每 80 格一个基本起伏 | |
   | 高度 | 64 + 44 × fBm（4 层），钳在 40–90 | 实际 41–83，相邻两列最多差 2 格 |
   | 沙子 | 地面高度 ≤ 54 的地方 | 约 10% 的地面 |
   | 树 | 每一列 1/50 的概率 | 平均每个区块约 3 棵 |

   没有水（spec 的非目标），所以沙地是低洼处的一片片沙坑。
4. **树的形状固定**：树干 4–6 格；树干最上面两层周围是 5×5 去掉四个角的树叶，再往上一层是十字形的 5 片树叶，一共 45 片。两棵树离得近时树冠可以重叠：树叶只长进空气里，树干会盖掉别的树的树叶。
5. **启动时同步生成**：生成 361 个区块和 289 个网格都在主线程上做，窗口出来前要等一会儿。日志打出耗时。M6 改成后台线程。
6. **标题栏不变**（FPS、帧时间、三角形数、VSync）。spec 要求的区块数量到 M6a 动态加载时再加；M3 在启动日志里打出区块数。
7. **世界边缘从外面看是空心的。** 最外一圈只有数据没有网格，挨着它的区块不会生成朝外的侧面（对面是实心的）。所以飞到世界外面往回看，山的侧面是透明的。这是"数据区比网格区大一圈"的正常结果，M6 动态加载以后就看不到边缘了。
8. **树叶贴图的"洞"保留绿色，只把 alpha 设成 0。** 生成 mipmap 时会把颜色和 alpha 一起平均，洞如果是黑色，远处的树叶会发黑。spec 说远处 mip 里树叶的透明部分（洞）会变稀，远处的树冠看起来是实心的，可以接受。
9. **相机起点**：还是飞行相机，放在出生点那一列 (0.5, _, 0.5) 的地面上方 12 格，看向 -Z 并低头 20°。真正的出生点（站在地面上）在 M5 做。
10. **hash 函数挪到 `src/hash.rs`**，贴图和地形共用同一个。函数本身不变，坐标参数改成 `i32`（地形坐标有负数），贴图调用时转换一下，生成的贴图和原来一模一样。

## Review Focus

按 spec，渲染、窗口和输入代码不写单元测试，所以第 1、2、5 条放进 Task 5 的冒烟测试和手动验收；第 3、4 条由单元测试覆盖：

1. **启动时间。** 361 个区块的地形和 289 个网格都在第一帧之前生成。debug 版本里窗口也要在几秒内出现，不能让人以为卡死了。（Task 5，日志打出耗时）
2. **树叶的镂空。** 透明的像素要被 `discard` 掉，透过树叶能看到后面的东西，不能出现黑色或天空色的方块；从树冠里面看，树叶也要画出来。（Task 5 手动验收）
3. **负数区块坐标。** 出生点在原点，一半的区块坐标是负数。负数区块的地形、树和接缝都要正确。（Task 3 的测试用了负数区块；Task 4 的接缝测试覆盖原点周围包括负数在内的 9 个区块）
4. **区块接缝。** 两个区块交界处不能多出面，也不能少面。（Task 4 `meshes_match_a_brute_force_face_count_across_chunk_seams`）
5. **289 个区块一起画的性能。** 每个区块一次 draw call。关掉 VSync 后帧时间要正常，标题里的三角形数是所有区块的总和。（Task 5 手动验收）

---

## 文件结构

| 文件 | 改动 | 职责 |
|---|---|---|
| `src/hash.rs` | 新建 | `hash(seed, x, y)`：把种子和两个整数打散成一个随机数 |
| `src/world/noise.rs` | 新建 | `perlin`、`fbm` |
| `src/world/block.rs` | 改 | 加 `Sand`、`Wood`、`Leaves` 和 4 个贴图层 |
| `src/renderer/texture.rs` | 改 | 用 `crate::hash::hash`；生成 4 张新贴图 |
| `src/world/mesher.rs` | 改 | `neighbor_index` 公开；`mesh_isolated` 挪进测试模块（Task 5） |
| `src/world/chunk.rs` | 改 | `Chunk` 加 `#[derive(PartialEq)]` |
| `src/world/terrain.rs` | 改 | 高度图、分层、树、`generate_chunk`；`flat_chunk` 改成只在测试里用（Task 5） |
| `src/world/mod.rs` | 改 | `World`、`RENDER_DISTANCE`、`chunks_in_radius` |
| `src/renderer/mod.rs` | 改 | 每个区块一份网格，逐个画 |
| `src/renderer/shaders/voxel.wgsl` | 改 | alpha 裁剪 |
| `src/app.rs` | 改 | 生成世界、生成并上传网格、相机起点 |
| `src/main.rs` | 改 | `mod hash;` |
| `docs/notes/M3.md` | 新建 | 学习笔记 |

---

### Task 1: 共用的 hash 和 Perlin 噪声

**Files:**
- Create: `src/hash.rs`、`src/world/noise.rs`
- Modify: `src/main.rs`、`src/world/mod.rs`、`src/renderer/texture.rs`

**Interfaces:**
- Produces:
  - `pub fn hash(seed: u32, x: i32, y: i32) -> u32`（`src/hash.rs`）：函数体就是现在 `texture.rs` 里的 `hash`，坐标先用 `as u32` 按位转换；
  - `pub fn perlin(seed: u32, x: f32, z: f32) -> f32`，结果在 [-1, 1]；
  - `pub fn fbm(seed: u32, x: f32, z: f32, octaves: u32) -> f32`，结果在 [-1, 1]。

- [ ] **Step 1: 写失败的测试**

`src/hash.rs`：

```rust
#[test]
fn hash_changes_when_any_input_changes() {
    let base = hash(1, 2, 3);
    assert_eq!(hash(1, 2, 3), base);
    assert_ne!(hash(2, 2, 3), base);
    assert_ne!(hash(1, 3, 3), base);
    assert_ne!(hash(1, 2, 4), base);
    assert_ne!(hash(1, -2, 3), base);
}
```

`src/world/noise.rs`：

```rust
const SEED: u32 = 2026;

/// 在 [-20, 20)² 里按 0.37 的步长取样。步长不是整数，取样点会落在格子里的各种位置。
fn samples() -> impl Iterator<Item = (f32, f32)> {
    (0..108).flat_map(|i| (0..108).map(move |j| (-20.0 + i as f32 * 0.37, -20.0 + j as f32 * 0.37)))
}

#[test]
fn perlin_is_zero_on_lattice_points() {
    for x in -3..=3 {
        for z in -3..=3 {
            assert_eq!(perlin(SEED, x as f32, z as f32), 0.0, "({x}, {z})");
        }
    }
}

#[test]
fn perlin_stays_between_minus_one_and_one() {
    for (x, z) in samples() {
        let v = perlin(SEED, x, z);
        assert!((-1.0..=1.0).contains(&v), "{v} at ({x}, {z})");
    }
}

#[test]
fn perlin_is_continuous() {
    for (x, z) in samples() {
        let step = (perlin(SEED, x + 0.01, z) - perlin(SEED, x, z)).abs();
        assert!(step < 0.05, "jump of {step} at ({x}, {z})");
    }
}

#[test]
fn perlin_depends_on_the_seed() {
    assert!(samples().any(|(x, z)| perlin(1, x, z) != perlin(2, x, z)));
}

#[test]
fn fbm_with_one_octave_is_plain_perlin() {
    for (x, z) in samples() {
        assert_eq!(fbm(SEED, x, z, 1), perlin(SEED, x, z));
    }
}

#[test]
fn fbm_stays_between_minus_one_and_one() {
    for (x, z) in samples() {
        let v = fbm(SEED, x, z, 4);
        assert!((-1.0..=1.0).contains(&v), "{v} at ({x}, {z})");
    }
}
```

（原型里 Perlin 的最大绝对值约 0.93，步长 0.01 时最大变化约 0.026。）

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test hash` 和 `cargo test noise`
  - Expected: 编译失败，找不到 `hash` 模块和 `perlin`、`fbm`。

- [ ] **Step 3: 实现**
  - `src/hash.rs`：把 `texture.rs` 里的 `hash` 连同注释挪过来，改成 `pub fn hash(seed: u32, x: i32, y: i32) -> u32`。`texture.rs` 删掉自己的 `hash`，改用 `crate::hash::hash`，调用处写 `x as i32`、`y as i32`（按位转换，贴图不变）。`main.rs` 加 `mod hash;`，`world/mod.rs` 加 `pub mod noise;`。
  - `perlin`：
    - 格点 (ix, iz) 的梯度由 `hash(seed, ix, iz) % 8` 从 8 个方向里挑：`(1,1) (-1,1) (1,-1) (-1,-1) (1,0) (-1,0) (0,1) (0,-1)`；
    - 取点所在格子的 4 个角，各算"梯度 · 角到点的向量"；
    - 用 fade 曲线 `6t⁵ − 15t⁴ + 10t³` 算出 x、z 两个方向的权重，对 4 个点积做双线性插值；
    - 格点坐标用 `x.floor() as i32`，负数也对。
  - `fbm`：第 o 层（从 0 开始）用种子 `seed.wrapping_add(o)`、频率 `2^o`、振幅 `0.5^o`，各层相加后除以振幅之和，结果回到 [-1, 1]。
  - 注释讲清楚：为什么纯随机数不能当地形（相邻两列毫无关系，会变成噪点）；Perlin 怎样在格点之间平滑过渡；fBm 为什么叠加"频率翻倍、振幅减半"的几层（大的起伏加上小的细节）。可以配 ASCII 示意图。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 55 个测试全部通过（原来的 48 个，包括贴图的测试，加上新的 7 个）。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M3: shared hash and Perlin noise with fBm"`

---

### Task 2: 沙子、木头、树叶

**Files:**
- Modify: `src/world/block.rs`、`src/renderer/texture.rs`、`src/world/mesher.rs`（只加测试）

**Interfaces:**
- Consumes: Task 1 的 `hash`
- Produces:
  - `Block::{Sand, Wood, Leaves}`，排在 `Stone` 后面，编号 4、5、6；
  - `TextureLayer::{Sand = 4, WoodSide = 5, WoodTop = 6, Leaves = 7}`，`TextureLayer::ALL` 变成 8 个；纹理数组的层数跟着 `ALL.len()` 自动变；
  - `Block::is_transparent`：空气和树叶返回 true；
  - `Block::face_texture`：沙子六面都是 `Sand`；木头 ±Y 是 `WoodTop`（年轮），其余是 `WoodSide`（树皮）；树叶六面都是 `Leaves`。

- [ ] **Step 1: 写失败的测试**

`block.rs`，把 `only_air_is_transparent` 改成：

```rust
#[test]
fn only_air_and_leaves_are_transparent() {
    assert!(Block::Air.is_transparent());
    assert!(Block::Leaves.is_transparent());
    for block in [Block::Grass, Block::Dirt, Block::Stone, Block::Sand, Block::Wood] {
        assert!(!block.is_transparent(), "{block:?}");
    }
}
```

`dirt_and_stone_look_the_same_on_every_face` 改名为 `single_texture_blocks_look_the_same_on_every_face`，在原来的 `(Dirt, Dirt)`、`(Stone, Stone)` 后面加上 `(Sand, Sand)`、`(Leaves, Leaves)`。再加两个：

```rust
#[test]
fn wood_has_rings_on_top_and_bottom_and_bark_around() {
    assert_eq!(Block::Wood.face_texture(Face::PosY), TextureLayer::WoodTop);
    assert_eq!(Block::Wood.face_texture(Face::NegY), TextureLayer::WoodTop);
    for face in [Face::PosX, Face::NegX, Face::PosZ, Face::NegZ] {
        assert_eq!(Block::Wood.face_texture(face), TextureLayer::WoodSide, "{face:?}");
    }
}

#[test]
fn block_ids_follow_the_spec_order() {
    let ids = [Block::Air, Block::Grass, Block::Dirt, Block::Stone, Block::Sand, Block::Wood, Block::Leaves]
        .map(|b| b as u8);
    assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6]);
}
```

`texture.rs`，把 `every_texture_is_16x16_rgba_and_opaque` 改成：

```rust
#[test]
fn every_texture_is_16x16_rgba_and_only_leaves_have_holes() {
    for layer in TextureLayer::ALL {
        let img = generate(layer);
        assert_eq!(img.len(), 16 * 16 * 4, "{layer:?}");
        let opaque = img.chunks(4).all(|p| p[3] == 255);
        assert_eq!(opaque, layer != TextureLayer::Leaves, "{layer:?}");
    }
}
```

再加三个：

```rust
#[test]
fn leaves_have_see_through_holes() {
    let img = generate(TextureLayer::Leaves);
    assert!(img.chunks(4).all(|p| p[3] == 0 || p[3] == 255));
    let holes = img.chunks(4).filter(|p| p[3] == 0).count();
    assert!((26..=102).contains(&holes), "{holes} of 256 pixels are holes");
    // 洞也保留绿色，生成 mipmap 时远处的树叶才不会发黑。
    assert!(img.chunks(4).all(|p| p[1] > p[0] && p[1] > p[2]));
}

#[test]
fn sand_is_yellow() {
    let img = generate(TextureLayer::Sand);
    assert!(img.chunks(4).all(|p| p[0] > p[2] + 30 && p[1] > p[2] + 20));
}

#[test]
fn wood_top_is_lighter_in_the_middle_than_at_the_edge() {
    let img = generate(TextureLayer::WoodTop);
    let brightness = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    assert!(brightness(pixel(&img, 7, 7)) > brightness(pixel(&img, 0, 0)));
}
```

`mesher.rs`：

```rust
#[test]
fn leaves_next_to_leaves_keep_the_faces_between_them() {
    let chunk = chunk_with(&[
        (IVec3::new(5, 10, 5), Block::Leaves),
        (IVec3::new(6, 10, 5), Block::Leaves),
    ]);
    assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 12);
}

#[test]
fn a_solid_block_next_to_leaves_keeps_that_face() {
    let chunk = chunk_with(&[
        (IVec3::new(5, 10, 5), Block::Stone),
        (IVec3::new(6, 10, 5), Block::Leaves),
    ]);
    assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 12);
}
```

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test`
  - Expected: 编译失败，找不到 `Block::Sand`、`TextureLayer::WoodTop` 等。

- [ ] **Step 3: 实现**
  - `block.rs`：加方块和贴图层，改 `is_transparent` 和 `face_texture`。注释说明为什么树叶算透明（透过它能看到后面，所以挨着树叶的面不能剔除），以及网格生成器为什么只跳过空气。
  - `texture.rs`：`generate` 改成每个像素产出 `[u8; 4]`。新贴图：
    - **沙子**：调色板 `[[219, 207, 163], [206, 192, 146], [226, 216, 175], [196, 182, 136]]`；
    - **树皮**：调色板 `[[102, 76, 46], [89, 66, 40], [115, 86, 52], [78, 58, 35]]`，按 `(x, y / 4)` 取 hash，形成竖条纹；
    - **年轮**：离中心 (7.5, 7.5) 超过 6.5 的像素用树皮的颜色；以内按距离取整后的奇偶，在 `[[176, 141, 87], [150, 116, 68]]` 两种颜色之间交替；
    - **树叶**：调色板 `[[58, 120, 40], [48, 104, 33], [70, 136, 48], [40, 92, 28]]`；`hash(LEAVES_HOLE_SEED, x, y) % 4 == 0` 的像素 alpha 为 0，颜色照常取；
    - 每种图案一个新种子常量，接着现有的编号往下排。
  - mipmap 不用改：`mip_chain` 本来就按 4 个通道平均。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 62 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M3: sand, wood and leaves blocks and textures"`

---

### Task 3: 地形生成

**Files:**
- Modify: `src/world/terrain.rs`、`src/world/chunk.rs`

**Interfaces:**
- Consumes: Task 1 的 `hash`、`fbm`；Task 2 的新方块
- Produces:
  - `pub fn surface_height(seed: u32, x: i32, z: i32) -> i32`：这一列最上面那个实心方块（草或沙子）的 y，在 40..=90 之间；
  - `pub fn generate_chunk(seed: u32, chunk_pos: IVec2) -> Chunk`；
  - `Chunk` 加 `#[derive(PartialEq)]`；
  - 私有：`fill_column(chunk: &mut Chunk, x: i32, z: i32, height: i32)`（区块内坐标）、`tree_height(seed: u32, x: i32, z: i32) -> Option<i32>`（世界坐标）、`place_tree(chunk: &mut Chunk, ground: IVec3, trunk_height: i32)`（`ground` 是树下那格草的区块内坐标）。
- 常量：`TERRAIN_SCALE = 80.0`、`BASE_HEIGHT = 64.0`、`HEIGHT_AMPLITUDE = 44.0`、`TERRAIN_OCTAVES = 4`、高度钳在 `MIN_HEIGHT = 40` 到 `MAX_HEIGHT = 90`、`DIRT_LAYERS = 3`（已有）、`SAND_MAX_HEIGHT = 54`、`TREE_CHANCE = 50`、`TREE_MARGIN = 2`、`TREE_SALT = 0x7472_6565`。

- [ ] **Step 1: 写失败的测试**

```rust
const SEED: u32 = 2026;

/// 原点周围 304 × 304 格，每隔 2 格取一列。R = 8 时数据区正好这么大。
fn sample_columns() -> impl Iterator<Item = (i32, i32)> {
    (-152..152).step_by(2).flat_map(|x| (-152..152).step_by(2).map(move |z| (x, z)))
}

/// 区块 (-2..=1, -2..=1) 这 16 个，一半坐标是负数。
fn sample_chunks() -> impl Iterator<Item = IVec2> {
    (-2..=1).flat_map(|cx| (-2..=1).map(move |cz| IVec2::new(cx, cz)))
}

fn count(chunk: &Chunk, block: Block) -> usize { /* 数整个区块里有多少个 block */ }

#[test]
fn surface_height_stays_between_40_and_90() {
    for (x, z) in sample_columns() {
        let h = surface_height(SEED, x, z);
        assert!((40..=90).contains(&h), "{h} at ({x}, {z})");
    }
}

#[test]
fn terrain_has_hills() {
    let heights: Vec<i32> = sample_columns().map(|(x, z)| surface_height(SEED, x, z)).collect();
    let (min, max) = (heights.iter().min().unwrap(), heights.iter().max().unwrap());
    assert!(max - min >= 20, "heights only span {min}..={max}");
}

#[test]
fn surface_height_changes_gradually() {
    for (x, z) in sample_columns() {
        let step = (surface_height(SEED, x + 1, z) - surface_height(SEED, x, z)).abs();
        assert!(step <= 3, "a {step}-block cliff at ({x}, {z})");
    }
}

#[test]
fn a_column_is_stone_then_three_dirt_then_grass() {
    let mut chunk = Chunk::new();
    fill_column(&mut chunk, 3, 4, 70);
    let at = |y| chunk.get(IVec3::new(3, y, 4));
    assert!((0..=66).all(|y| at(y) == Block::Stone));
    assert!((67..=69).all(|y| at(y) == Block::Dirt));
    assert_eq!(at(70), Block::Grass);
    assert!((71..CHUNK_HEIGHT).all(|y| at(y) == Block::Air));
    assert_eq!(chunk.get(IVec3::new(4, 70, 4)), Block::Air);
}

#[test]
fn low_ground_is_sand_instead_of_grass_and_dirt() {
    let mut chunk = Chunk::new();
    fill_column(&mut chunk, 3, 4, 54);
    let at = |y| chunk.get(IVec3::new(3, y, 4));
    assert!((0..=50).all(|y| at(y) == Block::Stone));
    assert!((51..=54).all(|y| at(y) == Block::Sand));
    assert_eq!(at(55), Block::Air);
}

#[test]
fn a_tree_is_a_trunk_with_leaves_around_its_top() {
    let mut chunk = Chunk::new();
    place_tree(&mut chunk, IVec3::new(8, 64, 8), 5);
    assert_eq!(count(&chunk, Block::Wood), 5);
    assert_eq!(count(&chunk, Block::Leaves), 45);
    assert!((65..=69).all(|y| chunk.get(IVec3::new(8, y, 8)) == Block::Wood));
    assert_eq!(chunk.get(IVec3::new(8, 70, 8)), Block::Leaves);
    assert_eq!(chunk.get(IVec3::new(10, 69, 8)), Block::Leaves);
    assert_eq!(chunk.get(IVec3::new(10, 69, 10)), Block::Air); // 5×5 的四个角是空的
    assert_eq!(chunk.get(IVec3::new(8, 71, 8)), Block::Air);
}

#[test]
fn trees_grow_only_on_grass_at_least_two_blocks_from_the_chunk_edge() {
    let mut trees = 0;
    for pos in sample_chunks() {
        let chunk = generate_chunk(SEED, pos);
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let wood = |y| chunk.get(IVec3::new(x, y, z)) == Block::Wood;
                let Some(bottom) = (0..CHUNK_HEIGHT).find(|&y| wood(y)) else { continue };
                trees += 1;
                assert!((2..=13).contains(&x) && (2..=13).contains(&z), "tree at ({x}, {z}) in {pos}");
                assert_eq!(chunk.get(IVec3::new(x, bottom - 1, z)), Block::Grass, "({x}, {z}) in {pos}");
                let trunk = (bottom..CHUNK_HEIGHT).take_while(|&y| wood(y)).count();
                assert!((4..=6).contains(&trunk), "trunk of {trunk} at ({x}, {z}) in {pos}");
            }
        }
    }
    assert!(trees >= 10, "only {trees} trees in 16 chunks");
}

/// spec §6 要求的确定性测试：先生成 A 再生成 B，和先 B 后 A，结果完全相同。
#[test]
fn chunk_generation_does_not_depend_on_order() {
    let (a, b) = (IVec2::new(0, 0), IVec2::new(-1, 2));
    let a_first = generate_chunk(SEED, a);
    let b_second = generate_chunk(SEED, b);
    let b_first = generate_chunk(SEED, b);
    let a_second = generate_chunk(SEED, a);
    assert!(a_first == a_second);
    assert!(b_first == b_second);
}

#[test]
fn a_different_seed_gives_a_different_world() {
    assert!(generate_chunk(1, IVec2::ZERO) != generate_chunk(2, IVec2::ZERO));
}
```

`Chunk` 只派生 `PartialEq`、不派生 `Debug`（打印 32768 个方块没法看），所以用 `assert!(a == b)`，不用 `assert_eq!`。

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test terrain`
  - Expected: 编译失败，找不到 `surface_height`、`fill_column`、`place_tree`、`generate_chunk`。

- [ ] **Step 3: 实现**
  - `surface_height`：`fbm(seed, x / TERRAIN_SCALE, z / TERRAIN_SCALE, TERRAIN_OCTAVES)` 乘 `HEIGHT_AMPLITUDE`，加 `BASE_HEIGHT`，四舍五入，再钳到 40..=90。
  - `fill_column`：
    - 高度 h 的一列：y 0..=h-4 是石头，h-3..=h-1 是土，h 是草；
    - h ≤ `SAND_MAX_HEIGHT` 时，h-3..=h 都是沙子。
  - `tree_height`：`let h = hash(seed ^ TREE_SALT, x, z)`；`h % TREE_CHANCE == 0` 时返回 `Some(4 + (h / TREE_CHANCE % 3) as i32)`，否则 `None`。
  - `place_tree`（`top = ground.y + trunk_height`）：
    - 树干：`ground.y + 1 ..= top` 设为木头，直接覆盖原来的方块；
    - 树叶：`top - 1` 和 `top` 两层是 `|dx| ≤ 2, |dz| ≤ 2` 去掉四个角，`top + 1` 层是 `|dx| + |dz| ≤ 1`；
    - 树叶只放进空气，不会覆盖树干。
  - `generate_chunk`：
    - 先填满全部 256 列；
    - 再在区块内坐标 `TREE_MARGIN..CHUNK_SIZE - TREE_MARGIN` 的列里种树：这一列顶上是草，并且 `tree_height` 返回 `Some` 才种。
    - 先填完地面再种树，树叶才不会被后面填的列盖掉。
  - 注释讲清楚：为什么所有随机都由 hash(seed, 坐标) 决定，而不是用一个按顺序取值的随机数生成器（后台线程生成区块的顺序每次不同，M6b）；为什么树离边缘 2 格（树冠半径是 2，这样树不会跨区块，生成一个区块不需要看邻居）。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 71 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M3: noise height map, layers, sand and trees"`

---

### Task 4: World：管理多个区块

**Files:**
- Modify: `src/world/mod.rs`、`src/world/mesher.rs`

**Interfaces:**
- Consumes: Task 3 的 `generate_chunk`；M2 的 `mesh_chunk`、`neighbor_index`、`split_block_pos`
- Produces（`src/world/mod.rs`）：
  - `pub const RENDER_DISTANCE: i32 = 8;`
  - `pub fn chunks_in_radius(center: IVec2, radius: i32) -> impl Iterator<Item = IVec2>`：以 `center` 为中心、边长 2·radius+1 的正方形里的所有区块坐标；
  - `pub struct World { chunks: HashMap<IVec2, Chunk> }`；
  - `World::generate(seed: u32, center: IVec2, render_distance: i32) -> World`：生成 `chunks_in_radius(center, render_distance + 1)` 里所有区块的数据，比网格多一圈；
  - `World::chunk_count(&self) -> usize`；
  - `World::neighborhood(&self, chunk_pos: IVec2) -> Option<[&Chunk; 9]>`：按 `neighbor_index` 的布局拼好 3×3，有任何一个不在就返回 `None`。
- `mesher::neighbor_index` 改成 `pub`。`World` 拼 3×3 数组时用它，不再抄一遍公式。

- [ ] **Step 1: 写失败的测试**（`world/mod.rs` 的测试模块；测试能直接读私有字段 `world.chunks`）

```rust
const SEED: u32 = 2026;

#[test]
fn chunks_in_radius_covers_a_square_of_side_2r_plus_1() {
    let center = IVec2::new(3, -2);
    assert_eq!(chunks_in_radius(center, 0).collect::<Vec<_>>(), [center]);
    let square: HashSet<IVec2> = chunks_in_radius(center, 2).collect();
    assert_eq!(square.len(), 25);
    assert!(square.iter().all(|p| (p.x - 3).abs() <= 2 && (p.y + 2).abs() <= 2));
    assert_eq!(chunks_in_radius(IVec2::ZERO, RENDER_DISTANCE).count(), 289);
}

#[test]
fn generate_keeps_one_extra_ring_of_data() {
    let center = IVec2::new(3, -2);
    let world = World::generate(SEED, center, 1);
    assert_eq!(world.chunk_count(), 25);
    for pos in chunks_in_radius(center, 1) {
        assert!(world.neighborhood(pos).is_some(), "{pos}");
    }
    assert!(world.neighborhood(IVec2::new(5, -2)).is_none());
}

#[test]
fn neighborhood_puts_each_neighbor_at_its_documented_index() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    let chunks = world.neighborhood(IVec2::ZERO).unwrap();
    for offset in chunks_in_radius(IVec2::ZERO, 1) {
        assert!(std::ptr::eq(chunks[neighbor_index(offset)], &world.chunks[&offset]), "{offset}");
    }
}

/// spec M3 的验收"区块之间的接缝处没有多余的面，也没有缺失的面"。
/// 对照组不用 3×3 数组：每个面挨着的那一格，直接到整个世界里查。
#[test]
fn meshes_match_a_brute_force_face_count_across_chunk_seams() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    for pos in chunks_in_radius(IVec2::ZERO, 1) {
        let (_, indices) = mesh_chunk(pos, world.neighborhood(pos).unwrap());
        assert_eq!(indices.len() / 6, brute_force_faces(&world, pos), "{pos}");
    }
}
```

`brute_force_faces(world: &World, chunk_pos: IVec2) -> usize` 写在测试模块里：
- 遍历这个区块里每个不是空气的方块，以及它的每个面；
- 面挨着的那一格在世界里的坐标是 `区块原点 + 区块内坐标 + face.normal()`；
- y < 0 算看不见，y ≥ 128 算看得见；
- 其余情况用 `split_block_pos` 拆开，到 `world.chunks` 里取那个区块，`is_transparent()` 就算看得见；
- 数看得见的面。

- [ ] **Step 2: 运行，确认失败**
  - Run: `cargo test world::tests`
  - Expected: 编译失败，找不到 `World`、`chunks_in_radius`、`RENDER_DISTANCE`。

- [ ] **Step 3: 实现。** 注释讲清楚：
  - 为什么数据要比网格多一圈：网格生成器要看邻居，最外一圈只当邻居，不画；
  - 半径为什么按正方形算：区块是方格，正方形最简单，spec 里的 (2R+1)² 就是这个意思。

- [ ] **Step 4: 运行，确认通过**
  - Run: `cargo test`
  - Expected: 75 个测试全部通过。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M3: World with a 3x3 neighborhood for the mesher"`

---

### Task 5: 画出整个世界

**Files:**
- Modify: `src/renderer/mod.rs`、`src/renderer/shaders/voxel.wgsl`、`src/app.rs`、`src/world/mesher.rs`、`src/world/terrain.rs`

**Interfaces:**
- Consumes: Task 4 的 `World`、`RENDER_DISTANCE`、`chunks_in_radius`；Task 3 的 `surface_height`
- Produces:
  - `Renderer`：
    - `mesh: Option<Mesh>` 换成 `meshes: HashMap<IVec2, Mesh>`；
    - `set_mesh` 换成 `pub fn set_chunk_mesh(&mut self, chunk_pos: IVec2, vertices: &[Vertex], indices: &[u32])`；
    - `indices` 为空时只删掉这个区块原来的网格，不建大小为 0 的缓冲；
    - `triangle_count` 改成所有区块的三角形之和。
  - `app.rs`：
    - `const WORLD_SEED: u32 = 2026;`
    - 相机起点在 `App::new` 里算：`(0.5, surface_height(WORLD_SEED, 0, 0) + START_HEIGHT_ABOVE_GROUND, 0.5)`，`START_HEIGHT_ABOVE_GROUND = 12.0`，yaw 0，pitch -20°；
    - 删掉 `START_POSITION`。

- [ ] **Step 1: 渲染器**
  - 画的时候只设一次管线和 bind group，然后逐个区块设顶点、索引缓冲，各调用一次 `draw_indexed`。
  - 注释说明：每个区块一次 draw call 的代价，以及为什么每个区块一份缓冲（M4 改一个方块只重建一个区块；M6 卸载区块时直接释放它的缓冲）。

- [ ] **Step 2: shader 的 alpha 裁剪**
  - `fs_main` 采样之后：`if color.a < 0.5 { discard; }`。
  - 先采样再 `discard`：`textureSample` 必须在"所有像素都会走到"的代码里调用。
  - 注释讲清楚：
    - alpha 裁剪（要么全画、要么不画）和半透明混合的区别；
    - 为什么裁剪不需要按远近排序：深度测试照常工作，被丢掉的像素不写深度；
    - 远处 mip 里树叶的洞为什么会消失。

- [ ] **Step 3: app 和清理**
  - `resumed` 里：
    - `World::generate(WORLD_SEED, IVec2::ZERO, RENDER_DISTANCE)`，记录耗时；
    - 对 `chunks_in_radius(IVec2::ZERO, RENDER_DISTANCE)` 里的每个区块调用 `mesh_chunk(pos, world.neighborhood(pos).expect(..))` 和 `renderer.set_chunk_mesh`，记录耗时；
    - 打两行日志：
      - `World: generated {n} chunks in {ms} ms`
      - `Meshes: {n} chunks, {vertices} vertices, {triangles} triangles in {ms} ms`
    - 世界数据 M3 之后不再用，`resumed` 结束时就丢掉；M4 挖方块时再把 `World` 存进 `App`。
  - `mesh_isolated` 从 `mesher.rs` 挪进它的测试模块，`terrain::flat_chunk` 加 `#[cfg(test)]`。主程序不再用它们，测试还在用。

- [ ] **Step 4: 全部检查和冒烟测试**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
    - Expected: 全部通过，75 个测试。
  - Run: X11 和嵌套 Wayland 冒烟测试，各跑 8 秒（`timeout` 时间按启动耗时加长）。
    - Expected：两边都没有 error、panic、validation；
    - 日志有 `generated 361 chunks` 和 `Meshes: 289 chunks`；
    - 把两行耗时记进 ledger。
  - X11 截图。
    - Expected：起伏的山丘；低处有沙地；有树，树叶能透过去看到后面；区块交界处看不出接缝。

- [ ] **Step 5: Commit** — `git add src && git commit -m "M3: render a noise-generated world of 289 chunks"`

- [ ] **Step 6: 手动验收清单**（交付时由我执行）
  1. `cargo run`，能看到起伏的山丘、低处的沙地、树。
  2. 沿着区块边界飞（每 16 格一条）：看不到缝，也没有多出来的面。按 F1 看边界两侧，被埋住的面没有生成。
  3. 树叶：透过镂空能看到后面的天空和地形，没有黑块；钻进树冠里，周围的树叶都画出来了。
  4. 远处的贴图不闪烁（远处的树冠是实心的、看不到镂空，可以接受）。
  5. 飞到 8 个区块以外往回看：地形到这里就没了，从外面看山的侧面是空的（取舍 7）。
  6. 按 F4 关 VSync：FPS 明显高于刷新率，标题里的三角形数是整个世界的总数。
  7. 窗口在几秒内出现，日志里有生成世界和网格的耗时。

---

### Task 6: 学习笔记、简化和收尾

**Files:**
- Create: `docs/notes/M3.md`

- [ ] **Step 1: 简化**：对 `git diff main...HEAD -- src` 跑 `/simplify`。（笔记里的代码位置表要按简化以后的代码写，所以先做这一步。）

- [ ] **Step 2: 写 `docs/notes/M3.md`**（spec §3 第 5 条）
  - **概念**（通俗的话，配 ASCII 示意图）：
    - 为什么纯随机数不能当地形；Perlin 噪声的格点、梯度、fade 插值；fBm 的多层叠加；
    - 确定性：为什么一切随机都来自 hash(seed, 坐标)，不能用按顺序取值的随机数生成器；
    - 高度图怎么变成分层的方块；沙子和树的规则；树为什么不能跨区块；
    - 数据区比网格区大一圈：361 和 289；世界边缘为什么从外面看是空的；
    - 每个区块一份缓冲、一次 draw call；
    - alpha 裁剪和半透明混合，mipmap 让树叶的洞消失；
    - 启动耗时：生成和网格各花了多少时间（填实测数字）。
  - **关键代码位置**：文件加函数名。
  - **实际踩到的坑**，以及怎么发现、怎么解决的。

- [ ] **Step 3: 全部检查**
  - Run: `cargo build && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`，Expected 全部通过；
  - 再跑一次 Task 5 Step 4 的冒烟测试，Expected 相同。

- [ ] **Step 4: Commit** — `git add docs/notes/M3.md src && git commit -m "M3: learning notes and simplification"`

- [ ] **Step 5: 交付**
  - 告诉我运行命令和应该看到的效果，附上 Task 5 Step 6 的手动验收清单。
  - 等我确认后，把 `m3` squash 合并到 `main`，commit 信息为 `M3: noise terrain and many chunks`，然后推送。
