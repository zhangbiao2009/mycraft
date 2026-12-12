//! 一只怪物：游荡、追、贴身打、点引信、吐孢子球，挨打变红、倒下（规则和数值的来由见 mobs/mod.rs 的模块注释）。
//! 所有怪物一起的事（炸、谁先走谁后走）在 mod.rs 的 `Mobs`，出怪、消失在 spawn.rs。

use std::f32::consts::TAU;

use glam::{IVec3, Vec3};

use super::kind::{Stats, stats};
use super::{Event, MobKind, MobState};
use crate::body::{Body, limb_swing};
use crate::camera::{heading, yaw_toward};
use crate::collision::Aabb;
use crate::combat::{Hit, on_mob};
use crate::player::eye_above_feet;
use crate::projectile::sweep;
use crate::rng::Rng;

/// 游荡时走路的速度（格/秒）。
const WANDER_SPEED: f32 = 1.2;
/// 玩家在这个水平距离以内时开始追（刷怪点出的怪按刷怪点的 `wake`，见 `Mob::chase`）。
const CHASE_START: f32 = 20.0;
/// 追击中玩家离开"开始追"的距离再远这么多格就跟丢了：20 格开始追，28 格跟丢。
const CHASE_SLACK: f32 = 8.0;
/// 游荡时每次决定管多久（秒）：在这两个数之间随机。
const WANDER_MIN: f32 = 3.0;
const WANDER_MAX: f32 = 6.0;
/// 碰撞盒向四周扩大多少以后碰到玩家，就算贴身。
const REACH_MARGIN: f32 = 0.3;
/// 打一下以后隔多久（秒）才能再打。
const ATTACK_COOLDOWN: f32 = 1.0;
/// 紫蘑菇追的时候：离玩家（水平）不到这么远就后退，超过 `KEEP_FAR` 就走近，中间站住。
const KEEP_NEAR: f32 = 8.0;
const KEEP_FAR: f32 = 14.0;
/// 紫蘑菇离玩家（水平）这么近以内才吐孢子球，每隔 `SPIT_INTERVAL` 秒吐一个。
const SPIT_RANGE: f32 = 16.0;
const SPIT_INTERVAL: f32 = 3.0;
/// 紫蘑菇的嘴在脚底往上多高、往前多远（格）：孢子球从这里吐出去。
const MOUTH_HEIGHT: f32 = 0.55;
const MOUTH_FORWARD: f32 = 0.35;
/// 紫蘑菇两只眼睛中间在脚底往上多高、往前多远（格）：它从这里看玩家。和模型里眼睛的位置一样
/// （model/mobs.rs 的 `mushroom`：眼睛在 0.72–0.82 高、菌柄正面再往前 0.01–0.02）。
const EYES_HEIGHT: f32 = 0.77;
const EYES_FORWARD: f32 = 0.31;
/// 两个身体中心相距这么近（格）时点燃引信。
const FUSE_LIGHT: f32 = 3.0;
/// 引信烧着时，玩家跑到这么远（格）以外就熄灭。
const FUSE_OUT: f32 = 7.0;
/// 引信烧多久（秒）爆炸。
const FUSE_TIME: f32 = 1.5;
/// 烧的时候每隔多久（秒）闪一次白：前一半白，后一半不白。
const FLASH_PERIOD: f32 = 0.2;
/// 爆炸前身体变到多大（倍）。
const MAX_SWELL: f32 = 1.2;

/// 被砍中以后身体红多久（秒）。
const RED_TIME: f32 = 0.3;
/// 死了以后倒下要多久（秒），倒完就移除。
const FALL_TIME: f32 = 0.5;

/// 一个怪物走一步时做了什么（大多数时候什么也没做，是 `None`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MobAct {
    /// 泥巴人贴身打了玩家一下。
    Hit,
    /// 火药桶的引信烧完，炸了。
    Explode,
    /// 紫蘑菇吐了一个孢子球：从 `from`（它的嘴）对准 `at`（它看得见的那一点：玩家身体的中心，
    /// 或者玩家的眼睛，见 `Mob::sees`）。瞄的永远是刚看见的那一点。
    Spit { from: Vec3, at: Vec3 },
}

/// 怪物现在在干什么。
pub(super) enum Behavior {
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
pub(super) struct Mob {
    /// 编号（见 `MobState::id`）。`Mob::new` 先给 0，`Mobs::add` 再给它一个新的。
    pub(super) id: u32,
    pub(super) kind: MobKind,
    pub(super) body: Body,
    /// 面朝的方向，和相机同一个约定：`camera::heading(yaw)` 是前方。
    pub(super) yaw: f32,
    pub(super) behavior: Behavior,
    /// 上一步想往前走却被方块挡住了：这一步着地时起跳。
    pub(super) bumped: bool,
    /// 攻击（泥巴人打一下、紫蘑菇吐一个孢子球）还要冷却多久（秒）。
    pub(super) cooldown: f32,
    /// 还剩多少点血。
    pub(super) health: u32,
    /// 被砍中以后还要红多久（秒）。
    pub(super) red_left: f32,
    /// 死了以后倒下了多久（秒）；活着时是 `None`。
    pub(super) dying: Option<f32>,
    /// 火药桶的引信烧了多久（秒）；没在烧（还有泥巴人）是 `None`。
    /// 烧满 `FUSE_TIME` 就是炸了（见 `exploded`）。
    pub(super) fuse: Option<f32>,
    /// 哪个刷怪点（地图里的第几个）出的；到处乱出的是 `None`。
    pub(super) nest: Option<usize>,
    /// 人在这么近（水平，格）以内时开始追：平常 20，刷怪点出的是它的 `wake`。
    /// 追的时候人跑到再远 8 格（`CHASE_SLACK`）以外才跟丢。
    pub(super) chase: f32,
}

impl Mob {
    /// 脚底在 `feet` 的新怪物。一开始是"游荡、这次决定还剩 0 秒"，第一步就会做决定。
    pub(super) fn new(kind: MobKind, feet: Vec3) -> Mob {
        let &Stats {
            width,
            height,
            health,
            ..
        } = stats(kind);
        Mob {
            id: 0,
            kind,
            body: Body::new(feet, width, height),
            yaw: 0.0,
            behavior: Behavior::DECIDE_NOW,
            bumped: false,
            cooldown: 0.0,
            health,
            red_left: 0.0,
            dying: None,
            fuse: None,
            nest: None,
            chase: CHASE_START,
        }
    }

    pub(super) fn feet(&self) -> Vec3 {
        self.body.feet()
    }

    /// 身体（碰撞盒）的中心：火药桶点燃引信、爆炸都按它量距离。
    pub(super) fn center(&self) -> Vec3 {
        self.body.aabb().center()
    }

    /// 紫蘑菇的嘴（世界坐标）：脚底往上 0.55 格、往前（面朝的方向）0.35 格，菌柄的正面。
    pub(super) fn mouth(&self) -> Vec3 {
        self.feet() + Vec3::Y * MOUTH_HEIGHT + heading(self.yaw) * MOUTH_FORWARD
    }

    /// 紫蘑菇两只眼睛中间（见 `EYES_HEIGHT`）。
    fn eyes(&self) -> Vec3 {
        self.feet() + Vec3::Y * EYES_HEIGHT + heading(self.yaw) * EYES_FORWARD
    }

    /// 紫蘑菇看得见玩家（碰撞盒 `player`）身上的哪一点：先看身体的中心，看不见再看眼睛。
    /// 从它两只眼睛中间连一条线过去，线段上没有实心方块（`is_solid`）就算看得见；都看不见是 `None`。
    /// 和孢子球飞的时候查方块用同一个 `sweep`（体素 DDA：线段经过的每一格按顺序查，一格也不漏；
    /// 起点所在的那一格不查）。
    fn sees(&self, player: &Aabb, is_solid: impl Fn(IVec3) -> bool) -> Option<Vec3> {
        let eye = eye_above_feet(feet_of(player));
        [player.center(), eye]
            .into_iter()
            .find(|&at| sweep(self.eyes(), at, &is_solid).is_none())
    }

    /// 火药桶已经炸了：不再动，这一步结束时移除。
    pub(super) fn exploded(&self) -> bool {
        self.fuse.is_some_and(|time| time >= FUSE_TIME)
    }

    pub(super) fn is_chasing(&self) -> bool {
        matches!(self.behavior, Behavior::Chase)
    }

    /// 倒完了，该移除了。
    pub(super) fn fallen(&self) -> bool {
        self.dying.is_some_and(|time| time >= FALL_TIME)
    }

    /// 被 `by` 号用 `hit` 打中（`dir` 是剑的视线、箭的飞行方向）：扣血、变红、击退。
    /// 返回"打中了"这件事（在哪儿挨的打按挨打前身体的中心）。
    pub(super) fn struck(&mut self, by: u8, hit: Hit, dir: Vec3) -> Event {
        let at = self.center();
        // 剑、箭打一下有多重、往哪儿推，按 `combat::on_mob` 算（数值都在 combat.rs）。
        let blow = on_mob(hit, dir);
        let health = self.hurt(blow.damage, blow.push, blow.up);
        Event::Struck { by, at, health }
    }

    /// 受伤（被剑砍、被箭射、被炸）：扣 `amount` 点血、变红、击退 `push`（水平，格/秒）、向上 `up`（格/秒），
    /// 血到 0 就开始倒下。返回还剩多少血。
    pub(super) fn hurt(&mut self, amount: u32, push: Vec3, up: f32) -> u32 {
        self.health = self.health.saturating_sub(amount);
        self.red_left = RED_TIME;
        self.body.knock(push, up);
        if self.health == 0 {
            self.dying = Some(0.0);
        }
        self.health
    }

    /// 此刻的样子（见 `MobState`）。
    pub(super) fn state(&self) -> MobState {
        MobState {
            id: self.id,
            kind: self.kind,
            feet: self.body.feet(),
            yaw: self.yaw,
            walked: self.body.walked(),
            red: self.red_left > 0.0,
            dying: self.dying,
            fuse: self.fuse,
        }
    }

    /// 画这个怪物用的姿势：位置在上一步和这一步之间按 `alpha`（0..1）插值，画面才平滑。
    pub(super) fn pose(&self, alpha: f32) -> Pose {
        let state = MobState {
            feet: self.body.interpolated_feet(alpha),
            ..self.state()
        };
        pose_of(&state, self.body.horizontal_step())
    }

    /// 走一个物理步。`target` 是可以追、可以打的玩家的碰撞盒：玩家死了或者在飞时是 `None`。
    /// 返回这一步做了什么：泥巴人打玩家（贴身并且冷却好了）、火药桶爆炸、
    /// 紫蘑菇吐孢子球（16 格以内、冷却好了、看得见玩家），或者 `None`。
    pub(super) fn step(
        &mut self,
        target: Option<&Aabb>,
        rng: &mut Rng,
        dt: f32,
        is_solid: impl Fn(IVec3) -> bool,
    ) -> Option<MobAct> {
        if self.exploded() {
            return None;
        }
        // 先记下现在的位置：渲染时从这里插值到这一步走完的位置（见 `pose`）。
        self.body.begin_step();
        // 倒下的时候自己不走、不打、引信也不管（砍死的火药桶不会爆炸），只受重力和击退。
        if let Some(time) = &mut self.dying {
            *time += dt;
            self.body.walk(Vec3::ZERO, false, dt, is_solid);
            return None;
        }
        self.red_left = (self.red_left - dt).max(0.0);
        // 怪物指向玩家的水平向量。
        let to_player = target.map(|player| horizontal(feet_of(player) - self.body.feet()));
        // 已经够得着玩家了（见 `touches`）：追的时候就站住打，不往玩家身体里钻。
        let in_reach = target.is_some_and(|player| touches(&self.body.aabb(), player));
        // 火药桶的引信烧着时站住不走（见模块注释"火药桶的引信"）。
        let burning = self.kind == MobKind::Keg && self.tend_fuse(target, dt);
        let velocity = if burning {
            Vec3::ZERO
        } else {
            self.decide(to_player, in_reach, rng, dt)
        };
        // 追的时候面朝玩家（站住打人、站住烧引信时也是），溜达时面朝移动的方向；
        // 方向是 0（站着不动、或者正好站在玩家的位置上）时保持原来的朝向（yaw_toward 不能吃 0）。
        let facing = match to_player {
            Some(to_player) if self.is_chasing() || burning => to_player,
            _ => velocity,
        };
        if facing != Vec3::ZERO {
            self.yaw = yaw_toward(facing);
        }

        let blocked = self.body.walk(velocity, self.bumped, dt, &is_solid);
        self.bumped = (blocked.x || blocked.z) && velocity != Vec3::ZERO;

        if self.exploded() {
            return Some(MobAct::Explode);
        }

        // 只有泥巴人贴身打人；紫蘑菇离玩家 16 格以内时吐孢子球（16 比开始追的 20 近，
        // 上面的 `decide` 已经让它追起来了）。两个都按冷却来。
        // 紫蘑菇还要看得见玩家（`sees`；M10b，以前隔着墙也吐，孢子球走的是弧线，会从墙上面
        // 飞过去打中人）。看不见时冷却照样走，一看得见马上吐。
        self.cooldown = (self.cooldown - dt).max(0.0);
        if self.cooldown > 0.0 {
            return None;
        }
        match (self.kind, target, to_player) {
            (MobKind::Mudling, Some(player), _) if touches(&self.body.aabb(), player) => {
                self.cooldown = ATTACK_COOLDOWN;
                Some(MobAct::Hit)
            }
            // 从嘴吐，瞄它看得见的那一点：孢子球的弧线在这条直线上面，直线下面的土坎挡不住它。
            (MobKind::Mushroom, Some(player), Some(to_player))
                if to_player.length() <= SPIT_RANGE =>
            {
                let at = self.sees(player, &is_solid)?;
                self.cooldown = SPIT_INTERVAL;
                Some(MobAct::Spit {
                    from: self.mouth(),
                    at,
                })
            }
            _ => None,
        }
    }

    /// 火药桶的引信：点燃、烧、熄灭（见模块注释）。返回这一步引信是不是烧着。
    fn tend_fuse(&mut self, target: Option<&Aabb>, dt: f32) -> bool {
        // 两个身体中心的距离；看不到玩家（死了、在飞）时是 `None`。
        let distance = target.map(|player| player.center().distance(self.center()));
        match self.fuse {
            Some(_) if distance.is_some_and(|d| d > FUSE_OUT) => {
                self.fuse = None;
                log::info!("A powder keg's fuse went out");
            }
            Some(time) => self.fuse = Some(time + dt),
            None if distance.is_some_and(|d| d <= FUSE_LIGHT) => {
                self.fuse = Some(0.0);
                log::info!("A powder keg's fuse is lit");
            }
            None => {}
        }
        self.fuse.is_some()
    }

    /// 更新追击 / 游荡的状态（见模块注释），返回这一步想走的水平速度。
    /// `in_reach`：已经贴身、够得着玩家了。
    fn decide(&mut self, to_player: Option<Vec3>, in_reach: bool, rng: &mut Rng, dt: f32) -> Vec3 {
        let range = if self.is_chasing() {
            self.chase + CHASE_SLACK
        } else {
            self.chase
        };
        match to_player {
            Some(to_player) if to_player.length() <= range => {
                self.behavior = Behavior::Chase;
                // 正好站在玩家的位置上时方向是 0：原地不动，不会算出 NaN。
                let toward = to_player.normalize_or_zero() * stats(self.kind).chase_speed;
                // 紫蘑菇不贴身：远了走近、近了后退、中间站住（见模块注释"紫蘑菇"）。
                if self.kind == MobKind::Mushroom {
                    let distance = to_player.length();
                    return if distance > KEEP_FAR {
                        toward
                    } else if distance < KEEP_NEAR {
                        -toward
                    } else {
                        Vec3::ZERO
                    };
                }
                // 贴身了就站住。要是一直往玩家的中心走，每步 0.05 格，会走过头、掉头、又走过头，
                // 在玩家身体中间来回抖：脸一会儿朝这边一会儿朝那边，打人往哪推也成了随机的。
                if in_reach {
                    return Vec3::ZERO;
                }
                return toward;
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

/// 画一个怪物需要知道的全部（怎么画见 model/mobs.rs）：什么怪、脚底在哪、面朝哪、四肢摆了多少（弧度）、
/// 是不是红的（刚挨了一剑）、倒下了多少（0 站着，1 躺平）、
/// 是不是白的（火药桶的引信烧着时一闪一闪）、放大了多少倍（火药桶快爆炸时变大）。
pub struct Pose {
    pub kind: MobKind,
    pub feet: Vec3,
    pub yaw: f32,
    pub swing: f32,
    pub red: bool,
    pub fall: f32,
    pub white: bool,
    pub scale: f32,
}

/// 按样子 `state` 画怪物的姿势：主机画自己的怪物、加入的一方画主机发来的，都用它，两边画得一样。
/// `step` 是这一步（加入的一方：前后两个样子之间）走了多远：四肢摆动的相位跟着走过的距离走，
/// 所以走得快摆得也快，站着时四肢是直的。
pub fn pose_of(state: &MobState, step: f32) -> Pose {
    let swing = limb_swing(state.walked, step);
    // 倒下的时候一直是红的，四肢不摆（就算被击退推着滑）。
    let (red, fall, swing) = match state.dying {
        Some(time) => (true, (time / FALL_TIME).min(1.0), 0.0),
        None => (state.red, 0.0, swing),
    };
    // 引信烧着（并且没在倒下）时：每 0.2 秒的前一半闪白；
    // 身体从 1 倍慢慢变到 1.2 倍，正好在爆炸时变满。
    let (white, scale) = match state.fuse.filter(|_| state.dying.is_none()) {
        Some(time) => (
            time % FLASH_PERIOD < FLASH_PERIOD / 2.0,
            1.0 + (MAX_SWELL - 1.0) * (time / FUSE_TIME).min(1.0),
        ),
        None => (false, 1.0),
    };
    Pose {
        kind: state.kind,
        feet: state.feet,
        yaw: state.yaw,
        swing,
        red,
        fall,
        white,
        scale,
    }
}

/// 怪物的碰撞盒（`mob`）向四周扩大 0.3 格以后和玩家的碰撞盒重叠：够得着，算贴身。
fn touches(mob: &Aabb, player: &Aabb) -> bool {
    mob.expand(REACH_MARGIN).intersects(player)
}

/// 去掉竖直分量。
pub(super) fn horizontal(v: Vec3) -> Vec3 {
    v.with_y(0.0)
}

/// 碰撞盒的脚底中心。
pub(super) fn feet_of(aabb: &Aabb) -> Vec3 {
    aabb.center().with_y(aabb.min.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::testing::*;
    use crate::player::{EYE_HEIGHT, Player};
    use std::f32::consts::FRAC_PI_2;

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
            .filter(|_| mob.step(Some(&player), &mut rng, DT, ground) == Some(MobAct::Hit))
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
        let wander = |mob: &mut Mob, speed: f32, steps: usize| {
            mob.behavior = Behavior::Wander {
                left: 5.0,
                velocity: Vec3::X * speed,
            };
            for _ in 0..steps {
                mob.step(None, &mut Rng::new(1), DT, ground);
            }
        };
        // 以 1.2 格/秒走 24 步（每步 0.02 格，一共 0.48 格），再站住：走过的距离不是 0，四肢也是直的。
        wander(&mut mob, 1.2, 24);
        wander(&mut mob, 0.0, 1);
        assert_eq!(mob.pose(1.0).swing, 0.0);
        // 再走一步，一共 0.5 格：按走过的距离摆，摆到 0.6 × sin(0.5π) = 0.6。
        wander(&mut mob, 1.2, 1);
        assert!(
            (mob.pose(1.0).swing - 0.6).abs() < 1e-3,
            "{}",
            mob.pose(1.0).swing
        );
    }

    #[test]
    fn an_unhurt_mudling_is_neither_red_nor_fallen() {
        let mut mob = mudling_at(0.5, 0.5);
        mob.step(None, &mut Rng::new(1), DT, ground);
        let pose = mob.pose(1.0);
        assert!(!pose.red);
        assert_eq!(pose.fall, 0.0);
    }

    // ---- 火药桶 ----

    #[test]
    fn a_keg_has_a_0_8_by_1_2_body_and_10_health() {
        let keg = keg_at(0.5, 0.5);
        let aabb = keg.body.aabb();
        assert!((aabb.max - aabb.min - Vec3::new(0.8, 1.2, 0.8)).length() < 1e-5);
        assert_eq!(keg.health, 10);
    }

    // ---- 紫蘑菇 ----

    /// 紫蘑菇对着 `player` 走 `steps` 步，返回每一步做了什么。
    fn mushroom_steps(mob: &mut Mob, player: Option<&Aabb>, steps: usize) -> Vec<Option<MobAct>> {
        let mut rng = Rng::new(1);
        (0..steps)
            .map(|_| mob.step(player, &mut rng, DT, ground))
            .collect()
    }

    /// 地面，再加上 x = 5 那一排 4 格高（y 64..=67）的墙，沿 Z 一直延伸。
    fn ground_and_wall(p: IVec3) -> bool {
        ground(p) || (p.x == 5 && (64..=67).contains(&p.y))
    }

    /// 地面，x = 5 往后的区块还没加载：碰撞的规则里没加载的区块是实心的，
    /// 从地底一直到天上（`is_solid_for_collision`），也看不过去。
    fn ground_then_unloaded(p: IVec3) -> bool {
        ground(p) || p.x >= 5
    }

    #[test]
    fn a_mushroom_sees_a_head_over_a_low_bump() {
        // 平地上正中间一格高的一块方块：挡住了身体的中心，挡不住眼睛对眼睛（M10b 复查：
        // 以前只看身体中心，你整个上半身露在外面它也不吐）。瞄你的眼睛。
        let bump = |p: IVec3| ground(p) || (p.x == 5 && p.y == 64 && p.z == 0);
        let mut rng = Rng::new(1);
        let mut mob = mushroom_at(0.5, 0.5);
        let player = player_at(11.5, 0.5);
        let act = mob.step(Some(&player), &mut rng, DT, bump);
        let eye = player.center().with_y(64.0 + EYE_HEIGHT);
        assert!(
            sweep(mob.mouth(), player.center(), bump).is_some(),
            "the bump must hide the body centre from the mouth"
        );
        let aim = MobAct::Spit {
            from: mob.mouth(),
            at: eye,
        };
        assert_eq!(act, Some(aim));
    }

    fn is_spit(act: &Option<MobAct>) -> bool {
        matches!(act, Some(MobAct::Spit { .. }))
    }

    #[test]
    fn a_mushroom_does_not_spit_at_what_it_cannot_see() {
        let blockers = [
            ("wall", ground_and_wall as fn(IVec3) -> bool),
            ("unloaded", ground_then_unloaded),
        ];
        for (name, blocked) in blockers {
            let mut rng = Rng::new(1);
            let mut mob = mushroom_at(0.5, 0.5);
            let player = player_at(11.5, 0.5);
            for _ in 0..60 {
                let act = mob.step(Some(&player), &mut rng, DT, blocked);
                assert_eq!(act, None, "{name}");
            }
            // 挡着的没了：冷却早就好了（没吐也没白等），马上吐，从嘴对准玩家身体的中心。
            let act = mob.step(Some(&player), &mut rng, DT, ground);
            let aim = MobAct::Spit {
                from: mob.mouth(),
                at: player.center(),
            };
            assert_eq!(act, Some(aim), "{name}");
        }
    }

    #[test]
    fn a_far_mushroom_walks_closer_at_2_blocks_per_second() {
        // 玩家在 18.5 格外：比 14 格远，走近；1 秒走 2 格，还在 14 格以外。
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(19.0, 0.5)), 60);
        assert!(mob.is_chasing());
        assert!((mob.feet().x - 2.5).abs() < 0.1, "x {}", mob.feet().x);
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn a_near_mushroom_backs_off_facing_the_player() {
        // 玩家在 +X 方向 5 格外：不到 8 格，往 −X 退，脸还朝着 +X。
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(5.5, 0.5)), 60);
        assert!(
            (mob.feet().x - (0.5 - 2.0)).abs() < 0.1,
            "x {}",
            mob.feet().x
        );
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn between_8_and_14_blocks_a_mushroom_stands() {
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(11.5, 0.5)), 60);
        let moved = horizontal(mob.feet() - Vec3::new(0.5, 0.0, 0.5)).length();
        assert!(moved < 0.05, "{moved}");
        assert!(heading(mob.yaw).dot(Vec3::X) > 0.99);
    }

    #[test]
    fn a_mushroom_spits_at_once_and_then_every_3_seconds() {
        let mut mob = mushroom_at(0.5, 0.5);
        let acts = mushroom_steps(&mut mob, Some(&player_at(11.5, 0.5)), 186);
        assert!(is_spit(&acts[0]));
        assert!(acts[1..=174].iter().all(Option::is_none));
        // 3 秒是 180 步；冷却按 f32 一步一步减，可能早一步或者晚一步到 0。
        let again = acts[175..].iter().filter(|act| is_spit(act));
        assert_eq!(again.count(), 1);
    }

    #[test]
    fn a_mushroom_does_not_spit_beyond_16_blocks() {
        let mut mob = mushroom_at(0.5, 0.5);
        let acts = mushroom_steps(&mut mob, Some(&player_at(19.0, 0.5)), 30);
        assert!(mob.is_chasing());
        assert!(acts.iter().all(Option::is_none));
    }

    #[test]
    fn a_mushroom_without_a_target_never_spits() {
        let mut mob = mushroom_at(0.5, 0.5);
        let acts = mushroom_steps(&mut mob, None, 300);
        assert!(acts.iter().all(Option::is_none));
    }

    #[test]
    fn a_dying_mushroom_does_not_spit() {
        let mut mob = mushroom_at(0.5, 0.5);
        mob.hurt(12, Vec3::ZERO, 0.0);
        let acts = mushroom_steps(&mut mob, Some(&player_at(11.5, 0.5)), 120);
        assert!(acts.iter().all(Option::is_none));
    }

    #[test]
    fn a_mushroom_on_top_of_the_player_stays_finite() {
        let mut mob = mushroom_at(0.5, 0.5);
        mushroom_steps(&mut mob, Some(&player_at(0.5, 0.5)), 60);
        assert!(mob.feet().is_finite(), "{}", mob.feet());
        assert!(mob.yaw.is_finite());
    }

    #[test]
    fn the_mouth_is_in_front_of_the_face() {
        let mut mob = mushroom_at(0.5, 0.5);
        mob.yaw = FRAC_PI_2;
        let mouth = mob.mouth() - mob.feet();
        assert!(
            mouth.abs_diff_eq(Vec3::new(0.35, 0.55, 0.0), 1e-5),
            "{mouth}"
        );
    }

    #[test]
    fn a_keg_chases_at_2_5_blocks_per_second() {
        let mut rng = Rng::new(1);
        let mut keg = keg_at(0.5, 0.5);
        let player = player_at(15.5, 0.5);
        for _ in 0..60 {
            keg.step(Some(&player), &mut rng, DT, ground);
        }
        assert!(keg.is_chasing());
        assert!((keg.feet().x - 3.0).abs() < 0.1, "x {}", keg.feet().x);
    }

    #[test]
    fn a_keg_lights_its_fuse_within_3_blocks_and_stands_still() {
        let (mut keg, player, mut rng) = lit_keg();
        let feet = keg.feet();
        for _ in 0..30 {
            assert_eq!(keg.step(Some(&player), &mut rng, DT, ground), None);
        }
        assert!(
            horizontal(keg.feet() - feet).length() < 1e-4,
            "{}",
            keg.feet()
        );
        // 脸朝着玩家（+Z）。
        assert!(heading(keg.yaw).dot(Vec3::Z) > 0.99);
    }

    #[test]
    fn a_keg_does_not_light_its_fuse_for_a_player_3_5_blocks_away() {
        let mut keg = keg_at(0.5, 0.5);
        // 中心距离 √(3.5² + 0.3²) ≈ 3.51。
        let player = player_at(0.5, 4.0);
        keg.step(Some(&player), &mut Rng::new(1), DT, ground);
        assert_eq!(keg.fuse, None);
        assert!(keg.feet().z > 0.52, "{}", keg.feet());
    }

    #[test]
    fn a_lit_keg_explodes_after_1_5_seconds() {
        let (mut keg, player, mut rng) = lit_keg();
        let blows = steps_until_it_blows(&mut keg, &player, &mut rng, 93);
        assert_eq!(blows.len(), 1, "{blows:?}");
        // 87 步是 1.45 秒，93 步是 1.55 秒。
        assert!(blows[0] > 87, "{blows:?}");
    }

    #[test]
    fn the_fuse_goes_out_when_the_player_is_beyond_7_and_the_keg_chases_again() {
        let (mut keg, player, mut rng) = lit_keg();
        for _ in 0..30 {
            keg.step(Some(&player), &mut rng, DT, ground);
        }
        let before = keg.feet();
        keg.step(Some(&player_at(0.5, 8.5)), &mut rng, DT, ground);
        assert_eq!(keg.fuse, None);
        assert!(
            keg.feet().z > before.z + 0.02,
            "{} -> {}",
            before,
            keg.feet()
        );
        // 玩家又回到身边：重新点燃，计时从 0 开始。
        keg.step(Some(&player), &mut rng, DT, ground);
        assert_eq!(keg.fuse, Some(0.0));
        assert!(steps_until_it_blows(&mut keg, &player, &mut rng, 87).is_empty());
    }

    #[test]
    fn a_burning_keg_keeps_burning_while_the_player_is_between_3_and_7() {
        let (mut keg, _, mut rng) = lit_keg();
        // 中心距离 ≈ 5.5。
        let player = player_at(0.5, 6.0);
        assert_eq!(
            steps_until_it_blows(&mut keg, &player, &mut rng, 93).len(),
            1
        );
    }

    #[test]
    fn a_keg_never_hits_the_player_in_melee() {
        let mut rng = Rng::new(1);
        let mut keg = keg_at(0.5, 0.5);
        let player = player_at(0.5, 0.9);
        // 引信会点着、1.5 秒后爆炸：只看前 80 步。
        for _ in 0..80 {
            assert_ne!(
                keg.step(Some(&player), &mut rng, DT, ground),
                Some(MobAct::Hit)
            );
        }
    }
}
