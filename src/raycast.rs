//! 射线拾取：从相机沿视线方向射出一条射线，找到它碰到的第一个实心方块。
//!
//! 为什么不能按固定步长采样（比如每走 0.1 格看一次脚下是哪一格）：
//!
//! ```text
//!   ┌─────┬─────┬─────┐
//!   │     │     │    ╱│
//!   │     │     │  ╱  │
//!   ├─────┼─────┼╱────┤   射线 o 斜着往右上走，只擦过 A 的一个角。
//!   │     │     ╱ A   │   1. 采样点可能一个落在 A 左边、下一个已经落在 A 上面，A 被跳过了；
//!   │     │   ╱ │     │   2. 就算采到了 A，也不知道射线是从 A 的左面还是下面进去的，
//!   ├─────┼─╱───┼─────┤      而放方块要放在"进去的那个面"外面。
//!   │     o     │     │
//!   └─────┴─────┴─────┘
//! ```
//!
//! 体素 DDA（Amanatides & Woo，1987）：射线每次只跨过一条格线，进入相邻的一格，
//! 所以它经过的每一格都会按顺序被检查到，一格也不漏。跨过的是哪个轴上的格线，
//! 就知道是从哪个面进去的。

use glam::{IVec3, Vec3};

/// 射线碰到的方块，以及射线是从它的哪个面进去的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// 命中的方块坐标。
    pub block: IVec3,
    /// 命中面朝外的方向（指向射线来的那一边）。`block + normal` 就是放新方块的格子。
    pub normal: IVec3,
}

/// 从 `origin` 沿 `direction` 射出射线，返回最先碰到的实心方块（`is_solid` 返回 true 的格子）。
///
/// - `direction` 不需要是单位向量，长度为 0 时什么也碰不到；
/// - 射线**进入**某一格时走过的距离不超过 `max_distance`，才检查这一格；
/// - `origin` 所在的那一格不检查：相机飞进方块里面时，选中的是前面的方块，而不是自己所在的这一格。
pub fn raycast(
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    is_solid: impl Fn(IVec3) -> bool,
) -> Option<RayHit> {
    raycast_with_distance(origin, direction, max_distance, is_solid).map(|(hit, _)| hit)
}

/// 和 `raycast` 一样，再加上射线进入碰到的那一格时走了多远（格）。
/// 这个距离 DDA 本来就知道：跨过的那条格线的 `t_max`（见下面的图）。
pub fn raycast_with_distance(
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    is_solid: impl Fn(IVec3) -> bool,
) -> Option<(RayHit, f32)> {
    // 归一化以后，"沿射线走了 t"就是走了 t 格的距离，可以直接和 max_distance 比。
    let dir = direction.try_normalize()?;
    let mut cell = origin.floor().as_ivec3();

    // 每个轴各记三个量（下面的图只画了 x 轴）：
    //
    //   x =    2         3         4         5
    //          │    o────┼─────────┼─────────┼──→ 射线
    //          │         │         │         │
    //               ↑    ↑
    //            origin  第一条格线：t_max.x = 走到这里的距离
    //                    ├─────────┤
    //                    t_delta.x = 跨过一整格要走的距离 = 1 / |dir.x|
    //
    // - step：沿这个轴往哪边走，+1 或 -1；
    // - t_max：再走多远会跨过这个轴上的下一条格线；
    // - t_delta：跨过一条格线以后，再走多远会跨过下一条。
    //
    // 方向分量为 0 的轴永远跨不过格线，t_max、t_delta 都是无穷大，不能用除法算：
    // 起点正好在格线上时，(格线 - 起点) / 0 = 0 / 0 = NaN，NaN 和谁比较都是 false，
    // 下面"挑最小的 t_max"就会挑错轴。
    let mut step = IVec3::ZERO;
    let mut t_max = Vec3::INFINITY;
    let mut t_delta = Vec3::INFINITY;
    for axis in 0..3 {
        let d = dir[axis];
        if d == 0.0 {
            continue;
        }
        step[axis] = if d > 0.0 { 1 } else { -1 };
        t_delta[axis] = 1.0 / d.abs();
        // 往正方向走，下一条格线是这一格的上界 cell + 1；往负方向走，是下界 cell。
        let boundary = cell[axis] as f32 + if d > 0.0 { 1.0 } else { 0.0 };
        t_max[axis] = (boundary - origin[axis]) / d;
    }

    loop {
        // 三个轴里哪条格线最近，就先跨过哪条。一样近时（射线正好穿过格子的棱或角）
        // 取编号小的轴，先跨哪条都对。
        let axis = t_max.min_position();
        if t_max[axis] > max_distance {
            return None;
        }
        cell[axis] += step[axis];
        if is_solid(cell) {
            // 沿 +X 走跨过格线，是从新格子的 -X 面进去的：法线和前进方向相反。
            let mut normal = IVec3::ZERO;
            normal[axis] = -step[axis];
            return Some((
                RayHit {
                    block: cell,
                    normal,
                },
                t_max[axis],
            ));
        }
        t_max[axis] += t_delta[axis];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只有 `cells` 里的格子是实心的。
    fn solid_at(cells: &[IVec3]) -> impl Fn(IVec3) -> bool + '_ {
        move |p| cells.contains(&p)
    }

    #[test]
    fn hits_the_floor_below_with_an_upward_normal() {
        let hit = raycast(
            Vec3::new(0.5, 5.5, 0.5),
            Vec3::NEG_Y,
            6.0,
            solid_at(&[IVec3::new(0, 2, 0)]),
        );
        assert_eq!(
            hit,
            Some(RayHit {
                block: IVec3::new(0, 2, 0),
                normal: IVec3::Y
            })
        );
    }

    #[test]
    fn hits_a_wall_ahead_with_a_normal_pointing_back() {
        let hit = raycast(
            Vec3::splat(0.5),
            Vec3::X,
            6.0,
            solid_at(&[IVec3::new(3, 0, 0)]),
        );
        assert_eq!(
            hit,
            Some(RayHit {
                block: IVec3::new(3, 0, 0),
                normal: IVec3::NEG_X
            })
        );
    }

    #[test]
    fn works_at_negative_coordinates() {
        // 从 (-0.5, 0.5, -0.5) 往 -X 看：经过 x = -2，在 x = -3 命中，是从它的 +X 面进去的。
        let hit = raycast(
            Vec3::new(-0.5, 0.5, -0.5),
            Vec3::NEG_X,
            6.0,
            solid_at(&[IVec3::new(-3, 0, -1)]),
        );
        assert_eq!(
            hit,
            Some(RayHit {
                block: IVec3::new(-3, 0, -1),
                normal: IVec3::X
            })
        );
    }

    #[test]
    fn a_diagonal_ray_reports_the_face_it_entered_through() {
        // 方向 (2, 1, 0)：先跨过 x = 1 进入 (1, 0, 0)，再跨过 y = 1 进入 (1, 1, 0)，是从下面进去的。
        let hit = raycast(
            Vec3::splat(0.5),
            Vec3::new(2.0, 1.0, 0.0),
            6.0,
            solid_at(&[IVec3::new(1, 1, 0)]),
        );
        assert_eq!(
            hit,
            Some(RayHit {
                block: IVec3::new(1, 1, 0),
                normal: IVec3::NEG_Y
            })
        );
    }

    /// 斜着、很平缓的射线：按顺序经过它穿过的每一格，一格不漏、也不多。
    /// 方向 (4, 1, 0)、从 (0.5, 0.5) 出发：到 x = 2.5 时 y 才升到 1，到 x = 6.5 才升到 2（已经超过 6 格）。
    #[test]
    fn a_shallow_diagonal_ray_visits_every_cell_it_crosses_in_order() {
        let visited = std::cell::RefCell::new(Vec::new());
        let hit = raycast(Vec3::splat(0.5), Vec3::new(4.0, 1.0, 0.0), 6.0, |p| {
            visited.borrow_mut().push(p);
            false
        });
        assert_eq!(hit, None);
        let expected = [(1, 0), (2, 0), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)]
            .map(|(x, y)| IVec3::new(x, y, 0));
        assert_eq!(*visited.borrow(), expected);
    }

    #[test]
    fn zero_direction_components_never_move_along_those_axes() {
        // 起点正好在格线上（x = 2.0、y = 5.0），方向只有 z 分量：x、y 轴上不能算出 0 / 0 = NaN。
        let visited = std::cell::RefCell::new(Vec::new());
        let hit = raycast(Vec3::new(2.0, 5.0, 0.5), Vec3::Z, 6.0, |p| {
            visited.borrow_mut().push(p);
            p.z == 3
        });
        assert_eq!(
            hit,
            Some(RayHit {
                block: IVec3::new(2, 5, 3),
                normal: IVec3::NEG_Z
            })
        );
        assert!(visited.borrow().iter().all(|p| p.x == 2 && p.y == 5));
    }

    #[test]
    fn nothing_beyond_the_reach_is_hit() {
        // 起点 x = 0.5：x = 6 那一格在 5.5 处进入，够得着；x = 7 在 6.5 处进入，够不着。
        let start = Vec3::splat(0.5);
        assert!(raycast(start, Vec3::X, 6.0, solid_at(&[IVec3::new(6, 0, 0)])).is_some());
        assert_eq!(
            raycast(start, Vec3::X, 6.0, solid_at(&[IVec3::new(7, 0, 0)])),
            None
        );
    }

    /// "不超过"包括正好等于：从格线 x = 0 出发，x = 6 那一格正好在走了 6.0 时进入，够得着。
    /// （1.0 + 1.0 + …… 在浮点数里是精确的，所以这里真的是"正好"。）
    #[test]
    fn a_block_entered_exactly_at_the_reach_is_hit() {
        let hit = raycast(
            Vec3::new(0.0, 0.5, 0.5),
            Vec3::X,
            6.0,
            solid_at(&[IVec3::new(6, 0, 0)]),
        );
        assert_eq!(hit.map(|h| h.block), Some(IVec3::new(6, 0, 0)));
    }

    #[test]
    fn the_block_the_ray_starts_in_is_ignored() {
        let inside = IVec3::ZERO;
        assert_eq!(
            raycast(Vec3::splat(0.5), Vec3::X, 6.0, solid_at(&[inside])),
            None
        );
        let hit = raycast(
            Vec3::splat(0.5),
            Vec3::X,
            6.0,
            solid_at(&[inside, IVec3::new(2, 0, 0)]),
        );
        assert_eq!(
            hit,
            Some(RayHit {
                block: IVec3::new(2, 0, 0),
                normal: IVec3::NEG_X
            })
        );
    }

    #[test]
    fn a_zero_direction_hits_nothing() {
        assert_eq!(raycast(Vec3::splat(0.5), Vec3::ZERO, 6.0, |_| true), None);
    }
}
