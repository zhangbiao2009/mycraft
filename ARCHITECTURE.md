# 代码结构图

读代码先看这一份：程序分几层、一帧里发生什么、新东西该放哪儿、每个文件管什么。

- 这里写的是代码**现在**的样子。还没理顺的地方列在"现在的例外"里，理顺一条删一条。
- 加功能之前，先在"东西放哪儿"里找到位置；放不进去，就先整理再加。
- 结构变了（新文件、东西挪了地方），在同一个提交里改这一份。
- 每 5 个里程碑的整体检查（`.claude/skills/structure-review/`）拿这一份当尺子，报告在 `docs/notes/structure-M*.md`。

## 一、分层

从下往上，上面的可以用下面的，下面的不用上面的。

| 层 | 模块 | 管什么 |
|---|---|---|
| 接线 | `main`、`launch`、`app`、`input` | 窗口、按键、鼠标、网络、声音、画面接到规则上；只有这一层把各部分接到一起 |
| 画面 | `renderer/` | 只管 GPU：管线、缓冲、每帧按顺序画。画什么由下面几层交上来；会动的东西的形状由 `model/` 算好，心、字、准星这些平面图形的几何在这里自己算（纯几何，有测试） |
| 联机、存档 | `net/`、`save` | 收发消息、谁说了算；写盘读盘 |
| 声音 | `sound/` | 合成声音、混音、声卡 |
| 模型（纯函数，有测试） | `model/` | 长方体模型 → 顶点：怪物、孢子球、爆炸、武器、箭、人形和手。renderer 只负责把顶点交给 GPU |
| 界面（纯逻辑，有测试） | `menu`、`debug` | 选地图画面的状态；调试开关、标题栏的统计 |
| 地图 | `maps/` | 每张地图：名字、目标、用哪些出怪设置（设置的类型在 `mobs/spawn.rs`），加上它的地面（`world::Land`：种子、地形、出生点、摆的方块） |
| 规则（纯逻辑，有测试） | `player`、`body`、`health`、`combat`、`projectile`、`arrows`、`mobs/`、`pvp`、`goal` | 怎么动、挨打、伤害、输赢、能不能做某件事 |
| 世界 | `world/` | 方块、区块、地形生成、地图的地面（`Land`）、网格、后台加载 |
| 底层工具 | `collision`、`raycast`、`frustum`、`camera`、`hash`、`rng`、`timestep`、`workers`、`logging`、`watchdog`、`lines` | 盒子和射线、相机矩阵、随机数、固定步长、后台线程、日志、看门狗；要写在屏幕上的字和颜色 |

## 二、一帧里发生什么

都在 `app/frame.rs`：`window_event` 收到 `RedrawRequested` 时调 `App::frame`，它按下面的顺序一步调一个方法，
一步算出来、后面要用的（这一刻、别人的样子、怪物那边的事）当返回值和参数往下传。
为什么物理用固定步长、画面要插值，见规格第 5 节"主循环"。

1. `clock_and_title`：帧时间，标题栏的统计；看门狗进入 `Stage::Game`（卡在 2–9 步时日志里写的就是它）。
2. `network`：联机：收别人发来的消息（不等网络），要改的方块马上改；主机检查加入的人说打中了的怪物；别人的脚步、挥剑、射箭。
3. `physics`：固定步长：这一帧的时间攒够几步就跑几步（每步 1/60 秒，最多 5 步）。每一步里依次是：
   玩家 → 脚步声 → 怪物（追的是玩家这一步走到的位置）→ 一局的输赢 → 自己的箭、别人的箭 → 联机这一步。
4. `after_physics`：物理步之后：主机那边发生的事、要不要存档、弓能不能拉、跑步时的视野、受伤的声音
   （和物理步之前 `frame` 记下的生命值、跑没跑比）。
5. `flash_and_events`：闪白、爆炸、各种事件的声音。
6. `goal_text`、`animate_weapons`：目标的文字，剑和弓的动画（按帧走，不进物理步，动画才平滑）。
7. `load_and_remesh`：区块：跟着玩家加载、卸载，改了的区块重建网格。
8. `camera_and_listener`：相机按 alpha 插值；听声音的人放在眼睛那里。
9. `build_scene`：怪物、箭、别的玩家、自己的手拼成一个顶点数组；准星和选中框。规则模块只交出"有什么、什么姿势"（`Mobs::poses`、`Arrows::shown`），
   `model/` 把它们算成顶点，renderer 交给 GPU。加入的人画主机的怪物、谁都画别的玩家，是 `net` 拿着收来的样子调 `model`
   （`Session::mob_vertices`、`Session::figures`）：主机和加入的人画怪物走的是同一个 `model::mobs::vertices`。
10. `render_and_beat`：画出来，请求下一帧，给看门狗记一次心跳。

## 三、联机和存档

- 主机说了算：怪物、方块改动、伤害、一局的输赢都由主机算，发给加入的人。加入的人比主机晚 0.1 秒画（`net/track.rs` 的计时），动作才连贯。
- 主循环不等网络：收发都在 `net/link.rs` 的后台线程里，存档也在后台线程写。
- **会发到网上或存进存档的类型**，不管写在哪个文件，改了就要加版本号（联机 `net/protocol.rs` 的 `NET_VERSION`，存档 `save.rs` 的 `FORMAT`）：

  | 文件 | 类型 |
  |---|---|
  | `net/protocol.rs` | `ToHost`、`ToGuest`、`Edits`、`Act`、`Refusal` |
  | `player.rs` | `PlayerState` |
  | `net/find.rs` | `Find` |
  | `mobs/kind.rs` | `MobKind` |
  | `mobs/mod.rs` | `Event`、`Strike`、`MobState`、`MobsFrame` |
  | `combat.rs` | `Hit`、`Held` |
  | `goal.rs` | `Outcome`、`Score` |
  | `pvp.rs` | `PlayerHit` |
  | `world/block.rs`、`world/mod.rs` | `Block`、`BlockChange`（也存进存档） |

  枚举的新成员只加在最后，已有的编号不变。
- **字节钉住了：** `net/protocol.rs` 的 `messages_keep_their_bytes` 存着样例消息编出来的字节（上面每个枚举的
  每个成员至少出现一次），`net/find.rs` 的 `datagrams_keep_their_bytes` 存着找主机的两种包，
  `save.rs` 的 `a_save_keeps_its_bytes` 存着一份存档的字节。上面哪个类型改了样子，这几个测试就失败，
  失败信息提醒加版本号；加了版本号，再把打印出来的新字节换上。新消息、新的枚举成员在 `messages()` 里加一条样例。

## 四、东西放哪儿

| 要加的东西 | 放哪儿 |
|---|---|
| 新方块、新的方块性质 | `world/block.rs`；贴图图案在 `renderer/texture.rs` |
| 新地形 | `world/terrain.rs` |
| 新地图 | `maps/` 下加一个文件，再登记到 `MAPS`；盖东西的工具在 `maps/builder.rs` |
| 新怪物、怪物的行为、出怪规则 | 种类和数值 `mobs/kind.rs`；一只怪怎么走、怎么打 `mobs/mob.rs`；出怪、消失和地图的出怪设置 `mobs/spawn.rs`；所有怪物一起走一步的先后 `mobs/mod.rs`；怪物扔出去的东西照 `mobs/spore.rs`；样子在 `model/mobs.rs` |
| 武器、武器的数值、打一下的效果 | `combat.rs`：`Hit`、`Swing`、`Aim`；打怪、打人各掉几点血和击退（`on_mob`、`on_player`、`knockback`），所有武器的数值都在这里；剑、弓、箭的样子在 `model/weapons.rs`，拿着它们的手和人形在 `model/figure.rs` |
| 玩家对玩家的规则 | `pvp.rs`：瞄准别人、挥剑先打怪还是先打人（`swing`）、主机认不认（`check`） |
| 主机检查加入的人说的"我打中了" | 够不够得着、跳劈算不算、数对不对：`combat::checked`（打的人 `combat::Striker` 从他最新报来的样子来，`pvp::striker`）；打怪的在 `Mobs::apply_strikes`，打人的在 `pvp::check`。`net` 只转交 |
| 玩家怎么动、挨打、复活、出生在哪 | `player.rs`；生命值的计时在 `health.rs`；会走会跳的身体在 `body.rs` |
| 抛出去的东西怎么飞 | `projectile.rs`；`arrows.rs` 是用它的例子 |
| 地图目标、一局的输赢 | `goal.rs`：`Round` 数进度、判输赢；`Rounds` 管一局的开始、回车重来、大家都死了、有人活过来重开 |
| 新声音 | `sound/mod.rs` 的 `sounds!` 名单（加在最后，`Sound` 和 `ALL` 都由它展开）；配方在 `sound/synth.rs` |
| 什么事出什么声音 | `sound/mod.rs`（`event_sounds`、`arrow_sound`、`sword_hit`、`footstep`、`hurt_sound`、`edit_sound`；自己和别人共用） |
| 新的联机消息 | `net/protocol.rs`，`NET_VERSION` 加 1，`messages()` 里加一条样例、换上新字节；收发和转给谁在 `net/mod.rs` |
| 存档里的新东西 | `save.rs`，`FORMAT` 加 1，`a_save_keeps_its_bytes` 换上新字节 |
| 屏幕上的平面元素（心、条、字） | 心和条 `renderer/hud.rs`；排字 `renderer/text.rs`；共用的顶点、矩形、像素换算 `renderer/flat.rs`；规则要写的字和颜色 `lines.rs`（不碰 GPU） |
| 新的一层画面 | `renderer/` 下新文件，做成"建、交数据、画"三步，在 `renderer/mod.rs` 接上 |
| 新按键 | `input.rs`（现在只有移动键在这里，别的键在 `app/input.rs`，菜单的键在 `menu.rs`）。数字键换成第几个只有 `menu::digit` 一处，菜单和快捷栏都用它 |
| 新的启动参数、开局方式 | `launch.rs` |
| 调试开关、标题栏统计 | `debug.rs` |
| 主线程新的阶段 | `watchdog.rs` 的 `Stage`。一帧里走游戏的 2–9 步都算 `Game`；某一步要能单独看出卡没卡住（像 `Load`、`Remesh`），才给它一个阶段，做完回到 `Game` |
| `app/` 里 | 只加"把 A 接到 B"的几行；判断写进上面对应的模块 |

## 五、谁不能用谁

1. 底层工具不用任何游戏模块。
2. `world/` 只用底层工具。
3. 规则和界面模块不用 `app`、`launch`、`net`、`renderer`、`sound`、`model`，也不碰 wgpu、cpal；`menu`、`input` 只用 winit 的按键类型。
   `model` 读规则模块的状态算顶点，自己也不用 `app`、`launch`、`net`、`renderer`、`sound`。
4. `net` 可以用规则模块的类型来收发，规则模块不能反过来用 `net`。
5. `renderer` 从规则模块读"该显示什么"，不自己定规则。
6. 模块之间不互相引用。

### 现在的例外

和上面几节对不上的地方写在这里，理顺一条删一条。M15 前的整体检查（`docs/notes/structure-M15.md`）找到的，
结构整理三批（`docs/notes/structure-M15-batch*.md`）都理顺了，现在没有例外。

分层和文件大小有测试盯着（`tests/structure.rs`，`cargo test` 时一起跑），下面几种情况测试就失败：

- 一个模块用了第一节那张表里比它高的一行的模块（表从上往下排，同一行的可以互相用）。第 1–4 条"谁不用谁"都是这一条。
- 规则、界面、模型模块（从那张表里"纯逻辑"的两行和"纯函数"的一行读）用了 wgpu、cpal（第 3 条）。
- 一个文件的正式代码超过 800 行（已经超过的在 `CAPS` 里各有上限）。
- 一个顶层模块不在那张表里（不然新模块是哪一层没人知道，就查不到它）。

它的 `ALLOWED` 是这里的例外（现在是空的）：这里加一条，那边也加一条；那边的例外不再出现、大文件变短了，测试也会失败，提醒删掉、调低。
别的几条（`menu`、`input` 只用 winit 的按键类型，第 5、6 条）还靠整体检查（`measure.py`）。

## 六、每个文件管什么

### 接线

- `main.rs`：程序入口。声明所有模块，初始化日志和看门狗，用 `launch` 看启动参数；没带 `--map`、不是加入就先出选地图的画面，否则直接开游戏。
- `launch.rs`：开游戏的过程。看启动参数（`parse_args`：这台电脑的角色 `Role`，一个人玩、当主机还是加入），带 `--map`、`--join` 时直接开始（`start_session`）；菜单阶段拿着窗口和渲染器，选好地图后当主机、读存档，建 `App` 并把窗口交给它。只有这里开窗口（`open_window`），也只有 `Launcher` 是 winit 的 `ApplicationHandler`，事件转给 `App`。
- `app/mod.rs`：接线中心。`App` 拿着世界、玩家、怪物、武器、联机、声音、存档、渲染器；开局的世界（`start_world`），窗口交过来（`show`），窗口看不见时的收发和存档（`about_to_wait`）。`window_event` 先把渲染器从 `self` 里拿出来（同时可变地借 `self` 和它的字段，Rust 不让），按事件分给下面几个文件的方法，再放回去。
- `app/input.rs`：鼠标键盘、焦点：挥剑、挖、放、拉弓、射箭，换武器、选方块、调试开关。
- `app/frame.rs`：画一帧，"一帧里发生什么"那十步各是一个方法。
- `app/edits.rs`：改方块（挖、放、炸、网上来的），谁说了算按联机的规矩。
- `app/chunks.rs`：区块的网格：开局上传，每帧加载、卸载，改了的重建。
- `input.rs`：移动键的状态（WASD、空格、Shift、连按两下 W 跑），锁定和放开鼠标。

### 画面

- `renderer/mod.rs`：渲染器总管。建 wgpu 设备和 surface、配置交换链、存每个区块的网格并做视锥剔除、按顺序画一帧，以及画菜单。别的模块用 `set_*` 把这一帧要画的东西交给它。
- `renderer/pipeline.rs`：方块管线的几种变体（线框、背面剔除）、bind group 布局、建管线的共用函数、每帧重写的顶点缓冲 `Batch`。
- `renderer/texture.rs`：用代码生成方块贴图和 mipmap，上传成纹理数组；采样器、深度缓冲。
- `renderer/hud.rs`：心、死亡画面、蓄力条、闪红闪白的几何（纯函数，有测试）和它们的 GPU 缓冲；字的缓冲。
- `renderer/text.rs`：8×8 点阵的英文字：排版、算出每个点的小方块（纯几何，有测试）；`Place`（一整块字放在哪）在这里。
- `renderer/flat.rs`：平面图形共用的：HUD 的顶点 `HudVertex`、描边色、矩形拆成两个三角形、物理像素换算成 NDC（hud、text、准星都用）。
- `renderer/overlay.rs`：准星和选中框。
- `renderer/entity.rs`：会动的东西（怪物、箭、别的玩家、自己）的管线和顶点缓冲：世界里的一批（`set_entities`、`draw_entities`），右手里的一批（`set_hand`）。
- `renderer/shaders/`：WGSL 着色器：方块、准星和选中框、HUD、会动的东西。

### 声音

- `sound/mod.rs`：`sounds!` 名单展开成声音清单 `Sound` 和 `ALL`；主线程这一头的 `Audio`（听的人在哪、放声音、静音）；
  什么事出什么声：怪物的事件、箭、跳劈、脚步、受伤、挖和放（纯函数，有测试；自己和别人共用一份）。
- `sound/synth.rs`：用代码合成每个声音的纯函数：噪声、滑音、滤波、包络。
- `sound/mixer.rs`：声音的位置变成左右声道的音量；在音频线程里把正在放的声音加起来，不分配内存、不加锁。
- `sound/output.rs`：用 cpal 打开声卡，启动时合成所有声音，音频线程的回调里跑混音。

### 联机、存档

- `net/mod.rs`：联机的总入口 `Session`（一个人玩、主机、加入三种身份）：握手和入座、方块谁说了算、把怪物和目标进度发给加入的人、
  别人的样子和动作；挥剑和"打中了几号"转给 `combat`、`pvp` 去判。
- `net/protocol.rs`：联机消息的格式、分帧（长度加内容）、`NET_VERSION` 和它的历史、检查网络上来的 `Act`；每种消息的字节钉在测试里。
- `net/link.rs`：一条 TCP 连接的收信、发信两个后台线程，报平安和超时。主循环不等网络靠的就是它。
- `net/find.rs`：用 UDP 广播在局域网里找主机，主机回答；算本机的局域网地址。
- `net/track.rs`：别人的样子晚 0.1 秒插值着画；别人的脚步和"哎"；画别人、画主机的怪物、别人的动作共用的"晚 0.1 秒"计时。
- `net/acts.rs`：别人挥剑、射箭的队列：按收到的时刻排好，晚 0.1 秒交出去，太旧的扔掉。
- `net/remote.rs`：加入的一方晚 0.1 秒画主机发来的怪物、孢子球、爆炸（和主机同一个 `model::mobs::vertices`），对着画着的怪物瞄准。
- `save.rs`：存档：文件名、坏存档改名留着、格式版本 `FORMAT`（字节钉在测试里）、每 30 秒在后台线程写一次。

### 地图

- `maps/mod.rs`：地图是什么（名字、目标、出怪设置 `Monsters`，和地面 `Land`）和地图清单 `MAPS`；刷怪点的柱子。
- `maps/builder.rs`：做地图的工具：摆方块、填长方体、一圈墙、种树、问地面多高。
- `maps/hills.rs`、`meadow.rs`、`arena.rs`、`castle.rs`：四张地图，一张一个文件。

### 模型

- `model/mod.rs`：几种模型共用的：部件 `Part`、层级变换、一个长方体的 36 个顶点（`EntityVertex`）。
- `model/mobs.rs`：三种怪物、孢子球、爆炸立方体的样子（倒下、变红、火药桶闪白和胀大）；主机和加入的人都用 `vertices` 画。
- `model/weapons.rs`：剑、弓、箭的样子；拿在手里的剑和弓在相机坐标里摆好。
- `model/figure.rs`：玩家的样子：第一人称的手、第三人称的人形、四件外套的颜色、按手里拿着什么（`combat::Held`）画手。

### 规则

- `player.rs`：玩家：按键变成走、跑、飞、跳，摔伤，挨打，死了复活，每个号的出生位置、最多几个人（`MAX_PLAYERS`），准星对着哪一格、方块能不能放；每秒报给别人 20 次的样子（`PlayerState`）。
- `body.rs`：玩家和怪物共用的身体物理：重力、碰撞、跳、击退慢慢变小；走路时四肢摆多少（`limb_swing`，脚步声也跟着它）。
- `health.rs`：生命值和计时：受伤、无敌时间、回血、多久能复活、摔伤公式，以及心和死亡画面该显示什么（怎么画在 `renderer/hud.rs`）。
- `combat.rs`：武器和"打一下"：`Hit`、`Swing`、`Aim`，手里拿着什么（`Held`），剑和箭找目标（`swing_on`、`aim_at`）；所有武器的数值，打怪、打人的效果
  （`on_mob`、`on_player`、`knockback`）；剑能砍多远、剑和弓的计时、能不能拉弓、换武器、跳劈；爆炸的伤害和击退；闪白；
  主机检查网络上来的"打中了"（`Striker` 是打的人，`checked`：够不够得着、跳劈算不算、箭的力度对不对）。
- `projectile.rs`：抛出去的东西在重力下飞一步，这一步扫过的线段先碰到哪个方块。
- `arrows.rs`：所有的箭：射出、飞、射中东西、插在方块上、消失，以及哪些箭要画（`shown`）。
- `mobs/kind.rs`：怪物的种类（`MobKind`）和每种的数值：碰撞盒、血、追击速度。
- `mobs/mob.rs`：一只怪物：追、游荡、贴身打、引信、看人、吐孢子，挨打变红、倒下，画它的姿势（`pose_of`，加入的一方也用）。
- `mobs/spawn.rs`：出怪和消失：地图的出怪设置（`Monsters`、`Roaming`、`Nest`、`Weights`），到处乱出、刷怪点、出在哪一列。
- `mobs/testing.rs`：只给测试用（开头 `#![cfg(test)]`）：几个怪物测试文件共用的世界、站着的人、走一步。
- `mobs/mod.rs`：所有怪物一起：每一步谁先谁后（`update`）、孢子球打人、挨剑挨箭挨炸、主机检查加入的人打中的怪（`apply_strikes`）、
  怪物的事件（`Event`，打到 0 血算一次击杀：`is_kill`）、联机快照（`MobState`、`MobsFrame`）、要画的样子（`Pose`、`poses`、`blasts`、`spores`）。
- `mobs/spore.rs`：紫蘑菇的孢子球：怎么瞄准（抛物线）、怎么飞、打没打中人。
- `pvp.rs`：玩家互相打：瞄准别人的身体、挥剑先打站着的怪还是人（`swing`）、打到人（数值在 `combat::on_player`）、
  主机检查加入的人说的"我打中了几号"（`check`），把一个人报来的样子当成"打的人"（`striker`，打怪物也用）。
- `goal.rs`：地图目标和一局的输赢：`Round` 数进度、赢、大家都死了算输、输了以后有人活过来就重开；`Rounds` 拿着这一局，
  管什么时候开始、谁能按回车重来、"大家"是谁（自己和别的玩家），只在说了算的那台上有；还有屏幕上方的目标文字。

### 界面

- `menu.rs`：选地图的画面：按键进来，要写的字和选好的地图出去；数字键是第几个（`digit`，快捷栏也用）。
- `debug.rs`：F1–F4 调试开关、帧率统计、标题栏的统计文字。

### 世界

- `world/mod.rs`：`World`：按区块存方块和版本号、哪些区块有网格、改动清单、要重建网格的区块、爆炸炸哪些格；还拿着当前地图的地面（`Land`）；一列的中心（`column_center`，人和怪物都出生在一列的中心）。
- `world/chunk.rs`：区块大小、方块数组和下标、世界坐标和区块坐标互换。
- `world/block.rs`：方块种类（存盘和联机的编号）、方块性质（实心、透明、能不能改、是不是天然的地面、是不是树）、每个面的贴图。
- `world/land.rs`：地图的地面 `Land`（种子、地形 `Terrain`、出生的那一列、摆上去的方块）和按它生成一个区块；世界只拿着这一份。
- `world/terrain.rs`：山地和平地的地形生成、种树。
- `world/noise.rs`：Perlin 噪声和 fBm。
- `world/mesher.rs`：区块变成三角形网格（面剔除）；面的四个角和明暗（怪物模型也用）。
- `world/loader.rs`：按每个人的位置决定加载、卸载哪些区块，发后台活、收结果、丢掉过期的结果。

### 底层工具

- `collision.rs`：`Aabb` 盒子；盒子和方块的重叠；按轴移动、分小步的碰撞；射线打盒子（`ray_aabb`，slab 方法：剑、准星对着谁、孢子打人都用）。
- `raycast.rs`：体素 DDA 射线：沿射线找第一个实心方块和进入的面。
- `frustum.rs`：从矩阵取视锥的 6 个平面、盒子和视锥求交、F3 冻结视锥。
- `camera.rs`：相机：yaw/pitch、视野、第一/第三人称、view 和投影矩阵；全游戏共用的朝向约定 `heading`（yaw 变方向）和反过来的 `yaw_toward`（方向变 yaw，怪物转身用）。
- `hash.rs`：(种子, x, y) → 整数的哈希；地形、贴图、种树的"随机"都从这里来。
- `rng.rs`：按顺序出数的 xorshift64 随机数（怪物和声音用）。
- `timestep.rs`：固定时间步长的累加器、`PHYSICS_DT`、每秒步数、插值用的 alpha。
- `workers.rs`：通用的后台线程组：任务队列、结果队列，线程 panic 时主线程跟着停。
- `logging.rs`：日志同时写终端和 `mycraft.log`，启动时把上一次的改名成 `mycraft.prev.log`。
- `watchdog.rs`：看门狗：主线程的心跳和当前阶段，卡住时写日志、落盘、结束进程。
- `lines.rs`：要写在屏幕上的字：`Line`（一行字、大小、对齐）和几种颜色。规则和界面（goal、menu）只说写什么，不碰 GPU；排版在 `renderer/text.rs`。
