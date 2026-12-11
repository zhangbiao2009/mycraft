# 整理第一批：把规则从 app.rs 和 net 里拿出来 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 一局的开始、重来、输，打中谁、伤多少，什么事出什么声音，各自回到自己的纯逻辑模块并配上测试；联机和存档的字节钉住。

**Architecture:** 只挪代码、不改行为。`goal.rs` 多一个 `Rounds`（这台电脑上的一局一局）；武器的类型、数值、"打一下的效果"、主机的检查都归 `combat.rs`；先打怪还是先打人归 `pvp.rs`；事件出什么声音归 `sound`。`app.rs` 和 `net/mod.rs` 只剩接线。

**Tech Stack:** Rust 2024，serde + postcard，glam。

**Spec:** `docs/notes/structure-M15.md` 第二节第 2、3、6、7 条和第五节"第一批"（用户 2026-12-11 说"都按你的理解继续"）。

## Global Constraints

- 只挪代码、不改行为：玩法、日志的英文句子、声音、数值一样；浮点数的计算顺序不变（结果要一位不差）。
- 不动联机和存档的格式：`NET_VERSION` 还是 10，`FORMAT` 还是 1；带 `Serialize` 的类型只换模块，字段和变体顺序不变。
- 注释用中文讲为什么；代码挪了注释跟着挪，不删。日志用英文。
- 不加依赖；不写别的游戏的名字。
- 规则模块（`goal`、`combat`、`pvp`、`mobs`）不能用 `net`、`renderer`、窗口（见 `ARCHITECTURE.md` 第五节）；新加的引用不能往上。
- 每个任务结束：`cargo test --quiet`、`cargo clippy --all-targets --quiet -- -D warnings`、`cargo fmt --check` 全过。

## Review Focus

1. 主机上大家都死了又有人复活（M14a）：一局自己重开、怪物清掉，和以前一样只清一次。
2. 加入的人按回车：只记一行 "A new round is started by the host"，不重开、不清怪；和主机断了以后自己的一局照常开始。
3. 加入的人挥剑时，视线上人比怪物近：砍人；剑在冷却时只挥剑；只对着倒下的怪物时砍后面的人。
4. 主机检查加入的人说的"我打中了"：剑够不着、箭力度不对、方向是 0 的都不算，日志照旧写 "Ignored a hit ..."。
5. 别人的箭射中东西不出声，插在方块上"笃"；我的箭射中"啪"。

---

### Task 1: 一局一局归 `goal::Rounds`，"打死了"只有一个判断

**Files:** Modify `src/goal.rs`, `src/mobs/mod.rs`（`Event::is_kill`），`src/app.rs`（字段 `round` → `rounds`，四处调用）。

**Interfaces:**
- Produces: `goal::Rounds { goal: Option<Goal>, round: Option<Round> }`；`Rounds::new(goal: Option<Goal>) -> Rounds`；`begin(&mut self, decides: bool)`；`step(&mut self, events: &[Event], me_dead: bool, others_alive: impl IntoIterator<Item = bool>) -> bool`（true = 自己重开了，调用的一方清怪）；`enter(&mut self, decides: bool) -> bool`（true = 重开了，清怪；不说了算而有目标时记 "A new round is started by the host"）；`score(&self) -> Option<Score>`。`mobs::Event::is_kill(&self) -> bool`（`Struck` 且剩 0 血）。

- [ ] 写失败的测试（`goal.rs`）：`rounds_begin_only_where_the_game_is_decided`（`begin(false)` 后 `score()` 是 `None`；`begin(true)` 后是 `Some(Score::default())`；没目标的地图 `begin(true)` 还是 `None`）；`begin_keeps_a_running_round`（打倒 1 个后再 `begin(true)`，进度还是 1）；`everyone_dead_is_me_and_all_the_others`（有人活过以后：我死、别人活 → 没输；我死、别人都死 → `Lost`；没有别人时我死就输）；`a_guest_pressing_enter_restarts_nothing`（`enter(false)` 是 `false`）；`enter_restarts_only_after_the_end`；`mobs` 里 `only_a_hit_to_zero_is_a_kill`。
- [ ] 跑，看它们因为 `Rounds`、`is_kill` 不存在而编译失败。
- [ ] 写 `Rounds`、`is_kill`；`Round::step` 数击杀用 `is_kill`；`app.rs` 换成 `Rounds`（回车两条分支并成一条），标题栏数自己的击杀用 `event.is_kill()`。
- [ ] 三条检查；提交 "Batch 1: the round's lifecycle lives in goal::Rounds"。

### Task 2: 武器的类型和数值归 `combat.rs`

**Files:** Modify `src/combat.rs`、`src/mobs/mod.rs`、`src/mobs/remote.rs`、`src/pvp.rs`、`src/net/mod.rs`、`src/net/protocol.rs`（引用）、`src/app.rs`（引用）。

**Interfaces:**
- Produces（都在 `combat`）：`Hit`（连同 `Hit::sword`）、`Swing`、`Aim`、`swing_on`、`pub fn aim_at`（从 `mobs` 原样挪过来，测试跟着挪）；数值 `SWORD_DAMAGE`、`STRIKE_PUSH`、`STRIKE_UP`、`ARROW_PUSH`、`ARROW_UP`（打怪物）和 `PLAYER_DAMAGE`、`PLAYER_PUSH`、`PLAYER_UP`（打人，原 `pvp::DAMAGE/PUSH/UP`）放在一起；`pub struct Blow { pub damage: u32, pub push: Vec3, pub up: f32 }`；`pub fn on_mob(hit: Hit, dir: Vec3) -> Blow`；`pub fn on_player(hit: Hit, dir: Vec3) -> Blow`；`pub fn knockback(dir: Vec3, speed: f32) -> Vec3`（`dir.with_y(0.0).normalize_or_zero() * speed`）；`Sword::try_strike(&mut self) -> bool`。

- [ ] 先原样挪 `Hit`、`Swing`、`Aim`、`swing_on`、`aim_at` 和它们的测试，改引用，三条检查（纯挪动，不需要新测试）。
- [ ] 写失败的测试：`a_sword_blow_on_a_mob_is_five_and_pushes_along_the_look`（伤害 5、跳劈 8、击退 = 旧公式）、`an_arrow_blow_scales_with_the_draw`、`a_blow_on_a_player_is_half_a_heart`（1 点，跳劈 2 点，击退 5、往上 4）、`knockback_straight_down_only_pushes_up`（0 向量）、`try_strike_starts_the_cooldown`。
- [ ] 写 `Blow`、`on_mob`、`on_player`、`knockback`、`try_strike`；`Mob::struck` 用 `on_mob`（删掉 `strike`、`shot`），`pvp::hurt` 用 `on_player`，爆炸和孢子球的击退用 `knockback`，`swing_on` 用 `try_strike`。浮点顺序：箭是 `knockback(dir, ARROW_PUSH) * draw`，爆炸是 `knockback(offset, BLAST_PUSH) * falloff`。
- [ ] 三条检查；提交 "Batch 1: weapons, their numbers and one blow rule live in combat"。

### Task 3: 主机的检查、先打谁归 `combat` 和 `pvp`；`net` 只转发

**Files:** Modify `src/combat.rs`、`src/pvp.rs`、`src/mobs/mod.rs`（`struck_by`）、`src/net/mod.rs`（`swing`、`take_strikes`、`fair`）、`src/app.rs`（`apply_strikes`、`can_draw`）。

**Interfaces:**
- Produces：`combat::checked(hit: Hit, eye: Option<Vec3>, body: &Aabb) -> Option<Hit>`（剑要够得着，箭的力度按 `draw_from_net`）；`combat::fair(hit: Hit, striker_vulnerable: bool) -> Hit`（从 net 挪来）；`combat::can_draw(weapon: Weapon, cursor_grabbed: bool, health: &Health) -> bool`（从 app 挪来）；`pvp::swing(mob: Swing, player: Option<u8>, sword: &mut Sword) -> Swing`；`Session::apply_strikes(&mut self, mobs: &mut Mobs)`（代替 `take_strikes` 和 app 的 `apply_strikes`：主机按 `latest(by)` 的眼睛查、算数，不通过的记 "Ignored a hit from player {by} on mob {id}"）。

- [ ] 写失败的测试：`checked_needs_reach_for_a_sword_and_a_sane_draw_for_an_arrow`、`a_crit_counts_only_from_someone_who_can_be_hurt`（原 `fair` 的测试若在 net 里，挪过来）、`you_can_draw_only_holding_the_bow_grabbed_and_alive`、`pvp::swing` 的四种情况（挥空对着人 → 砍人并冷却；剑在冷却 → `Cooldown`；砍中怪物 → 不变；只对着倒下的怪物而后面有人 → 砍人）。
- [ ] 写这些函数，`Mobs::struck_by`、`pvp::check` 用 `checked`；`Session::swing` 用 `pvp::swing`（删掉冷却那几行的第二份）；`apply_strikes` 进 `Session`；`can_draw` 的调用改到 `combat`。
- [ ] 三条检查；提交 "Batch 1: host checks and who gets hit first are pure functions"。

### Task 4: 什么事出什么声音归 `sound`

**Files:** Modify `src/sound/mod.rs`、`src/app.rs`、`src/net/track.rs`。

**Interfaces:**
- Produces：`sound::event_sounds(event: Event, me: u8) -> Option<(&'static [Sound], Vec3)>`（`Lit` 嘶、`Spat` 噗、`KilledByBlast` 惨叫、`Exploded` 轰、`Struck` 按 `struck_sounds(by == me, event.is_kill())`、`Hurt` 是 `None`）；`struck_sounds(mine: bool, killed: bool)`；`sound::arrow_sound(event: ArrowEvent, mine: bool) -> Option<(Sound, Vec3)>`（插住"笃"；射中：我的"啪"，别人的不出声）；`sound::sword_hit(sword: &Sword) -> Sound`（原 `app::sword_hit_sound`，日志 "Critical hit" 跟着走）；`sound::footstep(vulnerable: bool, before: Stride, after: Stride) -> bool`（能挨打才有脚步，自己和别人共用）。

- [ ] 写失败的测试：`each_mob_event_has_its_sound`、`their_arrow_hits_are_silent_but_sticks_are_heard`、`no_footsteps_when_flying_or_dead`；改 `struck_sounds` 的测试。
- [ ] 写这些函数，`app.rs` 和 `track.rs` 改用它们（日志、击杀数、闪白留在 app）。
- [ ] 三条检查；提交 "Batch 1: which sound goes with what lives in sound"。

### Task 5: 联机和存档的"标准字节"

**Files:** Modify `src/net/protocol.rs`（测试）、`src/save.rs`（测试）。

**Interfaces:** 测试里的 `fn host_messages() -> Vec<ToHost>`、`fn guest_messages() -> Vec<ToGuest>`（从 `every_message_comes_back_the_same` 里拿出来，两个测试共用）。

- [ ] 写 `messages_keep_their_bytes`：每条消息 postcard 编码成十六进制，和存着的一份逐条比；对不上时的信息写"联机消息的字节变了……要给 NET_VERSION 加 1、在历史里写一行，再换上新的字节"。`a_save_keeps_its_bytes`：一份有两格改动的存档同样处理，信息说 `FORMAT`。
- [ ] 先填错的字节跑一遍，看它失败、看信息；用打印出来的字节填上，跑过。再临时调换 `Score` 的两个字段，看测试失败，再改回来（证明它真能抓到格式变化）。
- [ ] 三条检查；提交 "Batch 1: pin the bytes of every message and of a save"。

### Task 6: 结构图跟上

**Files:** Modify `ARCHITECTURE.md`。

- [ ] 跑 `python3 -I .claude/skills/structure-review/measure.py .`；按现在的代码改第四节"东西放哪儿"（一局、武器数值、打一下的效果、主机的检查、事件的声音）、第五节的例外（app.rs 里的规则、net 里打人的判断去掉；还剩的照实写）、第六节每个文件的说明。往上用、互相引用要和例外清单一一对上。
- [ ] 提交 "Batch 1: the map follows"。

### 收尾（CLAUDE.md 第 4–7 步）

`/simplify`；三条检查；冒烟（`smoke14a.py` 输了点复活重开、`smoke14b.py` 跳劈打怪和打人，加一段对着怪物砍、射看声音和日志）；新开 Fable 审查员看整个分支；学习笔记 `docs/notes/structure-M15-batch1.md`；报告，等用户确认再合并。
