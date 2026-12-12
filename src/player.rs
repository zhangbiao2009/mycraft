//! 玩家：身体的大小和位置、行走和飞行、准星对着哪个方块、新方块能放在哪一格。
//!
//! 身体是一个 AABB（见 `collision.rs`）：放方块时不能放进身体里，行走时身体碰到方块就停下。
//!
//! 身体的物理（重力、碰撞、跳跃、着地怎么判断、击退）和怪物共用，在 body.rs。
//! 这里管的是"玩家"特有的东西：按键怎么变成走路的方向、飞行、生命值和摔伤、复活。
//!
//! ## 生命值和摔伤（M9a）
//!
//! 玩家带着一份生命值（见 health.rs）。摔伤按落差算：落差 = 离开地面以后到过的最高点
//! − 落地时脚的高度。所以要记住"最高点" `fall_start`：
//!
//! ```text
//!         ╭─╮  ← 跳起来的最高点：fall_start 跟着升到这里
//!   ──────╯ │
//!   台阶    │  落差 = fall_start − 落地时的脚
//!           ╰──────  落地：按落差扣血，fall_start 重新等于脚的高度
//! ```
//!
//! 站在地上时 `fall_start` 每一步都等于脚的高度，所以每一步算出来的落差都是 0，扣 0 点血
//! （`Health::damage(0)` 什么也不做）。从台阶上走下去，最高点就是台阶的高度；
//! 跳一下，最高点是跳起来的最高处。飞行时不算摔伤，切换模式时最高点重新从当前高度算起。
//!
//! 死了以后输入当作没按（不能走、不能跳），重力照常；死了 1 秒以后点一下左键，在出生点复活
//! （见 `request_respawn`、`update`）。

use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::body::{Body, is_solid_for_collision};
use crate::camera::heading;
use crate::collision::{Aabb, overlaps_solid};
use crate::combat::Held;
use crate::health::{Health, fall_damage};
use crate::raycast::{RayHit, raycast};
use crate::world::World;
use crate::world::block::Block;
use crate::world::chunk::CHUNK_HEIGHT;

/// 眼睛离脚底多高。相机的位置就是眼睛的位置。紫蘑菇也看你的眼睛（见 mobs）。
pub(crate) const EYE_HEIGHT: f32 = 1.62;
/// 身体的宽度（x 和 z 方向一样）。比一格窄，才能钻进一格宽的通道。
const PLAYER_WIDTH: f32 = 0.6;
/// 身体的高度。比两格矮，才能钻进两格高的洞。
const PLAYER_HEIGHT: f32 = 1.8;
/// 最远能挖、放多远的方块，单位：格。
const REACH: f32 = 6.0;

/// 行走速度，单位：格/秒。
const WALK_SPEED: f32 = 4.3;
/// 跑的速度（连按两下 W，M14b），单位：格/秒：比走快三成。
const RUN_SPEED: f32 = 5.6;
/// 飞行速度，单位：格/秒。
const FLY_SPEED: f32 = 11.0;

/// 什么键都没按。死了以后用它代替真正的输入。
const STILL: MoveInput = MoveInput {
    forward: 0.0,
    right: 0.0,
    up: 0.0,
    run: false,
};

/// 这一步想往哪个方向走（或飞）。每个分量取 -1、0 或 1。
pub struct MoveInput {
    /// W 为 1，S 为 -1。
    pub forward: f32,
    /// D 为 1，A 为 -1。
    pub right: f32,
    /// 空格为 1，Shift 为 -1。行走时空格是跳，Shift 没用。
    pub up: f32,
    /// 连按了两下 W、W 还按着（M14b）：想跑。真的跑还要在往前走（`forward` > 0）、在行走、活着。
    pub run: bool,
}

/// 移动模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 有重力、有碰撞。
    Walk,
    /// 没有重力、没有碰撞，空格上升、Shift 下降。
    Fly,
}

impl Mode {
    /// 标题栏和日志里显示的名字。
    pub fn name(self) -> &'static str {
        match self {
            Mode::Walk => "walk",
            Mode::Fly => "fly",
        }
    }
}

/// 玩家的物理状态。位置用脚底中心表示（眼睛在它上面 `EYE_HEIGHT`）。
pub struct Player {
    /// 身体：位置、竖直速度、着地、击退（见 body.rs）。水平速度每一步直接按输入算，不用存。
    body: Body,
    mode: Mode,
    health: Health,
    /// 离开地面以后到过的最高脚底高度，落地时用它算落差。站在地上时等于脚底高度。
    fall_start: f32,
    /// 死亡画面上点了一下，下一个物理步复活（见 `request_respawn`）。
    respawn_requested: bool,
    /// 已经复活（满血了），还在等出生点那一列加载好，好把人放到地面上。
    respawning: bool,
    /// 我是几号（M13）：复活回到这个号自己的位置（见 `spot`）。加入的人和主机断了以后号也不变。
    home: u8,
    /// 上一个物理步在跑（M14b，见 `running`）。
    running: bool,
}

impl Player {
    /// 脚底在 `feet`、行走模式、静止、满血、还没着地（第一步物理会判断）。
    pub fn new(feet: Vec3) -> Player {
        Player {
            body: Body::new(feet, PLAYER_WIDTH, PLAYER_HEIGHT),
            mode: Mode::Walk,
            health: Health::default(),
            fall_start: feet.y,
            respawn_requested: false,
            respawning: false,
            home: 0,
            running: false,
        }
    }

    /// 脚底所在的区块。
    pub fn chunk(&self) -> IVec2 {
        self.body.chunk()
    }

    /// 身体的 AABB（放方块时检查会不会放进身体里）。
    pub fn aabb(&self) -> Aabb {
        self.body.aabb()
    }

    /// 眼睛（相机）的位置。
    pub fn eye(&self) -> Vec3 {
        eye_above_feet(self.body.feet())
    }

    /// 脚底中心的位置。
    pub fn feet(&self) -> Vec3 {
        self.body.feet()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn health(&self) -> &Health {
        &self.health
    }

    /// 上一个物理步在跑（M14b）：连按了两下 W、在往前走、在行走、活着。摄像机按它放宽视野。
    pub fn running(&self) -> bool {
        self.running
    }

    /// 正往下落（M14b）：能挨打（在行走、活着，见 `vulnerable`）、身体过了最高点往下掉。
    /// 这时挥剑砍中是跳劈，伤害 1.5 倍。飞着的时候没有重力，不算。
    pub fn falling(&self) -> bool {
        self.vulnerable() && self.body.falling()
    }

    /// 走一步物理：`yaw` 是相机的水平转角，`dt` 是这一步的时长（秒）。
    fn step(&mut self, input: &MoveInput, yaw: f32, dt: f32, is_solid: impl Fn(IVec3) -> bool) {
        // 死了：当作什么键都没按，身体照样受重力往下掉。
        let input = if self.health.is_dead() { &STILL } else { input };
        let wish = horizontal_direction(input, yaw);
        // 跑（M14b）：连按了两下 W、在往前走、在行走。死了的时候 `input` 是 `STILL`，也就不跑。
        self.running = self.mode == Mode::Walk && input.run && input.forward > 0.0;
        match self.mode {
            Mode::Walk => {
                // 水平速度直接等于"方向 × 速度"：没有加速、没有惯性，空中也能转向。
                // 同时按 W 和 D 时方向的长度是 √2，限制成 1，斜着走就不会更快。
                let speed = if self.running { RUN_SPEED } else { WALK_SPEED };
                let horizontal = wish.clamp_length_max(1.0) * speed;
                // 按着空格就跳：着地时才能起跳，所以按住空格会落地后再跳。
                self.body.walk(horizontal, input.up > 0.0, dt, is_solid);
                // 摔伤（见模块注释）：着地时按落差扣血，再从脚下重新算起；在空中时记住最高点。
                let feet_y = self.body.feet().y;
                if self.body.on_ground() {
                    self.health.damage(fall_damage(self.fall_start - feet_y));
                    self.fall_start = feet_y;
                } else {
                    self.fall_start = self.fall_start.max(feet_y);
                }
            }
            Mode::Fly => {
                // 和行走同样的水平方向，再加上空格 / Shift 的上下。
                let direction = (wish + Vec3::Y * input.up).clamp_length_max(1.0);
                self.body.fly(direction * FLY_SPEED * dt);
            }
        }
    }

    /// 行走 ↔ 飞行。切回行走时如果身体卡在方块里，就往上挪到第一个放得下的整数高度。
    /// 死了的时候不能切换：飞起来就躲开了死亡。
    fn toggle_mode(&mut self, is_solid: impl Fn(IVec3) -> bool) {
        if self.health.is_dead() {
            return;
        }
        let mut feet = self.body.feet();
        self.mode = match self.mode {
            Mode::Walk => Mode::Fly,
            Mode::Fly => {
                if overlaps_solid(&self.aabb(), &is_solid) {
                    feet.y = free_height_above(&self.body, &is_solid);
                }
                Mode::Walk
            }
        };
        // 原地"瞬移"一下：停下来；挪出方块时不要从旧位置插值过去；落差从现在的高度算起。
        self.teleport(feet);
    }

    /// 瞬移到 `feet`：停下来（竖直速度和击退清零、离地，下一步再判断落没落地），
    /// 画面不从旧位置插值过去，落差也从这里重新算。
    fn teleport(&mut self, feet: Vec3) {
        self.body.teleport(feet);
        self.fall_start = feet.y;
    }

    /// 能不能被打：活着、并且在行走。飞行相当于创造模式，不受伤害。
    /// 怪物只追、只打能被打的玩家；`hurt` 也先看它。这条规则只写这一处。
    pub fn vulnerable(&self) -> bool {
        self.mode == Mode::Walk && !self.health.is_dead()
    }

    /// 被怪物打：`amount` 点伤害，击退 `push`（水平速度，格/秒）、向上 `up`（格/秒）。
    ///
    /// 不能被打（见 `vulnerable`）时什么也不发生；伤害没生效（无敌时间里）时也不击退，
    /// 免得被一群怪物围着时一直被推来推去。返回伤害有没有生效。
    /// 以后所有"被打"的来源（怪物、爆炸）都走这里。
    pub fn hurt(&mut self, amount: u32, push: Vec3, up: f32) -> bool {
        if !self.vulnerable() || !self.health.damage(amount) {
            return false;
        }
        self.body.knock(push, up);
        true
    }

    /// 被别人打（M13，剑、箭）：和 `hurt` 一样，只是最少留 1 点（半颗心），家里人闹着玩打不死。
    /// 只剩 1 点时什么也不发生：不掉血、不击退（也就不"哎"）。返回伤害有没有生效。
    pub fn hurt_by_player(&mut self, amount: u32, push: Vec3, up: f32) -> bool {
        let amount = amount.min(self.health.points().saturating_sub(1));
        amount > 0 && self.hurt(amount, push, up)
    }

    /// 死亡画面上点了一下左键：死了至少 1 秒，就记下"要复活"，返回 `true`；
    /// 还活着、刚死不到 1 秒（见 `Health::can_respawn`）、或者已经点过了，什么也不做，返回 `false`。
    ///
    /// 这里只是记下来，真正复活在下一个物理步（`update`）里：点击发生在两个物理步之间，
    /// 下一步之前可能还要画几帧。要是在这里就把人挪到出生点那一列上，这几帧画出来的
    /// 是"还没落地"的样子（死在高处就悬在半空，死在矿洞里就在地下），然后才跳到地面上。
    pub fn request_respawn(&mut self) -> bool {
        if self.respawn_requested || !self.health.can_respawn() {
            return false;
        }
        self.respawn_requested = true;
        true
    }

    /// 渲染用的眼睛位置：在上一步和这一步之间按 `alpha`（0..1）插值。
    pub fn interpolated_eye(&self, alpha: f32) -> Vec3 {
        eye_above_feet(self.interpolated_feet(alpha))
    }

    /// 渲染用的脚底位置（第三人称画人形用）：在上一步和这一步之间按 `alpha` 插值。
    pub fn interpolated_feet(&self, alpha: f32) -> Vec3 {
        self.body.interpolated_feet(alpha)
    }

    /// 玩家的身体：第三人称里手脚怎么摆，看它走了多远（`walked`、`horizontal_step`）。
    pub fn body(&self) -> &Body {
        &self.body
    }
}

/// 输入对应的水平方向（还没限制长度）。前方和相机的视线用同一个约定（`camera::heading`），
/// 只看 yaw，所以抬头时按 W 也不会往天上走。
fn horizontal_direction(input: &MoveInput, yaw: f32) -> Vec3 {
    let forward = heading(yaw);
    // 右方：前方在水平面上转 90°，(x, z) → (-z, x)。yaw = 0 时前方 -Z、右方 +X。
    let right = Vec3::new(-forward.z, 0.0, forward.x);
    forward * input.forward + right * input.right
}

/// 从身体现在的位置往上，第一个身体不和实心方块重叠的整数高度。
/// 最多找到世界顶上（y = 128，碰撞时那里一律是空气），所以一定会停下。
fn free_height_above(body: &Body, is_solid: impl Fn(IVec3) -> bool) -> f32 {
    let feet = body.feet();
    let start = feet.y.floor() as i32 + 1;
    (start..CHUNK_HEIGHT)
        .find(|&y| !overlaps_solid(&body.aabb_at(feet.with_y(y as f32)), &is_solid))
        .unwrap_or(CHUNK_HEIGHT) as f32
}

/// 脚踩在 `feet` 时，眼睛（相机）的位置。
pub(crate) fn eye_above_feet(feet: Vec3) -> Vec3 {
    feet + Vec3::new(0.0, EYE_HEIGHT, 0.0)
}

/// 一个人自己的出生位置（M13）：离地图出生点那一列 `offset` 格（x, z），刚进来时朝 `yaw`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub offset: IVec2,
    pub yaw: f32,
}

/// `id` 号（主机和一个人玩时是 0 号，加入的人 1–3 号）的出生位置。四个人在地图出生点旁边
/// 围成一个小圈，都朝着圈的中心 (0, -2)：
///
/// ```text
///          北 (-Z)
///           1          1 号在 (0, -4)，朝南
///       3   ·   2      3 号在 (-2, -2) 朝东，2 号在 (2, -2) 朝西；· 是圈的中心
///           0          0 号在 (0, 0)，朝北：就是原来的出生点和朝向，一个人玩时和以前一样
///          南 (+Z)
/// ```
///
/// 两个人之间最近约 2.8 格、最远 4 格，一进来就看得见彼此。朝向的算法见 `camera::heading`：
/// yaw = 0 朝 -Z（北），往右转变大，90° 朝 +X（东）。编号最多是 3（4 个人），万一更大就绕回来。
pub fn spot(id: u8) -> Spot {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (x, z, yaw) = match id % 4 {
        0 => (0, 0, 0.0),
        1 => (0, -4, PI),
        2 => (2, -2, -FRAC_PI_2),
        _ => (-2, -2, FRAC_PI_2),
    };
    Spot {
        offset: IVec2::new(x, z),
        yaw,
    }
}

/// `id` 号出生、复活的那一列：地图出生点那一列挪开 `spot(id).offset` 格。
/// 这一列最上面是树叶、树干（`hills` 的自然地形上长着树）时不站到树上去，改用地图出生点那一列。
/// 整列都是空气（被挖空了）的照样用它：和原来出生点那一列被挖空一样，飞着出现（见 `arrive`）。
fn home_column(world: &World, id: u8) -> IVec2 {
    let spawn = world.map().spawn;
    let own = spawn + spot(id).offset;
    let on_a_tree = world
        .highest_solid(own.x, own.y)
        .and_then(|y| world.block(IVec3::new(own.x, y, own.y)))
        .is_some_and(|block| matches!(block, Block::Leaves | Block::Wood));
    if on_a_tree { spawn } else { own }
}

/// `column` 这一列的中心，高度是 `y`。出生、复活都站在某一列的中心（M12a 起是地图定的那一列，
/// M13 起是自己的那一列，见 `home_column`）；刷怪点也从它那一列的中心出怪（`Mobs::nests`）。
pub(crate) fn spawn_column(column: IVec2, y: f32) -> Vec3 {
    let center = column.as_vec2() + 0.5;
    Vec3::new(center.x, y, center.y)
}

/// `id` 号的出生点：自己的那一列（见 `home_column`），脚站在这一列最高的实心方块上面。
/// 这一列还没加载，或者整列都被挖空了时返回 `None`。
pub fn spawn_point(world: &World, id: u8) -> Option<Vec3> {
    let column = home_column(world, id);
    world
        .highest_solid(column.x, column.y)
        .map(|y| spawn_column(column, (y + 1) as f32))
}

/// 开局的 `id` 号玩家：站在自己的出生点上（见 `spawn_point`），以后也在这里复活。
/// 这一列被挖空了（联机时后加入的人，别人把它挖穿了）就和复活时一样飞着出现：
/// 在世界的最高处，自己找地方落下去。
pub fn arrive(world: &World, id: u8) -> Player {
    let mut player = match spawn_point(world, id) {
        Some(spawn) => Player::new(spawn),
        None => {
            let column = home_column(world, id);
            let mut player = Player::new(spawn_column(column, CHUNK_HEIGHT as f32));
            player.mode = Mode::Fly;
            player
        }
    };
    player.home = id;
    player
}

/// 在 `world` 里走一步物理。
///
/// 行走时，脚底所在的区块和它的 3×3 邻居没加载完（也就是这个区块还没有网格），这一步什么也不做：
/// 不然出生时脚下还没有地面，玩家会直接掉下去。
/// 只看脚底这一个区块就够了：身体伸进去的邻居区块如果没加载，碰撞时它是实心的，走不进去也掉不下去。
/// 不能要求 3×3 个区块都**有网格**：最外一圈有网格的区块，邻居只有数据，那样玩家一走到那里就永远停住了。
///
/// 飞行不暂停：飞行没有重力、不碰撞，脚下没有地面也无所谓，而且还得靠它飞回加载了的地方。
///
/// 每一步开始时先记下"上一步的位置"，渲染时在它和这一步之间插值（见 `interpolated_eye`）。
/// 暂停的这一步也要记：玩家没动，两个位置一样，画面就不动；
/// 不记的话，相机会在更早的位置和现在之间按插值系数来回晃，直到恢复行走。
///
/// 生命值的计时（回血、死了多久）放在暂停检查前面，暂停时也照走。玩家在死亡画面上点过一下
/// （`Player::request_respawn`）的话，这一步复活：先挪到出生点那一列上，再放到地面上；
/// 那一列还没加载（死在很远的地方，出生点早就卸载了）时，
/// 这一步到此为止，等加载器把那里加载好了，再放到地面上。
pub fn update(player: &mut Player, world: &World, input: &MoveInput, yaw: f32, dt: f32) {
    player.body.begin_step();
    player.health.tick(dt);
    if player.respawn_requested {
        // 复活：满血，先挪到出生点那一列上（高度不变），紧接着下面把人放到地面上。
        player.respawn_requested = false;
        player.health = Health::default();
        player.respawning = true;
        let column = home_column(world, player.home);
        player.teleport(spawn_column(column, player.body.feet().y));
    }
    if player.respawning {
        // 人已经在出生点那一列上了：这一列还没加载就等着（物理也一起暂停）。
        if !world.is_meshed(player.chunk()) {
            return;
        }
        match spawn_point(world, player.home) {
            Some(spawn) => player.teleport(spawn),
            // 加载了却没有地面：这一列被挖空了（连 y = 0 都挖掉了），等下去永远等不到。
            // 就在现在的高度飞着复活，玩家自己找地方落下去。
            None => player.mode = Mode::Fly,
        }
        player.respawning = false;
    }
    if player.mode() == Mode::Walk && !world.is_meshed(player.chunk()) {
        return;
    }
    player.step(input, yaw, dt, |pos| is_solid_for_collision(world, pos));
}

/// 行走 ↔ 飞行（F 键）。切回行走时按碰撞的规则（`is_solid_for_collision`）判断身体有没有卡在方块里。
pub fn toggle_mode(player: &mut Player, world: &World) {
    player.toggle_mode(|pos| is_solid_for_collision(world, pos));
}

/// 准星对着的方块：从眼睛 `eye` 沿视线方向 `look` 做射线拾取，最远 `REACH` 格。
/// 世界外面（y 超出范围、没有网格的区块）当作空气，打不中。
pub fn target(world: &World, eye: Vec3, look: Vec3) -> Option<RayHit> {
    raycast(eye, look, REACH, |pos| world.is_solid(pos))
}

/// 方块放不下的原因。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaceError {
    /// 目标格在世界外面：y 超出 0..=127，或者所在的区块没有网格。
    OutsideWorld,
    /// 目标格已经有方块了。相机钻进方块里时会这样：射线忽略起始格，
    /// 瞄准的面外面就是相机所在的那一格。
    Occupied,
    /// 目标格和一个人（自己，或者看得见的别人）的身体重叠。
    OverlapsPlayer,
}

/// 脚在 `feet` 的一个人的身体（碰撞盒）：每个人一样大。联机时别人的身体也按它算
/// （放方块时挡路、怪物打谁）。
pub fn aabb_at(feet: Vec3) -> Aabb {
    Body::new(feet, PLAYER_WIDTH, PLAYER_HEIGHT).aabb()
}

/// 右键瞄准 `hit` 时，新方块放在哪一格：被瞄准的那个面外面的一格（`hit.block + hit.normal`）。
/// 那一格必须在世界里、是空气，并且不和 `bodies` 里任何一个人的身体重叠。
pub fn place_target(world: &World, hit: RayHit, bodies: &[Aabb]) -> Result<IVec3, PlaceError> {
    let pos = hit.block + hit.normal;
    match world.block(pos) {
        None => Err(PlaceError::OutsideWorld),
        Some(Block::Air) if bodies.iter().any(|body| body.overlaps_block(pos)) => {
            Err(PlaceError::OverlapsPlayer)
        }
        Some(Block::Air) => Ok(pos),
        Some(_) => Err(PlaceError::Occupied),
    }
}

/// 一个人此刻的样子：每个人每秒报 20 次（见 spec「报状态」）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    /// 脚底的中心（世界坐标）。
    pub feet: Vec3,
    /// 朝向和抬头低头（弧度，和 `Camera` 一样）。
    pub yaw: f32,
    pub pitch: f32,
    /// 一共走过的水平距离（格）：别的电脑用它算手脚摆到哪儿（`limb_swing`）。
    pub walked: f32,
    /// 手里拿着什么、挥到哪儿或者拉了多少。
    pub held: Held,
    /// 还活着没有（M11c）：主机看他是不是刚复活（上一步还死着、这一步活了），
    /// 是就清掉他复活点附近的怪物。
    pub alive: bool,
    /// 能不能挨打（M11c，见 `Player::vulnerable`）：活着、并且在行走。死了、在飞的人怪物不追、不打。
    pub vulnerable: bool,
    /// 站没站在地上（M11e）：别的电脑按它和走过的距离放他的脚步声（规则和自己的一样，`sound::footstep`）。
    pub on_ground: bool,
    /// 还剩多少点血（M11e）：别的电脑看它少了，就在他那里"哎"一声（`sound::hurt_sound`）。
    pub health: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::MAX_FALL_SPEED;
    use crate::collision::SKIN;
    use glam::IVec2;

    const SEED: u32 = 2026;

    /// y = 30 在任何地方都是石头（地面最低 40，表面 4 层以下全是石头）。
    const DEEP: i32 = 30;

    #[test]
    fn the_eyes_are_1_62_above_the_feet_and_the_body_stands_on_the_feet() {
        let player = Player::new(Vec3::new(0.5, 64.0, 0.5));
        assert!((player.eye().y - 65.62).abs() < 1e-4);
        assert_eq!(player.aabb().min.y, 64.0);
    }

    /// 站在方块上：脚底正好等于方块的顶面，这不能算重叠，否则没法往脚下放方块。
    #[test]
    fn standing_on_a_block_at_any_height_does_not_overlap_it() {
        for y in 0..=128 {
            assert!(
                !Player::new(Vec3::new(0.5, y as f32, 0.5))
                    .aabb()
                    .overlaps_block(IVec3::new(0, y - 1, 0)),
                "feet at {y}"
            );
        }
    }

    #[test]
    fn chunks_without_a_mesh_count_as_air_when_aiming() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        // 眼睛在最外一圈的区块 (2, 0) 里、地下深处。往 -X 看：先穿过那一圈看不见的石头，
        // 打中区块 (1, 0) 最东边的那一格。
        let eye = Vec3::new(33.5, DEEP as f32 + 0.5, 5.5);
        assert_eq!(
            target(&world, eye, Vec3::NEG_X),
            Some(RayHit {
                block: IVec3::new(31, DEEP, 5),
                normal: IVec3::X
            })
        );
        // 往 +X 看：前面全是没有网格的区块，什么也打不中。
        assert_eq!(target(&world, eye, Vec3::X), None);
    }

    /// 在区块 (0, 0) 地下深处挖出一格空气 `hole`，瞄准它下面那一格的顶面。
    fn world_with_a_hole() -> (World, RayHit, IVec3) {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let hole = IVec3::new(5, DEEP, 7);
        world.set_block(hole, Block::Air);
        let hit = RayHit {
            block: hole - IVec3::Y,
            normal: IVec3::Y,
        };
        (world, hit, hole)
    }

    #[test]
    fn a_block_goes_into_the_empty_cell_outside_the_aimed_face() {
        let (world, hit, hole) = world_with_a_hole();
        let far_away = Player::new(Vec3::splat(100.0)).aabb();
        assert_eq!(place_target(&world, hit, &[far_away]), Ok(hole));
    }

    #[test]
    fn a_block_cannot_go_inside_the_player_but_can_go_under_the_feet() {
        let (world, hit, hole) = world_with_a_hole();
        let center = hole.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let standing_in_the_hole = Player::new(center).aabb();
        assert_eq!(
            place_target(&world, hit, &[standing_in_the_hole]),
            Err(PlaceError::OverlapsPlayer)
        );
        let standing_on_the_hole = Player::new(center + Vec3::Y).aabb();
        assert_eq!(place_target(&world, hit, &[standing_on_the_hole]), Ok(hole));
    }

    #[test]
    fn a_block_cannot_replace_another_block_or_leave_the_world() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let far_away = Player::new(Vec3::splat(100.0)).aabb();
        // 相机在石头里面时，射线忽略起始格，瞄准的面外面就是相机所在的那块石头。
        let into_stone = RayHit {
            block: IVec3::new(5, DEEP, 7),
            normal: IVec3::Y,
        };
        assert_eq!(
            place_target(&world, into_stone, &[far_away]),
            Err(PlaceError::Occupied)
        );
        let above_the_top = RayHit {
            block: IVec3::new(5, 127, 7),
            normal: IVec3::Y,
        };
        assert_eq!(
            place_target(&world, above_the_top, &[far_away]),
            Err(PlaceError::OutsideWorld)
        );
    }

    /// 联机：别人站在洞里时也放不进去（按自己屏幕上画的他，见 spec「方块（M11b）」）。
    #[test]
    fn a_block_cannot_go_inside_someone_else() {
        let (world, hit, hole) = world_with_a_hole();
        let me = Player::new(Vec3::splat(100.0)).aabb();
        let someone_in_the_hole = Player::new(hole.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).aabb();
        assert_eq!(place_target(&world, hit, &[me]), Ok(hole));
        assert_eq!(
            place_target(&world, hit, &[me, someone_in_the_hole]),
            Err(PlaceError::OverlapsPlayer)
        );
    }

    #[test]
    fn the_player_is_0_6_wide_and_1_8_tall_with_eyes_1_62_above_the_feet() {
        let player = Player::new(Vec3::new(0.5, 64.0, 0.5));
        let aabb = player.aabb();
        assert!(aabb.min.abs_diff_eq(Vec3::new(0.2, 64.0, 0.2), 1e-4));
        assert!(aabb.max.abs_diff_eq(Vec3::new(0.8, 65.8, 0.8), 1e-4));
        assert!((player.eye().y - 65.62).abs() < 1e-4);
    }

    // ---- M5：移动、重力和飞行 ----

    const DT: f32 = crate::timestep::PHYSICS_DT;

    /// 地面顶面在 y = 64。
    fn ground(p: IVec3) -> bool {
        p.y <= 63
    }

    fn input(forward: f32, right: f32, up: f32) -> MoveInput {
        MoveInput {
            forward,
            right,
            up,
            run: false,
        }
    }

    /// 连按了两下 W（`run`），往前 `forward`。
    fn running(forward: f32) -> MoveInput {
        MoveInput {
            run: true,
            ..input(forward, 0.0, 0.0)
        }
    }

    fn run(
        player: &mut Player,
        steps: usize,
        inp: &MoveInput,
        yaw: f32,
        is_solid: impl Fn(IVec3) -> bool + Copy,
    ) {
        for _ in 0..steps {
            player.step(inp, yaw, DT, is_solid);
        }
    }

    #[test]
    fn a_player_in_the_air_falls_and_lands_on_the_ground() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        run(&mut p, 120, &STILL, 0.0, ground);
        assert!((p.feet().y - (64.0 + SKIN)).abs() < 1e-4);
        assert!(p.body.on_ground());
    }

    #[test]
    fn falling_speed_is_capped_at_60_blocks_per_second() {
        let mut p = Player::new(Vec3::new(0.5, 1000.0, 0.5));
        run(&mut p, 300, &STILL, 0.0, |_| false);
        let before = p.feet().y;
        p.step(&STILL, 0.0, DT, |_| false);
        assert!((before - p.feet().y - MAX_FALL_SPEED * DT).abs() < 1e-3);
    }

    #[test]
    fn walking_forward_moves_4_3_blocks_per_second_toward_negative_z() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &input(1.0, 0.0, 0.0), 0.0, ground);
        assert!((p.feet().z - (0.5 - WALK_SPEED)).abs() < 0.01);
        assert!((p.feet().x - 0.5).abs() < 1e-4);
    }

    #[test]
    fn yaw_turns_the_walking_direction_and_diagonals_are_no_faster() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(
            &mut p,
            60,
            &input(1.0, 0.0, 0.0),
            90f32.to_radians(),
            ground,
        );
        assert!((p.feet().x - (0.5 + WALK_SPEED)).abs() < 0.01);
        let mut q = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut q, 60, &input(1.0, 1.0, 0.0), 0.0, ground);
        let moved = (q.feet() - Vec3::new(0.5, q.feet().y, 0.5)).length();
        assert!((moved - WALK_SPEED).abs() < 0.01);
    }

    #[test]
    fn running_is_faster_than_walking() {
        assert_eq!(RUN_SPEED, 5.6);
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &running(1.0), 0.0, ground);
        assert!((p.feet().z - (0.5 - RUN_SPEED)).abs() < 0.01);
        assert!(p.running());
    }

    /// 跑要真的往前走：按着 W 又按着 S 不算；飞着、死了不跑。
    #[test]
    fn running_needs_forward() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        p.step(&running(0.0), 0.0, DT, ground);
        assert!(!p.running());
        p.step(&running(1.0), 0.0, DT, ground);
        assert!(p.running());
        p.step(&input(1.0, 0.0, 0.0), 0.0, DT, ground);
        assert!(!p.running());

        let mut flying = Player::new(Vec3::new(0.5, 70.0, 0.5));
        flying.toggle_mode(ground);
        let before = flying.feet();
        flying.step(&running(1.0), 0.0, DT, ground);
        assert!(!flying.running());
        assert!((before.z - flying.feet().z - FLY_SPEED * DT).abs() < 1e-4);

        let mut dead = Player::new(Vec3::new(0.5, 64.0, 0.5));
        dead.health.damage(20);
        dead.step(&running(1.0), 0.0, DT, ground);
        assert!(!dead.running());
    }

    /// 跳劈只算往下掉的时候（M14b）：站着、往上跳不算，过了最高点往下落才算；落地、飞着、死了都不算。
    #[test]
    fn only_coming_down_is_falling() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        p.step(&STILL, 0.0, DT, ground);
        assert!(!p.falling(), "standing");
        p.step(&input(0.0, 0.0, 1.0), 0.0, DT, ground);
        assert!(!p.falling(), "rising");
        let mut steps = 0;
        while !p.falling() {
            p.step(&STILL, 0.0, DT, ground);
            steps += 1;
            assert!(steps < 60, "never came down");
        }
        assert!(!p.body.on_ground());
        run(&mut p, 120, &STILL, 0.0, ground);
        assert!(!p.falling(), "landed");

        let mut flying = Player::new(Vec3::new(0.5, 70.0, 0.5));
        flying.toggle_mode(ground);
        flying.step(&STILL, 0.0, DT, ground);
        assert!(!flying.falling());

        let mut alive = Player::new(Vec3::new(0.5, 70.0, 0.5));
        let mut dead = Player::new(Vec3::new(0.5, 70.0, 0.5));
        dead.health.damage(20);
        run(&mut alive, 10, &STILL, 0.0, ground);
        run(&mut dead, 10, &STILL, 0.0, ground);
        assert!(alive.falling());
        assert!(!dead.falling());
    }

    /// 起跳能升到 1 格以上、2 格以下。
    #[test]
    fn a_jump_rises_more_than_one_block_but_less_than_two() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        p.step(&STILL, 0.0, DT, ground); // 先站稳
        p.step(&input(0.0, 0.0, 1.0), 0.0, DT, ground);
        let mut top = p.feet().y;
        for _ in 0..40 {
            p.step(&STILL, 0.0, DT, ground);
            top = top.max(p.feet().y);
        }
        assert!(
            top - 64.0 > 1.0 && top - 64.0 < 2.0,
            "jumped {}",
            top - 64.0
        );
    }

    /// 面朝 +X，按住 W 和空格：跳上 x ≥ 2 的 1 格高台阶。
    #[test]
    fn holding_jump_and_forward_climbs_a_one_block_step() {
        let step = |p: IVec3| p.y <= 63 || (p.x >= 2 && p.y == 64);
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &input(1.0, 0.0, 1.0), 90f32.to_radians(), step);
        assert!(p.feet().x > 2.0);
        assert!(p.feet().y >= 65.0);
    }

    #[test]
    fn a_two_block_wall_cannot_be_jumped() {
        let wall = |p: IVec3| p.y <= 63 || (p.x >= 2 && p.y <= 65);
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 120, &input(1.0, 0.0, 1.0), 90f32.to_radians(), wall);
        assert!(p.feet().x <= 2.0 - PLAYER_WIDTH / 2.0);
    }

    /// 飞行时斜着飞（W + D）或者边飞边升（W + 空格）也不会更快。
    #[test]
    fn diagonal_flying_is_not_faster() {
        let start = Vec3::new(0.5, 70.0, 0.5);
        for inp in [input(1.0, 1.0, 0.0), input(1.0, 0.0, 1.0)] {
            let mut p = Player::new(start);
            p.toggle_mode(ground);
            run(&mut p, 60, &inp, 0.0, ground);
            let distance = (p.feet() - start).length();
            assert!((distance - FLY_SPEED).abs() < 0.01, "distance = {distance}");
        }
    }

    #[test]
    fn flying_ignores_gravity_and_blocks() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.toggle_mode(ground);
        assert_eq!(p.mode(), Mode::Fly);
        run(&mut p, 60, &STILL, 0.0, ground);
        assert_eq!(p.feet(), Vec3::new(0.5, 70.0, 0.5));
        run(&mut p, 60, &input(0.0, 0.0, -1.0), 0.0, ground); // Shift：往下飞进地里
        assert!((p.feet().y - (70.0 - FLY_SPEED)).abs() < 0.01);
    }

    #[test]
    fn switching_to_walking_inside_blocks_lifts_the_player_onto_the_surface() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.toggle_mode(ground);
        run(&mut p, 60, &input(0.0, 0.0, -1.0), 0.0, ground); // 飞到 y ≈ 59，埋在地里
        p.toggle_mode(ground);
        assert_eq!(p.mode(), Mode::Walk);
        assert_eq!(p.feet().y, 64.0);
        assert_eq!(p.interpolated_eye(0.0), p.eye());
    }

    #[test]
    fn switching_to_walking_in_the_air_keeps_the_position() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.toggle_mode(ground);
        p.toggle_mode(ground);
        assert_eq!(p.feet(), Vec3::new(0.5, 70.0, 0.5));
    }

    #[test]
    fn the_rendered_eye_is_between_the_last_two_steps() {
        // 在空中往下掉，每一步的位置都不一样。走两步，插值的是第 1 步和第 2 步之间。
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let mut p = Player::new(Vec3::new(0.5, 90.0, 0.5));
        update(&mut p, &world, &STILL, 0.0, DT);
        let before = p.eye();
        update(&mut p, &world, &STILL, 0.0, DT);
        assert_ne!(before, p.eye());
        assert_eq!(p.interpolated_eye(0.0), before);
        assert!((p.interpolated_eye(1.0) - p.eye()).length() < 1e-5);
        assert!((p.interpolated_eye(0.5) - (before + p.eye()) / 2.0).length() < 1e-5);
    }

    #[test]
    fn strafing_right_moves_toward_positive_x() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &input(0.0, 1.0, 0.0), 0.0, ground);
        assert!((p.feet().x - (0.5 + WALK_SPEED)).abs() < 0.01);
        assert!((p.feet().z - 0.5).abs() < 1e-4);
    }

    /// 飞到一块悬空的板（y = 72）下面、头伸进板里，再按 F：往**上**挪到板的上面，
    /// 不往下找空位（"往上挪到第一个放得下的整数高度"）。
    #[test]
    fn switching_to_walking_with_the_head_in_a_block_lifts_the_player_above_it() {
        let slab = |p: IVec3| p.y <= 63 || p.y == 72;
        let mut p = Player::new(Vec3::new(0.5, 70.5, 0.5));
        p.toggle_mode(slab);
        p.toggle_mode(slab);
        assert_eq!(p.mode(), Mode::Walk);
        assert_eq!(p.feet().y, 73.0);
    }

    // ---- Review Focus ----

    #[test]
    fn walking_across_flat_ground_never_catches_on_block_edges() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 180, &input(1.0, 1.0, 0.0), 0.3, ground);
        let moved = (p.feet() - Vec3::new(0.5, p.feet().y, 0.5)).length();
        assert!((moved - WALK_SPEED * 3.0).abs() < 0.05, "moved {moved}");
        assert!((p.feet().y - 64.0).abs() <= SKIN + 1e-4);
        assert!(p.body.on_ground());
    }

    /// 墙在 x ≥ 3；斜着朝 +X、-Z 走（yaw = 45°）：x 被墙挡住，z 照样往前。
    #[test]
    fn walking_diagonally_into_a_wall_slides_along_it() {
        let wall = |p: IVec3| p.y <= 63 || p.x >= 3;
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &input(1.0, 0.0, 0.0), 45f32.to_radians(), wall);
        assert!(p.feet().x <= 3.0 - PLAYER_WIDTH / 2.0);
        assert!(p.feet().z < 0.5 - 2.5);
    }

    /// 只有 x ≤ 0 那一列有地面；脚底中心在 x = 1.2，身体（0.9..1.5）只压住 0.1 格。
    #[test]
    fn standing_half_over_an_edge_does_not_fall() {
        let ledge = |p: IVec3| p.y <= 63 && p.x <= 0;
        let mut p = Player::new(Vec3::new(1.2, 64.0, 0.5));
        run(&mut p, 60, &STILL, 0.0, ledge);
        assert!((p.feet().y - 64.0).abs() <= SKIN + 1e-4);
    }

    /// 天花板的底面在 y = 66，站着时头顶在 65.8，只有 0.2 格空隙。
    #[test]
    fn jumping_under_a_low_ceiling_falls_straight_back() {
        let room = |p: IVec3| p.y <= 63 || p.y == 66;
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        p.step(&STILL, 0.0, DT, room);
        p.step(&input(0.0, 0.0, 1.0), 0.0, DT, room);
        let mut heights = vec![p.feet().y];
        for _ in 0..30 {
            p.step(&STILL, 0.0, DT, room);
            heights.push(p.feet().y);
        }
        let top = heights.iter().copied().fold(f32::MIN, f32::max);
        assert!(top <= 66.0 - PLAYER_HEIGHT);
        // 撞到天花板的下一步就往下走：竖直速度清零了，不会"贴"在天花板上。
        let peak = heights.windows(2).position(|w| w[1] <= w[0]).unwrap();
        assert!(
            heights[peak + 1] < heights[peak] - 0.001,
            "stuck at the ceiling: {heights:?}"
        );
        assert!(p.body.on_ground());
    }

    /// 站着不动时每一步都被地面挡住、竖直速度清零，不会越攒越快：
    /// 站了 5 秒再走下台阶，第一步只往下落一点点，而不是一下子用 60 格/秒往下掉。
    #[test]
    fn standing_still_does_not_build_up_falling_speed() {
        let ledge = |p: IVec3| (p.y <= 63 && p.x <= 0) || p.y <= 40;
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 300, &STILL, 0.0, ledge);
        let mut first_drop = None;
        for _ in 0..60 {
            let before = p.feet().y;
            p.step(&input(1.0, 0.0, 0.0), 90f32.to_radians(), DT, ledge);
            if p.feet().y < before - 1e-6 {
                first_drop = Some(before - p.feet().y);
                break;
            }
        }
        let first_drop = first_drop.expect("walked off the ledge");
        assert!(first_drop < 0.02, "first drop = {first_drop}");
    }

    #[test]
    fn digging_the_block_underfoot_makes_the_player_fall() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 10, &STILL, 0.0, ground);
        let dug = |q: IVec3| ground(q) && !(q.x == 0 && q.z == 0 && q.y >= 60);
        run(&mut p, 30, &STILL, 0.0, dug);
        assert!(p.feet().y < 63.0);
    }

    // ---- 世界的规则 ----

    #[test]
    fn outside_the_world_is_solid_for_collision_except_above_the_sky() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        assert!(is_solid_for_collision(&world, IVec3::new(0, -1, 0)));
        assert!(!is_solid_for_collision(&world, IVec3::new(0, 128, 0)));
        assert!(is_solid_for_collision(&world, IVec3::new(1000, 64, 0))); // 没加载
        assert!(!is_solid_for_collision(&world, IVec3::new(0, 127, 0))); // 加载了，是空气
        assert!(is_solid_for_collision(&world, IVec3::new(0, DEEP, 0))); // 加载了，是石头
    }

    /// y = 0 那一层是世界里最低的方块，挖掉以后就是空气；再往下（y < 0）才一律是实心。
    #[test]
    fn a_block_dug_out_at_the_bottom_of_the_world_is_air_for_collision() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, 0, 0), Block::Air);
        assert!(!is_solid_for_collision(&world, IVec3::new(0, 0, 0)));
        assert!(is_solid_for_collision(&world, IVec3::new(0, -1, 0)));
    }

    #[test]
    fn the_player_spawns_on_the_highest_solid_block_and_stays_there() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, 120, 0), Block::Planks);
        let spawn = spawn_point(&world, 0).unwrap();
        assert_eq!(spawn, Vec3::new(0.5, 121.0, 0.5));
        let mut p = Player::new(spawn);
        for _ in 0..120 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert!((p.feet().y - 121.0).abs() <= SKIN + 1e-4);
        assert!(p.body.on_ground());
    }

    #[test]
    fn walking_waits_until_the_ground_around_the_player_is_loaded() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let far = Vec3::new(800.5, 100.0, 0.5);
        let mut p = Player::new(far);
        for _ in 0..30 {
            update(&mut p, &world, &input(1.0, 0.0, 0.0), 0.0, DT);
        }
        assert_eq!(p.feet(), far);
    }

    /// 半径 1 的世界里，区块 (2, 0)（x ≥ 32）只有数据、没有网格：碰撞时它是一堵看不见的墙。
    /// 站在区块 (1, 0) 的东边上往 +X 走，要能走到墙跟前，而不是在最外一圈有网格的区块里卡住不动。
    #[test]
    fn walking_to_the_edge_of_the_loaded_area_stops_at_an_invisible_wall() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let top = world
            .highest_solid(30, 8)
            .max(world.highest_solid(31, 8))
            .unwrap();
        let mut p = Player::new(Vec3::new(31.0, (top + 1) as f32, 8.5));
        for _ in 0..30 {
            update(
                &mut p,
                &world,
                &input(1.0, 0.0, 0.0),
                90f32.to_radians(),
                DT,
            );
        }
        assert!(
            (p.feet().x - (32.0 - PLAYER_WIDTH / 2.0 - SKIN)).abs() < 1e-4,
            "x = {}",
            p.feet().x
        );
    }

    #[test]
    fn flying_is_not_paused_outside_the_loaded_area() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let mut p = Player::new(Vec3::new(800.5, 100.0, 0.5));
        toggle_mode(&mut p, &world);
        for _ in 0..30 {
            update(&mut p, &world, &input(0.0, 0.0, 1.0), 0.0, DT);
        }
        assert!(p.feet().y > 100.0);
    }

    #[test]
    fn the_player_is_in_the_chunk_under_its_feet() {
        assert_eq!(
            Player::new(Vec3::new(-0.5, 70.0, 16.0)).chunk(),
            IVec2::new(-1, 1)
        );
        assert_eq!(
            Player::new(Vec3::new(15.9, 200.0, -0.1)).chunk(),
            IVec2::new(0, -1)
        );
    }

    /// 世界半径 1：区块 (2, 0) 只有数据、没有网格。
    #[test]
    fn a_paused_player_holds_still_on_screen() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let mut p = Player::new(Vec3::new(40.5, 80.0, 8.5));
        p.mode = Mode::Fly;
        update(
            &mut p,
            &world,
            &input(1.0, 0.0, 0.0),
            90f32.to_radians(),
            DT,
        ); // 飞了一步
        p.mode = Mode::Walk;
        update(&mut p, &world, &STILL, 0.0, DT); // 脚下没加载：暂停
        assert_eq!(p.interpolated_eye(0.0), p.interpolated_eye(1.0));
    }

    // ---- M9a：摔伤、死亡和复活 ----

    #[test]
    fn a_fall_of_ten_blocks_costs_seven_points() {
        let mut p = Player::new(Vec3::new(0.5, 74.0, 0.5));
        run(&mut p, 120, &STILL, 0.0, ground);
        assert!(p.body.on_ground());
        assert_eq!(p.health().points(), 13);
    }

    #[test]
    fn a_fall_of_twenty_three_blocks_kills() {
        let mut p = Player::new(Vec3::new(0.5, 87.0, 0.5));
        run(&mut p, 180, &STILL, 0.0, ground);
        assert!(p.health().is_dead());
    }

    #[test]
    fn walking_off_a_three_block_ledge_costs_nothing() {
        let ledge = |p: IVec3| p.y <= 63 || (p.x <= 0 && p.y <= 66);
        let mut p = Player::new(Vec3::new(0.5, 67.0, 0.5));
        run(&mut p, 30, &STILL, 0.0, ledge);
        run(&mut p, 120, &input(0.0, 1.0, 0.0), 0.0, ledge); // 往 +X 走下台阶
        assert!(p.feet().y < 65.0, "walked off the ledge");
        assert_eq!(p.health().points(), 20);
    }

    #[test]
    fn jumping_on_flat_ground_costs_nothing() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 300, &input(0.0, 0.0, 1.0), 0.0, ground); // 按住空格连跳 5 秒
        assert_eq!(p.health().points(), 20);
    }

    #[test]
    fn switching_to_walking_measures_the_fall_from_where_the_switch_happened() {
        // 站在 y = 100 的柱子上，切飞行，飞到柱子旁边 y = 70，再切回行走：落差 6 格，掉 3 点。
        // 如果"最高点"还记着柱顶的 100，会算成 36 格的落差，直接摔死。
        let pillar = |p: IVec3| p.y <= 63 || (p.x == 0 && p.z == 0 && p.y <= 99);
        let mut p = Player::new(Vec3::new(0.5, 100.0, 0.5));
        run(&mut p, 10, &STILL, 0.0, pillar);
        p.toggle_mode(pillar);
        p.body.fly(Vec3::new(5.0, -30.0, 0.0)); // 飞到柱子旁边 (5.5, 70, 0.5)
        p.toggle_mode(pillar);
        run(&mut p, 120, &STILL, 0.0, pillar);
        assert!(p.body.on_ground());
        assert_eq!(p.health().points(), 17);
    }

    #[test]
    fn flying_takes_no_fall_damage() {
        let mut p = Player::new(Vec3::new(0.5, 100.0, 0.5));
        p.toggle_mode(ground);
        run(&mut p, 600, &input(0.0, 0.0, -1.0), 0.0, ground); // 一直往下飞，穿过地面
        assert_eq!(p.health().points(), 20);
    }

    #[test]
    fn a_dead_player_ignores_movement_input_but_still_falls() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.health.damage(20);
        run(&mut p, 120, &input(1.0, 1.0, 1.0), 0.0, ground);
        assert_eq!((p.feet().x, p.feet().z), (0.5, 0.5));
        assert!(p.body.on_ground());
    }

    #[test]
    fn a_dead_player_cannot_switch_to_flying() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.health.damage(20);
        p.toggle_mode(ground);
        assert_eq!(p.mode(), Mode::Walk);
    }

    // ---- M9b：被怪物打 ----

    /// 站在平地上的玩家（先落地）。
    fn standing_player() -> Player {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 10, &STILL, 0.0, ground);
        assert!(p.body.on_ground());
        p
    }

    #[test]
    fn a_hit_hurts_and_pushes_the_player() {
        let mut p = standing_player();
        assert!(p.hurt(2, Vec3::X * 6.0, 5.0));
        assert_eq!(p.health().points(), 18);
        let mut left_the_ground = false;
        for _ in 0..20 {
            p.step(&STILL, 0.0, DT, ground);
            left_the_ground |= !p.body.on_ground();
        }
        assert!(p.feet().x > 0.5 + 0.4, "x {}", p.feet().x);
        assert!(left_the_ground);
    }

    #[test]
    fn a_flying_player_is_not_hurt_or_pushed() {
        let mut p = standing_player();
        p.toggle_mode(ground);
        let before = p.feet();
        assert!(!p.hurt(2, Vec3::X * 6.0, 5.0));
        assert_eq!(p.health().points(), 20);
        run(&mut p, 20, &STILL, 0.0, ground);
        assert_eq!(p.feet(), before);
    }

    #[test]
    fn a_hit_during_invulnerability_does_not_push() {
        let mut p = standing_player();
        assert!(p.hurt(2, Vec3::X * 6.0, 5.0));
        for _ in 0..24 {
            update_on(&mut p, ground);
        }
        assert!(!p.hurt(2, Vec3::X * 6.0, 5.0));
        let before = p.feet().x;
        for _ in 0..20 {
            update_on(&mut p, ground);
        }
        assert!((p.feet().x - before).abs() < 0.05);
    }

    /// 和 `run` 一样走一步，但同时让生命值计时（无敌时间要过去）。
    fn update_on(p: &mut Player, is_solid: impl Fn(IVec3) -> bool) {
        p.health.tick(DT);
        p.step(&STILL, 0.0, DT, is_solid);
    }

    #[test]
    fn health_comes_back_after_a_fall() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let spawn = spawn_point(&world, 0).unwrap();
        let mut p = Player::new(spawn + Vec3::new(0.0, 10.0, 0.0));
        for _ in 0..60 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert_eq!(p.health().points(), 13);
        for _ in 0..(7.5 / DT) as usize {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert!(p.health().points() >= 14);
    }

    #[test]
    fn a_dead_player_stays_dead_until_a_respawn_is_requested() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let spawn = spawn_point(&world, 0).unwrap();
        let mut p = Player::new(Vec3::new(8.5, 100.0, 8.5));
        p.health.damage(20);
        for _ in 0..10 * 60 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert!(p.health().is_dead(), "no automatic respawn");
        // 点了一下：先挪到出生点那一列上，下一步落到地面上
        assert!(p.request_respawn());
        update(&mut p, &world, &STILL, 0.0, DT);
        assert_eq!(p.health().points(), 20);
        assert_eq!((p.feet().x, p.feet().z), (spawn.x, spawn.z));
        assert!((p.feet().y - spawn.y).abs() <= SKIN + 1e-4);
        // 瞬移不插值：复活的这一步，画面不会从死的地方 (8.5, 8.5) 滑过来
        assert!(p.interpolated_eye(0.0).distance(p.eye()) < 0.1);
    }

    /// 死掉，站着等过 1 秒（60 步正好 1 秒，多走一步免得浮点误差差一点点），点一下复活。
    fn die_and_click(p: &mut Player, world: &World) {
        p.health.damage(20);
        for _ in 0..61 {
            update(p, world, &STILL, 0.0, DT);
        }
        assert!(p.request_respawn());
    }

    #[test]
    fn a_requested_respawn_waits_for_the_next_physics_step() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let spawn = spawn_point(&world, 0).unwrap();
        let mut p = Player::new(Vec3::new(8.5, 100.0, 8.5));
        p.health.damage(20);
        for _ in 0..61 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        let (feet, eye) = (p.feet(), p.interpolated_eye(0.5));
        assert!(p.request_respawn());
        // 点击和下一个物理步之间可能还要画几帧：画面还停在死的地方，还是死亡画面，
        // 不能先瞬移到出生点那一列上、却还没落地（可能在半空，也可能在地下）。
        assert_eq!(p.feet(), feet);
        assert_eq!(p.interpolated_eye(0.5), eye);
        assert!(p.health().is_dead());
        assert!(
            !p.request_respawn(),
            "a second click before the step does nothing"
        );
        // 下一步：满血、站在出生点上。
        update(&mut p, &world, &STILL, 0.0, DT);
        assert_eq!(p.health().points(), 20);
        assert_eq!((p.feet().x, p.feet().z), (spawn.x, spawn.z));
        assert!((p.feet().y - spawn.y).abs() <= SKIN + 1e-4);
    }

    #[test]
    fn respawn_requests_in_the_first_second_are_ignored() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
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
        assert!(!p.request_respawn(), "already requested");
    }

    #[test]
    fn respawning_on_ground_lower_than_the_death_spot_costs_no_fall_damage() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let spawn = spawn_point(&world, 0).unwrap();
        // 在 (5, 5) 竖一根比出生点高 20 格的木板柱，人站在柱顶上死掉
        let top = spawn.y as i32 + 20;
        for y in 0..top {
            world.set_block(IVec3::new(5, y, 5), Block::Planks);
        }
        let mut p = Player::new(Vec3::new(5.5, top as f32, 5.5));
        for _ in 0..10 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        die_and_click(&mut p, &world);
        for _ in 0..240 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert_eq!(p.health().points(), 20);
    }

    #[test]
    fn respawning_waits_until_the_spawn_column_is_loaded() {
        // 什么区块都没有的世界：死在这里的人不会往下掉，物理一直暂停
        let empty = World::new(crate::maps::hills_with_seed(SEED));
        let mut p = Player::new(Vec3::new(800.5, 90.0, 0.5));
        die_and_click(&mut p, &empty);
        for _ in 0..140 {
            update(&mut p, &empty, &STILL, 0.0, DT);
        }
        assert_eq!(p.health().points(), 20);
        assert_eq!(p.feet(), Vec3::new(0.5, 90.0, 0.5));
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        update(&mut p, &world, &STILL, 0.0, DT);
        assert!((p.feet().y - spawn_point(&world, 0).unwrap().y).abs() <= SKIN + 1e-4);
    }

    #[test]
    fn a_new_player_stands_on_the_spawn_point() {
        let world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        let p = arrive(&world, 0);
        assert_eq!(p.feet(), spawn_point(&world, 0).unwrap());
        assert_eq!(p.mode(), Mode::Walk);
    }

    /// 联机时后加入的人：别人把出生点那一列挖穿了。不能 panic，在世界最高处飞着出现。
    #[test]
    fn a_new_player_over_a_dug_out_spawn_column_starts_flying_at_the_top() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        for y in 0..CHUNK_HEIGHT {
            world.set_block(IVec3::new(0, y, 0), Block::Air);
        }
        let p = arrive(&world, 0);
        assert_eq!(p.mode(), Mode::Fly);
        assert_eq!(p.feet(), Vec3::new(0.5, CHUNK_HEIGHT as f32, 0.5));
    }

    /// 出生点是地图定的那一列（M12a）：站在这一列最高的方块上面、这一格的中心；
    /// 复活也回到这一列。
    #[test]
    fn the_spawn_point_is_the_maps_column() {
        let world = flat_world(|_| {});
        assert_eq!(spawn_point(&world, 0), Some(Vec3::new(20.5, 61.0, -6.5)));
        assert_eq!(arrive(&world, 0).feet(), Vec3::new(20.5, 61.0, -6.5));

        let mut p = Player::new(Vec3::new(8.5, 61.0, 8.5));
        die_and_click(&mut p, &world);
        update(&mut p, &world, &STILL, 0.0, DT);
        assert_eq!(p.feet(), Vec3::new(20.5, 61.0, -6.5));
    }

    /// 测试用的平地地图：地面在 60（脚站在 61），出生点那一列是 (20, -7)。
    /// `edit` 可以先在地图上摆几个方块。
    fn flat_world(edit: impl FnOnce(&mut crate::maps::Builder)) -> World {
        let mut builder = crate::maps::Builder::new(1, crate::maps::Terrain::Flat { height: 60 });
        edit(&mut builder);
        let map = crate::maps::test_map(builder, IVec2::new(20, -7));
        World::generate(std::sync::Arc::new(map), IVec2::new(1, -1), 1)
    }

    /// 每个人有自己的位置（M13）：0 号还是地图的出生点，1–3 号围在旁边。
    #[test]
    fn each_player_has_a_spot_around_the_spawn() {
        let world = flat_world(|_| {});
        assert_eq!(spawn_point(&world, 0), Some(Vec3::new(20.5, 61.0, -6.5)));
        assert_eq!(spawn_point(&world, 1), Some(Vec3::new(20.5, 61.0, -10.5)));
        assert_eq!(spawn_point(&world, 2), Some(Vec3::new(22.5, 61.0, -8.5)));
        assert_eq!(spawn_point(&world, 3), Some(Vec3::new(18.5, 61.0, -8.5)));
        assert_eq!(arrive(&world, 2).feet(), Vec3::new(22.5, 61.0, -8.5));
    }

    /// 每个人刚进来时都朝着小圈的中心 (0, -2)：一进来就看得见彼此。
    #[test]
    fn every_spot_faces_the_middle_of_the_circle() {
        for id in 0..4 {
            let s = spot(id);
            let to_middle = (IVec2::new(0, -2) - s.offset).as_vec2().normalize();
            let h = crate::camera::heading(s.yaw);
            assert!(
                (h.x - to_middle.x).abs() < 1e-5 && (h.z - to_middle.y).abs() < 1e-5,
                "spot {id}"
            );
        }
        // 0 号和以前一模一样：地图的出生点，朝北。
        assert_eq!(
            spot(0),
            Spot {
                offset: IVec2::ZERO,
                yaw: 0.0
            }
        );
    }

    /// `hills` 是自然地形：自己那一列上要是长着树，不站到树上去，改用地图出生点那一列。
    #[test]
    fn a_spot_on_a_tree_uses_the_maps_column() {
        let world = flat_world(|builder| builder.set(IVec3::new(22, 61, -9), Block::Leaves));
        assert_eq!(spawn_point(&world, 2), Some(Vec3::new(20.5, 61.0, -6.5)));
        let world = flat_world(|builder| builder.set(IVec3::new(22, 61, -9), Block::Wood));
        assert_eq!(spawn_point(&world, 2), Some(Vec3::new(20.5, 61.0, -6.5)));
    }

    /// 自己那一列被挖空了：和原来出生点那一列被挖空一样，飞着出现在这一列的最高处。
    #[test]
    fn a_dug_out_spot_starts_flying_at_the_top() {
        let mut world = flat_world(|_| {});
        for y in 0..CHUNK_HEIGHT {
            world.set_block(IVec3::new(22, y, -9), Block::Air);
        }
        let p = arrive(&world, 2);
        assert_eq!(p.mode(), Mode::Fly);
        assert_eq!(p.feet(), Vec3::new(22.5, CHUNK_HEIGHT as f32, -8.5));
    }

    /// 复活回到自己的位置，不是地图的出生点。
    #[test]
    fn respawn_returns_to_the_own_spot() {
        let world = flat_world(|_| {});
        let mut p = arrive(&world, 1);
        p.teleport(Vec3::new(8.5, 61.0, 8.5));
        die_and_click(&mut p, &world);
        update(&mut p, &world, &STILL, 0.0, DT);
        assert_eq!(p.feet(), Vec3::new(20.5, 61.0, -10.5));
    }

    /// 被别人打（M13）：最多打到剩 1 点（半颗心）。只剩 1 点时再挨打，不掉血也不被推开。
    #[test]
    fn a_friend_cannot_take_the_last_half_heart() {
        let world = flat_world(|_| {});
        let mut p = arrive(&world, 0);
        p.health.damage(18);
        // 过了 0.5 秒不掉血的时间，下一下才算数。
        p.health.tick(1.0);
        assert!(p.hurt_by_player(5, Vec3::X, 4.0));
        assert_eq!(p.health().points(), 1);
        // 落回地上、站稳。
        for _ in 0..120 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        let standing = p.feet();
        assert!(!p.hurt_by_player(1, Vec3::X * 5.0, 4.0));
        assert_eq!(p.health().points(), 1);
        for _ in 0..30 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert_eq!(p.feet(), standing, "not pushed");
    }

    #[test]
    fn a_dug_out_spawn_column_respawns_the_player_flying_instead_of_waiting_forever() {
        let mut world = World::generate(crate::maps::hills_with_seed(SEED), IVec2::ZERO, 1);
        // 出生点那一列从上到下全挖空，连 y = 0 都挖掉
        for y in 0..CHUNK_HEIGHT {
            world.set_block(IVec3::new(0, y, 0), Block::Air);
        }
        assert_eq!(spawn_point(&world, 0), None);
        let mut p = Player::new(Vec3::new(8.5, 100.0, 8.5));
        die_and_click(&mut p, &world);
        update(&mut p, &world, &STILL, 0.0, DT);
        assert_eq!(p.health().points(), 20);
        assert_eq!(p.mode(), Mode::Fly);
        // 不再等了：按键又能动了
        let feet = p.feet();
        update(&mut p, &world, &input(0.0, 0.0, -1.0), 0.0, DT);
        assert_ne!(p.feet(), feet);
    }
}
