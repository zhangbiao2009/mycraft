//! 玩家和怪物共用的身体物理：重力、碰撞、跳跃、击退。
//!
//! 玩家和怪物都是"一个会走、会跳、会被打飞的盒子"，只是盒子大小不同（玩家 0.6 × 1.8，
//! 泥巴人 0.7 × 1.6）。写成同一个 `Body`，重力、碰撞（按轴移动、子步、间隙，见 collision.rs）
//! 和击退就只有一份代码：玩家那边修过的坑（比如撞到天花板要把竖直速度清零），怪物自动也对。
//! 身体之间不互相推挤：怪物可以和玩家、和别的怪物重叠，碰撞只看方块。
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
//! ## 击退：指数衰减
//!
//! 被打的一方得到一个额外的水平速度 `knockback`，叠加在自己走路的速度上；竖直速度直接设成
//! 向上的值（像起跳一样）。击退速度每秒衰减成原来的 e⁻⁸：每一步乘 `exp(−8 · dt)`。
//!
//! ```text
//! 速度  6 ┤█
//!         ┤█▇
//!       3 ┤███▅
//!         ┤█████▃▂
//!       0 ┼─────────▁▁▁────→ 时间
//!         0     0.3 s（剩不到 1/10）
//! ```
//!
//! 为什么乘 `exp(−8 · dt)` 而不是"每步减掉一点"：一秒分成多少步，乘起来都是
//! `exp(−8 · dt)^(1/dt) = e⁻⁸`，结果和步长无关；每步乘一个固定的 0.9 就不行，
//! 步长一变（比如 120 Hz）衰减速度就跟着变。和重力一样，先更新速度（衰减），再用新速度移动。

use std::f32::consts::PI;

use glam::{BVec3, IVec2, IVec3, Vec3};

use crate::collision::{Aabb, move_and_collide};
use crate::world::World;
use crate::world::block::Block;
use crate::world::chunk::{CHUNK_HEIGHT, chunk_containing};

/// 重力加速度，单位：格/秒²。
pub const GRAVITY: f32 = 32.0;
/// 起跳时的竖直速度，单位：格/秒。
pub const JUMP_SPEED: f32 = 9.0;
/// 下落速度的上限，单位：格/秒。
pub const MAX_FALL_SPEED: f32 = 60.0;
/// 击退速度的衰减率：每秒衰减成原来的 e⁻⁸（0.3 秒后剩下不到 1/10）。
const KNOCKBACK_DECAY: f32 = 8.0;

/// 一个会走、会跳、会被击退的盒子。位置用脚底中心表示。
pub struct Body {
    feet: Vec3,
    /// 上一步物理开始时的脚底位置。渲染时在它和 `feet` 之间插值。
    previous_feet: Vec3,
    /// 竖直速度，单位：格/秒，向上为正。
    vertical_speed: f32,
    on_ground: bool,
    /// 击退带来的额外水平速度（y 总是 0），按指数衰减。
    knockback: Vec3,
    /// 一共走过（飞过）的水平距离（格）。四肢摆动的相位跟着它走（见 `limb_swing`）。
    walked: f32,
    half_width: f32,
    height: f32,
}

impl Body {
    /// 脚底在 `feet`、静止、还没着地（第一步物理会判断）的盒子，宽 `width`（x、z 一样）、高 `height`。
    pub fn new(feet: Vec3, width: f32, height: f32) -> Body {
        Body {
            feet,
            previous_feet: feet,
            vertical_speed: 0.0,
            on_ground: false,
            knockback: Vec3::ZERO,
            walked: 0.0,
            half_width: width / 2.0,
            height,
        }
    }

    pub fn feet(&self) -> Vec3 {
        self.feet
    }

    pub fn on_ground(&self) -> bool {
        self.on_ground
    }

    /// 不在地上、正往下落（竖直速度向下）。刚起跳往上升、站在地上都不算（M14b 跳劈）。
    pub fn falling(&self) -> bool {
        !self.on_ground && self.vertical_speed < 0.0
    }

    /// 脚底所在的区块。区块只按 x、z 分，y 是多少都一样（跳到 128 以上也行）。
    pub fn chunk(&self) -> IVec2 {
        chunk_containing(self.feet)
    }

    /// 现在的碰撞盒。
    pub fn aabb(&self) -> Aabb {
        self.aabb_at(self.feet)
    }

    /// 脚底在 `feet` 时的碰撞盒：x、z 方向以脚底为中心。
    pub fn aabb_at(&self, feet: Vec3) -> Aabb {
        let half = Vec3::new(self.half_width, 0.0, self.half_width);
        Aabb {
            min: feet - half,
            max: feet + half + Vec3::new(0.0, self.height, 0.0),
        }
    }

    /// 渲染用的脚底位置：在上一步和这一步之间按 `alpha`（0..1）插值。
    pub fn interpolated_feet(&self, alpha: f32) -> Vec3 {
        self.previous_feet.lerp(self.feet, alpha)
    }

    /// 这一步在水平方向走了多远（格）：这一步走完的位置 − 开始时（`begin_step`）的位置。
    /// 它几乎是 0 时就算站着，四肢不摆。
    pub fn horizontal_step(&self) -> f32 {
        (self.feet - self.previous_feet).with_y(0.0).length()
    }

    /// 一共走过（飞过）的水平距离（格）：被墙挡住、直直往下掉都不算。
    pub fn walked(&self) -> f32 {
        self.walked
    }

    /// 一步物理开始前调用：记下现在的位置，渲染时从这里插值到这一步走完的位置。
    /// 这一步什么也不做（比如脚下的区块没加载、暂停）时也要调用，画面才会停住不抖。
    pub fn begin_step(&mut self) {
        self.previous_feet = self.feet;
    }

    /// 行走一步：`velocity` 是想走的水平速度（格/秒，y 不用），`jump` 为真并且着地时起跳。
    /// 返回这一步哪些轴被方块挡住了（怪物看水平方向被挡住没有，决定下一步要不要跳）。
    pub fn walk(
        &mut self,
        velocity: Vec3,
        jump: bool,
        dt: f32,
        is_solid: impl Fn(IVec3) -> bool,
    ) -> BVec3 {
        if jump && self.on_ground {
            self.vertical_speed = JUMP_SPEED;
        }
        // 半隐式欧拉：先更新速度（重力、击退的衰减），再用新速度移动。
        self.vertical_speed = (self.vertical_speed - GRAVITY * dt).max(-MAX_FALL_SPEED);
        self.knockback *= (-KNOCKBACK_DECAY * dt).exp();
        let horizontal = velocity.with_y(0.0) + self.knockback;
        let moved = move_and_collide(
            self.aabb(),
            horizontal.with_y(self.vertical_speed) * dt,
            is_solid,
        );
        self.feet += moved.offset;
        self.walked += moved.offset.with_y(0.0).length();
        self.on_ground = moved.blocked.y && self.vertical_speed < 0.0;
        if moved.blocked.y {
            self.vertical_speed = 0.0;
        }
        moved.blocked
    }

    /// 飞行：直接挪 `displacement`，没有重力、没有碰撞。
    pub fn fly(&mut self, displacement: Vec3) {
        self.feet += displacement;
        self.walked += displacement.with_y(0.0).length();
    }

    /// 被打了：额外的水平速度 `push`（y 不用），竖直速度直接设成 `up`，离开地面。
    pub fn knock(&mut self, push: Vec3, up: f32) {
        self.knockback = push.with_y(0.0);
        self.vertical_speed = up;
        self.on_ground = false;
    }

    /// 瞬移到 `feet`：停下来（竖直速度和击退都清零、离地，下一步再判断落没落地），
    /// 画面不从旧位置插值过去。
    pub fn teleport(&mut self, feet: Vec3) {
        self.feet = feet;
        self.previous_feet = feet;
        self.vertical_speed = 0.0;
        self.on_ground = false;
        self.knockback = Vec3::ZERO;
    }
}

/// 碰撞时，世界坐标 `pos` 那一格算不算实心。
///
/// 世界外面的规则和射线拾取（`player::target`）正好相反：
/// - 碰撞时，y < 0 和没加载的区块都当**实心**：宁可走不过去，也不能掉出世界。
///   没加载的区块就像一堵看不见的墙，走到世界边上会被它挡住；
/// - 拾取时，它们都当**空气**：看不见的东西不该被选中、被挖掉。
///
/// y ≥ 128 两边都当空气：天上什么也没有，跳到最高处也不该撞到"天花板"。
pub fn is_solid_for_collision(world: &World, pos: IVec3) -> bool {
    if pos.y < 0 {
        return true;
    }
    if pos.y >= CHUNK_HEIGHT {
        return false;
    }
    world.block(pos).is_none_or(Block::is_solid)
}

/// 一步里水平移动超过这么多格才算"在走"（四肢摆不摆用它判断）。
const MOVING_EPSILON: f32 = 1e-4;
/// 走路时四肢最多摆多少（弧度）。
const MAX_SWING: f32 = 0.6;
/// 走多远（格）四肢摆半个周期（从往前摆到往后摆）。脚步声也按它响（见 `sound::footstep`）。
pub const SWING_STRIDE: f32 = 1.0;

/// 走路时四肢摆多少（弧度）：`walked` 是一共走过的水平距离，`step` 是这一步走了多远。
/// 摆动的相位跟着走过的距离走，所以走得快摆得也快；这一步没动（不到 0.0001 格，比如顶着墙走）
/// 就算站着，四肢是直的。怪物和玩家（第三人称）都用它，脚步声也跟着它（`SWING_STRIDE`）。
pub fn limb_swing(walked: f32, step: f32) -> f32 {
    if step > MOVING_EPSILON {
        MAX_SWING * (walked * PI / SWING_STRIDE).sin()
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limbs_hold_still_when_the_step_did_not_move() {
        assert_eq!(limb_swing(0.5, 0.0), 0.0);
        assert_eq!(limb_swing(0.5, 1e-5), 0.0);
    }

    #[test]
    fn limbs_swing_with_the_distance_walked() {
        assert!((limb_swing(0.5, 0.07) - MAX_SWING).abs() < 1e-5);
        assert!(limb_swing(1.0, 0.07).abs() < 1e-5);
    }

    const DT: f32 = crate::timestep::PHYSICS_DT;

    /// 地面顶面在 y = 64。
    fn ground(p: IVec3) -> bool {
        p.y <= 63
    }

    /// 站在地面上的一个身体（先走几步，让它落地）。
    fn standing(x: f32) -> Body {
        let mut body = Body::new(Vec3::new(x, 64.0, 0.5), 0.6, 1.8);
        for _ in 0..5 {
            body.walk(Vec3::ZERO, false, DT, ground);
        }
        assert!(body.on_ground());
        body
    }

    #[test]
    fn walking_adds_up_the_horizontal_distance() {
        let mut body = standing(0.5);
        assert_eq!(body.walked(), 0.0);
        for _ in 0..60 {
            body.walk(Vec3::new(3.0, 0.0, 4.0), false, DT, ground);
        }
        // 1 秒、5 格/秒。
        assert!((body.walked() - 5.0).abs() < 1e-3, "{}", body.walked());
    }

    #[test]
    fn falling_and_walking_into_a_wall_walk_nowhere() {
        let mut body = Body::new(Vec3::new(0.5, 70.0, 0.5), 0.6, 1.8);
        for _ in 0..60 {
            // x = 1 那一列是墙：往 +X 走一点就被挡住。
            body.walk(Vec3::X * 3.0, false, DT, |p| ground(p) || p.x == 1);
        }
        let blocked = body.walked();
        assert!(blocked < 0.3, "{blocked}");
        for _ in 0..30 {
            body.walk(Vec3::X * 3.0, false, DT, |p| ground(p) || p.x == 1);
        }
        assert_eq!(body.walked(), blocked);
    }

    #[test]
    fn flying_adds_up_only_the_horizontal_part() {
        let mut body = Body::new(Vec3::ZERO, 0.6, 1.8);
        body.fly(Vec3::new(3.0, 7.0, -4.0));
        assert_eq!(body.walked(), 5.0);
    }

    #[test]
    fn knockback_fades_below_a_tenth_within_0_3_seconds() {
        let mut body = standing(0.5);
        body.knock(Vec3::X * 6.0, 0.0);
        let mut steps = Vec::new();
        for _ in 0..120 {
            let before = body.feet().x;
            body.walk(Vec3::ZERO, false, DT, ground);
            steps.push(body.feet().x - before);
        }
        assert!(steps[18] < steps[0] / 10.0, "{} vs {}", steps[18], steps[0]);
        let total = body.feet().x - 0.5;
        assert!((0.6..0.8).contains(&total), "total {total}");
    }

    #[test]
    fn knockback_adds_to_walking() {
        let mut body = standing(0.5);
        body.knock(Vec3::X * 6.0, 0.0);
        let before = body.feet();
        body.walk(Vec3::Z * 3.0, false, DT, ground);
        assert!(body.feet().x > before.x);
        assert!(body.feet().z > before.z);
    }

    #[test]
    fn a_knock_sets_the_vertical_speed_and_lifts_off_the_ground() {
        let mut body = standing(0.5);
        body.knock(Vec3::ZERO, 5.0);
        for _ in 0..6 {
            body.walk(Vec3::ZERO, false, DT, ground);
        }
        assert!(body.feet().y > 64.2, "y {}", body.feet().y);
        assert!(!body.on_ground());
    }

    #[test]
    fn teleport_cancels_knockback() {
        let mut body = standing(0.5);
        body.knock(Vec3::X * 6.0, 5.0);
        body.teleport(Vec3::new(10.5, 64.0, 0.5));
        for _ in 0..30 {
            body.walk(Vec3::ZERO, false, DT, ground);
        }
        assert_eq!(body.feet().x, 10.5);
        assert!(body.on_ground());
    }

    #[test]
    fn a_blocked_walk_reports_the_blocked_axis() {
        let wall = |p: IVec3| p.x >= 2 || p.y <= 63;
        let mut body = Body::new(Vec3::new(1.5, 64.0, 0.5), 0.7, 1.6);
        let mut blocked = BVec3::FALSE;
        for _ in 0..10 {
            blocked = body.walk(Vec3::X * 4.0, false, DT, wall);
        }
        assert!(blocked.x);
        assert!(body.feet().x <= 2.0 - 0.35);
    }
}
