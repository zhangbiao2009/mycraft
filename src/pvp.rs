//! 玩家互相打（M13）：家里人闹着玩，掉血很少，打不死。
//!
//! - 打的是这台电脑上画着的别人（晚 0.1 秒画的那个样子，M11a），身体就是他的碰撞盒；
//!   只有能挨打的人（活着、在行走）挡剑、挡箭。打没打中由打的那台电脑判断（`aim`），和打怪物一样；
//! - 主机说了算：主机自己打中的直接算；加入的人打中了发"我打了几号人"（`PlayerHit`），
//!   主机检查（`check`）再算；
//! - 算数的一下变成一件事 `Event::Hurt { by_player: true, .. }`（`hurt`），和怪物打人一样跟着
//!   "怪物的样子"发给每个人（M11c）。挨打的那台电脑自己扣血、击退，"最少剩 1 点"也按它自己现在的血算
//!   （`Player::hurt_by_player`）：主机上那个人的血是 0.05 秒以前报来的，不准。
//!
//! ```text
//!   加入的人 A 砍了 B          主机                         B 的电脑
//!   aim 画着的 B ──"我打了 B"──→ check（够得着？B 能挨打？）
//!                               hurt → Event::Hurt ──跟着怪物──→ 扣 1 点，最少剩 1 点，往后推
//! ```
//!
//! 跳劈（M14b，往下落的时候挥剑砍中）扣 2 点、一颗心；"最少剩 1 点"照旧，所以还是打不死。

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::collision::Aabb;
use crate::combat::{SWORD_REACH, crit_damage, draw_from_net, ray_aabb};
use crate::mobs::{Event, Hit, STRIKE_SLACK};
use crate::net::protocol::PlayerState;
use crate::player::{aabb_at, eye_above_feet};

/// 挨一下掉几点血：半颗心。剑和箭一样，不管箭拉了多少（泥巴人打一下是 2 点，剑砍怪物是 5 点）。
/// 跳劈的剑是它的 1.5 倍，四舍五入成 2 点（M14b，见 `hurt`）。
pub const DAMAGE: u32 = 1;
/// 击退：水平速度（格/秒），沿打的方向的水平分量（泥巴人打人是 6）。
pub const PUSH: f32 = 5.0;
/// 击退：往上的速度（格/秒）（泥巴人打人是 5）。
pub const UP: f32 = 4.0;

/// 加入的人说"我打中了 `id` 号人"（`ToHost::HitPlayer`）：用 `hit` 打的，`dir` 是剑的视线方向、
/// 箭的飞行方向（击退沿它的水平分量）。主机检查过（`check`）才算数。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerHit {
    pub id: u8,
    pub hit: Hit,
    pub dir: Vec3,
}

/// 从 `origin` 沿 `dir`（单位向量）看，`reach` 以内最先碰到 `bodies`（编号, 身体）里的哪一个：
/// 返回他的编号和离多远。一个也碰不到是 `None`。
///
/// `origin` 在谁的身体里面，就不算碰到谁：玩家能互相穿过去，两个人挤着打同一个怪物时，
/// 一个人的眼睛常常在另一个人身体里。`ray_aabb` 对这种情况说"离 0 格就碰到了"，
/// 要是算数，不管往哪边砍、往哪边射都打在朋友身上，前面的怪物打不着，方块也挖不了。
pub fn aim(bodies: &[(u8, Aabb)], origin: Vec3, dir: Vec3, reach: f32) -> Option<(u8, f32)> {
    bodies
        .iter()
        .filter(|(_, body)| !(body.min.cmplt(origin).all() && origin.cmplt(body.max).all()))
        .filter_map(|&(id, body)| {
            ray_aabb(origin, dir, &body)
                .filter(|&distance| distance <= reach)
                .map(|distance| (id, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// 用 `hit` 打中了 `victim` 号、往 `dir` 打的那一下：掉 `DAMAGE` 点，跳劈（M14b）是 1.5 倍
/// （`crit_damage`，1 点变 2 点，一颗心）；沿 `dir` 的水平方向推开（往下砍也是水平推开）、往上抛。
/// `dir` 不是有限的数、或者长度是 0 时是 `None`（网络上来的数不可信）。
pub fn hurt(victim: u8, hit: Hit, dir: Vec3) -> Option<Event> {
    let dir = dir.try_normalize()?;
    let amount = match hit {
        Hit::Sword { crit: true } => crit_damage(DAMAGE),
        Hit::Sword { crit: false } | Hit::Arrow { .. } => DAMAGE,
    };
    Some(Event::Hurt {
        id: victim,
        amount,
        push: dir.with_y(0.0).normalize_or_zero() * PUSH,
        up: UP,
        by_player: true,
    })
}

/// 主机检查 `by` 号说的"我打中了 `hit.id` 号人"（`striker`、`victim` 是两个人最新报来的样子，
/// 不知道时是 `None`）。规则和查怪物一样（M11d，`Mobs::struck_by`）：
/// - 不能打自己；那个号要有人，并且按他最新的样子能挨打（活着、在行走）；
/// - 方向、力度要是有限的数，方向长度不能是 0；
/// - 剑还要够得着：打的人的眼睛到被打的人的身体不超过剑的距离再加 `STRIKE_SLACK`
///   （他看到的别人晚 0.1 秒，他自己报来的位置也晚一点）；箭不查远近。
pub fn check(
    by: u8,
    hit: PlayerHit,
    striker: Option<PlayerState>,
    victim: Option<PlayerState>,
) -> bool {
    let Some(victim) = victim else {
        return false;
    };
    if by == hit.id || !victim.vulnerable || hit.dir.try_normalize().is_none() {
        return false;
    }
    match hit.hit {
        Hit::Sword { .. } => striker.is_some_and(|striker| {
            let eye = eye_above_feet(striker.feet);
            let body = aabb_at(victim.feet);
            // 眼睛到碰撞盒的距离：把眼睛夹进盒子里，就是盒子上离它最近的点。是 NaN 时比较是假的。
            eye.distance(eye.clamp(body.min, body.max)) <= SWORD_REACH + STRIKE_SLACK
        }),
        Hit::Arrow { draw } => draw_from_net(draw).is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::model::Held;
    use crate::player;

    /// 站在 `feet` 的一个人报来的样子（能不能挨打：`vulnerable`）。
    fn state(feet: Vec3, vulnerable: bool) -> PlayerState {
        PlayerState {
            feet,
            yaw: 0.0,
            pitch: 0.0,
            walked: 0.0,
            held: Held::Sword(None),
            alive: true,
            vulnerable,
            on_ground: true,
            health: 20,
        }
    }

    #[test]
    fn the_nearest_player_on_the_line_is_aimed_at() {
        let near = (2, player::aabb_at(Vec3::new(3.0, 70.0, 0.0)));
        let far = (3, player::aabb_at(Vec3::new(6.0, 70.0, 0.0)));
        let eye = Vec3::new(0.0, 71.0, 0.0);
        let (id, distance) = aim(&[far, near], eye, Vec3::X, 10.0).unwrap();
        assert_eq!(id, 2);
        // 身体半宽 0.3：从 x = 2.7 进去。
        assert!((distance - 2.7).abs() < 1e-4, "{distance}");
        assert_eq!(aim(&[near], eye, Vec3::X, 2.0), None);
        assert_eq!(aim(&[near], eye, Vec3::Z, 10.0), None);
    }

    /// 两个人挤在一起（玩家能互相穿过去）：眼睛在朋友身体里面时，不算打中他，
    /// 剑和箭照样够得着前面的人（和怪物，见 net 的测试）。
    #[test]
    fn a_body_the_line_starts_inside_is_not_aimed_at() {
        let eye = Vec3::new(0.0, 71.0, 0.0);
        let around = (1, player::aabb_at(Vec3::new(0.1, 70.0, 0.0)));
        let ahead = (2, player::aabb_at(Vec3::new(3.0, 70.0, 0.0)));
        assert_eq!(aim(&[around], eye, Vec3::X, 10.0), None);
        assert_eq!(
            aim(&[around, ahead], eye, Vec3::X, 10.0).map(|(id, _)| id),
            Some(2)
        );
    }

    /// 跳劈砍人掉一颗心（2 点），平常的剑和箭半颗心（M14b）。最后半颗心照样砍不掉：
    /// 那是挨打的人自己留的（`Player::hurt_by_player`，见它的测试）。
    #[test]
    fn a_falling_hit_on_a_friend_still_spares_the_last_point() {
        let amount = |hit| match hurt(1, hit, Vec3::X) {
            Some(Event::Hurt { amount, .. }) => amount,
            other => panic!("{other:?}"),
        };
        assert_eq!(amount(Hit::Sword { crit: true }), 2);
        assert_eq!(amount(Hit::Sword { crit: false }), 1);
        assert_eq!(amount(Hit::Arrow { draw: 1.0 }), 1);
    }

    /// 击退只沿着地面推（往下砍也是水平推开），往上抛另算；方向不对的不算数。
    #[test]
    fn a_hurt_pushes_along_the_ground() {
        assert_eq!(
            hurt(2, Hit::Sword { crit: false }, Vec3::new(3.0, -4.0, 0.0)),
            Some(Event::Hurt {
                id: 2,
                amount: 1,
                push: Vec3::new(5.0, 0.0, 0.0),
                up: 4.0,
                by_player: true
            })
        );
        assert_eq!(hurt(2, Hit::Sword { crit: false }, Vec3::NAN), None);
        assert_eq!(hurt(2, Hit::Sword { crit: false }, Vec3::ZERO), None);
    }

    /// 主机检查加入的人说的"我打了几号人"：不可能的不算。
    #[test]
    fn the_host_ignores_impossible_player_hits() {
        let striker = Some(state(Vec3::new(0.0, 70.0, 0.0), true));
        let victim = Some(state(Vec3::new(2.0, 70.0, 0.0), true));
        let sword = PlayerHit {
            id: 2,
            hit: Hit::Sword { crit: false },
            dir: Vec3::X,
        };
        let arrow = PlayerHit {
            hit: Hit::Arrow { draw: 1.0 },
            ..sword
        };
        assert!(check(1, sword, striker, victim));
        assert!(check(1, arrow, striker, victim));

        // 打自己；那个号没人；他在飞（或者死了）。
        assert!(!check(2, sword, striker, victim));
        assert!(!check(1, sword, striker, None));
        let flying = Some(state(Vec3::new(2.0, 70.0, 0.0), false));
        assert!(!check(1, sword, striker, flying));
        // 方向不是有限的数、长度是 0。
        for dir in [Vec3::NAN, Vec3::ZERO] {
            assert!(!check(1, PlayerHit { dir, ..sword }, striker, victim));
        }
        // 剑：不知道打的人在哪；离得太远（眼睛到身体 9.7 格，剑 3.5 + 1.5）。
        assert!(!check(1, sword, None, victim));
        let far = Some(state(Vec3::new(10.0, 70.0, 0.0), true));
        assert!(!check(1, sword, striker, far));
        // 箭：力度不是有限的数不算；不查远近。
        let bad_draw = PlayerHit {
            hit: Hit::Arrow { draw: f32::NAN },
            ..sword
        };
        assert!(!check(1, bad_draw, striker, victim));
        let very_far = Some(state(Vec3::new(40.0, 70.0, 0.0), true));
        assert!(check(1, arrow, striker, very_far));
    }
}
