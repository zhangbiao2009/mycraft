# 第二批整理 学习笔记：大文件拆开，一帧分成十步，结构有测试盯着

## 1. 为什么做

M15 前的整体结构检查（`structure-M15.md`）里，这一批管三条：

- **第 1 条：** `app.rs` 有 1137 行正式代码，其中 `window_event` 一个函数就有 602 行：按键、鼠标、画一帧全在里面；
- **第 4 条：** `mobs/mod.rs` 有 1217 行正式代码，`update` 有 138 行。一种怪物的数值、一只怪物怎么动、出怪、炸，都挤在一个文件里；
- **第 5 条：** 模块互相引用，或者往上用：
  - `pvp` 为了 `PlayerState` 用 `net`；
  - `mobs` 和 `net` 互相用（加入的人画主机怪物的代码放在 mobs 里）；
  - `maps` 和 `mobs` 互相用（出怪设置的类型放在 maps 里）；
  - 启动的过程散在 main、net、app 三处。

和第一批一样，**只挪代码、不改行为**：`NET_VERSION`（10）和存档的 `FORMAT`（1）都没动，联机消息和存档的字节有测试钉着，没变。

挪完以后：

| | 以前 | 现在 |
|---|---|---|
| `app` | `app.rs` 1137 行 | `app/` 五个文件：mod 353、frame 483、input 252、chunks 130、edits 84 |
| 最长的函数 | `window_event` 602 行 | `physics` 107 行（物理步那个循环，原样搬过来的） |
| `mobs/mod.rs` | 1217 行 | 683 行，另有 mob 427、spawn 238、kind 54 |
| `Mobs::update` | 138 行 | 20 行，按顺序调八个小方法 |
| 往上用、互相引用（`measure.py` 列的） | 10 条 | 4 条（`goal`/`menu` → `renderer`，`world` → `maps`，`maps` ↔ `world`，留给第三批） |

## 2. 一个文件变成一个目录：Rust 的模块树

`app.rs` 改名成 `app/mod.rs`，模块还叫 `app`，外面的 `use crate::app::App` 一个字都不用改。
`mod.rs` 里写 `mod frame;`，编译器就去找 `app/frame.rs`，它是 `app` 的子模块 `app::frame`。

拆开以后最常碰到的是"看得见看不见"：

- **子模块看得见祖先的私有东西。** `App` 的字段都是私有的，可 `app/frame.rs` 里的 `impl App` 照样能用 `self.player`、`self.world`：
  Rust 的私有是"这个模块和它下面的模块能用"，不是"这个文件能用"。
- **反过来不行。** `frame.rs` 里写的方法，默认只有 `frame` 模块自己看得见。`mod.rs` 要调 `self.frame(...)`，
  它就得写成 `pub(super) fn frame`："上一层（`app`）和它下面的都能用"。
- **`pub(crate)` 是整个程序都能用。** `net/remote.rs` 搬出 `mobs` 以后，要用 `mobs/model/` 里画怪物的几样东西，
  只好把它们放宽成 `pub(crate)`。这说明那几样东西也许放错了地方，结构图里记成了一条例外，第三批再看。
- **整个文件只给测试用：** `mobs/testing.rs` 开头写 `#![cfg(test)]`（感叹号表示"整个文件"），
  `mod.rs` 里写 `#[cfg(test)] mod testing;`。正式编译时这个文件根本不存在。

还有一个小坑：结构体更新语法 `Mob { id, ..Mob::new(kind, feet) }` 要求**每个字段**在写的地方都看得见，
哪怕只写了 `id`。所以 `Mob` 的字段全是 `pub(super)`，不能为了"只在 mob.rs 里用"就改回私有。

## 3. 同时借"整个 `self`"和"`self` 的一个字段"：先拿出来

拆 `app.rs` 时碰到的最典型的 Rust 问题。画一帧既要改 `self` 上的游戏状态（玩家、怪物、世界），
又要用渲染器，而渲染器是 `self` 的一个字段 `self.renderer`。

以前全写在一个大函数里，Rust 允许同一个函数里分别借不同的字段：

```rust
let renderer = self.renderer.as_mut()?;   // 借着 self.renderer
self.player.update(...);                   // 同时借 self.player：不同的字段，可以
```

可一旦写成方法 `self.physics(renderer, ...)`，调方法要借**整个** `self`，而 `renderer` 还借着它的一个字段，
编译器不让：同一块内存不能同时有两个可变的借用。以前的代码为了绕开它，把 `load_chunks`、`change_blocks`
写成只借几个字段的自由函数。

这次的办法是**先把渲染器拿出来**：

```rust
let Some(mut renderer) = self.renderer.take() else { return; };   // 这时 self.renderer 是 None
self.dispatch(&mut renderer, event_loop, event);                   // 渲染器是局部变量了，可以和 &mut self 一起传
self.renderer = Some(renderer);                                    // 放回去
```

`Option::take` 把里面的东西搬出来，原地留下 `None`。渲染器成了局部变量，和 `self` 再没关系，
就能当参数传给 `App` 的方法。代价是"一定要放回去"：放回去只写在 `window_event` 一处，
分事件的 `dispatch` 里怎么 `return` 都丢不了它。要是丢了，`is_shown()` 会以为窗口没开，
`Launcher` 就会再开一个窗口。

两个审查员都提了一个更彻底的办法：渲染器干脆由 `Launcher` 拿着，借给 `App` 用，
`App` 里就没有渲染器这个字段了。那样改的是"谁拥有渲染器、谁先被扔掉"，不只是挪代码，留给第三批。

## 4. 一帧的十步：局部变量变成参数和返回值

`RedrawRequested` 原来是一个 340 行的分支，现在是 `app/frame.rs` 的 `App::frame`：

```rust
let (now, frame_time) = self.clock_and_title(renderer);
let (others, me) = self.network(now);
let before = *self.player.health();
let was_running = self.player.running();
let mob_events = self.physics(now, frame_time, me, &others);
let from_host = self.after_physics(renderer, now, frame_time, me, before, was_running);
self.flash_and_events(renderer, frame_time, me, mob_events, from_host);
...
```

一眼就能看出一帧的顺序（和 `ARCHITECTURE.md` 二那十步一一对应），也看得出每一步用了上一步的什么。
以前 `from_host` 在 60 行以外定义、在 40 行以外用，现在它是 `after_physics` 的返回值，交给 `flash_and_events`。

要不要换顺序，也看得更清楚了。比如"主机那边发生的事"要放在"炸掉的方块"之后才并进来
（`mob_events.extend(from_host)`）：主机发来的爆炸，坑已经由主机炸好了，这边不能再炸一遍。
这个顺序还在 `flash_and_events` 里，没动。

每一步里面的代码一行没改，只改了参数，所以 `physics` 还是 107 行。以后要拆它，再单独做一次。

## 5. 先钉住，再拆：特征测试

拆 `Mobs::update` 之前，先写了一个测试 `a_seeded_minute_on_the_hills_keeps_its_history`：

1. 用固定的随机种子开一个世界，放三只怪物在玩家旁边，跑 3600 步（一分钟）；
2. 把每一步发生的事（谁打了谁、谁炸了、谁吐了孢子球……）写成一串字，算一个哈希；
3. 把结果（多少件事、多少次爆炸、最后的哈希）写死在测试里。

这种测试叫**特征测试**（characterization test）：它不判断对错，只记下"现在是这样"。
拆完以后还是这个数，就说明怪物的顺序、随机数抽的顺序一点没变。随机数差一次抽取，后面的一分钟就全变了，哈希马上不一样。

第一次写的时候，一分钟里什么事都没发生（怪物离玩家太远，哈希只记了"什么也没有"），这样的测试钉不住任何东西。
所以在玩家旁边放了泥巴人、火药桶、紫蘑菇各一只，打、炸、吐都会发生。
**特征测试要先看一眼它记下了什么**：记的是空的，就等于没有测试。

这个测试是在拆之前提交的（62dee2d），拆完以后数字一个没改。审查时有人建议把它里面自己写的哈希换成项目里的 `hash`，
没换：一换就得在拆完以后重新记数字，"拆之前记下的"这个证明就没了。

## 6. 类型搬家，字节不变

`Held`（手里拿着什么）搬到了 `combat`，`PlayerState`（报给别人的样子）搬到了 `player`，`MobKind` 搬进了 `mobs/kind.rs`。
它们都要发到网上（`PlayerState`、`Held`）或者存盘（`MobKind`）。

postcard（联机和存档用的编码）只认**字段的顺序和类型**，不认类型在哪个模块、叫什么路径。
所以只要字段一个不动，搬家不改字节。第一批加的三个测试（`messages_keep_their_bytes`、`datagrams_keep_their_bytes`、
`a_save_keeps_its_bytes`）把编出来的字节一个一个写死了，这一批没碰它们，它们照样通过，就是证据。

## 7. 启动放一处，只有一个地方开窗口

以前：main 看启动参数（函数在 net 里），main 开第一局，`App` 在 `resumed` 里开窗口，菜单的 `Launcher` 也开窗口。

现在全在 `launch.rs`：看参数（`parse_args`）、开第一局（`start_session`）、开窗口（`open_window`）。
`Launcher` 是唯一的 winit `ApplicationHandler`，事件转给 `App` 的普通方法。

"窗口只开一次"现在只要看一个地方：`Launcher::resumed` 里 `if !app.is_shown()`。
有的平台会调好几次 `resumed`，这一句保证不会开出第二个窗口。

## 8. 把规矩写成测试：`tests/structure.rs`

结构图写得再清楚，没人看着也会慢慢走样（第一批之前 `app.rs` 就是这么长到 1137 行的）。
`tests/structure.rs` 把能自动查的几条写成了 `cargo test`：

- **规则和界面模块不往上用：** 规则模块（玩家、战斗、怪物……）和界面模块（菜单、调试）的正式代码里出现 `crate::net`、
  `crate::renderer` 这些，或者 `wgpu::`、`cpal::`，测试就失败。要查哪些模块，直接从 `ARCHITECTURE.md` 第一节那张表里读：
  表里加了新的规则模块，测试自动跟着查，不会两处对不上。
- **每个模块都在表里：** `src/` 下每个顶层模块都要在第一节那张表里有一行。最后的审查员发现，少了这一条，
  新写一个模块、忘了写进表里，它往上用测试也看不见：要查哪些模块是从表里读的，不在表里就不查。
  读表时还要求"纯逻辑"的正好两行，哪一行的名字改了也会失败。
- **文件不越写越长：** 每个文件的正式代码最多 800 行。已经超过的（现在只有 `net/mod.rs`，1120 行）各有一个上限（1150），
  只许变短。

两张例外表都**只会变短**：例外不再出现，或者大文件短了 50 行以上，测试也会失败，提醒把表改小。
这种"规矩写成测试"有个名字叫 fitness function：不是测功能对不对，是测结构有没有走样。

写完以后故意犯了五次规矩，看测试能不能抓到：

1. 在 `combat.rs` 里加一行 `use crate::renderer::Line;`；
2. 用成组的写法 `use crate::{renderer::Line};`；
3. 把上限调低到比文件还小；
4. 把上限调到远大于文件；
5. 在例外表里加一条不存在的例外。

五次都失败了，消息里说清楚了是哪个文件、该怎么办。审查员又找到第六种（一个不在表里的新模块），
先放一个这样的文件证明测试真的漏了，再补上"每个模块都在表里"，看它失败、再通过。**测试要先看它失败一次**，才知道它真的在查。

## 9. 留给以后的

- **第三批：** `goal`、`menu` 用 `renderer` 的 `Line` 和颜色（把这些"显示什么"的数据挪到下面一层）；`world` 和 `maps` 互相引用。
- **审查时提的，记下了没做：**
  - 渲染器改由 `Launcher` 拿着（见第 3 节）；
  - 主机和加入的人画怪物的循环各写了一遍（`Mobs::vertices` 和 `net/remote.rs`）；
  - "报给别人的样子"（`PlayerState` 的 9 个字段）还在 `app/frame.rs` 里拼，可以挪成 `Player::state`；
  - `measure.py` 和 `tests/structure.rs` 各写了一遍"哪里是测试、用了谁"的规则。
- **还长的函数：** `physics` 107 行、`press_button` 92 行、`press_key` 83 行，都是原样搬过来的，以后拆时一个一个来。
