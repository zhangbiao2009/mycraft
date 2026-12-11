//! 所有射出去的箭：射出、飞、射中怪物或别的玩家、插在方块上、消失。
//!
//! ## 每一步
//!
//! 箭和玩家、怪物一样按固定的物理步更新。一支飞着的箭每一步：
//!
//! 1. 受重力飞一步，箭尖从这一步的起点走到终点，把这一段扫一遍，找最先碰到的实心方块
//!    （这两件事孢子球也要做，都在 `Projectile::fly` 里）；
//! 2. 再看这一段上有没有怪物（或别的玩家，M13），但只看到方块为止：`reach` 是碰到方块时走了多远，
//!    没碰到方块就是整段的长度。所以箭不会隔着墙射中墙后面的怪物；
//! 3. 射中了：挨这一箭（怪物见 `Mobs::arrow_hit`，玩家见 `pvp`），箭消失；
//! 4. 什么都没射中但碰到了方块：箭尖停在方块的表面上，插在那里，保持飞行时的朝向；
//! 5. 都没碰到：箭到了这一段的终点，接着飞。
//!
//! 箭从眼睛出发，第一步的线段就从射箭的人身体里面开始，所以箭**不和射箭的人求交**：
//! 要不然每一箭都会射中自己。为此每支箭记着是谁射的（`by`，玩家编号），
//! 找东西的闭包拿到它，把这个人排除在外（M13：别的玩家是能射中的）。
//!
//! ## 怪物和方块从外面传进来
//!
//! `update` 不直接拿 `World` 和 `Mobs`，而是两个闭包：`is_solid` 说某一格是不是实心的，
//! `hit` 说这一段上射中了什么（怪物或别的玩家）。这样测试里不用生成世界、摆怪物，
//! 用 `|pos| pos.z == -6`（一堵墙）这样的闭包就能把各种情况试一遍；
//! 游戏里传进来的就是 `World::is_solid` 和 `Session::arrow_hit`（一个人玩、主机是 `Mobs::arrow_hit`，
//! 加入的一方射这一刻画着的主机的怪物，M11d）。
//!
//! 别人射的箭（M11e）在这台电脑上也飞一支，放在另一个 `Arrows` 里，规则一模一样；
//! 只是 `hit` 换成 `Session::arrow_touches`：碰到怪物（倒下的也算）或射箭的人以外的玩家，箭就消失，
//! 但谁都不挨打（打没打中是射的那台电脑说了算）。
//!
//! ## 消失
//!
//! - 飞了 10 秒还没碰到东西（比如射向天空），或者掉到 y < 0：消失；
//! - 插在方块上 5 秒后消失；那个方块被挖掉、炸掉（不再是实心的）时马上消失，
//!   不会悬在空中。方块所在的区块被卸载了也读成空气，箭一样消失。
//!
//! ## 画在哪
//!
//! 和怪物一样，箭画在上一步和这一步之间按 `alpha` 插值的位置，画面才平滑；
//! 插在方块上的箭两个位置一样，就不动了。
//!
//! 刚射出去的箭还贴着眼睛：摄像机在箭杆里面，箭杆的面都是背面、被剔掉了，
//! 只剩箭头朝着我们的那一面，会在准星上画成一大块灰方块。
//! 所以飞着的箭要等箭尖离射出的地方 1.5 格（箭尾也离开了 1 格）以后才画。
//! 插住的箭不管多近都画：射到面前的墙上，箭就在那儿。

use glam::{IVec3, Vec3};

use crate::mobs::model::{self, EntityVertex};
use crate::projectile::{Projectile, Swept};

/// 每一箭射出去的速度（格/秒），不管拉得多满（拉多满只决定伤害和击退）。
const SPEED: f32 = 60.0;
/// 箭的重力加速度（格/秒²）：比玩家的 32 小得多，箭飞得很平。
/// 飞 D 格往下掉 5 / 2 × (D / 60)²：20 格外 0.3 格，30 格外 0.6 格，准星对着哪就射到哪。
const GRAVITY: f32 = 5.0;
/// 飞着的箭离射出的地方不到这么远（格）不画，见模块注释"画在哪"。
const SHOW_AFTER: f32 = 1.5;
/// 飞了这么久（秒）还没碰到东西就消失。
const FLIGHT_TIME: f32 = 10.0;
/// 插在方块上这么久（秒）以后消失。
const STUCK_TIME: f32 = 5.0;

/// 一支箭。`flight.pos` 是箭尖；`flight.vel` 是飞行的速度，插住以后不再变，当朝向用。
struct Arrow {
    flight: Projectile,
    /// 上一步结束时箭尖在哪（画的时候插值用）。
    prev: Vec3,
    /// 拉弓的程度，射中怪物时按它算伤害和击退。
    draw: f32,
    /// 谁射的（玩家编号）：找射中了什么时不算这个人自己。
    by: u8,
    /// 从哪儿射出来的（眼睛）。
    origin: Vec3,
    /// 插在哪个方块上；还在飞时是 `None`。
    stuck_in: Option<IVec3>,
    /// 还剩多久消失（秒）：射出去时从 10 秒倒数，插住时重新从 5 秒倒数。
    life: f32,
}

/// 一支箭这一步碰到了什么（`Arrows::update` 返回）。调用方拿它记日志、放声音（M10）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArrowEvent {
    /// 射中了一个怪物或别的玩家（怪物还剩多少血见 `mobs::Event::Struck`）。
    /// `at` 是这一步箭尖出发的地方，离射中的东西不到一步（1 格）。
    Hit { at: Vec3 },
    /// 插在了方块上，`at` 是箭尖（方块的表面上）。每支箭只报一次：插住的那一步。
    Stuck { at: Vec3 },
}

/// 所有的箭。
#[derive(Default)]
pub struct Arrows {
    list: Vec<Arrow>,
}

impl Arrows {
    /// 玩家 `by` 从眼睛 `eye` 沿视线 `look` 射一支力度 `draw` 的箭：速度都是 60 格/秒，
    /// `draw` 记下来算伤害和击退。
    pub fn shoot(&mut self, by: u8, eye: Vec3, look: Vec3, draw: f32) {
        self.list.push(Arrow {
            flight: Projectile {
                pos: eye,
                vel: look.normalize() * SPEED,
            },
            prev: eye,
            draw,
            by,
            origin: eye,
            stuck_in: None,
            life: FLIGHT_TIME,
        });
    }

    /// 走一个物理步（见模块注释"每一步"）。`hit(谁射的, 起点, 单位方向, 最远多远, 力度)`
    /// 说射没射中东西（游戏里是 `Session::arrow_hit`；别人的箭是 `Session::arrow_touches`，见模块注释）。
    /// 返回这一步射中了什么、插住了哪些箭（大多数时候是空的）。
    pub fn update(
        &mut self,
        is_solid: impl Fn(IVec3) -> bool,
        mut hit: impl FnMut(u8, Vec3, Vec3, f32, f32) -> bool,
        dt: f32,
    ) -> Vec<ArrowEvent> {
        let mut events = Vec::new();
        self.list.retain_mut(|arrow| {
            arrow.prev = arrow.flight.pos;
            arrow.life -= dt;
            if arrow.life <= 0.0 {
                return false;
            }
            if let Some(block) = arrow.stuck_in {
                // 插着的方块被挖掉、炸掉（不再是实心的）时马上消失。
                return is_solid(block);
            }
            let Swept {
                from,
                dir,
                reach,
                block,
            } = arrow.flight.fly(GRAVITY, dt, &is_solid);
            // `reach` 只到方块为止，不能隔着方块射中东西；这一步没动时是 0，不找。
            if reach > 0.0 && hit(arrow.by, from, dir, reach, arrow.draw) {
                events.push(ArrowEvent::Hit { at: from });
                return false;
            }
            // `fly` 已经让箭停在了方块的表面上。
            if let Some(hit) = block {
                arrow.stuck_in = Some(hit.block);
                arrow.life = STUCK_TIME;
                events.push(ArrowEvent::Stuck {
                    at: arrow.flight.pos,
                });
                return true;
            }
            arrow.flight.pos.y >= 0.0
        });
        events
    }

    /// 所有箭的顶点（世界坐标）加到 `out` 后面，位置在上一步和这一步之间按 `alpha` 插值。
    pub fn vertices(&self, alpha: f32, out: &mut Vec<EntityVertex>) {
        out.reserve(self.list.len() * model::ARROW_VERTICES);
        for arrow in &self.list {
            let tip = arrow.prev.lerp(arrow.flight.pos, alpha);
            if arrow.stuck_in.is_none() && tip.distance(arrow.origin) < SHOW_AFTER {
                continue;
            }
            model::arrow_vertices(tip, arrow.flight.vel, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Aabb;
    use crate::combat::ray_aabb;

    const DT: f32 = crate::timestep::PHYSICS_DT;

    fn nothing(_: IVec3) -> bool {
        false
    }

    fn no_mobs(_: u8, _: Vec3, _: Vec3, _: f32, _: f32) -> bool {
        false
    }

    /// 只有一支箭时它的箭尖。
    fn tip(arrows: &Arrows) -> Vec3 {
        assert_eq!(arrows.list.len(), 1);
        arrows.list[0].flight.pos
    }

    fn is_stuck(arrows: &Arrows) -> bool {
        arrows.list[0].stuck_in.is_some()
    }

    /// 现在画出来的箭有多少个顶点（`alpha` = 1：画在这一步的位置）。
    fn drawn(arrows: &Arrows) -> usize {
        let mut out = Vec::new();
        arrows.vertices(1.0, &mut out);
        out.len()
    }

    #[test]
    fn a_flying_arrow_is_not_drawn_until_its_tip_is_1_5_from_where_it_was_shot() {
        let mut arrows = Arrows::default();
        // 一步飞 1 格。
        arrows.shoot(0, Vec3::new(0.5, 10.0, 0.5), Vec3::NEG_Z, 1.0);
        assert_eq!(drawn(&arrows), 0, "just shot, the tip is at the eye");
        arrows.update(nothing, no_mobs, DT);
        assert_eq!(drawn(&arrows), 0, "1.0 from the eye");
        arrows.update(nothing, no_mobs, DT);
        assert_eq!(drawn(&arrows), model::ARROW_VERTICES, "2.0 from the eye");
    }

    #[test]
    fn a_stuck_arrow_is_drawn_even_right_in_front_of_the_eye() {
        let mut arrows = Arrows::default();
        // 墙是 z = -2 那一层，表面在 z = -1；眼睛离表面 0.3（贴着墙站）。
        arrows.shoot(0, Vec3::new(0.5, 10.5, -0.7), Vec3::NEG_Z, 1.0);
        arrows.update(|pos| pos.z == -2, no_mobs, DT);
        assert!(is_stuck(&arrows));
        assert_eq!(drawn(&arrows), model::ARROW_VERTICES);
    }

    /// 只有 z == −6 那一层是实心的：一堵墙，正面在 z = −5。
    fn wall(pos: IVec3) -> bool {
        pos.z == -6
    }

    fn steps(
        arrows: &mut Arrows,
        n: usize,
        is_solid: impl Fn(IVec3) -> bool + Copy,
    ) -> Vec<ArrowEvent> {
        (0..n)
            .flat_map(|_| arrows.update(is_solid, no_mobs, DT))
            .collect()
    }

    fn shot(eye: Vec3, look: Vec3, draw: f32) -> Arrows {
        let mut arrows = Arrows::default();
        arrows.shoot(0, eye, look, draw);
        arrows
    }

    #[test]
    fn every_arrow_flies_60_blocks_per_second_along_the_look() {
        for draw in [1.0, 0.5, 0.03] {
            let mut arrows = shot(Vec3::new(0.0, 100.0, 0.0), Vec3::NEG_Z, draw);
            steps(&mut arrows, 1, nothing);
            let tip = tip(&arrows);
            assert!((tip.z + 1.0).abs() < 1e-4, "{draw}: {tip}");
            assert!(
                (tip.y - (100.0 - 5.0 / 3600.0)).abs() < 1e-4,
                "{draw}: {tip}"
            );
        }
    }

    #[test]
    fn an_arrow_arcs_down_at_5_per_second_squared() {
        let mut arrows = shot(Vec3::new(0.0, 100.0, 0.0), Vec3::NEG_Z, 1.0);
        steps(&mut arrows, 60, nothing);
        let vel = arrows.list[0].flight.vel;
        assert!((vel.y + 5.0).abs() < 1e-3, "{vel}");
    }

    /// 从地面（y < 64 是实心的）上方 1.6 格水平往前射，箭落在离起点水平多远的地方。
    fn range(draw: f32) -> f32 {
        let start = Vec3::new(0.5, 65.6, 0.5);
        let mut arrows = shot(start, Vec3::NEG_Z, draw);
        let ground = |pos: IVec3| pos.y < 64;
        for _ in 0..600 {
            steps(&mut arrows, 1, ground);
            if is_stuck(&arrows) {
                let tip = tip(&arrows);
                assert!((tip.y - 64.0).abs() < 1e-4, "{tip}");
                return (tip - start).with_y(0.0).length();
            }
        }
        panic!("the arrow never landed");
    }

    #[test]
    fn a_level_shot_lands_as_far_whatever_the_draw() {
        // 掉 1.6 格要 √(2 × 1.6 / 5) ≈ 0.8 秒，这段时间飞了 60 × 0.8 ≈ 48 格。
        let full = range(1.0);
        assert!((46.0..50.0).contains(&full), "{full}");
        let tap = range(0.03);
        assert!((tap - full).abs() < 1e-3, "{tap} vs {full}");
    }

    /// 从眼睛 (0.5, 65.6, 0.5) 对准前面 `distance` 格（−Z 方向）一个泥巴人大小的碰撞盒的中心，
    /// 点一下（d = 0.03）射一箭：`steps` 步以内射中了吗。
    fn hits_a_mob(distance: f32, steps: usize) -> bool {
        let eye = Vec3::new(0.5, 65.6, 0.5);
        let mob = Aabb {
            min: Vec3::new(0.2, 64.0, -distance - 0.3),
            max: Vec3::new(0.8, 65.8, -distance + 0.3),
        };
        let mut arrows = shot(eye, mob.center() - eye, 0.03);
        (0..steps).any(|_| {
            let hits = arrows.update(
                nothing,
                |_, from, dir, reach, _| ray_aabb(from, dir, &mob).is_some_and(|d| d <= reach),
                DT,
            );
            hits.iter()
                .any(|event| matches!(event, ArrowEvent::Hit { .. }))
        })
    }

    #[test]
    fn an_arrow_aimed_at_a_mob_20_blocks_away_hits_it() {
        assert!(hits_a_mob(20.0, 60));
    }

    #[test]
    fn an_arrow_aimed_at_a_mob_30_blocks_away_hits_it() {
        // 30 格外往下掉 5 / 2 × (30 / 60)² ≈ 0.6 格，还在 1.8 格高的身体上。
        assert!(hits_a_mob(30.0, 60));
    }

    #[test]
    fn a_mob_closer_than_one_step_is_still_hit() {
        // 身体前面离眼睛只有 0.3 格，比一步（1 格）还近。
        assert!(hits_a_mob(0.6, 1));
    }

    #[test]
    fn an_arrow_sticks_with_its_tip_on_the_face_it_hit() {
        let mut arrows = shot(Vec3::new(0.5, 100.5, 0.5), Vec3::NEG_Z, 1.0);
        steps(&mut arrows, 10, wall);
        assert!(is_stuck(&arrows));
        let stuck_at = tip(&arrows);
        assert!((stuck_at.z + 5.0).abs() < 1e-4, "{stuck_at}");
        assert!(arrows.list[0].stuck_in.is_some_and(|block| block.z == -6));
        steps(&mut arrows, 10, wall);
        assert_eq!(tip(&arrows), stuck_at);
    }

    #[test]
    fn an_arrow_reports_sticking_once_at_its_tip() {
        let mut arrows = shot(Vec3::new(0.5, 100.5, 0.5), Vec3::NEG_Z, 1.0);
        let events = steps(&mut arrows, 20, wall);
        assert_eq!(events, [ArrowEvent::Stuck { at: tip(&arrows) }]);
    }

    #[test]
    fn an_arrow_shot_point_blank_at_a_wall_sticks_in_it() {
        let mut arrows = shot(Vec3::new(0.5, 100.5, -4.9), Vec3::NEG_Z, 1.0);
        steps(&mut arrows, 1, wall);
        assert!(is_stuck(&arrows));
        assert!((tip(&arrows).z + 5.0).abs() < 1e-4, "{}", tip(&arrows));
    }

    #[test]
    fn a_mob_is_only_looked_for_before_the_block() {
        // 墙的正面在 z = −1；从 z = 0.5 射，每步走 1 格，第 2 步碰到墙时只走了 0.5 格。
        let mut arrows = shot(Vec3::new(0.5, 100.5, 0.5), Vec3::NEG_Z, 1.0);
        let mut reaches = Vec::new();
        for _ in 0..2 {
            arrows.update(
                |pos| pos.z == -2,
                |_, _, _, reach, _| {
                    reaches.push(reach);
                    false
                },
                DT,
            );
        }
        assert!((reaches[0] - 1.0).abs() < 1e-4, "{reaches:?}");
        assert!((reaches[1] - 0.5).abs() < 1e-4, "{reaches:?}");
        assert!(is_stuck(&arrows));
    }

    #[test]
    fn an_arrow_that_hits_a_mob_vanishes_and_reports_where() {
        let eye = Vec3::new(0.5, 100.5, 0.5);
        let mut arrows = shot(eye, Vec3::NEG_Z, 1.0);
        let mut seen = None;
        let hits = arrows.update(
            nothing,
            |_, from, dir, _, draw| {
                seen = Some((from, dir, draw));
                true
            },
            DT,
        );
        assert_eq!(hits, [ArrowEvent::Hit { at: eye }]);
        assert_eq!(arrows.list.len(), 0);
        let (from, dir, draw) = seen.unwrap();
        assert_eq!(from, eye);
        assert!(dir.abs_diff_eq(Vec3::NEG_Z, 0.01), "{dir}");
        assert!((dir.length() - 1.0).abs() < 1e-5, "{dir}");
        assert_eq!(draw, 1.0);
    }

    /// 射进墙里，返回插着以后的箭。
    fn stuck_in_wall() -> Arrows {
        let mut arrows = shot(Vec3::new(0.5, 100.5, -4.9), Vec3::NEG_Z, 1.0);
        steps(&mut arrows, 1, wall);
        assert!(is_stuck(&arrows));
        arrows
    }

    #[test]
    fn a_stuck_arrow_disappears_after_5_seconds() {
        let mut arrows = stuck_in_wall();
        steps(&mut arrows, 294, wall); // 4.9 秒
        assert_eq!(arrows.list.len(), 1);
        steps(&mut arrows, 9, wall); // 5.05 秒
        assert_eq!(arrows.list.len(), 0);
    }

    #[test]
    fn a_stuck_arrow_disappears_as_soon_as_its_block_is_gone() {
        let mut arrows = stuck_in_wall();
        steps(&mut arrows, 1, nothing);
        assert_eq!(arrows.list.len(), 0);
    }

    #[test]
    fn an_arrow_that_hits_nothing_disappears_after_10_seconds() {
        let mut arrows = shot(Vec3::new(0.5, 2000.0, 0.5), Vec3::NEG_Z, 1.0);
        steps(&mut arrows, 594, nothing); // 9.9 秒
        assert_eq!(arrows.list.len(), 1);
        steps(&mut arrows, 9, nothing); // 10.05 秒
        assert_eq!(arrows.list.len(), 0);
    }

    #[test]
    fn an_arrow_below_y_0_disappears() {
        let mut arrows = shot(Vec3::new(0.5, 1.0, 0.5), Vec3::NEG_Y, 1.0);
        steps(&mut arrows, 5, nothing);
        assert_eq!(arrows.list.len(), 0);
    }

    /// 画出来的箭最靠前（z 最小）的那一点。
    fn front(arrows: &Arrows, alpha: f32) -> f32 {
        let mut out = Vec::new();
        arrows.vertices(alpha, &mut out);
        out.iter().map(|v| v.position[2]).fold(f32::MAX, f32::min)
    }

    #[test]
    fn the_drawn_arrow_is_interpolated_between_its_last_two_steps() {
        let mut arrows = shot(Vec3::new(0.5, 100.5, 0.5), Vec3::NEG_Z, 1.0);
        // 先飞 3 步（3 格），离眼睛够远了才画出来；再看第 3 步和第 4 步之间。
        steps(&mut arrows, 4, nothing);
        let step = SPEED * DT;
        assert!((front(&arrows, 0.0) - (0.5 - 3.0 * step)).abs() < 1e-3);
        assert!((front(&arrows, 0.5) - (0.5 - 3.5 * step)).abs() < 1e-3);
        assert!((front(&arrows, 1.0) - (0.5 - 4.0 * step)).abs() < 1e-3);
    }

    #[test]
    fn the_hit_callback_is_told_who_shot() {
        let mut arrows = Arrows::default();
        arrows.shoot(2, Vec3::new(0.0, 70.0, 0.0), Vec3::X, 1.0);
        let mut shooters = Vec::new();
        let events = arrows.update(
            |_| false,
            |by, _, _, _, _| {
                shooters.push(by);
                true
            },
            DT,
        );
        assert_eq!(shooters, [2]);
        assert!(matches!(events[..], [ArrowEvent::Hit { .. }]));
    }
}
