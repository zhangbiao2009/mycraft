//! 剑、弓和箭的长方体模型（部件、层级变换见 model/mod.rs）。
//!
//! ## 剑
//!
//! 剑一直拿在右手，跟着视角走，所以它在**相机坐标**里摆好：相机在原点，x 向右、y 向上、看向 −Z。
//! 剑先在自己的坐标里搭好（握柄上端是原点，剑刃朝 +Y），再往前倾、往屏幕中间斜一点，
//! 挥砍时绕握柄往前下方劈，最后搬到右下角。最后乘上 `Camera::to_world()` 换到世界坐标，
//! 就能和怪物用同一条管线、同一个相机矩阵画（view 矩阵正好把它变回相机坐标）。
//!
//! ## 弓
//!
//! 拿着弓时，弓在右下角，也在相机坐标里摆好（和剑一样）。弓自己的坐标：握把中心是原点，
//! 弓竖着（+Y 朝上），射箭的方向是 −Z。所有部件都只绕 X 轴转，所以还是 `Part` 那一套：
//!
//! ```text
//!   侧面看（右边是 +Z，朝着玩家）        拉满时
//!
//!        ╲ 上弓臂（往后弯）               ╲
//!         ╲·                              ╲·
//!          │·  弓弦                         │ ·
//!   握把 ─ │ ·                       握把 ─ │   · ← 弦的中间往后拉 0.25，
//!          │·                               │ ·      箭尾搭在这里
//!         ╱·                              ╱·
//!        ╱ 下弓臂                         ╱
//! ```
//!
//! 弓弦是两段：从弦的中间（搭箭的地方）分别连到上下两个弓梢。没拉的时候两段正好接成一条直线；
//! 拉弓时中间往后（+Z）退，两段各自绕中间那一点转一个角度，还是从中间连到弓梢。
//! 弓梢和中间都在 x = 0 的平面里，所以这个角度也只是绕 X 轴转。
//!
//! ## 箭
//!
//! 箭在自己的坐标里搭好：箭尖是原点，朝 −Z，箭身往 +Z 那边伸 0.5 格。
//! 飞着的箭要朝着飞行的方向，这个方向可以是任何方向，不能只绕一个轴转了：
//! `Quat::from_rotation_arc(−Z, 方向)` 给出"把 −Z 转到这个方向"的最短的那个旋转
//! （转轴垂直于两个方向，转的角度是两个方向的夹角）。
//! 两个方向正好相反（往 +Z 飞）时这样的转轴有无数个，它会自己挑一个，转 180°。

use std::f32::consts::PI;

use glam::{Affine3A, Quat, Vec3};

use super::{BOX_VERTICES, EntityVertex, Part, about, parts_vertices};

/// 剑的颜色（线性值）：剑刃浅灰 sRGB (200, 200, 205)，护手深灰 (70, 70, 75)，剑柄棕色 (110, 70, 40)。
const BLADE: [f32; 3] = [0.578, 0.578, 0.610];
const GUARD: [f32; 3] = [0.061, 0.061, 0.070];
const HANDLE: [f32; 3] = [0.156, 0.061, 0.021];
/// 握柄上端在相机坐标里的位置：右下角，眼睛前方 0.8 格。
const GRIP: Vec3 = Vec3::new(0.5, -0.42, -0.8);
/// 静止时剑刃往前倾多少（弧度，绕 X 轴；负的让朝上的剑刃转向前方 −Z）。
const TILT: f32 = -0.9;
/// 静止时剑刃往屏幕中间斜多少（弧度，绕 Z 轴；正的让剑尖往左）。
const LEAN: f32 = 0.35;
/// 挥砍时最多往前下方劈多少（弧度）。
const CHOP: f32 = 1.0;
/// 握柄多长（格）：从护手往下 0.14 格。
pub(super) const HANDLE_LENGTH: f32 = 0.14;

/// 弓的颜色（线性值）：弓身棕色 sRGB (140, 90, 45)，弓弦浅灰 (220, 220, 220)。
const BOW_WOOD: [f32; 3] = [0.262, 0.102, 0.026];
const STRING: [f32; 3] = [0.716, 0.716, 0.716];
/// 握把中心在相机坐标里的位置：右下角，眼睛前方 0.9 格。比剑的握柄高一点：
/// 下弓臂有 0.3 格长，握得太低，下弓梢就贴着屏幕下边了。
pub(super) const BOW_GRIP: Vec3 = Vec3::new(0.38, -0.2, -0.9);
/// 弓斜多少（弧度，绕 Z 轴；正的让上弓梢往左）。负的：上弓梢往外（往右）斜，下弓臂往左下伸，
/// 离开袖子（袖子从拳头往右下伸出屏幕）。M9f 时是 +0.3，往中间斜，下弓臂正好藏在袖子后面，
/// 第一人称只看得到上半截弓（M10b 改的）。
const BOW_LEAN: f32 = -0.25;
/// 弓绕竖直方向转多少（弧度，绕 Y 轴；正的让箭头朝屏幕中间）。不转的话正好从弓的背后看过去，
/// 弓弦和弓身叠成一条线；转一点才看得出弓臂的弧度和弦。
const BOW_TURN: f32 = 0.2;
/// 弓臂往后弯多少（弧度，绕 X 轴）。
const LIMB_BEND: f32 = 0.35;
/// 上弓臂的转轴（握把上端）和末端的中心；下弓臂上下对称。
const LIMB_ROOT: Vec3 = Vec3::new(0.0, 0.07, 0.0);
const LIMB_END: Vec3 = Vec3::new(0.0, 0.32, 0.0);
/// 弓弦的粗细的一半。
const STRING_HALF: f32 = 0.006;
/// 拉满时弦的中间往后拉多少（格）。
const MAX_PULL: f32 = 0.25;
/// 搭在弦上的箭在握把左边多远（弓自己的坐标，−X 是屏幕中间那边）。
const NOCK_SIDE: f32 = -0.035;

/// 箭的颜色：箭头深灰、箭杆棕色（和剑的护手、剑柄一样），羽毛白色 sRGB (240, 240, 240)。
const FEATHER: [f32; 3] = [0.871, 0.871, 0.871];
/// 箭长多少（格）。
const ARROW_LENGTH: f32 = 0.5;
/// 一支箭有几个长方体、几个顶点。
const ARROW_BOXES: usize = 4;
/// 弓有几个长方体：握把、两段弓臂、两半弓弦。
pub(super) const BOW_BOXES: usize = 5;
pub(super) const ARROW_VERTICES: usize = ARROW_BOXES * BOX_VERTICES;

/// 剑的 3 个部件，剑自己的坐标：握柄上端（护手底面中心）是原点，剑刃朝 +Y。
pub(super) fn sword_parts() -> [Part; 3] {
    [
        Part::fixed([-0.02, -HANDLE_LENGTH, -0.02], [0.02, 0.0, 0.02], HANDLE),
        Part::fixed([-0.08, 0.0, -0.025], [0.08, 0.03, 0.025], GUARD),
        Part::fixed([-0.03, 0.03, -0.008], [0.03, 0.55, 0.008], BLADE),
    ]
}

/// 弓弦一半的长方体：从弦的中间 `nock` 连到弓梢 `tip`（两个点都在 x = 0 的平面里，见模块注释"弓"）。
/// 先在 `nock` 处竖着搭一根 0.012 粗的长条（往上或往下，看弓梢在哪边），再绕 `nock` 转到弓梢的方向。
fn string_half(nock: Vec3, tip: Vec3) -> Part {
    let to_tip = tip - nock;
    // 长条竖着搭的那一头：往上的一半在 +length，往下的一半在 −length。
    let end = to_tip.length().copysign(to_tip.y);
    // (0, end, 0) 绕 X 转 φ 得到 end · (0, cos φ, sin φ)，要等于 to_tip：tan φ = z / y，
    // 上下两半是同一个式子（往下那一半 y、z 的符号都跟着 end 一起反过来）。
    let angle = (to_tip.z / to_tip.y).atan();
    Part::swinging(
        (nock + Vec3::new(-STRING_HALF, end.min(0.0), -STRING_HALF)).to_array(),
        (nock + Vec3::new(STRING_HALF, end.max(0.0), STRING_HALF)).to_array(),
        nock,
        angle,
        STRING,
    )
}

/// 上弓梢（弓自己的坐标）：上弓臂末端的中心转过 `LIMB_BEND` 以后在哪。下弓梢上下对称。
pub(super) fn upper_tip() -> Vec3 {
    about(LIMB_ROOT, Affine3A::from_rotation_x(LIMB_BEND)).transform_point3(LIMB_END)
}

/// 弦的中间（搭箭的地方）：没拉时在两个弓梢的连线上，拉弓时往后 `pull` 格。
fn nock(pull: f32) -> Vec3 {
    Vec3::new(0.0, 0.0, upper_tip().z + pull)
}

/// 弓的 5 个部件（弓自己的坐标），弦的中间（搭箭的地方）在 `nock`。
fn bow_parts(nock: Vec3) -> [Part; BOW_BOXES] {
    let tip = upper_tip();
    let lower_tip = tip * Vec3::new(1.0, -1.0, 1.0);
    [
        Part::fixed([-0.025, -0.07, -0.025], [0.025, 0.07, 0.025], BOW_WOOD),
        Part::swinging(
            [-0.02, LIMB_ROOT.y, -0.015],
            [0.02, LIMB_END.y, 0.015],
            LIMB_ROOT,
            LIMB_BEND,
            BOW_WOOD,
        ),
        Part::swinging(
            [-0.02, -LIMB_END.y, -0.015],
            [0.02, -LIMB_ROOT.y, 0.015],
            -LIMB_ROOT,
            -LIMB_BEND,
            BOW_WOOD,
        ),
        string_half(nock, tip),
        string_half(nock, lower_tip),
    ]
}

/// 箭的 4 个部件，箭自己的坐标：箭尖是原点，朝 −Z。两片羽毛交叉成十字。
fn arrow_parts() -> [Part; ARROW_BOXES] {
    [
        Part::fixed([-0.025, -0.025, 0.0], [0.025, 0.025, 0.08], GUARD),
        Part::fixed(
            [-0.0125, -0.0125, 0.08],
            [0.0125, 0.0125, ARROW_LENGTH],
            HANDLE,
        ),
        Part::fixed([-0.04, -0.004, 0.38], [0.04, 0.004, 0.49], FEATHER),
        Part::fixed([-0.004, -0.04, 0.38], [0.004, 0.04, 0.49], FEATHER),
    ]
}

/// 右手里的剑的顶点（世界坐标）加到 `out` 后面。`to_world` 是 `Camera::to_world()`；
/// `progress` 是挥砍进度（0..1），没在挥时是 `None`。挥砍的角度按 `swing_arc` 变：
/// 从静止的位置劈下去，进度一半时劈得最深，再回到静止的位置。
pub(super) fn sword_vertices(
    to_world: Affine3A,
    progress: Option<f32>,
    out: &mut Vec<EntityVertex>,
) {
    // 从右往左：先往前倾，再往中间斜，再绕握柄往前下方劈，最后搬到右下角、换到世界坐标。
    parts_vertices(
        sword_parts(),
        sword_hand(to_world, progress) * sword_tilt(),
        out,
    );
}

/// 右手里的弓的顶点（世界坐标）加到 `out` 后面。`to_world` 是 `Camera::to_world()`；
/// `draw` 是拉弓的程度（0..=1），没在拉时是 `None`。拉弓时弦的中间往后拉 0.25 × d，
/// 一支箭搭在弦上（箭尾在弦的中间），跟着往后退。
pub(super) fn bow_vertices(to_world: Affine3A, draw: Option<f32>, out: &mut Vec<EntityVertex>) {
    bow_with_arrow(bow_pose(to_world), draw, out);
}

/// 第一人称的弓自己的坐标 → 世界坐标。
pub(super) fn bow_pose(to_world: Affine3A) -> Affine3A {
    // 从右往左：先转一点露出弓弦，再斜过来，再搬到右下角、换到世界坐标。
    bow_hand(to_world) * Affine3A::from_rotation_z(BOW_LEAN) * Affine3A::from_rotation_y(BOW_TURN)
}

/// 挥一下剑的弧线：挥砍进度 `progress`（0..1）从 0 变到 1 再回到 0，按 sin(π·进度) 变，
/// 进度一半时最大；没在挥（`None`）时是 0。第一人称剑往下劈多少、第三人称右臂往上甩多少
/// （见 figure.rs）都按它变，两边才对得上。
pub(super) fn swing_arc(progress: Option<f32>) -> f32 {
    progress.map_or(0.0, |p| (PI * p).sin())
}

/// 第一人称握剑的那只手的坐标系（相机坐标里，原点在握柄上端）：搬到右下角，再跟着挥砍绕握柄转。
/// 剑和手臂（见 figure.rs）都挂在它上面，所以挥剑时手和剑一起劈。
pub(super) fn sword_hand(to_world: Affine3A, progress: Option<f32>) -> Affine3A {
    to_world
        * Affine3A::from_translation(GRIP)
        * Affine3A::from_rotation_x(-CHOP * swing_arc(progress))
}

/// 剑在手里的姿势：先往前倾，再往屏幕中间斜。
pub(super) fn sword_tilt() -> Affine3A {
    Affine3A::from_rotation_z(LEAN) * Affine3A::from_rotation_x(TILT)
}

/// 第一人称握弓的那只手的坐标系：原点在握把中间，搬到右下角。
pub(super) fn bow_hand(to_world: Affine3A) -> Affine3A {
    to_world * Affine3A::from_translation(BOW_GRIP)
}

/// 弓（拉到 `draw`）的部件经过 `transform` 加到 `out` 后面；拉着的时候弦上再搭一支箭。
/// 第一人称（`bow_vertices`）和第三人称（figure.rs）都用它。
pub(super) fn bow_with_arrow(transform: Affine3A, draw: Option<f32>, out: &mut Vec<EntityVertex>) {
    let nock = nock(draw.unwrap_or(0.0) * MAX_PULL);
    parts_vertices(bow_parts(nock), transform, out);
    if draw.is_some() {
        // 箭尖在箭尾前面 0.5 格，箭尾搭在弦的中间。
        let tip = nock + Vec3::new(NOCK_SIDE, 0.0, -ARROW_LENGTH);
        parts_vertices(
            arrow_parts(),
            transform * Affine3A::from_translation(tip),
            out,
        );
    }
}

/// 所有要画的箭（`Arrows::shown`：箭尖, 速度）的顶点（世界坐标），加到 `out` 后面。
pub fn arrows(shown: impl Iterator<Item = (Vec3, Vec3)>, out: &mut Vec<EntityVertex>) {
    let (_, most) = shown.size_hint();
    out.reserve(most.unwrap_or(0) * ARROW_VERTICES);
    for (tip, vel) in shown {
        arrow_vertices(tip, vel, out);
    }
}

/// 一支箭的顶点（世界坐标）加到 `out` 后面：箭尖在 `tip`，朝着 `dir`（不用是单位向量）。
/// `dir` 是 0（直直往上射，正好在最高点停住的那一刻）时箭头朝下。
fn arrow_vertices(tip: Vec3, dir: Vec3, out: &mut Vec<EntityVertex>) {
    let turn = Quat::from_rotation_arc(Vec3::NEG_Z, dir.normalize_or(Vec3::NEG_Y));
    parts_vertices(
        arrow_parts(),
        Affine3A::from_rotation_translation(turn, tip),
        out,
    );
}

#[cfg(test)]
mod tests {
    use super::super::testing::{
        assert_srgb, average, base_of, bow, bow_at, position, sword, sword_at,
    };
    use super::*;

    // ---- 剑 ----

    /// 这个顶点是剑的哪个部件：剑刃、护手、剑柄。
    fn part_color(v: &EntityVertex) -> [f32; 3] {
        base_of(v, &[BLADE, GUARD, HANDLE])
    }

    /// 相机坐标里的顶点经过 `to_world` 以后。
    fn moved(vertices: Vec<EntityVertex>, to_world: Affine3A) -> Vec<EntityVertex> {
        vertices
            .into_iter()
            .map(|v| EntityVertex {
                position: to_world.transform_point3(position(&v)).to_array(),
                ..v
            })
            .collect()
    }

    fn some_camera() -> Affine3A {
        crate::camera::Camera::new(Vec3::new(3.0, 70.0, -2.0), 1.0, -0.3).to_world()
    }

    /// 剑尖（相机坐标里的剑）：离握柄超过 0.5 的顶点只有剑刃最远那一端的角
    /// （剑刃长 0.55，护手、柄离握柄都不到 0.15；挥砍是绕握柄转，距离不变），取平均。
    fn tip(vertices: &[EntityVertex]) -> Vec3 {
        average(
            vertices
                .iter()
                .map(position)
                .filter(|p| p.distance(GRIP) > 0.5),
        )
    }

    fn same_positions(a: &[EntityVertex], b: &[EntityVertex], eps: f32) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| position(a).abs_diff_eq(position(b), eps))
    }

    #[test]
    fn the_sword_rests_in_the_lower_right_in_front_of_the_near_plane() {
        for v in sword(None) {
            let p = position(&v);
            assert!(p.x > 0.0 && p.y < 0.0, "{p}");
            // 近裁剪面在 0.1：比它近的部分会被裁掉。
            assert!(p.z < -0.1, "{p}");
        }
    }

    #[test]
    fn the_blade_tip_is_on_screen_at_4_3_and_16_9() {
        let tip = tip(&sword(None));
        // 垂直视角 70°：上下看得到 y / −z < tan 35°；4:3 的窗口左右再乘 4/3（16:9 更宽）。
        let half = 35f32.to_radians().tan();
        assert!((tip.x / -tip.z).abs() < half * 4.0 / 3.0, "{tip}");
        assert!((tip.y / -tip.z).abs() < half, "{tip}");
    }

    #[test]
    fn a_swing_chops_forward_and_down_then_comes_back() {
        let rest = sword(None);
        let chop = tip(&sword(Some(0.5)));
        assert!(chop.y < tip(&rest).y - 0.2, "{chop} vs {}", tip(&rest));
        assert!(same_positions(&sword(Some(0.0)), &rest, 1e-5));
        assert!(same_positions(&sword(Some(1.0)), &rest, 1e-5));
    }

    #[test]
    fn the_sword_has_a_light_blade_a_dark_guard_and_a_brown_handle() {
        let vertices = sword(None);
        assert_eq!(vertices.len(), 3 * BOX_VERTICES);
        for base in [BLADE, GUARD, HANDLE] {
            let count = vertices.iter().filter(|v| part_color(v) == base).count();
            assert_eq!(count, BOX_VERTICES, "{base:?}");
        }
    }

    #[test]
    fn the_sword_follows_the_camera() {
        let to_world = some_camera();
        assert!(same_positions(
            &sword_at(to_world, None),
            &moved(sword(None), to_world),
            1e-4
        ));
    }

    // ---- 箭 ----

    fn arrow(tip: Vec3, dir: Vec3) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        arrow_vertices(tip, dir, &mut out);
        out
    }

    /// 顶点沿箭的方向（单位向量 `dir`）在箭尖前面多远：箭身上都是负的。
    fn along(v: &EntityVertex, tip: Vec3, dir: Vec3) -> f32 {
        (position(v) - tip).dot(dir)
    }

    #[test]
    fn an_arrow_is_0_5_long_and_points_along_its_direction() {
        let tip = Vec3::new(3.0, 4.0, 5.0);
        // +Z 正好和模型本来的朝向（−Z）相反，转法不唯一，也要转对。
        for dir in [
            Vec3::NEG_Z,
            Vec3::Z,
            Vec3::NEG_Y,
            Vec3::new(1.0, -1.0, 2.0).normalize(),
        ] {
            // 方向不用是单位向量（飞着的箭直接传速度）。
            let vertices = arrow(tip, dir * 40.0);
            assert_eq!(vertices.len(), ARROW_BOXES * BOX_VERTICES);
            for v in &vertices {
                let offset = position(v) - tip;
                let s = offset.dot(dir);
                assert!((-0.5 - 1e-4..=1e-4).contains(&s), "{dir}: {s}");
                assert!((offset - s * dir).length() < 0.06, "{dir}: {offset}");
            }
            assert!(vertices.iter().any(|v| along(v, tip, dir) > -0.01), "{dir}");
            assert!(vertices.iter().any(|v| along(v, tip, dir) < -0.49), "{dir}");
        }
    }

    /// `arrows`：`Arrows::shown` 给的每一支箭（箭尖, 速度）各画一支，按顺序接在 `out` 已有的顶点后面。
    #[test]
    fn every_shown_arrow_is_drawn_after_what_is_already_there() {
        let shown = [
            (Vec3::new(3.0, 4.0, 5.0), Vec3::NEG_Z * 40.0),
            (Vec3::ZERO, Vec3::X),
        ];
        let mut out = arrow(Vec3::ONE, Vec3::Y);
        let before = out.len();
        arrows(shown.into_iter(), &mut out);
        assert_eq!(out.len(), before + 2 * ARROW_VERTICES);
        let (first, second) = out[before..].split_at(ARROW_VERTICES);
        assert_eq!(first, arrow(shown[0].0, shown[0].1));
        assert_eq!(second, arrow(shown[1].0, shown[1].1));
    }

    #[test]
    fn an_arrow_has_a_dark_head_a_brown_shaft_and_white_feathers() {
        let (tip, dir) = (Vec3::ZERO, Vec3::new(1.0, -1.0, 2.0).normalize());
        let vertices = arrow(tip, dir);
        let of = |base: [f32; 3]| {
            vertices
                .iter()
                .filter(move |v| base_of(v, &[GUARD, HANDLE, FEATHER]) == base)
        };
        assert_eq!(of(GUARD).count(), BOX_VERTICES);
        assert_eq!(of(HANDLE).count(), BOX_VERTICES);
        assert_eq!(of(FEATHER).count(), 2 * BOX_VERTICES);
        assert!(of(GUARD).all(|v| along(v, tip, dir) > -0.1));
        assert!(of(FEATHER).all(|v| along(v, tip, dir) < -0.35));
        assert_srgb(FEATHER, [240, 240, 240]);
    }

    // ---- 弓 ----

    /// `base` 颜色的那些部件的顶点位置。
    fn colored(vertices: &[EntityVertex], base: [f32; 3]) -> Vec<Vec3> {
        let bases = [BOW_WOOD, STRING, GUARD, HANDLE, FEATHER];
        vertices
            .iter()
            .filter(|v| base_of(v, &bases) == base)
            .map(position)
            .collect()
    }

    /// 搭在弦上的箭：箭头、箭杆、羽毛三种颜色的顶点。
    fn nocked_arrow(vertices: &[EntityVertex]) -> Vec<Vec3> {
        [GUARD, HANDLE, FEATHER]
            .into_iter()
            .flat_map(|base| colored(vertices, base))
            .collect()
    }

    /// 最靠后（离相机最近、z 最大）的那个点的 z。
    fn rearmost(points: &[Vec3]) -> f32 {
        points.iter().map(|p| p.z).fold(f32::MIN, f32::max)
    }

    #[test]
    fn the_bow_is_brown_wood_with_a_light_grey_string() {
        let vertices = bow(None);
        assert_eq!(vertices.len(), 5 * BOX_VERTICES);
        assert_eq!(colored(&vertices, BOW_WOOD).len(), 3 * BOX_VERTICES);
        assert_eq!(colored(&vertices, STRING).len(), 2 * BOX_VERTICES);
        assert_srgb(BOW_WOOD, [140, 90, 45]);
        assert_srgb(STRING, [220, 220, 220]);
    }

    #[test]
    fn the_bow_is_held_on_the_right_in_front_of_the_near_plane() {
        for draw in [None, Some(0.0), Some(1.0)] {
            for v in bow(draw) {
                let p = position(&v);
                // 近裁剪面在 0.1：比它近的部分会被裁掉。
                assert!(p.x > 0.1 && p.z < -0.1, "{draw:?}: {p}");
            }
        }
    }

    #[test]
    fn the_drawn_string_and_arrow_stay_on_screen_at_4_3() {
        // 垂直视角 70°：上下看得到 y / −z < tan 35°；4:3 的窗口左右再乘 4/3。
        let half = 35f32.to_radians().tan();
        let vertices = bow(Some(1.0));
        let string = colored(&vertices, STRING);
        for p in string.into_iter().chain(nocked_arrow(&vertices)) {
            assert!(p.x / -p.z < half * 4.0 / 3.0, "{p}");
            assert!((p.y / -p.z).abs() < half, "{p}");
        }
    }

    #[test]
    fn drawing_pulls_the_string_back_up_to_0_25() {
        let rest = rearmost(&colored(&bow(None), STRING));
        for (draw, back) in [(0.5, 0.125), (1.0, 0.25)] {
            let pulled = rearmost(&colored(&bow(Some(draw)), STRING));
            assert!(
                (pulled - rest - back).abs() < 0.01,
                "{draw}: {}",
                pulled - rest
            );
        }
    }

    #[test]
    fn each_string_half_runs_from_the_nock_to_its_bow_tip() {
        let upper = upper_tip();
        let lower = upper * Vec3::new(1.0, -1.0, 1.0);
        for pull in [0.0, 0.1, MAX_PULL] {
            let nock = nock(pull);
            for tip in [upper, lower] {
                let part = string_half(nock, tip);
                // 长条远离弦中间的那一头的中心，转过去以后应该正好落在弓梢上。
                let far_y = if tip.y > 0.0 { part.max.y } else { part.min.y };
                let far_end = (part.min + part.max).with_y(0.0) / 2.0 + Vec3::Y * far_y;
                let end = about(part.pivot, Affine3A::from_rotation_x(part.angle))
                    .transform_point3(far_end);
                assert!(end.abs_diff_eq(tip, 1e-5), "{pull}: {end} vs {tip}");
            }
        }
    }

    #[test]
    fn an_arrow_is_nocked_only_while_drawing() {
        assert!(nocked_arrow(&bow(None)).is_empty());
        let start = bow(Some(0.0));
        assert_eq!(start.len(), (5 + ARROW_BOXES) * BOX_VERTICES);
        let back = rearmost(&nocked_arrow(&bow(Some(1.0)))) - rearmost(&nocked_arrow(&start));
        assert!((back - 0.25).abs() < 0.01, "{back}");
    }

    #[test]
    fn the_bow_follows_the_camera() {
        let to_world = some_camera();
        assert!(same_positions(
            &bow_at(to_world, Some(0.5)),
            &moved(bow(Some(0.5)), to_world),
            1e-4
        ));
    }
}
