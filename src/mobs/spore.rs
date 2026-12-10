//! 紫蘑菇吐的孢子球（M9h）：怎么瞄准、怎么飞、打中了玩家还是碰到了方块。
//!
//! 孢子球和箭一样是"抛出去的东西"：重力下飞行、每一步把起点到终点当成一条线段扫过去，
//! 都用 projectile.rs 的 `Projectile::fly`（碰到方块时停在方块的表面上）。不一样的地方是：
//! - 箭是玩家射的，打怪物；孢子球是怪物吐的，打玩家，从怪物身上穿过去；
//! - 箭插在方块上，孢子球碰到方块就没了。
//!
//! ## 瞄准：先定飞多久，再算往上多快
//!
//! 要从 `from` 打到 `to`，速度有无数种（高高地抛过去，或者平平地射过去）。
//! 这里先把水平速度定成 10 格/秒，飞到目标的时间就定了：T = 水平距离 / 10。
//! 剩下的是竖直方向：T 秒以后要正好在目标的高度上。竖直方向是匀加速运动：
//!
//! ```text
//! Δy = v_y · T − ½ · g · T²     ⇒     v_y = Δy / T + ½ · g · T
//! ```
//!
//! 第二项就是"为了抵消 T 秒里重力往下拉的那一段，要多往上抛多少"：飞得越远（T 越大），抛得越高，
//! 所以远处吐过来的孢子球是一道高高的弧线，近处的几乎是平的。
//!
//! 目标就在正上方（或者正好在嘴上）时，水平距离是 0，T 也是 0，Δy / T 就成了无穷大。
//! 所以 T 最少取 0.25 秒：这时孢子球直直往上抛，0.25 秒后正好到目标的高度。
//!
//! 物理步是一步一步算的（先改速度再走，见 projectile.rs），和上面连续的公式比，
//! T 秒后会多往下掉 ½ · g · T · dt（12 格远时大约 0.1 格）。玩家的身体有 1.8 格高，不用管它。
//!
//! ## 孢子球的半径：把玩家的盒子放大
//!
//! 孢子球是边长 0.3 的小方块，不是一个点。判断"球碰没碰到玩家"，
//! 等于判断"球心碰没碰到玩家的碰撞盒向四周扩大 0.15 格（球的半径）以后的盒子"。
//! 这样球心还是沿着一条线段走，用的还是 `combat::ray_aabb` 那个射线和盒子求交。
//! 碰方块时没有这样放大：球心碰到方块才算，擦着墙角飞过去也可以。

use glam::{IVec3, Vec3};

use crate::collision::Aabb;
use crate::combat::ray_aabb;
use crate::projectile::{Projectile, Swept};

/// 孢子球的水平速度（格/秒）。
const SPEED: f32 = 10.0;
/// 孢子球的重力加速度（格/秒²）。
const GRAVITY: f32 = 12.0;
/// 飞到目标最少用多久（秒）：目标在正上方时也不会算出无穷大的速度。
const MIN_FLIGHT: f32 = 0.25;
/// 飞了这么久（秒）还没碰到东西就消失。
const LIFE: f32 = 4.0;
/// 孢子球的半径（格）：玩家的碰撞盒向四周扩大这么多再求交。
pub(super) const RADIUS: f32 = 0.15;

/// 从 `from` 吐向 `to` 的初速度（见模块注释"瞄准"）。
fn aim(from: Vec3, to: Vec3) -> Vec3 {
    let offset = to - from;
    let across = super::horizontal(offset);
    let time = (across.length() / SPEED).max(MIN_FLIGHT);
    across / time + Vec3::Y * (offset.y / time + 0.5 * GRAVITY * time)
}

/// 一个飞着的孢子球。
pub(super) struct Spore {
    /// 编号（M11c，和怪物共用一个计数，见 `Mobs::next_id`）。
    pub(super) id: u32,
    flight: Projectile,
    /// 上一步结束时在哪（画的时候插值用）。
    prev: Vec3,
    /// 还剩多久消失（秒）。
    life: f32,
}

/// 孢子球飞了一步以后怎么样了。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fate {
    /// 还在飞。
    Flying,
    /// 碰到方块、飞得太久、掉出世界：消失。
    Gone,
    /// 打中了 `id` 号：`dir` 是这一步飞行的方向（单位向量），击退按它的水平分量。
    HitPlayer { id: u8, dir: Vec3 },
}

impl Spore {
    /// 从 `from`（紫蘑菇的嘴）对准 `at`（玩家身体的中心）吐出去，编号是 `id`。
    pub(super) fn launch(id: u32, from: Vec3, at: Vec3) -> Spore {
        Spore {
            id,
            flight: Projectile {
                pos: from,
                vel: aim(from, at),
            },
            prev: from,
            life: LIFE,
        }
    }

    /// 飞一个物理步：受重力飞一步，把这一段扫一遍，先看最先碰到的方块，
    /// 再看路上有没有人比它更近（和箭一样，不会隔着方块打中人）；好几个人都在路上时打中最先碰到的。
    /// `targets` 是能被打中的人（编号, 碰撞盒）：飞着、死了的人不在里面，孢子球从他身上穿过去。
    pub(super) fn step(
        &mut self,
        targets: &[(u8, Aabb)],
        dt: f32,
        is_solid: impl Fn(IVec3) -> bool,
    ) -> Fate {
        self.prev = self.flight.pos;
        self.life -= dt;
        if self.life <= 0.0 {
            return Fate::Gone;
        }
        let Swept {
            from,
            dir,
            reach,
            block,
        } = self.flight.fly(GRAVITY, dt, is_solid);
        // `reach` 只到方块为止，不会隔着方块打中人；这一步没动时是 0，不找人。
        if reach > 0.0
            && let Some((id, _)) = targets
                .iter()
                .filter_map(|(id, body)| Some((*id, ray_aabb(from, dir, &body.expand(RADIUS))?)))
                .filter(|&(_, distance)| distance <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Fate::HitPlayer { id, dir };
        }
        if block.is_some() || self.flight.pos.y < 0.0 {
            return Fate::Gone;
        }
        Fate::Flying
    }

    /// 画的时候的位置：在上一步和这一步之间按 `alpha`（0..1）插值。
    pub(super) fn position(&self, alpha: f32) -> Vec3 {
        self.prev.lerp(self.flight.pos, alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;

    const DT: f32 = crate::timestep::PHYSICS_DT;

    /// 一直飞，直到不是 `Flying`（或者飞满 `steps` 步）：返回最后的结果。
    fn fly_until(
        spore: &mut Spore,
        steps: usize,
        targets: &[(u8, Aabb)],
        is_solid: impl Fn(IVec3) -> bool + Copy,
    ) -> Fate {
        let mut fate = Fate::Flying;
        for _ in 0..steps {
            fate = spore.step(targets, DT, is_solid);
            if fate != Fate::Flying {
                break;
            }
        }
        fate
    }

    fn nothing(_: IVec3) -> bool {
        false
    }

    /// 地面顶面在 y = 64。
    fn ground(p: IVec3) -> bool {
        p.y <= 63
    }

    /// 脚底在 (6.5, 64, 0.5) 的玩家的碰撞盒。
    fn player() -> Aabb {
        Player::new(Vec3::new(6.5, 64.0, 0.5)).aabb()
    }

    /// 从 (0.5, 65, 0.5) 对准玩家身体中心吐的孢子球。
    fn shot_at_player() -> Spore {
        Spore::launch(0, Vec3::new(0.5, 65.0, 0.5), player().center())
    }

    #[test]
    fn a_spore_aimed_at_a_point_passes_close_to_it() {
        let from = Vec3::new(0.5, 70.0, 0.5);
        for offset in [
            Vec3::new(12.0, 0.0, 0.0),
            Vec3::new(9.0, 3.0, 4.0),
            Vec3::new(-6.0, -4.0, 0.0),
        ] {
            // 飞过目标（水平方向）再多飞一步，记下离目标最近的时候有多近。
            // 不比"刚飞过目标那一步"的位置：那一步最多会多飞出去 10 / 60 ≈ 0.17 格。
            let to = from + offset;
            let mut spore = Spore::launch(0, from, to);
            let far = offset.with_y(0.0).length() + 0.2;
            let mut closest = f32::MAX;
            while (spore.position(1.0) - from).with_y(0.0).length() < far {
                assert_eq!(spore.step(&[], DT, nothing), Fate::Flying, "{offset}");
                closest = closest.min(spore.position(1.0).distance(to));
            }
            assert!(closest < 0.2, "{offset}: {closest}");
        }
    }

    #[test]
    fn a_target_straight_above_gives_a_finite_launch() {
        let p = Vec3::new(0.5, 70.0, 0.5);
        let up = aim(p, p + Vec3::Y * 5.0);
        assert!(up.is_finite(), "{up}");
        assert_eq!(up.with_y(0.0), Vec3::ZERO);
        assert!(up.y > 0.0);
        assert!(aim(p, p).is_finite());
    }

    #[test]
    fn a_spore_hits_the_player_in_its_path() {
        let target = player();
        let fate = fly_until(&mut shot_at_player(), 120, &[(0, target)], ground);
        let Fate::HitPlayer { id: 0, dir } = fate else {
            panic!("{fate:?}");
        };
        assert!(dir.x > 0.9, "{dir}");
    }

    /// 两个人一前一后站在孢子球的路上（M11c）：打中前面那个。
    #[test]
    fn a_spore_hits_the_first_player_on_its_way() {
        let behind = Player::new(Vec3::new(8.5, 64.0, 0.5)).aabb();
        let fate = fly_until(
            &mut shot_at_player(),
            120,
            &[(2, behind), (3, player())],
            ground,
        );
        assert!(matches!(fate, Fate::HitPlayer { id: 3, .. }), "{fate:?}");
    }

    #[test]
    fn a_block_in_front_of_the_player_shields_them() {
        let target = player();
        let wall = |p: IVec3| ground(p) || (p.x == 3 && p.y <= 70);
        let mut spore = shot_at_player();
        // 60 步（1 秒）远没到 4 秒的寿命：在这之前没了，就是撞上了墙；一路上从来没穿到墙里（x 不超过 3）。
        for _ in 0..60 {
            let fate = spore.step(&[(0, target)], DT, wall);
            assert!(spore.position(1.0).x <= 3.0, "{}", spore.position(1.0));
            match fate {
                Fate::Flying => {}
                Fate::Gone => return,
                Fate::HitPlayer { .. } => panic!("hit through the wall"),
            }
        }
        panic!("still flying");
    }

    #[test]
    fn without_a_target_a_spore_flies_through() {
        let mut spore = shot_at_player();
        while spore.position(1.0).x < 7.0 {
            assert_eq!(spore.step(&[], DT, ground), Fate::Flying);
        }
    }

    #[test]
    fn a_spore_vanishes_after_4_seconds() {
        let from = Vec3::new(0.5, 1000.0, 0.5);
        let mut spore = Spore::launch(0, from, from + Vec3::X * 40.0);
        for _ in 0..234 {
            assert_eq!(spore.step(&[], DT, nothing), Fate::Flying);
        }
        assert_eq!(fly_until(&mut spore, 12, &[], nothing), Fate::Gone);
    }

    #[test]
    fn a_spore_below_the_world_is_gone() {
        let from = Vec3::new(0.5, 0.5, 0.5);
        let mut spore = Spore::launch(0, from, from + Vec3::new(3.0, -2.0, 0.0));
        assert_eq!(fly_until(&mut spore, 240, &[], nothing), Fate::Gone);
        assert!(spore.position(1.0).y < 0.0, "{}", spore.position(1.0));
    }

    #[test]
    fn position_interpolates_between_steps() {
        let from = Vec3::new(0.5, 70.0, 0.5);
        let mut spore = Spore::launch(0, from, from + Vec3::X * 10.0);
        spore.step(&[], DT, nothing);
        assert_eq!(spore.position(0.0), from);
        let now = spore.position(1.0);
        assert!(now.x > from.x);
        assert!(spore.position(0.5).abs_diff_eq((from + now) / 2.0, 1e-5));
    }
}
