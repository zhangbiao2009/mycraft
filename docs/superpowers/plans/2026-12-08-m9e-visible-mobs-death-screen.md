# M9e：更显眼、更多的怪，死亡画面 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 试玩时怪太少、混在地里看不见，死了以后又自动复活、没有结束的感觉。这一步：泥巴人改成黑灰色、火药桶刷成红色；同时最多 10 只怪，每 2 秒试一次生成；死了以后停在死亡画面（碎掉的心、闪着左键的鼠标），死了 1 秒以后点一下左键才复活。

**Architecture:**
- `src/mobs/mod.rs`：`MAX_MOBS` 6 → 10，`SPAWN_INTERVAL` 3 → 2。`src/renderer/entity.rs` 的初始顶点数跟着改。
- `src/mobs/model.rs`：泥巴人、火药桶的颜色常量（`WOOD` 改名 `RED_PAINT`）。
- `src/health.rs`（纯逻辑）：复活从"死了 3 秒自动"改成"死了 1 秒以后可以复活"（`can_respawn`）；`death_screen()` 告诉 HUD 这一刻画什么。`src/player.rs`：`update` 不再自动复活，新加 `Player::request_respawn`。
- `src/renderer/hud.rs`：画像素图案的代码抽成一个函数，心和死亡画面共用；死亡画面的顶点是纯函数 `death_screen_vertices`，GPU 部分多一个缓冲。`src/app.rs`：死着时点左键 → `request_respawn`。

**Tech Stack:** 和 M9d 相同（wgpu 31.0.1、winit 0.30.13、glam 0.34.3、bytemuck 1.25.2）。不加新依赖。

**Spec:** `voxel-game-spec.md`。M9e 在 §7；颜色在 §6「怪物（M9b）」的表（外形那一行）和表上面那段；生成在同一节的「生成」；死亡画面在 §6「血量和伤害（M9a）」的「死亡」。§4「不要实现文字渲染」不变：死亡画面全是像素画。

**不在这一步做：** 弓箭（M9f）、第三种怪（M9g，远程的紫蘑菇，复用 M9f 的抛物线飞行）。

## Global Constraints

- 不加新依赖。edition 2024；注释用中文，日志和 panic 信息用英文。
- 纯逻辑代码（`mobs/*`、`health.rs`、`player.rs`、`hud.rs` 里算顶点的函数）严格 TDD。GPU 部分和 `app.rs` 不写单元测试，靠冒烟测试。
- 不做文字渲染：死亡画面上只有图形（和心一样按逻辑像素定大小、按缩放比例换算、对齐到整的物理像素、不被拉伸）。
- spec 的数值，原样照抄：
  - 泥巴人：黑灰色泥巴（腿再深一点），两只发光的橙色眼睛不变。火药桶：红漆木桶，两条深红色的短腿；两圈深色铁箍、引信、两只白眼睛不变。
  - 生成：每 2 秒尝试一次，怪物总数少于 **10** 时才生成。生成距离 20–36、权重 3 : 1、复活清场 16 格都不变。
  - 死亡：红色盖屏（0.45）不变；正中偏上一颗碎掉的大心；死了 1 秒以后正中偏下出现鼠标，左键每 0.5 秒亮、暗交替；死了 1 秒以后、鼠标锁定时点一下左键复活，1 秒以内的点击不算；不点就一直死着；没锁定鼠标时第一下点击只锁定鼠标。复活的规则（满血、速度清零、出生点那一列、那一列没加载就等、被挖空就飞着复活、清掉 16 格以内的怪）不变。
- **已确认**（本计划定下的，执行时照做）：
  - 颜色（sRGB → 线性，线性值写进常量，注释里写 sRGB）：泥巴人身体 `MUD` (60, 58, 62) → `[0.045, 0.042, 0.048]`；腿 `LEG` (40, 38, 42) → `[0.021, 0.019, 0.023]`；火药桶桶身 `RED_PAINT` (180, 35, 30) → `[0.456, 0.017, 0.013]`；腿 `KEG_LEG` (110, 25, 22) → `[0.156, 0.0097, 0.008]`。`EYE`、`IRON`、`FUSE`、`KEG_EYE` 不动。
  - 被砍中变红还是 `mix(颜色, 纯红)`，不为红桶另想办法（spec 说可以接受）。
  - `entity.rs` 的 `INITIAL_VERTICES` 改成 4096（10 只 × 288 = 2880，取下一个 2 的幂）。缓冲放不下时自己会换大的，不把怪物上限拉进渲染代码。
  - 复活的点击延迟 `RESPAWN_DELAY = 1.0` 秒（原来是自动复活的 3 秒），闪烁的半个周期 `BLINK_TIME = 0.5` 秒，鼠标出现的那一刻左键是亮的。
  - 死亡画面的尺寸（逻辑像素）：大心每格 8 × 8，13 × 11 格（104 × 88），水平居中，下边在屏幕中线以上 16；鼠标每格 4 × 4，9 × 12 格（36 × 48），水平居中，上边在中线以下 24。准星半长 10，两样都不压住准星。
  - 颜色：大心用心的 `OUTLINE`、`RED`；鼠标身体 `MOUSE_WHITE = [0.8, 0.8, 0.8, 1.0]`，描边 `OUTLINE`，亮着的左键 `BUTTON_LIT = [1.0, 0.716, 0.045, 1.0]`（sRGB (255, 220, 60)），暗着时左键也是 `MOUSE_WHITE`。
  - 画的顺序：闪红、闪白、死亡画面、心（死亡画面不被染色，心还在最上面）。
  - 日志：复活时 `app.rs` 打 `Respawned`（info）。复活发生在点击的事件里，不在物理循环里，所以 `log_health_change` 去掉 `(true, false)` 那一支，只管 `Player died`。

## Review Focus

1. 鼠标没锁定时（死着按了 Esc）点左键：这一下只锁定鼠标，不复活；再点一下才复活。`app.rs` 的两个 `MouseInput` 分支，没有单元测试。
2. 复活在两个物理步之间的事件里发生：下一次 `Mobs::update` 还要看到"上一步死着、这一步活着"，清掉出生点 16 格以内的怪（Task 3 改的那个 mobs 测试按"先请求复活，再走一步"的顺序覆盖）。
3. 死着时改窗口大小：大心和鼠标按新尺寸重新居中（`Hud::resize` 也要重写死亡画面的缓冲）。
4. 死在很远的地方（出生点那一列已卸载）时点击复活：人挪到出生点那一列，物理暂停，等加载好再落地；在等的时候再点不会出错（已经活了，`request_respawn` 返回 `false`）。
5. 正挥剑时被打死：死前按下的那一下、和死后 1 秒内的连点都不复活；1 秒后第一下点击复活，这一下不挥剑、不挖方块。

---

### Task 1: 最多 10 只，每 2 秒试一次

**Files:**
- Modify: `src/mobs/mod.rs:35`（模块注释）、`:90-91`（`MAX_MOBS`）、`:125-126`（`SPAWN_INTERVAL`）、`:1514-1538`（测试）
- Modify: `src/renderer/entity.rs:3`、`:13-14`

**Interfaces:**
- Consumes: 无。
- Produces: 无（常量都是私有的）。

- [ ] **Step 1: 把测试 `mudlings_appear_at_most_one_per_3_seconds_and_never_more_than_6` 换成下面这个**

```rust
#[test]
fn mobs_appear_at_most_one_per_2_seconds_up_to_10() {
    let world = world();
    let mut player = flying_player(&world);
    let mut mobs = Mobs::new(1);
    let (mut last_spawn, mut previous, mut peak) = (None::<usize>, 0, 0);
    let mut closest = usize::MAX;
    for i in 0..120 * 60 {
        mobs.update(&world, &mut player, DT);
        let count = mobs.count();
        assert!(count <= 10, "{count} mobs");
        if i < 119 {
            assert_eq!(count, 0, "step {i}");
        }
        if count > previous {
            assert_eq!(count, previous + 1, "step {i}");
            if let Some(last) = last_spawn {
                assert!(i - last >= 119, "spawns at {last} and {i}");
                closest = closest.min(i - last);
            }
            last_spawn = Some(i);
        }
        peak = peak.max(count);
        previous = count;
    }
    assert_eq!(peak, 10, "the cap is never reached");
    // 有连着两次都找到生成点的时候：最近的两次只隔 2 秒。
    assert!(closest <= 121, "the closest two spawns are {closest} steps apart");
}
```

- [ ] **Step 2: 跑测试，看它失败**

Run: `cargo test mobs_appear_at_most_one_per_2_seconds_up_to_10`
Expected: FAIL，`the cap is never reached`（peak 是 6）。

- [ ] **Step 3: `MAX_MOBS = 10`，`SPAWN_INTERVAL = 2.0`；模块注释第 35 行改成"每 2 秒试一次：不到 10 个"；`entity.rs` 的模块注释（"最多 10 个，每个 288 个顶点"）和 `INITIAL_VERTICES = 4096`（注释"10 只怪是 10 × 288 = 2880 个"）**

- [ ] **Step 4: 跑全部测试**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 5: Commit**

```bash
git add src/mobs/mod.rs src/renderer/entity.rs
git commit -m "M9e: up to 10 mobs, a spawn attempt every 2 s"
```

### Task 2: 黑泥人、红桶

**Files:**
- Modify: `src/mobs/model.rs:60-71`（颜色常量和注释）、`:191-210`（`keg` 用 `RED_PAINT`）、测试模块（新测试、`WOOD` → `RED_PAINT`、`a_red_mudling_is_red_all_over` 的注释）

**Interfaces:**
- Consumes: 测试里已有的 `pose`、`keg`、`vertices_of`、`triangles`。
- Produces: 无。

- [ ] **Step 1: 在测试模块里加三个辅助函数和两个测试**

```rust
/// 线性颜色换回 sRGB 的 0..255（surface 输出时 GPU 做的就是这个换算）。
fn srgb(linear: [f32; 3]) -> [i32; 3] {
    linear.map(|c| {
        let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as i32
    })
}

/// 高度 `y` 上朝上的那些面的颜色（顶面不变暗，就是部件自己的颜色）。
fn top_colors(vertices: &[EntityVertex], y: f32) -> Vec<[f32; 3]> { … }

/// `color` 的每个通道和 sRGB 的 `expected` 最多差 1。
fn assert_srgb(color: [f32; 3], expected: [i32; 3]) { … }

#[test]
fn mudlings_are_dark_grey_with_orange_eyes() {
    let vertices = pose(0.0, 0.0);
    let head = top_colors(&vertices, 1.6);
    let legs = top_colors(&vertices, 0.5); // 腿的顶面藏在身体里，颜色还是腿的颜色
    assert!(!head.is_empty() && !legs.is_empty());
    head.iter().for_each(|&c| assert_srgb(c, [60, 58, 62]));
    legs.iter().for_each(|&c| assert_srgb(c, [40, 38, 42]));
    assert_srgb(EYE, [255, 150, 30]);
}

#[test]
fn kegs_are_painted_red_with_dark_iron_hoops() {
    let vertices = vertices_of(keg());
    let barrel = top_colors(&vertices, 1.05);
    let legs = top_colors(&vertices, 0.25);
    let hoops = [0.46, 0.92].map(|y| top_colors(&vertices, y));
    assert!(!barrel.is_empty() && !legs.is_empty() && hoops.iter().all(|h| !h.is_empty()));
    barrel.iter().for_each(|&c| assert_srgb(c, [180, 35, 30]));
    legs.iter().for_each(|&c| assert_srgb(c, [110, 25, 22]));
    hoops.iter().flatten().for_each(|&c| assert_srgb(c, [60, 60, 65]));
}
```

`top_colors`：用 `triangles`，挑法线朝上（`normal.normalize().y > 0.99`）、三个顶点的高度都在 `y ± 1e-5` 的三角形，取它的颜色。

- [ ] **Step 2: 跑测试，看它们失败**

Run: `cargo test -- mudlings_are_dark_grey_with_orange_eyes kegs_are_painted_red_with_dark_iron_hoops`
Expected: 两个都 FAIL：泥巴人头顶是 (110, 78, 48)，桶身是 (150, 100, 55)。

- [ ] **Step 3: 改颜色常量（数值见 Global Constraints），`WOOD` 改名 `RED_PAINT`，注释里的 sRGB 跟着改**

`a_red_mudling_is_red_all_over` 里"泥的颜色红绿只差两倍"那句注释改成按新颜色说（黑灰色的身体本来就不偏红）。`a_flashing_keg_is_mixed_half_with_white_and_red_wins` 里的 `WOOD` 换成 `RED_PAINT`、注释"木色"换成"红漆"。

- [ ] **Step 4: 跑全部测试**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 5: Commit**

```bash
git add src/mobs/model.rs
git commit -m "M9e: dark grey mudlings and red powder kegs"
```

### Task 3: 死了以后点击复活

**Files:**
- Modify: `src/health.rs`（`RESPAWN_DELAY`、`respawn_due` → `can_respawn`、新的 `BLINK_TIME`、`DeathScreen`、`death_screen`；测试）
- Modify: `src/player.rs:216-222`（`begin_respawn` 的注释）、`:258-284`（`update` 的注释和自动复活）、新方法 `request_respawn`；测试 `:975-1060`
- Modify: `src/mobs/mod.rs:1683-1720`（测试 `a_dead_player_is_not_hit_and_respawning_clears_mobs_within_16_blocks`）

**Interfaces:**
- Consumes: 无。
- Produces:
  - `health.rs`：
    ```rust
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum DeathScreen {
        /// 活着：什么也不画。
        Hidden,
        /// 刚死不到 1 秒：只有碎掉的心。
        Heart,
        /// 可以点击复活了：碎掉的心，下面一个鼠标，左键亮或暗。
        Click { lit: bool },
    }
    impl Health {
        pub fn can_respawn(&self) -> bool;          // 死了，并且死了至少 RESPAWN_DELAY 秒
        pub fn death_screen(&self) -> DeathScreen;
    }
    ```
  - `player.rs`：`pub fn request_respawn(&mut self) -> bool` —— `can_respawn` 时调用 `begin_respawn` 并返回 `true`，否则什么也不做、返回 `false`。真正落到地面还是下一次 `update` 做（和原来一样）。

- [ ] **Step 1: `health.rs` 的测试**

删掉 `the_screen_stays_red_while_dead_and_respawn_is_due_after_three_seconds`，`a_living_player_is_never_due_to_respawn` 改用 `can_respawn`（改名 `a_living_player_can_never_respawn`）。新加：

```rust
#[test]
fn a_dead_player_can_respawn_after_one_second_and_stays_dead_until_then() {
    let mut health = Health::default();
    health.damage(20);
    wait(&mut health, 0.9);
    assert!(!health.can_respawn());
    wait(&mut health, 0.2);
    assert!(health.can_respawn());
    wait(&mut health, 60.0);
    assert!(health.is_dead() && health.can_respawn());
    assert!((health.screen_tint() - 0.45).abs() < 1e-6);
}

#[test]
fn the_death_screen_shows_the_heart_then_a_mouse_whose_button_blinks() {
    let mut health = Health::default();
    assert_eq!(health.death_screen(), DeathScreen::Hidden);
    health.damage(20);
    wait(&mut health, 0.5);
    assert_eq!(health.death_screen(), DeathScreen::Heart);
    for (at, lit) in [(1.1, true), (1.6, false), (2.1, true), (2.6, false)] {
        let mut h = health.clone();
        wait(&mut h, at - 0.5);
        assert_eq!(h.death_screen(), DeathScreen::Click { lit }, "at {at} s");
    }
}
```

（`Health` 没有 `Clone` 就给它 derive 一个。）

- [ ] **Step 2: `player.rs` 的测试**

`a_dead_player_respawns_on_the_spawn_column_three_seconds_later_with_full_health` 改成 `a_dead_player_stays_dead_until_a_respawn_is_requested`：死了以后走 10 秒，还死着；`request_respawn()` 返回 `true`；再走一步，满血、站在出生点上（原来那几条断言照留，包括瞬移不插值）。新加：

```rust
#[test]
fn respawn_requests_in_the_first_second_are_ignored() {
    let world = World::generate(SEED, IVec2::ZERO, 1);
    let mut p = Player::new(Vec3::new(8.5, 100.0, 8.5));
    p.health.damage(20);
    for _ in 0..54 {
        update(&mut p, &world, &STILL, 0.0, DT);
        assert!(!p.request_respawn());
    }
    assert!(p.health().is_dead());
    for _ in 0..7 {
        update(&mut p, &world, &STILL, 0.0, DT);
    }
    assert!(p.request_respawn());
    assert!(!p.request_respawn(), "already alive");
}
```

另外三个复活测试（`respawning_on_ground_lower_…`、`respawning_waits_until_…`、`a_dug_out_spawn_column_…`）：在原来"等自动复活"的地方，先走满 1 秒以上，再 `assert!(p.request_respawn())`，后面的步数和断言不变。

- [ ] **Step 3: `mobs/mod.rs` 的测试**

`a_dead_player_is_not_hit_and_respawning_clears_mobs_within_16_blocks`：循环里每一步**先** `player.request_respawn()`（和游戏里一样：点击发生在两个物理步之间），再 `player::update`、`mobs.update`；死着的那些步断言不变；上限从 `4 * 60` 改成 `2 * 60`。

- [ ] **Step 4: 跑测试，看它们失败**

Run: `cargo test 2>&1 | tail -30`
Expected: 编译失败：`DeathScreen`、`can_respawn`、`death_screen`、`request_respawn` 不存在。

- [ ] **Step 5: 实现**

- `health.rs`：`RESPAWN_DELAY = 1.0`（注释：死了多久以后才能点击复活），`BLINK_TIME = 0.5`；`can_respawn` 就是原来的 `respawn_due` 换个名字；`death_screen`：活着 `Hidden`；死了不到 `RESPAWN_DELAY` 是 `Heart`；之后 `t = 死了多久 − RESPAWN_DELAY`，`lit = (t / BLINK_TIME) as u32 % 2 == 0`。
- `player.rs`：`update` 里去掉 `if respawn_due { begin_respawn }`（`respawning` 那一段留着）；加 `request_respawn`；`begin_respawn` 和 `update` 的注释改成"点击复活"。

- [ ] **Step 6: 跑全部测试**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 7: Commit**

```bash
git add src/health.rs src/player.rs src/mobs/mod.rs
git commit -m "M9e: stay dead until a click after one second"
```

### Task 4: 死亡画面，点左键复活

**Files:**
- Modify: `src/renderer/hud.rs`（像素图案、`draw_pattern`、`death_screen_vertices`、GPU 缓冲、测试）
- Modify: `src/renderer/mod.rs:262-266`（`set_health` 多传死亡画面）
- Modify: `src/app.rs:191-200`（死着时的点击）、`:586-598`（`log_health_change`）
- Create: `docs/notes/M9e.md`

**Interfaces:**
- Consumes: Task 3 的 `DeathScreen`、`Health::death_screen`、`Player::request_respawn`。
- Produces:
  - `hud.rs`：`pub fn death_screen_vertices(screen: DeathScreen, width: u32, height: u32, scale: f32) -> Vec<HudVertex>`；`const MAX_DEATH_VERTICES: usize`（大心和鼠标所有不透明格子 × 6）。
  - `Hud::set_health(&mut self, queue, hearts, tint, death: DeathScreen)`。

- [ ] **Step 1: 图案和尺寸常量**

`B` 描边（裂缝也是 `B`），`R` 红，`W` 鼠标的白，`L` 左键，`.` 透明，第 0 行在上：

```rust
const BROKEN_HEART: [&[u8; 13]; 11] = [
    b"..BBB...BBB..",
    b".BRRRB.BRRRB.",
    b"BRRRRRBRRRRRB",
    b"BRRRRRBRRRRRB",
    b"BRRRRBRRRRRRB",
    b".BRRRRBRRRRB.",
    b"..BRRRRBRRB..",
    b"...BRRBRRB...",
    b"....BRBRB....",
    b".....BBB.....",
    b"......B......",
];
const MOUSE: [&[u8; 9]; 12] = [
    b".BBBBBBB.",
    b"BLLLBWWWB",
    b"BLLLBWWWB",
    b"BLLLBWWWB",
    b"BBBBBBBBB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b".BWWWWWB.",
    b"..BBBBB..",
];
```

尺寸、位置、颜色见 Global Constraints。

- [ ] **Step 2: 写失败的测试**

```rust
#[test]
fn nothing_is_drawn_while_alive() {
    assert!(death_screen_vertices(DeathScreen::Hidden, 1280, 720, 1.0).is_empty());
}

#[test]
fn the_broken_heart_is_centered_just_above_the_middle_in_any_window() {
    for (width, height, scale) in [(1280, 720, 1.0), (1001, 777, 1.25), (2560, 1440, 2.0)] {
        let v = death_screen_vertices(DeathScreen::Heart, width, height, scale);
        let (min, max) = bounds(&to_pixels(&v, width, height));
        assert!((min.x - (width as f32 - max.x)).abs() <= 1.0, "centered in {width}x{height}");
        assert!(((max.x - min.x) - 104.0 * scale).abs() <= 1.0);
        assert!(((max.y - min.y) - 88.0 * scale).abs() <= 1.0, "not stretched");
        assert!((min.y - (height as f32 / 2.0 + 16.0 * scale)).abs() <= 1.0);
    }
}

#[test]
fn the_mouse_appears_centered_just_below_the_middle() {
    let (width, height, scale) = (1001, 777, 1.25);
    let heart = death_screen_vertices(DeathScreen::Heart, width, height, scale);
    let both = death_screen_vertices(DeathScreen::Click { lit: true }, width, height, scale);
    assert_eq!(&both[..heart.len()], &heart[..]);
    let (min, max) = bounds(&to_pixels(&both[heart.len()..], width, height));
    assert!((min.x - (width as f32 - max.x)).abs() <= 1.0);
    assert!(((max.x - min.x) - 36.0 * scale).abs() <= 1.0);
    assert!(((max.y - min.y) - 48.0 * scale).abs() <= 1.0);
    assert!((max.y - (height as f32 / 2.0 - 24.0 * scale)).abs() <= 1.0);
}

#[test]
fn only_a_lit_mouse_has_a_yellow_button_and_both_fill_the_buffer_exactly() {
    let lit = death_screen_vertices(DeathScreen::Click { lit: true }, 1280, 720, 1.0);
    let dim = death_screen_vertices(DeathScreen::Click { lit: false }, 1280, 720, 1.0);
    assert!(distinct_colors(&lit).contains(&color_key(BUTTON_LIT)));
    assert!(!distinct_colors(&dim).contains(&color_key(BUTTON_LIT)));
    assert_eq!(lit.len(), MAX_DEATH_VERTICES);
    assert_eq!(dim.len(), MAX_DEATH_VERTICES);
}

#[test]
fn the_death_screen_sits_on_whole_physical_pixels() {
    let v = death_screen_vertices(DeathScreen::Click { lit: true }, 1001, 777, 1.25);
    for p in to_pixels(&v, 1001, 777) {
        assert!((p.x - p.x.round()).abs() < 1e-3 && (p.y - p.y.round()).abs() < 1e-3, "{p}");
    }
}
```

Run: `cargo test -- death_screen mouse broken_heart nothing_is_drawn`
Expected: 编译失败（`death_screen_vertices` 不存在）。

- [ ] **Step 3: 实现**

把 `heart_row_vertices` 里"一格画一个矩形"的循环抽成
`fn draw_pattern(pattern: &[&[u8]], left: f32, bottom: f32, pixel: f32, (width, height): (f32, f32), color: impl Fn(u8, usize) -> Option<[f32; 4]>, out: &mut Vec<HudVertex>)`
（`left`、`bottom`、`pixel` 是物理像素；格子的边按 `round()` 对齐，和现在一样），心那一排改用它（心的测试不动，应当照样通过）。`death_screen_vertices` 先画大心，`Click` 时再画鼠标。

- [ ] **Step 4: 跑全部测试**

Run: `cargo test`
Expected: 全部通过。

- [ ] **Step 5: GPU 部分和 `app.rs`（冒烟测试验证）**

- `Hud`：加 `death_buffer`（`MAX_DEATH_VERTICES` 个顶点）、`death: DeathScreen`、`death_count: u32`；`set_health` 多一个 `death` 参数，变了才重写；`resize` 也重写；`draw` 的顺序：闪红、闪白、死亡画面（`death_count` 为 0 时不画）、心。管线注释里"闪屏的 α 是 0.35 或 0.45"顺手改成"受伤 0.35、死了 0.45、闪白最多 0.8"。
- `Renderer::set_health` 传 `health.death_screen()`。
- `app.rs`：锁定时的 `MouseInput` 分支里，死着时：左键并且 `self.player.request_respawn()` 为真就 `log::info!("Respawned")`；不管怎样都 `return`（死着不能砍、挖、放）。`log_health_change` 去掉 `(true, false)`。注释写明：没锁定时的第一下点击走上面那个分支，只锁定鼠标。

Run: `cargo build && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
Expected: 都通过。

- [ ] **Step 6: 学习笔记 `docs/notes/M9e.md`**

中文，讲：线性颜色和 sRGB（为什么常量里写的数比 sRGB 小那么多）、怎么挑"在地上显眼"的颜色、刷怪的两个参数怎么影响节奏、为什么复活从物理循环挪到了点击事件里（以及日志跟着挪）、为什么点击要等 1 秒、像素图案怎么复用一个画格子的函数、不做文字渲染也能做出看得懂的画面。

- [ ] **Step 7: Commit**

```bash
git add src/renderer/hud.rs src/renderer/mod.rs src/app.rs docs/notes/M9e.md
git commit -m "M9e: death screen, click to respawn"
```
