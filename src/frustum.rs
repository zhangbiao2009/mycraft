//! 视锥剔除：看不见的区块不画。
//!
//! **视锥**是相机能看到的那块空间：一个被削掉尖的四棱锥，由 6 个平面围成——
//! 左、右、下、上，再加近平面和远平面。在它外面的东西画了也看不见
//! （GPU 会在裁剪阶段把它们的三角形全扔掉），白白占了 draw call 和顶点处理的时间。
//!
//! ```text
//!             远平面
//!        ┌───────────────┐
//!         \             /
//!   左平面  \   视锥   /  右平面        （从上往下看）
//!           \         /
//!            └───────┘ 近平面
//!               相机
//! ```
//!
//! **平面方程**：一个平面用 4 个数 `(a, b, c, d)` 表示，`n = (a, b, c)` 是法线。
//! 对空间里任意一点 `p`，`n·p + d` 的正负号说明 `p` 在平面的哪一边：
//! 这里 6 个平面的法线都朝视锥里面，所以 `n·p + d ≥ 0` 就是"在这个平面的里侧"。
//! 一个点在 6 个平面的里侧，它才在视锥里。
//!
//! **Gribb–Hartmann**：6 个平面可以直接从 view-projection 矩阵 `M` 里读出来。
//! 一个世界坐标的点 `p` 乘以 `M` 得到裁剪坐标 `(x, y, z, w)`。它能被看见，当且仅当
//!
//! ```text
//! -w ≤ x ≤ w      -w ≤ y ≤ w      0 ≤ z ≤ w
//! ```
//!
//! 而 `x` 就是矩阵第 1 行和 `(p, 1)` 的点乘：`x = row0·(p, 1)`，同样 `w = row3·(p, 1)`。所以
//!
//! ```text
//! x ≥ -w   ⇔   row3·(p, 1) + row0·(p, 1) ≥ 0   ⇔   (row3 + row0)·(p, 1) ≥ 0
//! ```
//!
//! `(row3 + row0)` 这 4 个数就是左平面的 `(a, b, c, d)`。其余 5 个同理：
//! 右 `row3 - row0`，下 `row3 + row1`，上 `row3 - row1`，近 `row2`，远 `row3 - row2`。
//!
//! **近平面只取第 3 行（`row2`）**：网上的教程大多按 OpenGL 写，OpenGL 的深度范围是
//! `-w ≤ z ≤ w`，近平面是 `row3 + row2`。wgpu 的深度范围是 `0 ≤ z ≤ w`（相机用的是
//! `directx` 投影，见 camera.rs），近平面的不等式是 `z ≥ 0`，也就是 `row2·(p, 1) ≥ 0`。
//! 照抄 OpenGL 的公式不会出大错（近平面挪到了相机和真正的近平面之间，只会多画一点），
//! 但它不是我们用的投影。
//!
//! 平面**不用归一化**：把 `(a, b, c, d)` 同时乘一个正数，正负号不变。
//! 我们只看正负号，不算点到平面的距离，所以省掉这一步。
//!
//! **盒子和视锥的测法**：区块用一个和坐标轴对齐的盒子（AABB，见 collision.rs）包住。
//! 对每个平面，取盒子在法线方向上最远的那个角——这个角都在平面外侧，整个盒子就都在外侧，可以不画。
//!
//! ```text
//!         法线 →
//!   外侧  │  里侧         ┌───┐
//!         │               │   ●  ← 法线方向上最远的角：它在里侧，盒子就可能看得见
//!   ┌───┐ │               └───┘
//!   │   ● │  ← 最远的角也在外侧：整个盒子在外面
//!   └───┘ │
//! ```
//!
//! 这个测法**宁可多画、不会少画**：盒子在视锥某个角的外面、却不完全在任何一个平面外侧时，
//! 会被判成"在里面"。多画一个区块没关系，GPU 会把看不见的三角形裁掉；
//! 反过来，把看得见的区块剔掉，画面上就缺了一块。

use glam::{Mat4, Vec3, Vec4};

use crate::collision::Aabb;

/// 视锥：6 个平面，法线都朝里（见模块注释）。顺序是左、右、下、上、近、远。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frustum {
    /// 每个平面的 `(a, b, c, d)`：xyz 是法线 `n`，w 是 `d`。没有归一化。
    planes: [Vec4; 6],
}

impl Frustum {
    /// 从 view-projection 矩阵取出 6 个平面（Gribb–Hartmann，见模块注释）。
    pub fn from_view_proj(view_proj: Mat4) -> Frustum {
        let [x, y, z, w] = [0, 1, 2, 3].map(|i| view_proj.row(i));
        Frustum {
            // 近平面是 z 而不是 w + z：wgpu 的深度范围是 0..1（见模块注释）
            planes: [w + x, w - x, w + y, w - y, z, w - z],
        }
    }

    /// 盒子有没有可能在视锥里：只要有一个平面，盒子整个在它外侧，就不在；否则算在
    /// （宁可多画、不会少画，见模块注释）。
    pub fn intersects(&self, aabb: &Aabb) -> bool {
        self.planes.iter().all(|plane| {
            let normal = plane.truncate();
            // 盒子在法线方向上最远的角：法线哪一维朝正，那一维就取最大值，否则取最小值
            let corner = Vec3::select(normal.cmpge(Vec3::ZERO), aabb.max, aabb.min);
            normal.dot(corner) + plane.w >= 0.0
        })
    }
}

/// F3 冻结视锥：记住冻结那一刻的视锥。冻结以后画面照常跟着相机，
/// 剔除却一直用记住的那个，飞出去就能从外面看到哪些区块没有画。
#[derive(Default)]
pub struct FrustumFreeze {
    /// 冻结时记下的视锥；没冻结时是 `None`。
    frozen: Option<Frustum>,
}

impl FrustumFreeze {
    /// 这一帧剔除用的视锥。`freeze` 是 F3 开关，`current` 是相机这一帧的视锥。
    ///
    /// 冻结时：第一帧记下 `current`，之后一直返回它。解冻时忘掉，下次冻结时重新记。
    pub fn frustum(&mut self, freeze: bool, current: Frustum) -> Frustum {
        if freeze {
            *self.frozen.get_or_insert(current)
        } else {
            self.frozen = None;
            current
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;

    /// 相机在 `position`、朝向 `yaw` / `pitch`（弧度）时的视锥，宽高比 1。
    fn frustum_at(position: Vec3, yaw: f32, pitch: f32) -> Frustum {
        Frustum::from_view_proj(Camera::new(position, yaw, pitch).view_proj(1.0))
    }

    /// 相机在原点，看向 -Z。
    fn looking_down_negative_z() -> Frustum {
        frustum_at(Vec3::ZERO, 0.0, 0.0)
    }

    fn aabb(min: [f32; 3], max: [f32; 3]) -> Aabb {
        Aabb {
            min: Vec3::from(min),
            max: Vec3::from(max),
        }
    }

    #[test]
    fn a_box_straight_ahead_is_inside() {
        assert!(looking_down_negative_z().intersects(&aabb([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0])));
    }

    #[test]
    fn a_box_behind_the_camera_is_outside() {
        assert!(!looking_down_negative_z().intersects(&aabb([-1.0, -1.0, 9.0], [1.0, 1.0, 11.0])));
    }

    #[test]
    fn a_chunk_right_behind_the_camera_is_outside() {
        // 紧贴在身后、横跨视线延长线的一整个区块。左右上下 4 个平面各取自己方向上最远的角，
        // 都觉得盒子"有一部分在里侧"；只有近平面能把它排除（见模块注释"宁可多画"那一段）。
        assert!(!looking_down_negative_z().intersects(&aabb([-8.0, -10.0, 0.5], [8.0, 5.0, 16.5])));
    }

    #[test]
    fn boxes_past_the_left_right_top_and_bottom_edges_are_outside() {
        let frustum = looking_down_negative_z();
        // 距离 9–11 处视野的半宽最多 7.7，这 4 个盒子都在 20 以外
        assert!(!frustum.intersects(&aabb([20.0, -1.0, -11.0], [22.0, 1.0, -9.0])));
        assert!(!frustum.intersects(&aabb([-22.0, -1.0, -11.0], [-20.0, 1.0, -9.0])));
        assert!(!frustum.intersects(&aabb([-1.0, 20.0, -11.0], [1.0, 22.0, -9.0])));
        assert!(!frustum.intersects(&aabb([-1.0, -22.0, -11.0], [1.0, -20.0, -9.0])));
        // 同样距离、离中心 5–6 的在视野里
        assert!(frustum.intersects(&aabb([5.0, -1.0, -11.0], [6.0, 1.0, -9.0])));
        assert!(frustum.intersects(&aabb([-1.0, -6.0, -11.0], [1.0, -5.0, -9.0])));
    }

    #[test]
    fn a_box_beyond_the_far_plane_is_outside() {
        let frustum = looking_down_negative_z();
        assert!(!frustum.intersects(&aabb([-1.0, -1.0, -1100.0], [1.0, 1.0, -1050.0])));
        assert!(frustum.intersects(&aabb([-1.0, -1.0, -990.0], [1.0, 1.0, -980.0])));
    }

    #[test]
    fn a_box_between_the_camera_and_the_near_plane_is_outside() {
        // wgpu 的深度是 0..1：近平面在 z = -0.1。按 OpenGL 的公式（第 4 行 + 第 3 行）取近平面，
        // 它会落在 z = -0.05，这个盒子就被当成在里面了。
        let frustum = looking_down_negative_z();
        assert!(!frustum.intersects(&aabb([-0.01, -0.01, -0.09], [0.01, 0.01, -0.06])));
        assert!(frustum.intersects(&aabb([-0.01, -0.01, -0.2], [0.01, 0.01, -0.15])));
    }

    #[test]
    fn a_box_crossing_an_edge_of_the_view_is_inside() {
        assert!(
            looking_down_negative_z().intersects(&aabb([-100.0, -1.0, -11.0], [100.0, 1.0, -9.0]))
        );
    }

    #[test]
    fn the_box_the_camera_is_in_is_inside() {
        assert!(looking_down_negative_z().intersects(&aabb([-8.0, -8.0, -8.0], [8.0, 8.0, 8.0])));
    }

    #[test]
    fn follows_where_the_camera_is_and_where_it_looks() {
        // 在 (100, 70, 100)，yaw 90° 看向 +X：正前方的在，原来"前方"（-Z）的那边现在在左手边，不在
        let east = frustum_at(Vec3::new(100.0, 70.0, 100.0), 90f32.to_radians(), 0.0);
        assert!(east.intersects(&aabb([109.0, 69.0, 99.0], [111.0, 71.0, 101.0])));
        assert!(!east.intersects(&aabb([99.0, 69.0, 89.0], [101.0, 71.0, 91.0])));
        // 在 (0, 100, 0) 低头 60°：斜下方 50 格处的在，正前方水平 50 格处的不在（偏了 60°，视野半角只有 35°）
        let down = frustum_at(Vec3::new(0.0, 100.0, 0.0), 0.0, -60f32.to_radians());
        assert!(down.intersects(&aabb([-1.0, 56.0, -26.0], [1.0, 58.0, -24.0])));
        assert!(!down.intersects(&aabb([-1.0, 99.0, -51.0], [1.0, 101.0, -49.0])));
    }

    #[test]
    fn a_frozen_frustum_stays_where_it_was_frozen() {
        let first = looking_down_negative_z();
        let later = frustum_at(Vec3::new(50.0, 0.0, 0.0), 1.0, 0.0);
        let mut freeze = FrustumFreeze::default();
        assert_eq!(freeze.frustum(true, first), first);
        assert_eq!(freeze.frustum(true, later), first);
    }

    #[test]
    fn unfreezing_follows_the_camera_again_and_freezing_again_takes_the_new_view() {
        let first = looking_down_negative_z();
        let second = frustum_at(Vec3::new(50.0, 0.0, 0.0), 1.0, 0.0);
        let third = frustum_at(Vec3::new(0.0, 0.0, 50.0), 2.0, 0.0);
        let mut freeze = FrustumFreeze::default();
        freeze.frustum(true, first);
        assert_eq!(freeze.frustum(false, second), second);
        assert_eq!(freeze.frustum(true, third), third);
        assert_eq!(freeze.frustum(true, first), third);
    }
}
