//! 抛出去的东西（M9f 的箭、M9h 的孢子球）：重力下飞行，每一步扫过的线段上碰到哪个方块。
//!
//! ## 飞一步：先改速度，再走
//!
//! 和身体的物理（body.rs）一样用"半隐式欧拉"：这一步先把速度加上重力，再用**新的**速度走。
//!
//! ```text
//! vel.y = vel.y − g · dt
//! pos   = pos + vel · dt
//! ```
//!
//! 反过来（先用旧速度走、再改速度）的"显式欧拉"在这里也能用，但两种算法每一步的落点差一点，
//! 和身体用同一种，抛出去的东西和人跳起来的弧线才是同一个"手感"。
//!
//! ## 为什么要"扫"一条线段，而不是只看落点
//!
//! 拉满的箭一秒飞 40 格，一个物理步（1/60 秒）就是 0.67 格。只看每一步的落点在不在方块里，
//! 会像固定步长的射线采样一样（见 raycast.rs 开头的图）：擦过方块一个角时，
//! 上一步的落点在方块前面，这一步的已经在方块后面，方块就被"穿"过去了。
//! 所以每一步把起点到终点当成一条射线，用 raycast.rs 的体素 DDA 一格一格地走，
//! 路上的每一格都检查到，一格也不漏。
//!
//! 碰到的那一格知道了，还要知道**在哪儿**碰到的（箭要插在方块表面上）。DDA 本来就知道：
//! 它是一条格线一条格线地跨的，跨进这一格的那条格线离起点多远，就是进入它时走了多远
//! （`raycast_with_distance`）。

use glam::{IVec3, Vec3};

use crate::raycast::raycast_with_distance;

/// 一个抛出去的东西：位置和速度（格、格/秒）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    pub pos: Vec3,
    pub vel: Vec3,
}

impl Projectile {
    /// 过了 `dt` 秒：先加重力（`gravity` 格/秒²，向下），再按新的速度走（见模块注释）。
    pub fn step(&mut self, gravity: f32, dt: f32) {
        self.vel.y -= gravity * dt;
        self.pos += self.vel * dt;
    }

    /// 飞一个物理步（`step`），再把这一步走过的线段扫一遍（`sweep`）。
    /// 碰到方块时停在方块的表面上（位置从来不会在方块里面）。
    /// 返回扫过的这一段：调用方拿它找打中了谁（箭找怪物，孢子球找玩家），再决定碰到方块以后怎么办。
    pub fn fly(&mut self, gravity: f32, dt: f32, is_solid: impl Fn(IVec3) -> bool) -> Swept {
        let from = self.pos;
        self.step(gravity, dt);
        let path = self.pos - from;
        let dir = path.normalize_or_zero();
        let block = sweep(from, self.pos, is_solid);
        if let Some(hit) = block {
            self.pos = from + dir * hit.distance;
        }
        Swept {
            from,
            dir,
            reach: block.map_or(path.length(), |hit| hit.distance),
            block,
        }
    }
}

/// 抛出去的东西一个物理步扫过的一段（见 `Projectile::fly`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swept {
    /// 这一步从哪儿出发。
    pub from: Vec3,
    /// 往哪个方向飞（单位向量）；这一步没动时是 0。
    pub dir: Vec3,
    /// 从 `from` 沿 `dir` 找打中了谁时，最远看多远：碰到方块时只看到方块为止（不能隔着方块打中），
    /// 没碰到时是整段的长度。长度为 0 的一段（直直往上抛，正好停在最高点的那一步）没有方向，是 0：
    /// 调用方看到 0 就不用找了。
    pub reach: f32,
    /// 这一步最先碰到的方块。
    pub block: Option<BlockHit>,
}

/// 线段碰到的方块，和从线段起点走到它表面有多远（格）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockHit {
    pub block: IVec3,
    pub distance: f32,
}

/// 从 `from` 直线走到 `to`，最先碰到的实心方块（`is_solid` 返回 true 的格子）。
///
/// - 正好停在方块的面上（`to` 在面上）也算碰到；
/// - 长度为 0 的线段什么也碰不到；
/// - `from` 所在的那一格不检查（和 `raycast` 一样）：上一步没碰到东西，才走到了 `from`。
pub fn sweep(from: Vec3, to: Vec3, is_solid: impl Fn(IVec3) -> bool) -> Option<BlockHit> {
    let path = to - from;
    let (hit, distance) = raycast_with_distance(from, path, path.length(), is_solid)?;
    Some(BlockHit {
        block: hit.block,
        distance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = crate::timestep::PHYSICS_DT;

    fn close(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() < eps
    }

    #[test]
    fn a_projectile_moves_with_its_velocity_and_falls_under_gravity() {
        let mut p = Projectile {
            pos: Vec3::new(0.0, 100.0, 0.0),
            vel: Vec3::new(10.0, 0.0, 0.0),
        };
        for _ in 0..60 {
            p.step(16.0, DT);
        }
        assert!(close(p.pos.x, 10.0, 1e-3), "{}", p.pos);
        assert!(close(p.vel.y, -16.0, 1e-3), "{}", p.vel);
        // 先改速度再走：第 k 步往下走 16 · k · dt²，60 步一共 16 · dt² · (1 + … + 60) = 16 / 3600 · 1830。
        assert!(
            close(p.pos.y, 100.0 - 16.0 / 3600.0 * 1830.0, 1e-3),
            "{}",
            p.pos
        );
    }

    #[test]
    fn without_gravity_it_flies_straight() {
        let mut p = Projectile {
            pos: Vec3::ZERO,
            vel: Vec3::new(1.0, 2.0, 3.0),
        };
        p.step(0.0, 0.5);
        p.step(0.0, 0.5);
        assert!(
            p.pos.abs_diff_eq(Vec3::new(1.0, 2.0, 3.0), 1e-6),
            "{}",
            p.pos
        );
    }

    fn two_blocks(pos: IVec3) -> bool {
        pos == IVec3::new(3, 10, 0) || pos == IVec3::new(5, 10, 0)
    }

    #[test]
    fn a_sweep_finds_the_first_solid_block_and_how_far_its_face_is() {
        let hit = sweep(
            Vec3::new(0.5, 10.5, 0.5),
            Vec3::new(6.5, 10.5, 0.5),
            two_blocks,
        )
        .unwrap();
        assert_eq!(hit.block, IVec3::new(3, 10, 0));
        assert!(close(hit.distance, 2.5, 1e-5), "{hit:?}");
    }

    #[test]
    fn a_sweep_that_stops_short_of_a_block_hits_nothing() {
        let from = Vec3::new(0.5, 10.5, 0.5);
        assert_eq!(sweep(from, Vec3::new(2.9, 10.5, 0.5), two_blocks), None);
        // 正好停在方块的面上也算碰到。
        let hit = sweep(from, Vec3::new(3.0, 10.5, 0.5), two_blocks).unwrap();
        assert_eq!(hit.block, IVec3::new(3, 10, 0));
        assert!(close(hit.distance, 2.5, 1e-5), "{hit:?}");
    }

    #[test]
    fn a_diagonal_sweep_reports_the_distance_along_the_segment() {
        // 往右下 45° 走，y 从 10.5 降到 9 时（走了 1.5·√2）进入 y = 8 那一层，这时 x = 1.7。
        let hit = sweep(Vec3::new(0.2, 10.5, 0.5), Vec3::new(3.2, 7.5, 0.5), |pos| {
            pos.y < 9
        })
        .unwrap();
        assert_eq!(hit.block, IVec3::new(1, 8, 0));
        assert!(close(hit.distance, 1.5 * 2f32.sqrt(), 1e-4), "{hit:?}");
    }

    #[test]
    fn flying_a_step_reports_the_segment_it_swept() {
        let start = Vec3::new(0.5, 10.5, 0.5);
        let mut p = Projectile {
            pos: start,
            vel: Vec3::new(6.0, 0.0, 0.0),
        };
        let swept = p.fly(0.0, 0.5, |_| false);
        assert_eq!(swept.from, start);
        assert!(swept.dir.abs_diff_eq(Vec3::X, 1e-6), "{swept:?}");
        assert!(close(swept.reach, 3.0, 1e-5), "{swept:?}");
        assert_eq!(swept.block, None);
        assert!(p.pos.abs_diff_eq(start + Vec3::X * 3.0, 1e-5), "{}", p.pos);
    }

    #[test]
    fn a_step_into_a_block_stops_on_its_face_and_reaches_only_that_far() {
        let start = Vec3::new(0.5, 10.5, 0.5);
        let mut p = Projectile {
            pos: start,
            vel: Vec3::new(12.0, 0.0, 0.0),
        };
        let swept = p.fly(0.0, 0.5, two_blocks);
        assert_eq!(swept.block.map(|hit| hit.block), Some(IVec3::new(3, 10, 0)));
        // 只看到方块为止：找打中了谁的时候不能隔着方块。
        assert!(close(swept.reach, 2.5, 1e-5), "{swept:?}");
        // 停在方块的表面上，不在方块里面。
        assert!(
            p.pos.abs_diff_eq(Vec3::new(3.0, 10.5, 0.5), 1e-5),
            "{}",
            p.pos
        );
    }

    #[test]
    fn a_step_that_goes_nowhere_reaches_nothing() {
        // 直直往上抛，这一步正好停在最高点：速度先减成 0，再走 0 格。
        let at = Vec3::new(0.5, 10.5, 0.5);
        let mut p = Projectile {
            pos: at,
            vel: Vec3::new(0.0, 12.0 * DT, 0.0),
        };
        let swept = p.fly(12.0, DT, |_| true);
        assert_eq!(swept.reach, 0.0);
        assert_eq!(swept.dir, Vec3::ZERO);
        assert_eq!(swept.block, None);
        assert_eq!(p.pos, at);
    }

    #[test]
    fn a_zero_length_sweep_hits_nothing() {
        let at = Vec3::new(0.5, 10.5, 0.5);
        assert_eq!(sweep(at, at, |_| true), None);
    }
}
