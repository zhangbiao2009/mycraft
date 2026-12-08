//! 怪物：一个泥巴人怎么动、怎么打人；所有怪物怎么生成、消失。
//!
//! 每个物理步，每个怪物先决定"想往哪走"，再交给和玩家共用的身体（`Body`，见 body.rs）去走：
//! 重力、碰撞、跳跃、击退都和玩家一样。
//!
//! ## 追还是不追：两个距离
//!
//! 玩家活着、在行走、并且在 20 格以内时开始追；追的时候玩家要跑到 28 格以外才算跟丢。
//! 如果开始和放弃用同一个距离（比如都是 20），玩家正好站在 20 格附近时，
//! 怪物会一步追、一步不追，来回抖。中间留 8 格的"缓冲"，状态就稳定了：
//!
//! ```text
//!  距离   0 ──────────── 20 ─────── 28 ──────→
//!  没在追   开始追      │  继续不追  │ 继续不追
//!  正在追   继续追      │  继续追    │ 跟丢了
//! ```
//!
//! ## 游荡
//!
//! 不追的时候每隔 3–6 秒（随机）做一次决定：一半概率站着不动，一半朝随机方向以 1.2 格/秒走。
//! 随机数来自 `Rng`（见 rng.rs）：怪物只在主线程上一个一个地更新，按顺序取数就行。
//!
//! ## 被挡住就跳
//!
//! 每一步走完，看水平方向有没有被方块挡住；被挡住了，下一步（着地时）就起跳。
//! 一格高的台阶跳得上去（起跳能跳 1.19 格，见 body.rs）；两格高的墙会一直跳，这可以接受。
//!
//! ## 贴身攻击
//!
//! 泥巴人的碰撞盒向四周扩大 0.3 格，和玩家的碰撞盒重叠就算贴身，打一下后冷却 1 秒。
//! 打中以后玩家怎么掉血、被往哪推，由 `Mobs` 交给 `Player::hurt`。
//!
//! ## 生成和消失（`Mobs`）
//!
//! 怪物开着时每 3 秒试一次：不到 6 个，就在玩家周围水平 20–36 格的随机一列找生成点。
//! 那一列要有网格、最高的方块要是天然的地面（草、土、沙子、石头），不然这一次就不生成。
//! 离玩家水平超过 80 格、或者所在的区块卸载了（没有网格）的怪物直接移除。
//!
//! 玩家复活时，移除复活点 16 格以内的怪物，免得一复活就被围住。
//! "复活"这件事发生在 `player::update` 里面，`Mobs` 看不到，所以每一步记下玩家是不是死着：
//! 上一步还死着、这一步活了，就是刚复活。
//!
//! ## 挨剑（`Mobs::swing`）
//!
//! 从眼睛沿视线射一条射线，和每个没在倒下的怪物的碰撞盒求交（见 combat.rs），
//! 取 `reach` 以内最近的那个：扣 5 点血、变红 0.3 秒、沿视线的水平方向击退。
//! 泥巴人 20 点血，4 下砍死。砍死的那一下击杀数加 1，然后它向自己的左边倒下（0.5 秒转 90°，
//! 一直是红的），倒完就移除。倒下的时候不追、不打、不再受伤，射线也直接穿过它
//! （不挡住后面的活怪物；只对着它时这一下什么也不做，不挖它身后的方块）；
//! 但还受重力，致命一击的击退也照常衰减，所以会被推着倒下。

pub mod model;

use std::f32::consts::{PI, TAU};

use glam::{IVec3, Vec3};

use crate::body::{Body, is_solid_for_collision};
use crate::camera::heading;
use crate::collision::Aabb;
use crate::combat::{Sword, ray_aabb};
use crate::player::Player;
use crate::rng::Rng;
use crate::world::World;
use crate::world::block::Block;
use model::{EntityVertex, MAX_VERTICES_PER_MOB, Pose};

/// 同时最多有几个怪物。
const MAX_MOBS: usize = 6;
/// 追击速度（格/秒）：比玩家走路（4.3）慢，跑得掉。
const CHASE_SPEED: f32 = 3.0;
/// 游荡时走路的速度（格/秒）。
const WANDER_SPEED: f32 = 1.2;
/// 玩家在这个水平距离以内时开始追。
const CHASE_START: f32 = 20.0;
/// 追击中玩家离开这个水平距离以外就跟丢了。
const CHASE_LOSE: f32 = 28.0;
/// 游荡时每次决定管多久（秒）：在这两个数之间随机。
const WANDER_MIN: f32 = 3.0;
const WANDER_MAX: f32 = 6.0;
/// 碰撞盒向四周扩大多少以后碰到玩家，就算贴身。
const REACH_MARGIN: f32 = 0.3;
/// 打一下以后隔多久（秒）才能再打。
const ATTACK_COOLDOWN: f32 = 1.0;
/// 泥巴人碰撞盒的宽和高、生命值。
const MUDLING_WIDTH: f32 = 0.7;
const MUDLING_HEIGHT: f32 = 1.6;
const MUDLING_HEALTH: u32 = 20;
/// 一步里水平移动超过这么多格才算"在走"（四肢摆不摆用它判断）。
const MOVING_EPSILON: f32 = 1e-4;
/// 走路时四肢最多摆多少（弧度）。
const MAX_SWING: f32 = 0.6;
/// 走多远（格）四肢摆半个周期（从往前摆到往后摆）。
const SWING_STRIDE: f32 = 1.0;

/// 每隔多久（秒）试一次生成。
const SPAWN_INTERVAL: f32 = 3.0;
/// 生成点离玩家的水平距离范围（格）：太近会凭空出现在眼前，太远还没走过来就被移除了。
const SPAWN_MIN: f32 = 20.0;
const SPAWN_MAX: f32 = 36.0;
/// 离玩家水平超过这么远（格）就移除。
const DESPAWN_DISTANCE: f32 = 80.0;
/// 玩家复活时，复活点这么近（格）以内的怪物移除。
const RESPAWN_CLEAR: f32 = 16.0;
/// 泥巴人打一下：伤害、水平击退速度、向上的速度（格/秒）。
const HIT_DAMAGE: u32 = 2;
const HIT_PUSH: f32 = 6.0;
const HIT_UP: f32 = 5.0;

/// 剑砍一下：伤害、水平击退速度、向上的速度（格/秒）。
const SWORD_DAMAGE: u32 = 5;
const STRIKE_PUSH: f32 = 8.0;
const STRIKE_UP: f32 = 5.0;
/// 被砍中以后身体红多久（秒）。
const RED_TIME: f32 = 0.3;
/// 死了以后倒下要多久（秒），倒完就移除。
const FALL_TIME: f32 = 0.5;

/// 怪物的种类。M9b 只有泥巴人，M9d 再加火药桶。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobKind {
    Mudling,
}

/// 挥一下剑的结果（见 `Mobs::swing`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swing {
    /// 没对着怪物：调用方照常挖方块。
    Miss,
    /// 对着怪物，但剑还在冷却：只挥剑，不扣血，也不挖它身后的方块。
    Cooldown,
    /// 只对着正在倒下的怪物：它不再受伤，但还在眼前，也不挖它身后的方块。
    Falling,
    /// 砍中了，怪物还剩 `health` 点血（0 就是砍死了）。
    Hit { health: u32 },
}

/// 怪物现在在干什么。
enum Behavior {
    /// 直线朝玩家走（不寻路）。
    Chase,
    /// 游荡：这次决定还剩 `left` 秒，这段时间按 `velocity` 走（站着时是 0）。
    Wander { left: f32, velocity: Vec3 },
}

impl Behavior {
    /// 游荡、这次决定还剩 0 秒：下一步马上重新做决定。
    const DECIDE_NOW: Behavior = Behavior::Wander {
        left: 0.0,
        velocity: Vec3::ZERO,
    };
}

/// 一个怪物。
struct Mob {
    kind: MobKind,
    body: Body,
    /// 面朝的方向，和相机同一个约定：`camera::heading(yaw)` 是前方。
    yaw: f32,
    /// 一共走过的水平距离。四肢摆动的相位跟着它走（见 model.rs）。
    walked: f32,
    behavior: Behavior,
    /// 上一步想往前走却被方块挡住了：这一步着地时起跳。
    bumped: bool,
    /// 攻击还要冷却多久（秒）。
    cooldown: f32,
    /// 还剩多少点血。
    health: u32,
    /// 被砍中以后还要红多久（秒）。
    red_left: f32,
    /// 死了以后倒下了多久（秒）；活着时是 `None`。
    dying: Option<f32>,
}

impl Mob {
    /// 脚底在 `feet` 的新怪物。一开始是"游荡、这次决定还剩 0 秒"，第一步就会做决定。
    fn new(kind: MobKind, feet: Vec3) -> Mob {
        let (width, height, health) = match kind {
            MobKind::Mudling => (MUDLING_WIDTH, MUDLING_HEIGHT, MUDLING_HEALTH),
        };
        Mob {
            kind,
            body: Body::new(feet, width, height),
            yaw: 0.0,
            walked: 0.0,
            behavior: Behavior::DECIDE_NOW,
            bumped: false,
            cooldown: 0.0,
            health,
            red_left: 0.0,
            dying: None,
        }
    }

    fn feet(&self) -> Vec3 {
        self.body.feet()
    }

    fn is_chasing(&self) -> bool {
        matches!(self.behavior, Behavior::Chase)
    }

    /// 倒完了，该移除了。
    fn fallen(&self) -> bool {
        self.dying.is_some_and(|time| time >= FALL_TIME)
    }

    /// 被剑砍中（视线方向 `look`）：扣血、变红、沿视线的水平方向击退，血到 0 就开始倒下。
    /// 返回还剩多少血。
    fn strike(&mut self, look: Vec3) -> u32 {
        self.health = self.health.saturating_sub(SWORD_DAMAGE);
        self.red_left = RED_TIME;
        // 正对着上下看时没有水平方向：只往上弹，不会算出 NaN。
        self.body.knock(
            horizontal(look).normalize_or_zero() * STRIKE_PUSH,
            STRIKE_UP,
        );
        if self.health == 0 {
            self.dying = Some(0.0);
        }
        self.health
    }

    /// 画这个怪物用的姿势：位置在上一步和这一步之间按 `alpha`（0..1）插值，画面才平滑。
    /// 四肢摆动的相位跟着走过的距离走，所以走得快摆得也快，站着时四肢是直的。
    fn pose(&self, alpha: f32) -> Pose {
        // 这一步没动（水平移动不到 0.0001 格）就算站着。
        let moving = horizontal(self.body.step_displacement()).length() > MOVING_EPSILON;
        let swing = if moving {
            MAX_SWING * (self.walked * PI / SWING_STRIDE).sin()
        } else {
            0.0
        };
        // 倒下的时候一直是红的，四肢不摆（就算被击退推着滑）。
        let (red, fall, swing) = match self.dying {
            Some(time) => (true, (time / FALL_TIME).min(1.0), 0.0),
            None => (self.red_left > 0.0, 0.0, swing),
        };
        Pose {
            kind: self.kind,
            feet: self.body.interpolated_feet(alpha),
            yaw: self.yaw,
            swing,
            red,
            fall,
        }
    }

    /// 走一个物理步。`target` 是可以追、可以打的玩家的碰撞盒：玩家死了或者在飞时是 `None`。
    /// 返回这一步要不要打玩家（贴身并且冷却好了）。
    fn step(
        &mut self,
        target: Option<&Aabb>,
        rng: &mut Rng,
        dt: f32,
        is_solid: impl Fn(IVec3) -> bool,
    ) -> bool {
        // 先记下现在的位置：渲染时从这里插值到这一步走完的位置（见 `pose`）。
        self.body.begin_step();
        // 倒下的时候自己不走、不打，只受重力和击退。
        if let Some(time) = &mut self.dying {
            *time += dt;
            self.body.walk(Vec3::ZERO, false, dt, is_solid);
            return false;
        }
        self.red_left = (self.red_left - dt).max(0.0);
        // 怪物指向玩家的水平向量。
        let to_player = target.map(|player| horizontal(feet_of(player) - self.body.feet()));
        // 已经够得着玩家了（见 `touches`）：追的时候就站住打，不往玩家身体里钻。
        let in_reach = target.is_some_and(|player| touches(&self.body.aabb(), player));
        let velocity = self.decide(to_player, in_reach, rng, dt);
        // 追的时候面朝玩家（站住打人时也是），溜达时面朝移动的方向；
        // 方向是 0（站着不动、或者正好站在玩家的位置上）时保持原来的朝向。
        // heading(yaw) = (sin, 0, −cos)，所以 yaw = atan2(x, −z)。
        let facing = match to_player {
            Some(to_player) if self.is_chasing() => to_player,
            _ => velocity,
        };
        if facing != Vec3::ZERO {
            self.yaw = facing.x.atan2(-facing.z);
        }

        let blocked = self.body.walk(velocity, self.bumped, dt, is_solid);
        self.walked += horizontal(self.body.step_displacement()).length();
        self.bumped = (blocked.x || blocked.z) && velocity != Vec3::ZERO;

        self.cooldown = (self.cooldown - dt).max(0.0);
        match target {
            Some(player) if self.cooldown <= 0.0 && touches(&self.body.aabb(), player) => {
                self.cooldown = ATTACK_COOLDOWN;
                true
            }
            _ => false,
        }
    }

    /// 更新追击 / 游荡的状态（见模块注释），返回这一步想走的水平速度。
    /// `in_reach`：已经贴身、够得着玩家了。
    fn decide(&mut self, to_player: Option<Vec3>, in_reach: bool, rng: &mut Rng, dt: f32) -> Vec3 {
        let range = if self.is_chasing() {
            CHASE_LOSE
        } else {
            CHASE_START
        };
        match to_player {
            Some(to_player) if to_player.length() <= range => {
                self.behavior = Behavior::Chase;
                // 贴身了就站住。要是一直往玩家的中心走，每步 0.05 格，会走过头、掉头、又走过头，
                // 在玩家身体中间来回抖：脸一会儿朝这边一会儿朝那边，打人往哪推也成了随机的。
                if in_reach {
                    return Vec3::ZERO;
                }
                // 正好站在玩家的位置上时方向是 0：原地不动，不会算出 NaN。
                return to_player.normalize_or_zero() * CHASE_SPEED;
            }
            // 刚跟丢：马上重新做一次游荡的决定。
            _ if self.is_chasing() => self.behavior = Behavior::DECIDE_NOW,
            _ => {}
        }
        let Behavior::Wander { left, velocity } = &mut self.behavior else {
            unreachable!("not chasing means wandering");
        };
        if *left <= 0.0 {
            *left = rng.range(WANDER_MIN, WANDER_MAX);
            *velocity = if rng.next_f32() < 0.5 {
                Vec3::ZERO
            } else {
                heading(rng.range(0.0, TAU)) * WANDER_SPEED
            };
        }
        *left -= dt;
        *velocity
    }
}

/// 怪物的碰撞盒（`mob`）向四周扩大 0.3 格以后和玩家的碰撞盒重叠：够得着，算贴身。
fn touches(mob: &Aabb, player: &Aabb) -> bool {
    mob.expand(REACH_MARGIN).intersects(player)
}

/// 去掉竖直分量。
fn horizontal(v: Vec3) -> Vec3 {
    v.with_y(0.0)
}

/// 碰撞盒的脚底中心。
fn feet_of(aabb: &Aabb) -> Vec3 {
    let center = (aabb.min + aabb.max) / 2.0;
    center.with_y(aabb.min.y)
}

/// 所有怪物，和生成它们要用的东西。
pub struct Mobs {
    list: Vec<Mob>,
    /// 怪物只在主线程上一个一个地更新，一个随机数生成器按顺序取数就行。
    rng: Rng,
    /// F5：关掉时没有怪物，也不生成。
    enabled: bool,
    /// 离上一次试着生成过了多久（秒）。
    spawn_timer: f32,
    /// 上一步结束时玩家是不是死着（见模块注释"生成和消失"）。
    player_was_dead: bool,
    /// 一共砍死了几个。
    kills: u32,
}

impl Mobs {
    /// 没有怪物、开着。
    pub fn new(seed: u64) -> Mobs {
        Mobs {
            list: Vec::new(),
            rng: Rng::new(seed),
            enabled: true,
            spawn_timer: 0.0,
            player_was_dead: false,
            kills: 0,
        }
    }

    pub fn kills(&self) -> u32 {
        self.kills
    }

    /// 从眼睛 `eye` 沿视线 `look` 挥一下剑：`reach` 以内最近的、没在倒下的怪物挨砍（见模块注释）。
    /// `sword` 还在冷却时对着怪物也不扣血；砍中了才开始冷却（挥空、挖方块都不算）。
    pub fn swing(&mut self, eye: Vec3, look: Vec3, reach: f32, sword: &mut Sword) -> Swing {
        // 射线从眼睛到这个怪物的碰撞盒有多远；在 reach 以外就算没对着。
        let distance = |mob: &Mob| ray_aabb(eye, look, &mob.body.aabb()).filter(|&d| d <= reach);
        let nearest = self
            .list
            .iter_mut()
            .filter(|mob| mob.dying.is_none())
            .filter_map(|mob| Some((distance(mob)?, mob)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, mob)) = nearest else {
            // 射线穿过倒下的怪物（不挡住后面的活怪物）；可要是只对着倒下的怪物，
            // 它还在眼前，这一下不能当成"没对着怪物"去挖它身后的方块。
            return if self.list.iter().any(|mob| distance(mob).is_some()) {
                Swing::Falling
            } else {
                Swing::Miss
            };
        };
        if !sword.ready() {
            return Swing::Cooldown;
        }
        sword.struck();
        let health = mob.strike(look);
        if health == 0 {
            self.kills += 1;
        }
        Swing::Hit { health }
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 开 ↔ 关。关掉时移除所有怪物。
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if !self.enabled {
            self.list.clear();
        }
    }

    /// 所有怪物拼成的一个顶点数组（世界坐标），一次 draw call 画完。`alpha` 见 `Mob::pose`。
    pub fn vertices(&self, alpha: f32) -> Vec<EntityVertex> {
        let mut out = Vec::with_capacity(self.list.len() * MAX_VERTICES_PER_MOB);
        for mob in &self.list {
            model::mob_vertices(&mob.pose(alpha), &mut out);
        }
        out
    }

    /// 走一个物理步：在 `player::update` 之后调用（要看到玩家这一步有没有复活）。
    pub fn update(&mut self, world: &World, player: &mut Player, dt: f32) {
        let player_feet = player.feet();
        let dead = player.health().is_dead();
        let near_player =
            |mob: &Mob, distance: f32| horizontal(mob.feet() - player_feet).length() <= distance;

        if self.player_was_dead && !dead {
            self.list.retain(|mob| !near_player(mob, RESPAWN_CLEAR));
        }

        if self.enabled {
            self.spawn_timer += dt;
            if self.spawn_timer >= SPAWN_INTERVAL {
                self.spawn_timer -= SPAWN_INTERVAL;
                if self.list.len() < MAX_MOBS
                    && let Some(feet) = spawn_spot(world, player_feet, &mut self.rng)
                {
                    self.list.push(Mob::new(MobKind::Mudling, feet));
                }
            }
        }

        // 死了或者在飞（相当于创造模式）：不追、不打（见 `Player::vulnerable`）。
        let target = player.vulnerable().then(|| player.aabb());
        for mob in &mut self.list {
            let hits = mob.step(target.as_ref(), &mut self.rng, dt, |pos| {
                is_solid_for_collision(world, pos)
            });
            if hits {
                // 从怪物指向玩家；正好站在同一点上时没有方向，就往怪物面朝的方向推。
                let away = horizontal(player_feet - mob.feet()).normalize_or(heading(mob.yaw));
                player.hurt(HIT_DAMAGE, away * HIT_PUSH, HIT_UP);
            }
        }

        self.list.retain(|mob| {
            !mob.fallen() && near_player(mob, DESPAWN_DISTANCE) && world.is_meshed(mob.body.chunk())
        });
        self.player_was_dead = player.health().is_dead();
    }
}

/// 在 `around` 周围水平 20–36 格的随机一列找生成点（见 `spawn_feet`）。
fn spawn_spot(world: &World, around: Vec3, rng: &mut Rng) -> Option<Vec3> {
    let angle = rng.range(0.0, TAU);
    let distance = rng.range(SPAWN_MIN, SPAWN_MAX);
    let spot = around + heading(angle) * distance;
    spawn_feet(world, spot.x.floor() as i32, spot.z.floor() as i32)
}

/// 在 (x, z) 这一列生成时怪物的脚底：站在最高的方块上，在这一列的中心。
/// 这一列没有网格、或者最高的方块不是天然的地面（树、玩家盖的木板）时返回 `None`。
/// （区块没有网格时 `World::block` 把它当作没加载，`highest_solid` 就是 `None`。）
///
/// 不用再检查"身体放不放得下"：最高的方块上面全是空气，
/// 而身体比一格窄、站在这一列的中心，碰不到旁边的列，所以一定放得下。
fn spawn_feet(world: &World, x: i32, z: i32) -> Option<Vec3> {
    let y = world.highest_solid(x, z)?;
    let natural = matches!(
        world.block(IVec3::new(x, y, z)),
        Some(Block::Grass | Block::Dirt | Block::Sand | Block::Stone)
    );
    natural.then(|| Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{SWORD_REACH, sword_reach};
    use crate::player::{MoveInput, spawn_point};
    use glam::IVec2;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    const DT: f32 = crate::timestep::PHYSICS_DT;

    /// 地面顶面在 y = 64。
    fn ground(p: IVec3) -> bool {
        p.y <= 63
    }

    fn mudling_at(x: f32, z: f32) -> Mob {
        Mob::new(MobKind::Mudling, Vec3::new(x, 64.0, z))
    }

    /// 脚底在 (x, 64, z) 的玩家的碰撞盒。
    fn player_at(x: f32, z: f32) -> Aabb {
        Player::new(Vec3::new(x, 64.0, z)).aabb()
    }

    #[test]
    fn a_mudling_chases_a_player_within_20_blocks_at_3_blocks_per_second() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = player_at(15.5, 0.5);
        for _ in 0..60 {
            mob.step(Some(&player), &mut rng, DT, ground);
        }
        assert!(mob.is_chasing());
        assert!((mob.feet().x - 3.5).abs() < 0.1, "x {}", mob.feet().x);
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn a_chasing_mudling_stops_within_reach_and_keeps_facing_the_player() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player_feet = Vec3::new(5.5, 64.0, 0.5);
        let player = Player::new(player_feet).aabb();
        for i in 0..180 {
            mob.step(Some(&player), &mut rng, DT, ground);
            let distance = horizontal(player_feet - mob.feet()).length();
            // 两个身体的半宽加起来是 0.35 + 0.3 = 0.65：不能钻进玩家的身体里。
            assert!(distance >= 0.65, "step {i}: {distance}");
            // 走到了（3 格/秒走 4 格多，1.5 秒内）以后一直面朝 +X（yaw = π/2）。
            if i >= 90 {
                assert!(
                    (mob.yaw - FRAC_PI_2).abs() < 0.1,
                    "step {i}: yaw {}",
                    mob.yaw
                );
            }
        }
    }

    #[test]
    fn a_player_21_blocks_away_is_not_noticed() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(Some(&player_at(21.5, 0.5)), &mut rng, DT, ground);
        assert!(!mob.is_chasing());
    }

    #[test]
    fn a_chase_continues_to_28_blocks_and_is_lost_beyond() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(Some(&player_at(15.5, 0.5)), &mut rng, DT, ground);
        assert!(mob.is_chasing());
        let x = mob.feet().x;
        mob.step(Some(&player_at(x + 27.5, 0.5)), &mut rng, DT, ground);
        assert!(mob.is_chasing());
        let x = mob.feet().x;
        mob.step(Some(&player_at(x + 28.6, 0.5)), &mut rng, DT, ground);
        assert!(!mob.is_chasing());
    }

    #[test]
    fn without_a_target_the_chase_stops_at_once() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(Some(&player_at(10.5, 0.5)), &mut rng, DT, ground);
        assert!(mob.is_chasing());
        mob.step(None, &mut rng, DT, ground);
        assert!(!mob.is_chasing());
    }

    #[test]
    fn wandering_is_standing_or_walking_at_1_2_and_each_choice_lasts_3_to_6_seconds() {
        let (mut stood, mut walked) = (false, false);
        for seed in 1..=20 {
            let mut rng = Rng::new(seed);
            let mut mob = mudling_at(0.5, 0.5);
            // 每一步的水平位移，连续相同的算一段
            let mut runs: Vec<(Vec3, usize)> = Vec::new();
            for _ in 0..(40.0 / DT) as usize {
                let before = mob.feet();
                mob.step(None, &mut rng, DT, ground);
                let offset = horizontal(mob.feet() - before);
                let speed = offset.length() / DT;
                assert!(
                    speed < 1e-3 || (speed - 1.2).abs() < 0.01,
                    "seed {seed}: speed {speed}"
                );
                stood |= speed < 1e-3;
                walked |= speed > 1.0;
                match runs.last_mut() {
                    Some((last, count)) if last.distance(offset) < 1e-4 => *count += 1,
                    _ => runs.push((offset, 1)),
                }
            }
            runs.pop(); // 最后一段被 40 秒截断了
            for (_, count) in &runs {
                assert!(
                    *count >= 179,
                    "seed {seed}: a choice lasted only {count} steps"
                );
            }
        }
        assert!(stood && walked);
    }

    #[test]
    fn a_blocked_mudling_jumps_onto_a_one_block_step() {
        let step_up = |p: IVec3| p.y <= 63 || (p.x >= 3 && p.y <= 64);
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = Player::new(Vec3::new(10.5, 65.0, 0.5)).aabb();
        for _ in 0..180 {
            mob.step(Some(&player), &mut rng, DT, step_up);
        }
        assert!(mob.feet().x > 3.5, "x {}", mob.feet().x);
        assert!((mob.feet().y - 65.0).abs() < 0.01, "y {}", mob.feet().y);
    }

    #[test]
    fn touching_means_the_box_grown_by_0_3_overlaps_the_player() {
        let mob = mudling_at(0.0, 0.5);
        assert!(touches(&mob.body.aabb(), &player_at(0.94, 0.5)));
        assert!(!touches(&mob.body.aabb(), &player_at(0.96, 0.5)));
    }

    #[test]
    fn a_mudling_next_to_the_player_attacks_once_a_second() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = player_at(1.4, 0.5);
        let attacks: Vec<usize> = (1..=150)
            .filter(|_| mob.step(Some(&player), &mut rng, DT, ground))
            .collect();
        assert_eq!(attacks.len(), 3, "{attacks:?}");
        assert_eq!(attacks[0], 1);
        for pair in attacks.windows(2) {
            assert!((60..=61).contains(&(pair[1] - pair[0])), "{attacks:?}");
        }
    }

    #[test]
    fn a_mudling_standing_exactly_on_the_player_stays_finite() {
        let mut rng = Rng::new(1);
        let mut mob = mudling_at(0.5, 0.5);
        let player = player_at(0.5, 0.5);
        for _ in 0..60 {
            mob.step(Some(&player), &mut rng, DT, ground);
        }
        assert!(mob.feet().is_finite());
        assert!(mob.yaw.is_finite());
    }

    #[test]
    fn a_mudling_has_a_0_7_by_1_6_body() {
        let mob = mudling_at(0.5, 0.5);
        let aabb = mob.body.aabb();
        assert!((aabb.max - aabb.min - Vec3::new(0.7, 1.6, 0.7)).length() < 1e-5);
    }

    #[test]
    fn a_standing_mudling_has_straight_limbs() {
        let mut mob = mudling_at(0.5, 0.5);
        mob.walked = 1.23;
        mob.behavior = Behavior::Wander {
            left: 5.0,
            velocity: Vec3::ZERO,
        };
        mob.step(None, &mut Rng::new(1), DT, ground);
        assert_eq!(mob.pose(1.0).swing, 0.0);
        // 走着的时候按走过的距离摆：这一步以 1.2 格/秒走了 0.02 格，一共 1.25 格，
        // 摆到 0.6 × sin(1.25π) = −0.6 × sin(π/4)。
        mob.behavior = Behavior::Wander {
            left: 5.0,
            velocity: Vec3::X * 1.2,
        };
        mob.step(None, &mut Rng::new(1), DT, ground);
        assert!((mob.pose(1.0).swing + 0.6 * FRAC_PI_4.sin()).abs() < 1e-3);
    }

    #[test]
    fn an_unhurt_mudling_is_neither_red_nor_fallen() {
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(None, &mut Rng::new(1), DT, ground);
        let pose = mob.pose(1.0);
        assert!(!pose.red);
        assert_eq!(pose.fall, 0.0);
    }

    // ---- 挨剑（Mobs::swing）----

    /// 挥剑的眼睛：地面 64 上方 0.8 格，正好对着泥巴人的身体（64..65.6），
    /// 也不在方块 y = 64..65 的边界上。
    const EYE: Vec3 = Vec3::new(0.5, 64.8, 0.5);

    fn mobs_with(list: Vec<Mob>) -> Mobs {
        let mut mobs = Mobs::new(1);
        mobs.list = list;
        mobs
    }

    /// 从 `EYE` 沿 −Z 平视，用一把冷却好了的剑挥一下。
    fn swing_at(mobs: &mut Mobs, reach: f32) -> Swing {
        mobs.swing(EYE, Vec3::NEG_Z, reach, &mut Sword::default())
    }

    #[test]
    fn four_sword_hits_kill_a_mudling() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let hits: Vec<Swing> = (0..4).map(|_| swing_at(&mut mobs, SWORD_REACH)).collect();
        assert_eq!(hits, [15, 10, 5, 0].map(|health| Swing::Hit { health }));
        assert_eq!(mobs.kills(), 1);
    }

    #[test]
    fn a_struck_mudling_turns_red_for_0_3_s_and_is_pushed_along_the_view() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        // 往下 45° 看：击退只用视线的水平方向（−Z）。
        let look = Vec3::new(0.0, -1.0, -1.0).normalize();
        assert_eq!(
            mobs.swing(
                Vec3::new(0.5, 66.5, 1.0),
                look,
                SWORD_REACH,
                &mut Sword::default()
            ),
            Swing::Hit { health: 15 }
        );
        let mob = &mut mobs.list[0];
        assert!(mob.pose(1.0).red);
        let mut rng = Rng::new(1);
        let before = mob.feet();
        mob.step(None, &mut rng, DT, ground);
        let moved = mob.feet() - before;
        assert!(moved.z < -0.05, "{moved}");
        assert!(moved.y > 0.0, "{moved}");
        // 游荡一步最多走 0.02 格。
        assert!(moved.x.abs() < 0.03, "{moved}");
        for _ in 1..17 {
            mob.step(None, &mut rng, DT, ground);
        }
        assert!(mob.pose(1.0).red, "still red after 17 steps");
        for _ in 17..19 {
            mob.step(None, &mut rng, DT, ground);
        }
        assert!(!mob.pose(1.0).red, "red after 19 steps");
    }

    #[test]
    fn the_sword_misses_a_mudling_beyond_reach() {
        // 近面在 z = −3.1，离眼睛 3.6。
        let mut mobs = mobs_with(vec![mudling_at(0.5, -3.45)]);
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Miss);
        assert_eq!(mobs.list[0].health, 20);
        // 近面在 z = −2.9，离眼睛 3.4。
        let mut mobs = mobs_with(vec![mudling_at(0.5, -3.25)]);
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Hit { health: 15 });
    }

    #[test]
    fn the_nearer_of_two_mudlings_in_line_takes_the_hit() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -2.5), mudling_at(0.5, -1.5)]);
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Hit { health: 15 });
        assert_eq!(mobs.list[0].health, 20);
        assert_eq!(mobs.list[1].health, 15);
    }

    #[test]
    fn a_swing_in_cooldown_at_a_mudling_neither_hurts_nor_counts_as_a_miss() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        let mut sword = Sword::default();
        sword.struck();
        assert_eq!(
            mobs.swing(EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Cooldown
        );
        assert_eq!(mobs.list[0].health, 20);
        assert!(!mobs.list[0].pose(1.0).red);
    }

    #[test]
    fn only_a_hit_starts_the_sword_s_cooldown() {
        let mut sword = Sword::default();
        let mut nobody = mobs_with(vec![]);
        assert_eq!(
            nobody.swing(EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Miss
        );
        assert!(sword.ready());
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        assert_eq!(
            mobs.swing(EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Hit { health: 15 }
        );
        assert_eq!(
            mobs.swing(EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Cooldown
        );
        sword.update(0.4);
        assert_eq!(
            mobs.swing(EYE, Vec3::NEG_Z, SWORD_REACH, &mut sword),
            Swing::Hit { health: 10 }
        );
    }

    #[test]
    fn a_mudling_behind_the_targeted_block_is_not_hit() {
        let swing_past = |block: IVec3| {
            let mut mobs = mobs_with(vec![mudling_at(0.5, -2.5)]);
            let reach = sword_reach(EYE, Vec3::NEG_Z, Some(block));
            swing_at(&mut mobs, reach)
        };
        // 方块 (0, 64, −2) 的近面离眼睛 1.5，泥巴人的近面 2.65：躲在方块后面。
        assert_eq!(swing_past(IVec3::new(0, 64, -2)), Swing::Miss);
        // 方块在泥巴人后面：砍得到。
        assert_eq!(swing_past(IVec3::new(0, 64, -5)), Swing::Hit { health: 15 });
    }

    #[test]
    fn a_falling_mudling_is_skipped_by_the_sword_and_counted_once() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5), mudling_at(0.5, -2.5)]);
        for _ in 0..4 {
            swing_at(&mut mobs, SWORD_REACH);
        }
        assert_eq!(mobs.list[0].health, 0);
        // 倒下的那个不挡路，第 5 下砍到它后面的。
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Hit { health: 15 });
        assert_eq!(mobs.kills(), 1);
        assert_eq!(mobs.list[0].health, 0);
        assert_eq!(mobs.list[1].health, 15);
    }

    #[test]
    fn a_click_on_a_falling_mudling_digs_nothing_behind_it() {
        let mut mobs = mobs_with(vec![mudling_at(0.5, -1.5)]);
        for _ in 0..4 {
            swing_at(&mut mobs, SWORD_REACH);
        }
        // 砍死以后马上再点（剑还在冷却），和冷却好了再点：都不是"没对着怪物"，不挖它身后的方块。
        let mut cooling = Sword::default();
        cooling.struck();
        assert_eq!(
            mobs.swing(EYE, Vec3::NEG_Z, SWORD_REACH, &mut cooling),
            Swing::Falling
        );
        assert_eq!(swing_at(&mut mobs, SWORD_REACH), Swing::Falling);
        assert_eq!(mobs.kills(), 1);
        assert_eq!(mobs.list[0].health, 0);
    }

    // ---- 所有怪物（Mobs）----

    const SEED: u32 = 2026;
    const STILL: MoveInput = MoveInput {
        forward: 0.0,
        right: 0.0,
        up: 0.0,
    };

    /// 有网格的区块是 −3..=3（方块 x、z 在 −48..64）。
    fn world() -> World {
        World::generate(SEED, IVec2::ZERO, 3)
    }

    fn player_at_spawn(world: &World) -> Player {
        Player::new(spawn_point(world).unwrap())
    }

    fn flying_player(world: &World) -> Player {
        let mut player = player_at_spawn(world);
        crate::player::toggle_mode(&mut player, world);
        player
    }

    /// 离玩家脚底 `offset` 的泥巴人。
    fn mudling_near(player: &Player, offset: Vec3) -> Mob {
        Mob::new(MobKind::Mudling, player.feet() + offset)
    }

    fn horizontal_distance(a: Vec3, b: Vec3) -> f32 {
        horizontal(a - b).length()
    }

    #[test]
    fn a_spawn_column_needs_natural_ground_and_room_for_the_body() {
        let mut world = world();
        let spawn = spawn_point(&world).unwrap();
        assert_eq!(spawn_feet(&world, 0, 0), Some(spawn));

        // 玩家盖的木板上不生成。
        let top = spawn.as_ivec3() - IVec3::Y;
        let above = spawn.as_ivec3();
        world.set_block(above, Block::Planks).unwrap();
        assert_eq!(spawn_feet(&world, 0, 0), None);
        world.set_block(above, Block::Air).unwrap();

        // 树上（最高的是树叶）不生成。
        world.set_block(top, Block::Leaves).unwrap();
        assert_eq!(spawn_feet(&world, 0, 0), None);
    }

    #[test]
    fn no_spawn_spot_in_an_unloaded_column() {
        assert_eq!(spawn_feet(&world(), 1000, 0), None);
    }

    #[test]
    fn spawn_spots_are_20_to_36_blocks_away() {
        let world = world();
        let around = spawn_point(&world).unwrap();
        let mut rng = Rng::new(7);
        let spots: Vec<Vec3> = (0..200)
            .filter_map(|_| spawn_spot(&world, around, &mut rng))
            .collect();
        assert!(spots.len() >= 20, "only {} spots", spots.len());
        for spot in spots {
            // 取整到列中心，最多偏 √2/2 ≈ 0.71。
            let distance = horizontal_distance(spot, around);
            assert!((19.2..36.8).contains(&distance), "{distance}");
        }
    }

    #[test]
    fn mudlings_appear_at_most_one_per_3_seconds_and_never_more_than_6() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = Mobs::new(1);
        let mut last_spawn: Option<usize> = None;
        let mut previous = 0;
        for i in 0..120 * 60 {
            mobs.update(&world, &mut player, DT);
            let count = mobs.count();
            assert!(count <= MAX_MOBS, "{count} mobs");
            if i < 179 {
                assert_eq!(count, 0, "step {i}");
            }
            if count > previous {
                assert_eq!(count, previous + 1, "step {i}");
                if let Some(last) = last_spawn {
                    assert!(i - last >= 179, "spawns at {last} and {i}");
                }
                last_spawn = Some(i);
            }
            previous = count;
        }
        assert!(last_spawn.is_some(), "nothing spawned in 120 s");
    }

    #[test]
    fn toggling_off_removes_every_mob_and_stops_spawning() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = Mobs::new(1);
        assert!(mobs.enabled());
        for _ in 0..60 * 60 {
            mobs.update(&world, &mut player, DT);
            if mobs.count() > 0 {
                break;
            }
        }
        assert!(mobs.count() > 0);

        mobs.toggle();
        assert_eq!(mobs.count(), 0);
        assert!(!mobs.enabled());
        for _ in 0..30 * 60 {
            mobs.update(&world, &mut player, DT);
        }
        assert_eq!(mobs.count(), 0);

        mobs.toggle();
        assert!(mobs.enabled());
        let mut appeared = false;
        for _ in 0..30 * 60 {
            mobs.update(&world, &mut player, DT);
            appeared |= mobs.count() > 0;
        }
        assert!(appeared);
    }

    #[test]
    fn mobs_beyond_80_blocks_disappear() {
        let world = world();
        // 玩家在 x ≈ −40：+81 和 +60 两处都有网格，只有距离不同。
        let mut player = Player::new(Vec3::new(-39.5, 80.0, 0.5));
        let mut mobs = Mobs::new(1);
        let far = mudling_near(&player, Vec3::X * 81.0);
        let near = mudling_near(&player, Vec3::X * 60.0);
        assert!(world.is_meshed(far.body.chunk()) && world.is_meshed(near.body.chunk()));
        mobs.list.push(far);
        mobs.list.push(near);
        mobs.update(&world, &mut player, DT);
        assert_eq!(mobs.count(), 1);
        let left = &mobs.list[0];
        assert!((horizontal_distance(left.feet(), player.feet()) - 60.0).abs() < 1.0);
    }

    #[test]
    fn every_mob_is_drawn_into_one_vertex_list() {
        let mut mobs = Mobs::new(1);
        assert!(mobs.vertices(0.5).is_empty());
        mobs.list.push(mudling_at(0.5, 0.5));
        mobs.list.push(mudling_at(5.5, 0.5));
        assert_eq!(mobs.vertices(0.5).len(), 2 * model::MAX_VERTICES_PER_MOB);
    }

    #[test]
    fn mobs_in_unloaded_chunks_disappear_even_when_close() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1);
        // x = 70 在区块 4：有数据，没有网格；离玩家不到 80 格。
        mobs.list
            .push(Mob::new(MobKind::Mudling, Vec3::new(70.5, 80.0, 0.5)));
        mobs.update(&world, &mut player, DT);
        assert_eq!(mobs.count(), 0);
    }

    #[test]
    fn a_mudling_hits_a_walking_player_for_2_and_pushes_them_away() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let start = player.feet();
        let mut mobs = Mobs::new(1);
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        mobs.update(&world, &mut player, DT);
        assert_eq!(player.health().points(), 18);
        for _ in 0..20 {
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
        }
        assert!(player.feet().x < start.x - 0.4, "{}", player.feet());
    }

    #[test]
    fn every_hit_of_a_chasing_mudling_pushes_the_player_the_same_way() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1);
        mobs.list.push(mudling_near(&player, -Vec3::X * 6.0));
        // 每次挨打时"怪物 → 玩家"的水平方向（也就是这一下把人往哪推）。
        let mut pushes = Vec::new();
        for _ in 0..10 * 60 {
            let before = player.health().points();
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
            mobs.update(&world, &mut player, DT);
            if player.health().points() < before {
                let mob = &mobs.list[0];
                pushes.push(horizontal(player.feet() - mob.feet()).normalize());
            }
            if pushes.len() == 3 {
                break;
            }
        }
        assert_eq!(pushes.len(), 3, "{pushes:?}");
        for push in &pushes {
            assert!(push.dot(pushes[0]) > 0.0, "{pushes:?}");
        }
    }

    #[test]
    fn a_hit_from_exactly_the_same_spot_pushes_along_the_mudling_s_facing() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let start = player.feet();
        let mut mobs = Mobs::new(1);
        let mut mob = mudling_near(&player, Vec3::ZERO);
        mob.yaw = FRAC_PI_2; // 面朝 +X
        mobs.list.push(mob);
        mobs.update(&world, &mut player, DT);
        assert_eq!(player.health().points(), 18);
        for _ in 0..20 {
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
        }
        assert!(player.feet().is_finite());
        assert!(player.feet().x > start.x, "{}", player.feet());
    }

    #[test]
    fn a_flying_player_is_neither_chased_nor_hit() {
        let world = world();
        let mut player = flying_player(&world);
        let mut mobs = Mobs::new(1);
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        for _ in 0..3 * 60 {
            mobs.update(&world, &mut player, DT);
            assert!(!mobs.list[0].is_chasing());
        }
        assert_eq!(player.health().points(), 20);
    }

    #[test]
    fn a_dead_player_is_not_hit_and_respawning_clears_mobs_within_16_blocks() {
        let world = world();
        let mut player = player_at_spawn(&world);
        assert!(player.hurt(20, Vec3::ZERO, 0.0));
        assert!(player.health().is_dead());
        let mut mobs = Mobs::new(1);
        let thirty = player.feet() + Vec3::X * 30.0;
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        mobs.list.push(mudling_near(&player, Vec3::X * 10.0));
        mobs.list.push(mudling_near(&player, Vec3::X * 30.0));

        let within_16 = |mobs: &Mobs, player: &Player| {
            mobs.list
                .iter()
                .filter(|mob| horizontal_distance(mob.feet(), player.feet()) <= 16.0)
                .count()
        };
        let mut steps = 0;
        loop {
            crate::player::update(&mut player, &world, &STILL, 0.0, DT);
            mobs.update(&world, &mut player, DT);
            if !player.health().is_dead() {
                break;
            }
            // 死着的时候：不追，也还没清场。
            assert!(
                mobs.list.iter().all(|mob| !mob.is_chasing()),
                "step {steps}"
            );
            assert_eq!(within_16(&mobs, &player), 2, "step {steps}");
            steps += 1;
            assert!(steps <= 4 * 60, "never respawned");
        }

        assert_eq!(player.health().points(), 20);
        assert_eq!(within_16(&mobs, &player), 0);
        assert!(
            mobs.list
                .iter()
                .any(|mob| horizontal_distance(mob.feet(), thirty) < 4.0)
        );
    }

    /// 出生点 +X 方向的两列和出生点一样高：泥巴人放在那里，眼睛稍微往下看就对着它的身体。
    fn kill_the_mudling_at(mobs: &mut Mobs, player: &Player) {
        let look = Vec3::new(1.0, -0.3, 0.0).normalize();
        for health in [15, 10, 5, 0] {
            assert_eq!(
                mobs.swing(player.eye(), look, SWORD_REACH, &mut Sword::default()),
                Swing::Hit { health }
            );
        }
    }

    #[test]
    fn a_killed_mudling_falls_over_in_half_a_second_then_disappears() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1);
        mobs.list.push(mudling_near(&player, Vec3::X * 2.0));
        kill_the_mudling_at(&mut mobs, &player);
        assert_eq!(mobs.kills(), 1);
        for step in 1..=31 {
            mobs.update(&world, &mut player, DT);
            if step == 15 {
                let pose = mobs.list[0].pose(1.0);
                assert!((pose.fall - 0.5).abs() < 0.05, "fall {}", pose.fall);
                assert!(pose.red);
            }
            if step == 29 {
                assert_eq!(mobs.count(), 1, "gone too early");
            }
        }
        assert_eq!(mobs.count(), 0);
        assert_eq!(mobs.kills(), 1);
    }

    #[test]
    fn a_falling_mudling_neither_attacks_nor_chases() {
        let world = world();
        let mut player = player_at_spawn(&world);
        let mut mobs = Mobs::new(1);
        // 贴身：一下就能打到玩家。
        mobs.list.push(mudling_near(&player, Vec3::X * 0.9));
        kill_the_mudling_at(&mut mobs, &player);
        let mut distance = horizontal_distance(mobs.list[0].feet(), player.feet());
        for step in 0..25 {
            mobs.update(&world, &mut player, DT);
            let mob = &mobs.list[0];
            let now = horizontal_distance(mob.feet(), player.feet());
            assert!(now >= distance - 1e-6, "step {step}: came closer");
            distance = now;
            assert_eq!(mob.pose(1.0).swing, 0.0);
        }
        assert_eq!(player.health().points(), 20);
    }
}
