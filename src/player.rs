//! 玩家：身体的大小和位置、行走和飞行、准星对着哪个方块、新方块能放在哪一格。
//!
//! 身体是一个 AABB（见 `collision.rs`）：放方块时不能放进身体里，行走时身体碰到方块就停下。
//!
//! ## 每一步物理怎么算（半隐式欧拉）
//!
//! 物理每一步过 `dt` = 1/60 秒（见 `timestep.rs`）。每一步先用加速度更新速度，
//! 再用**新的**速度更新位置：
//!
//! ```text
//! velocity.y = velocity.y - GRAVITY · dt     // 先更新速度
//! position   = position + velocity · dt      // 再用新速度更新位置
//! ```
//!
//! 这叫半隐式欧拉（semi-implicit / symplectic Euler）。反过来（先用旧速度走、再更新速度）
//! 叫显式欧拉，它每一步都会多算一点能量，跳起来一次比一次高；半隐式欧拉能量基本守恒，又一样简单。
//!
//! 跳多高：起跳速度 v = 9、重力 g = 32 时，连续的物理公式给出最高点 v² / 2g = 81 / 64 ≈ 1.27 格。
//! 按 1/60 秒一步离散地算，第一步就先减掉了一点速度，实际大约 1.19 格：比 1 格高（能跳上台阶），
//! 比 2 格矮（跳不上两格高的墙）。
//!
//! 着地怎么判断：每一步都往下推（重力让竖直速度小于 0），如果 Y 轴被方块挡住了，说明脚下有东西，
//! 就是着地。所以着地状态每一步都重新算，脚下的方块被挖掉，下一步就开始往下掉。
//! Y 轴被挡住时（落地或者头撞到天花板）都把竖直速度清零：撞头时不清零的话，
//! 速度还是向上的，人会"贴"在天花板上，直到重力把速度慢慢减成负的才往下掉。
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
//! 死了以后输入当作没按（不能走、不能跳），重力照常；3 秒后在出生点复活（见 `update`）。

use glam::{IVec2, IVec3, Vec3};

use crate::camera::heading;
use crate::collision::{Aabb, move_and_collide, overlaps_solid};
use crate::health::{Health, fall_damage};
use crate::raycast::{RayHit, raycast};
use crate::world::World;
use crate::world::block::Block;
use crate::world::chunk::{CHUNK_HEIGHT, split_block_pos};

/// 眼睛离脚底多高。相机的位置就是眼睛的位置。
const EYE_HEIGHT: f32 = 1.62;
/// 身体的宽度（x 和 z 方向一样）。比一格窄，才能钻进一格宽的通道。
const PLAYER_WIDTH: f32 = 0.6;
/// 身体的高度。比两格矮，才能钻进两格高的洞。
const PLAYER_HEIGHT: f32 = 1.8;
/// 最远能挖、放多远的方块，单位：格。
const REACH: f32 = 6.0;

/// 重力加速度，单位：格/秒²。
const GRAVITY: f32 = 32.0;
/// 起跳时的竖直速度，单位：格/秒。
const JUMP_SPEED: f32 = 9.0;
/// 行走速度，单位：格/秒。
const WALK_SPEED: f32 = 4.3;
/// 飞行速度，单位：格/秒。
const FLY_SPEED: f32 = 11.0;
/// 下落速度的上限，单位：格/秒（相当于空气阻力，从很高的地方掉下来也不会无限加速）。
const MAX_FALL_SPEED: f32 = 60.0;
/// 出生点所在的那一列的中心（x, z）：出生和复活都在这里。
const SPAWN_X: f32 = 0.5;
const SPAWN_Z: f32 = 0.5;

/// 什么键都没按。死了以后用它代替真正的输入。
const STILL: MoveInput = MoveInput {
    forward: 0.0,
    right: 0.0,
    up: 0.0,
};

/// 这一步想往哪个方向走（或飞）。每个分量取 -1、0 或 1。
pub struct MoveInput {
    /// W 为 1，S 为 -1。
    pub forward: f32,
    /// D 为 1，A 为 -1。
    pub right: f32,
    /// 空格为 1，Shift 为 -1。行走时空格是跳，Shift 没用。
    pub up: f32,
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
    feet: Vec3,
    /// 上一步物理结束时的脚底位置。渲染时在它和 `feet` 之间插值。
    previous_feet: Vec3,
    /// 竖直速度，单位：格/秒，向上为正。水平速度每一步直接按输入算，不用存。
    vertical_speed: f32,
    on_ground: bool,
    mode: Mode,
    health: Health,
    /// 离开地面以后到过的最高脚底高度，落地时用它算落差。站在地上时等于脚底高度。
    fall_start: f32,
    /// 已经复活（满血了），还在等出生点那一列加载好，好把人放到地面上。
    respawning: bool,
}

impl Player {
    /// 脚底在 `feet`、行走模式、静止、满血、还没着地（第一步物理会判断）。
    pub fn new(feet: Vec3) -> Player {
        Player {
            feet,
            previous_feet: feet,
            vertical_speed: 0.0,
            on_ground: false,
            mode: Mode::Walk,
            health: Health::default(),
            fall_start: feet.y,
            respawning: false,
        }
    }

    /// 脚底所在的区块。区块只按 x、z 分，y 是多少都一样（跳到 128 以上也行）。
    pub fn chunk(&self) -> IVec2 {
        split_block_pos(self.feet.floor().as_ivec3()).0
    }

    /// 身体的 AABB（放方块时检查会不会放进身体里）。
    pub fn aabb(&self) -> Aabb {
        aabb_at_feet(self.feet)
    }

    /// 眼睛（相机）的位置。
    pub fn eye(&self) -> Vec3 {
        eye_above_feet(self.feet)
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn health(&self) -> &Health {
        &self.health
    }

    /// 走一步物理：`yaw` 是相机的水平转角，`dt` 是这一步的时长（秒）。
    fn step(&mut self, input: &MoveInput, yaw: f32, dt: f32, is_solid: impl Fn(IVec3) -> bool) {
        // 死了：当作什么键都没按，身体照样受重力往下掉。
        let input = if self.health.is_dead() { &STILL } else { input };
        let wish = horizontal_direction(input, yaw);
        match self.mode {
            Mode::Walk => {
                // 水平速度直接等于"方向 × 速度"：没有加速、没有惯性，空中也能转向。
                // 同时按 W 和 D 时方向的长度是 √2，限制成 1，斜着走就不会更快。
                let horizontal = wish.clamp_length_max(1.0) * WALK_SPEED;
                // 按着空格就跳：着地时才能起跳，所以按住空格会落地后再跳。
                if input.up > 0.0 && self.on_ground {
                    self.vertical_speed = JUMP_SPEED;
                }
                // 半隐式欧拉：先更新速度，再用新速度移动。
                self.vertical_speed = (self.vertical_speed - GRAVITY * dt).max(-MAX_FALL_SPEED);
                let velocity = horizontal.with_y(self.vertical_speed);
                let moved = move_and_collide(self.aabb(), velocity * dt, is_solid);
                self.feet += moved.offset;
                self.on_ground = moved.blocked.y && self.vertical_speed < 0.0;
                if moved.blocked.y {
                    self.vertical_speed = 0.0;
                }
                // 摔伤（见模块注释）：着地时按落差扣血，再从脚下重新算起；在空中时记住最高点。
                if self.on_ground {
                    self.health
                        .damage(fall_damage(self.fall_start - self.feet.y));
                    self.fall_start = self.feet.y;
                } else {
                    self.fall_start = self.fall_start.max(self.feet.y);
                }
            }
            Mode::Fly => {
                // 和行走同样的水平方向，再加上空格 / Shift 的上下。
                let direction = (wish + Vec3::Y * input.up).clamp_length_max(1.0);
                self.feet += direction * FLY_SPEED * dt;
            }
        }
    }

    /// 行走 ↔ 飞行。切回行走时如果身体卡在方块里，就往上挪到第一个放得下的整数高度。
    /// 死了的时候不能切换：飞起来就躲开了死亡。
    fn toggle_mode(&mut self, is_solid: impl Fn(IVec3) -> bool) {
        if self.health.is_dead() {
            return;
        }
        self.mode = match self.mode {
            Mode::Walk => Mode::Fly,
            Mode::Fly => {
                if overlaps_solid(&self.aabb(), &is_solid) {
                    self.feet.y = free_height_above(self.feet, &is_solid);
                }
                Mode::Walk
            }
        };
        // 原地"瞬移"一下：停下来；挪出方块时不要从旧位置插值过去；落差从现在的高度算起。
        self.teleport(self.feet);
    }

    /// 瞬移到 `feet`：停下来（竖直速度清零、离地，下一步再判断落没落地），
    /// 画面不从旧位置插值过去，落差也从这里重新算。
    fn teleport(&mut self, feet: Vec3) {
        self.feet = feet;
        self.previous_feet = feet;
        self.fall_start = feet.y;
        self.vertical_speed = 0.0;
        self.on_ground = false;
    }

    /// 死了 3 秒，复活：满血，先挪到出生点那一列上（高度不变），
    /// 等那一列加载好了，`update` 再把人放到地面上。
    fn begin_respawn(&mut self) {
        self.health = Health::default();
        self.respawning = true;
        self.teleport(Vec3::new(SPAWN_X, self.feet.y, SPAWN_Z));
    }

    /// 渲染用的眼睛位置：在上一步和这一步之间按 `alpha`（0..1）插值。
    pub fn interpolated_eye(&self, alpha: f32) -> Vec3 {
        eye_above_feet(self.previous_feet.lerp(self.feet, alpha))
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

/// 从 `feet` 往上，第一个身体不和实心方块重叠的整数高度。
/// 最多找到世界顶上（y = 128，碰撞时那里一律是空气），所以一定会停下。
fn free_height_above(feet: Vec3, is_solid: impl Fn(IVec3) -> bool) -> f32 {
    let start = feet.y.floor() as i32 + 1;
    (start..CHUNK_HEIGHT)
        .find(|&y| !overlaps_solid(&aabb_at_feet(feet.with_y(y as f32)), &is_solid))
        .unwrap_or(CHUNK_HEIGHT) as f32
}

/// 脚底在 `feet` 时身体的 AABB：x、z 方向以脚底为中心。
fn aabb_at_feet(feet: Vec3) -> Aabb {
    let half = Vec3::new(PLAYER_WIDTH / 2.0, 0.0, PLAYER_WIDTH / 2.0);
    Aabb {
        min: feet - half,
        max: feet + half + Vec3::new(0.0, PLAYER_HEIGHT, 0.0),
    }
}

/// 脚踩在 `feet` 时，眼睛（相机）的位置。
fn eye_above_feet(feet: Vec3) -> Vec3 {
    feet + Vec3::new(0.0, EYE_HEIGHT, 0.0)
}

/// 碰撞时，世界坐标 `pos` 那一格算不算实心。
///
/// 世界外面的规则和射线拾取（`target`）正好相反：
/// - 碰撞时，y < 0 和没加载的区块都当**实心**：宁可走不过去，也不能掉出世界。
///   没加载的区块就像一堵看不见的墙，走到世界边上会被它挡住；
/// - 拾取时，它们都当**空气**：看不见的东西不该被选中、被挖掉。
///
/// y ≥ 128 两边都当空气：天上什么也没有，跳到最高处也不该撞到"天花板"。
fn is_solid_for_collision(world: &World, pos: IVec3) -> bool {
    if pos.y < 0 {
        return true;
    }
    if pos.y >= CHUNK_HEIGHT {
        return false;
    }
    world.block(pos).is_none_or(Block::is_solid)
}

/// 出生点：x = 0.5、z = 0.5，脚站在这一列最高的实心方块上面。
/// 这一列还没加载，或者整列都被挖空了时返回 `None`。
pub fn spawn_point(world: &World) -> Option<Vec3> {
    world
        .highest_solid(SPAWN_X.floor() as i32, SPAWN_Z.floor() as i32)
        .map(|y| Vec3::new(SPAWN_X, (y + 1) as f32, SPAWN_Z))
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
/// 生命值的计时（回血、死了多久）放在暂停检查前面，暂停时也照走。死了 3 秒就复活：
/// 先挪到出生点那一列上；那一列还没加载（死在很远的地方，出生点早就卸载了）时，
/// 这一步到此为止，等加载器把那里加载好了，再放到地面上。
pub fn update(player: &mut Player, world: &World, input: &MoveInput, yaw: f32, dt: f32) {
    player.previous_feet = player.feet;
    player.health.tick(dt);
    if player.health.respawn_due() {
        player.begin_respawn();
    }
    if player.respawning {
        // 人已经在出生点那一列上了：这一列还没加载就等着（物理也一起暂停）。
        if !world.is_meshed(player.chunk()) {
            return;
        }
        match spawn_point(world) {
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
    raycast(eye, look, REACH, |pos| {
        world.block(pos).is_some_and(Block::is_solid)
    })
}

/// 方块放不下的原因。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaceError {
    /// 目标格在世界外面：y 超出 0..=127，或者所在的区块没有网格。
    OutsideWorld,
    /// 目标格已经有方块了。相机钻进方块里时会这样：射线忽略起始格，
    /// 瞄准的面外面就是相机所在的那一格。
    Occupied,
    /// 目标格和玩家的身体重叠。
    OverlapsPlayer,
}

/// 右键瞄准 `hit` 时，新方块放在哪一格：被瞄准的那个面外面的一格（`hit.block + hit.normal`）。
/// 那一格必须在世界里、是空气，并且不和玩家的身体 `body` 重叠。
pub fn place_target(world: &World, hit: RayHit, body: &Aabb) -> Result<IVec3, PlaceError> {
    let pos = hit.block + hit.normal;
    match world.block(pos) {
        None => Err(PlaceError::OutsideWorld),
        Some(Block::Air) if body.overlaps_block(pos) => Err(PlaceError::OverlapsPlayer),
        Some(Block::Air) => Ok(pos),
        Some(_) => Err(PlaceError::Occupied),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                !aabb_at_feet(Vec3::new(0.5, y as f32, 0.5)).overlaps_block(IVec3::new(
                    0,
                    y - 1,
                    0
                )),
                "feet at {y}"
            );
        }
    }

    #[test]
    fn chunks_without_a_mesh_count_as_air_when_aiming() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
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
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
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
        let far_away = aabb_at_feet(Vec3::splat(100.0));
        assert_eq!(place_target(&world, hit, &far_away), Ok(hole));
    }

    #[test]
    fn a_block_cannot_go_inside_the_player_but_can_go_under_the_feet() {
        let (world, hit, hole) = world_with_a_hole();
        let center = hole.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let standing_in_the_hole = aabb_at_feet(center);
        assert_eq!(
            place_target(&world, hit, &standing_in_the_hole),
            Err(PlaceError::OverlapsPlayer)
        );
        let standing_on_the_hole = aabb_at_feet(center + Vec3::Y);
        assert_eq!(place_target(&world, hit, &standing_on_the_hole), Ok(hole));
    }

    #[test]
    fn a_block_cannot_replace_another_block_or_leave_the_world() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let far_away = aabb_at_feet(Vec3::splat(100.0));
        // 相机在石头里面时，射线忽略起始格，瞄准的面外面就是相机所在的那块石头。
        let into_stone = RayHit {
            block: IVec3::new(5, DEEP, 7),
            normal: IVec3::Y,
        };
        assert_eq!(
            place_target(&world, into_stone, &far_away),
            Err(PlaceError::Occupied)
        );
        let above_the_top = RayHit {
            block: IVec3::new(5, 127, 7),
            normal: IVec3::Y,
        };
        assert_eq!(
            place_target(&world, above_the_top, &far_away),
            Err(PlaceError::OutsideWorld)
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
        MoveInput { forward, right, up }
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
        assert!((p.feet.y - (64.0 + SKIN)).abs() < 1e-4);
        assert!(p.on_ground);
    }

    #[test]
    fn falling_speed_is_capped_at_60_blocks_per_second() {
        let mut p = Player::new(Vec3::new(0.5, 1000.0, 0.5));
        run(&mut p, 300, &STILL, 0.0, |_| false);
        let before = p.feet.y;
        p.step(&STILL, 0.0, DT, |_| false);
        assert!((before - p.feet.y - MAX_FALL_SPEED * DT).abs() < 1e-3);
    }

    #[test]
    fn walking_forward_moves_4_3_blocks_per_second_toward_negative_z() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &input(1.0, 0.0, 0.0), 0.0, ground);
        assert!((p.feet.z - (0.5 - WALK_SPEED)).abs() < 0.01);
        assert!((p.feet.x - 0.5).abs() < 1e-4);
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
        assert!((p.feet.x - (0.5 + WALK_SPEED)).abs() < 0.01);
        let mut q = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut q, 60, &input(1.0, 1.0, 0.0), 0.0, ground);
        let moved = (q.feet - Vec3::new(0.5, q.feet.y, 0.5)).length();
        assert!((moved - WALK_SPEED).abs() < 0.01);
    }

    /// 起跳能升到 1 格以上、2 格以下。
    #[test]
    fn a_jump_rises_more_than_one_block_but_less_than_two() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        p.step(&STILL, 0.0, DT, ground); // 先站稳
        p.step(&input(0.0, 0.0, 1.0), 0.0, DT, ground);
        let mut top = p.feet.y;
        for _ in 0..40 {
            p.step(&STILL, 0.0, DT, ground);
            top = top.max(p.feet.y);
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
        assert!(p.feet.x > 2.0);
        assert!(p.feet.y >= 65.0);
    }

    #[test]
    fn a_two_block_wall_cannot_be_jumped() {
        let wall = |p: IVec3| p.y <= 63 || (p.x >= 2 && p.y <= 65);
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 120, &input(1.0, 0.0, 1.0), 90f32.to_radians(), wall);
        assert!(p.feet.x <= 2.0 - PLAYER_WIDTH / 2.0);
    }

    /// 飞行时斜着飞（W + D）或者边飞边升（W + 空格）也不会更快。
    #[test]
    fn diagonal_flying_is_not_faster() {
        let start = Vec3::new(0.5, 70.0, 0.5);
        for inp in [input(1.0, 1.0, 0.0), input(1.0, 0.0, 1.0)] {
            let mut p = Player::new(start);
            p.toggle_mode(ground);
            run(&mut p, 60, &inp, 0.0, ground);
            let distance = (p.feet - start).length();
            assert!((distance - FLY_SPEED).abs() < 0.01, "distance = {distance}");
        }
    }

    #[test]
    fn flying_ignores_gravity_and_blocks() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.toggle_mode(ground);
        assert_eq!(p.mode(), Mode::Fly);
        run(&mut p, 60, &STILL, 0.0, ground);
        assert_eq!(p.feet, Vec3::new(0.5, 70.0, 0.5));
        run(&mut p, 60, &input(0.0, 0.0, -1.0), 0.0, ground); // Shift：往下飞进地里
        assert!((p.feet.y - (70.0 - FLY_SPEED)).abs() < 0.01);
    }

    #[test]
    fn switching_to_walking_inside_blocks_lifts_the_player_onto_the_surface() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.toggle_mode(ground);
        run(&mut p, 60, &input(0.0, 0.0, -1.0), 0.0, ground); // 飞到 y ≈ 59，埋在地里
        p.toggle_mode(ground);
        assert_eq!(p.mode(), Mode::Walk);
        assert_eq!(p.feet.y, 64.0);
        assert_eq!(p.interpolated_eye(0.0), p.eye());
    }

    #[test]
    fn switching_to_walking_in_the_air_keeps_the_position() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.toggle_mode(ground);
        p.toggle_mode(ground);
        assert_eq!(p.feet, Vec3::new(0.5, 70.0, 0.5));
    }

    #[test]
    fn the_rendered_eye_is_between_the_last_two_steps() {
        // 在空中往下掉，每一步的位置都不一样。走两步，插值的是第 1 步和第 2 步之间。
        let world = World::generate(SEED, IVec2::ZERO, 1);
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
        assert!((p.feet.x - (0.5 + WALK_SPEED)).abs() < 0.01);
        assert!((p.feet.z - 0.5).abs() < 1e-4);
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
        assert_eq!(p.feet.y, 73.0);
    }

    // ---- Review Focus ----

    #[test]
    fn walking_across_flat_ground_never_catches_on_block_edges() {
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 180, &input(1.0, 1.0, 0.0), 0.3, ground);
        let moved = (p.feet - Vec3::new(0.5, p.feet.y, 0.5)).length();
        assert!((moved - WALK_SPEED * 3.0).abs() < 0.05, "moved {moved}");
        assert!((p.feet.y - 64.0).abs() <= SKIN + 1e-4);
        assert!(p.on_ground);
    }

    /// 墙在 x ≥ 3；斜着朝 +X、-Z 走（yaw = 45°）：x 被墙挡住，z 照样往前。
    #[test]
    fn walking_diagonally_into_a_wall_slides_along_it() {
        let wall = |p: IVec3| p.y <= 63 || p.x >= 3;
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        run(&mut p, 60, &input(1.0, 0.0, 0.0), 45f32.to_radians(), wall);
        assert!(p.feet.x <= 3.0 - PLAYER_WIDTH / 2.0);
        assert!(p.feet.z < 0.5 - 2.5);
    }

    /// 只有 x ≤ 0 那一列有地面；脚底中心在 x = 1.2，身体（0.9..1.5）只压住 0.1 格。
    #[test]
    fn standing_half_over_an_edge_does_not_fall() {
        let ledge = |p: IVec3| p.y <= 63 && p.x <= 0;
        let mut p = Player::new(Vec3::new(1.2, 64.0, 0.5));
        run(&mut p, 60, &STILL, 0.0, ledge);
        assert!((p.feet.y - 64.0).abs() <= SKIN + 1e-4);
    }

    /// 天花板的底面在 y = 66，站着时头顶在 65.8，只有 0.2 格空隙。
    #[test]
    fn jumping_under_a_low_ceiling_falls_straight_back() {
        let room = |p: IVec3| p.y <= 63 || p.y == 66;
        let mut p = Player::new(Vec3::new(0.5, 64.0, 0.5));
        p.step(&STILL, 0.0, DT, room);
        p.step(&input(0.0, 0.0, 1.0), 0.0, DT, room);
        let mut heights = vec![p.feet.y];
        for _ in 0..30 {
            p.step(&STILL, 0.0, DT, room);
            heights.push(p.feet.y);
        }
        let top = heights.iter().copied().fold(f32::MIN, f32::max);
        assert!(top <= 66.0 - PLAYER_HEIGHT);
        // 撞到天花板的下一步就往下走：竖直速度清零了，不会"贴"在天花板上。
        let peak = heights.windows(2).position(|w| w[1] <= w[0]).unwrap();
        assert!(
            heights[peak + 1] < heights[peak] - 0.001,
            "stuck at the ceiling: {heights:?}"
        );
        assert!(p.on_ground);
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
            let before = p.feet.y;
            p.step(&input(1.0, 0.0, 0.0), 90f32.to_radians(), DT, ledge);
            if p.feet.y < before - 1e-6 {
                first_drop = Some(before - p.feet.y);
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
        assert!(p.feet.y < 63.0);
    }

    // ---- 世界的规则 ----

    #[test]
    fn outside_the_world_is_solid_for_collision_except_above_the_sky() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        assert!(is_solid_for_collision(&world, IVec3::new(0, -1, 0)));
        assert!(!is_solid_for_collision(&world, IVec3::new(0, 128, 0)));
        assert!(is_solid_for_collision(&world, IVec3::new(1000, 64, 0))); // 没加载
        assert!(!is_solid_for_collision(&world, IVec3::new(0, 127, 0))); // 加载了，是空气
        assert!(is_solid_for_collision(&world, IVec3::new(0, DEEP, 0))); // 加载了，是石头
    }

    /// y = 0 那一层是世界里最低的方块，挖掉以后就是空气；再往下（y < 0）才一律是实心。
    #[test]
    fn a_block_dug_out_at_the_bottom_of_the_world_is_air_for_collision() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, 0, 0), Block::Air);
        assert!(!is_solid_for_collision(&world, IVec3::new(0, 0, 0)));
        assert!(is_solid_for_collision(&world, IVec3::new(0, -1, 0)));
    }

    #[test]
    fn the_player_spawns_on_the_highest_solid_block_and_stays_there() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        world.set_block(IVec3::new(0, 120, 0), Block::Planks);
        let spawn = spawn_point(&world).unwrap();
        assert_eq!(spawn, Vec3::new(0.5, 121.0, 0.5));
        let mut p = Player::new(spawn);
        for _ in 0..120 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert!((p.feet.y - 121.0).abs() <= SKIN + 1e-4);
        assert!(p.on_ground);
    }

    #[test]
    fn walking_waits_until_the_ground_around_the_player_is_loaded() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let far = Vec3::new(800.5, 100.0, 0.5);
        let mut p = Player::new(far);
        for _ in 0..30 {
            update(&mut p, &world, &input(1.0, 0.0, 0.0), 0.0, DT);
        }
        assert_eq!(p.feet, far);
    }

    /// 半径 1 的世界里，区块 (2, 0)（x ≥ 32）只有数据、没有网格：碰撞时它是一堵看不见的墙。
    /// 站在区块 (1, 0) 的东边上往 +X 走，要能走到墙跟前，而不是在最外一圈有网格的区块里卡住不动。
    #[test]
    fn walking_to_the_edge_of_the_loaded_area_stops_at_an_invisible_wall() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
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
            (p.feet.x - (32.0 - PLAYER_WIDTH / 2.0 - SKIN)).abs() < 1e-4,
            "x = {}",
            p.feet.x
        );
    }

    #[test]
    fn flying_is_not_paused_outside_the_loaded_area() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let mut p = Player::new(Vec3::new(800.5, 100.0, 0.5));
        toggle_mode(&mut p, &world);
        for _ in 0..30 {
            update(&mut p, &world, &input(0.0, 0.0, 1.0), 0.0, DT);
        }
        assert!(p.feet.y > 100.0);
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
        let world = World::generate(SEED, IVec2::ZERO, 1);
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
        assert!(p.on_ground);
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
        assert!(p.feet.y < 65.0, "walked off the ledge");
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
        p.feet = Vec3::new(5.5, 70.0, 0.5);
        p.toggle_mode(pillar);
        run(&mut p, 120, &STILL, 0.0, pillar);
        assert!(p.on_ground);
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
        assert_eq!((p.feet.x, p.feet.z), (0.5, 0.5));
        assert!(p.on_ground);
    }

    #[test]
    fn a_dead_player_cannot_switch_to_flying() {
        let mut p = Player::new(Vec3::new(0.5, 70.0, 0.5));
        p.health.damage(20);
        p.toggle_mode(ground);
        assert_eq!(p.mode(), Mode::Walk);
    }

    #[test]
    fn health_comes_back_after_a_fall() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let spawn = spawn_point(&world).unwrap();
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
    fn a_dead_player_respawns_on_the_spawn_column_three_seconds_later_with_full_health() {
        let world = World::generate(SEED, IVec2::ZERO, 1);
        let spawn = spawn_point(&world).unwrap();
        let mut p = Player::new(Vec3::new(8.5, 100.0, 8.5));
        p.health.damage(20);
        for _ in 0..170 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert!(p.health().is_dead());
        // 一步一步走到复活的那一步
        let mut steps = 0;
        while p.health().is_dead() && steps < 30 {
            update(&mut p, &world, &STILL, 0.0, DT);
            steps += 1;
        }
        assert_eq!(p.health().points(), 20);
        assert_eq!((p.feet.x, p.feet.z), (spawn.x, spawn.z));
        assert!((p.feet.y - spawn.y).abs() <= SKIN + 1e-4);
        // 瞬移不插值：复活的这一步，画面不会从死的地方 (8.5, 8.5) 滑过来
        assert!(p.interpolated_eye(0.0).distance(p.eye()) < 0.1);
    }

    #[test]
    fn respawning_on_ground_lower_than_the_death_spot_costs_no_fall_damage() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        let spawn = spawn_point(&world).unwrap();
        // 在 (5, 5) 竖一根比出生点高 20 格的木板柱，人站在柱顶上死掉
        let top = spawn.y as i32 + 20;
        for y in 0..top {
            world.set_block(IVec3::new(5, y, 5), Block::Planks);
        }
        let mut p = Player::new(Vec3::new(5.5, top as f32, 5.5));
        for _ in 0..10 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        p.health.damage(20);
        for _ in 0..300 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert_eq!(p.health().points(), 20);
    }

    #[test]
    fn respawning_waits_until_the_spawn_column_is_loaded() {
        // 什么区块都没有的世界：死在这里的人不会往下掉，物理一直暂停
        let empty = World::new(SEED);
        let mut p = Player::new(Vec3::new(800.5, 90.0, 0.5));
        p.health.damage(20);
        for _ in 0..200 {
            update(&mut p, &empty, &STILL, 0.0, DT);
        }
        assert_eq!(p.health().points(), 20);
        assert_eq!(p.feet, Vec3::new(0.5, 90.0, 0.5));
        let world = World::generate(SEED, IVec2::ZERO, 1);
        update(&mut p, &world, &STILL, 0.0, DT);
        assert!((p.feet.y - spawn_point(&world).unwrap().y).abs() <= SKIN + 1e-4);
    }

    #[test]
    fn a_dug_out_spawn_column_respawns_the_player_flying_instead_of_waiting_forever() {
        let mut world = World::generate(SEED, IVec2::ZERO, 1);
        // 出生点那一列从上到下全挖空，连 y = 0 都挖掉
        for y in 0..CHUNK_HEIGHT {
            world.set_block(IVec3::new(0, y, 0), Block::Air);
        }
        assert_eq!(spawn_point(&world), None);
        let mut p = Player::new(Vec3::new(8.5, 100.0, 8.5));
        p.health.damage(20);
        for _ in 0..240 {
            update(&mut p, &world, &STILL, 0.0, DT);
        }
        assert_eq!(p.health().points(), 20);
        assert_eq!(p.mode(), Mode::Fly);
        // 不再等了：按键又能动了
        let feet = p.feet;
        update(&mut p, &world, &input(0.0, 0.0, -1.0), 0.0, DT);
        assert_ne!(p.feet, feet);
    }
}
