//! 怪物和剑的长方体模型 → 顶点。纯函数，不碰 GPU（GPU 那边见 renderer/entity.rs）。
//!
//! ## 层级变换
//!
//! 每个部件是一个长方体，先在"本地坐标"里摆好：脚底中心是原点，面朝 −Z，单位是格。
//! 一个顶点要经过三步才到世界里：
//!
//! 1. 四肢绕自己的转轴（髋、肩）绕 X 轴摆：先把转轴平移到原点，转，再平移回去；
//! 2. 整个身体绕 Y 轴转身，面朝 `camera::heading(yaw)`；
//! 3. 平移到脚底的位置。
//!
//! 写成矩阵是 `平移(脚底) · 绕 Y 转(−yaw) · 平移(转轴) · 绕 X 转(角度) · 平移(−转轴)`，
//! 从右往左作用在顶点上。转身用 −yaw，是因为 heading(yaw) = (sin yaw, 0, −cos yaw)：
//! 把本地的前方 (0, 0, −1) 绕 Y 转 −yaw，正好得到它。
//!
//! ## 倒下
//!
//! 死了的怪物绕本地 Z 轴（前后方向）转 90°，往自己的左边（本地 −X）倒。
//! 转轴不放在脚底中心，而放在最左边那条线上（x = −0.42，手臂的外侧）：
//! 绕中心转的话，身体的左半边会转到地面以下；绕左边缘转，整个身体都在地面以上，
//! 像一块木板从左边那条棱倒下去。这一步夹在"转身"和"四肢摆动"之间：
//! `平移(脚底) · 绕 Y 转(−yaw) · 平移(转轴) · 绕 Z 转(倒下的角度) · 平移(−转轴) · 四肢`。
//!
//! ## 火药桶
//!
//! 火药桶是竖着的木桶站在两条短腿上，和泥巴人用同一套部件和变换，只是部件表不同。
//! 引信烧着时它慢慢胀大：在所有部件外面再乘一个"均匀放大"，放在倒下之后、四肢之前。
//! 放大是以本地原点（脚底中心）为中心的，所以脚还踩在地上，只是往上、往四周变大；
//! 要是以身体中心为中心放大，腿就会陷进地里。
//!
//! ## 剑
//!
//! 剑一直拿在右手，跟着视角走，所以它在**相机坐标**里摆好：相机在原点，x 向右、y 向上、看向 −Z。
//! 剑先在自己的坐标里搭好（握柄上端是原点，剑刃朝 +Y），再往前倾、往屏幕中间斜一点，
//! 挥砍时绕握柄往前下方劈，最后搬到右下角。最后乘上 `Camera::to_world()` 换到世界坐标，
//! 就能和怪物用同一条管线、同一个相机矩阵画（view 矩阵正好把它变回相机坐标）。
//!
//! ## 绕序和背面剔除
//!
//! 每个面的 4 个角和方块用同一张表（`mesher::face_corners`），也一样拆成 0-1-2、0-2-3
//! 两个三角形（`mesher::QUAD_TRIANGLES`），从外面看是逆时针。
//! 旋转和平移不会把盒子翻成镜像，变换以后从外面看还是逆时针，
//! 所以背面剔除照样对。（只有缩放成负数这种"照镜子"的变换才会翻转绕序；
//! 这里只把单位立方体按 min..max 正向拉伸。）

use std::f32::consts::{FRAC_PI_2, PI};

use glam::{Affine3A, Vec3};

use super::MobKind;
use crate::world::block::Face;
use crate::world::mesher::{QUAD_TRIANGLES, face_corners, face_shade};

/// 一个长方体的顶点数：6 个面 × 2 个三角形 × 3 个顶点。
pub(super) const BOX_VERTICES: usize = 36;
/// 一个怪物最多几个顶点：泥巴人 8 个长方体（两条腿、身体、两条手臂、头、两只眼睛），
/// 火药桶也是 8 个（两条腿、桶身、两圈铁箍、引信、两只眼睛）。
pub(super) const MAX_VERTICES_PER_MOB: usize = 8 * BOX_VERTICES;

/// 泥巴人的颜色（线性值，surface 是 sRGB 格式，输出时 GPU 会换算）。
/// 黑灰色的泥：sRGB (60, 58, 62)；腿深一点：(40, 38, 42)；眼睛是发光的橙色：(255, 150, 30)。
/// 原来是泥土褐色，和土、树干几乎一个颜色，远处看不出来；黑灰色在草地、土、沙子、石头上都是最暗的一块。
const MUD: [f32; 3] = [0.045, 0.042, 0.048];
const LEG: [f32; 3] = [0.021, 0.019, 0.023];
const EYE: [f32; 3] = [1.0, 0.305, 0.013];

/// 火药桶的颜色（线性值）：桶身刷了红漆 sRGB (180, 35, 30)，腿深红 (110, 25, 22)，
/// 铁箍深灰 (60, 60, 65)，引信近黑 (40, 35, 30)，眼睛白色（不变暗）。
/// 地上没有这么红的方块，远处一眼就能认出来。
const RED_PAINT: [f32; 3] = [0.456, 0.017, 0.013];
const KEG_LEG: [f32; 3] = [0.156, 0.0097, 0.008];
const IRON: [f32; 3] = [0.045, 0.045, 0.053];
const FUSE: [f32; 3] = [0.021, 0.017, 0.013];
const KEG_EYE: [f32; 3] = [1.0, 1.0, 1.0];
/// 火药桶的腿绕这条（平行于 X 轴的）线摆：桶底。
const KEG_HIP: Vec3 = Vec3::new(0.0, 0.25, 0.0);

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

/// 爆炸处的立方体：橙黄色 sRGB (255, 190, 40)，不变暗；0.25 秒内边长从 1 格涨到 4 格，然后消失。
const BLAST_ORANGE: [f32; 3] = [1.0, 0.515, 0.021];
pub(super) const BLAST_TIME: f32 = 0.25;
const BLAST_GROWTH: f32 = 3.0;

/// 被砍中时变红：颜色和纯红各取一半（再按面的朝向变暗）。
const HURT_RED: [f32; 3] = [1.0, 0.0, 0.0];
/// 火药桶的引信烧着时闪白：颜色和白色各取一半。
const FLASH_WHITE: [f32; 3] = [1.0, 1.0, 1.0];

/// 倒下时绕这条（平行于 Z 轴的）线转：身体最左边（手臂外侧）贴地的那条线。
const FALL_PIVOT: Vec3 = Vec3::new(-0.42, 0.0, 0.0);

/// 髋和肩：腿、手臂绕这两条（平行于 X 轴的）线摆。
const HIP: Vec3 = Vec3::new(0.0, 0.5, 0.0);
const SHOULDER: Vec3 = Vec3::new(0.0, 1.05, 0.0);

/// 怪物的一个顶点：世界坐标和颜色（已经按面的朝向变暗）。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct EntityVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

/// 画一个怪物需要知道的全部：什么怪、脚底在哪、面朝哪、四肢摆了多少（弧度）、
/// 是不是红的（刚挨了一剑）、倒下了多少（0 站着，1 躺平）、
/// 是不是白的（火药桶的引信烧着时一闪一闪）、放大了多少倍（火药桶快爆炸时变大）。
pub(super) struct Pose {
    pub kind: MobKind,
    pub feet: Vec3,
    pub yaw: f32,
    pub swing: f32,
    pub red: bool,
    pub fall: f32,
    pub white: bool,
    pub scale: f32,
}

/// 模型的一个部件：本地坐标里 `min`..`max` 的长方体，绕过 `pivot` 的 X 轴转 `angle`。
struct Part {
    min: Vec3,
    max: Vec3,
    pivot: Vec3,
    angle: f32,
    color: [f32; 3],
    /// 按面的朝向变暗。眼睛不变暗：看起来像自己在发光。
    shaded: bool,
}

impl Part {
    /// 不动的部件。
    fn fixed(min: [f32; 3], max: [f32; 3], color: [f32; 3]) -> Part {
        Part {
            min: Vec3::from_array(min),
            max: Vec3::from_array(max),
            pivot: Vec3::ZERO,
            angle: 0.0,
            color,
            shaded: true,
        }
    }

    /// 绕 `pivot` 摆 `angle` 的部件（四肢）。正角度让下端往前（−Z）。
    fn swinging(min: [f32; 3], max: [f32; 3], pivot: Vec3, angle: f32, color: [f32; 3]) -> Part {
        Part {
            pivot,
            angle,
            ..Part::fixed(min, max, color)
        }
    }

    /// 眼睛：不变暗。
    fn glowing(min: [f32; 3], max: [f32; 3], color: [f32; 3]) -> Part {
        Part {
            shaded: false,
            ..Part::fixed(min, max, color)
        }
    }
}

/// 泥巴人的 8 个部件。左边是 −X（面朝 −Z 时，左手在 −X 那边）。
/// 走路时左腿和右臂一起往前，右腿和左臂一起往后，像人走路一样。
fn mudling(swing: f32) -> [Part; 8] {
    [
        Part::swinging([-0.24, 0.0, -0.12], [-0.02, 0.5, 0.12], HIP, swing, LEG),
        Part::swinging([0.02, 0.0, -0.12], [0.24, 0.5, 0.12], HIP, -swing, LEG),
        Part::fixed([-0.26, 0.5, -0.16], [0.26, 1.1, 0.16], MUD),
        Part::swinging(
            [-0.42, 0.55, -0.1],
            [-0.26, 1.1, 0.1],
            SHOULDER,
            -swing,
            MUD,
        ),
        Part::swinging([0.26, 0.55, -0.1], [0.42, 1.1, 0.1], SHOULDER, swing, MUD),
        Part::fixed([-0.25, 1.1, -0.25], [0.25, 1.6, 0.25], MUD),
        // 眼睛比脸（z = −0.25）往前凸出 0.02 格：贴在同一个平面上会 z-fighting。
        Part::glowing([-0.17, 1.36, -0.27], [-0.07, 1.44, -0.25], EYE),
        Part::glowing([0.07, 1.36, -0.27], [0.17, 1.44, -0.25], EYE),
    ]
}

/// 火药桶的 8 个部件：竖着的红漆木桶，两圈铁箍，两条短腿，顶上一根引信，正面两只白眼睛。
/// 铁箍和眼睛比桶身往外凸 0.02 格：贴在同一个平面上会 z-fighting。
fn keg(swing: f32) -> [Part; 8] {
    [
        Part::swinging(
            [-0.25, 0.0, -0.1],
            [-0.05, 0.25, 0.1],
            KEG_HIP,
            swing,
            KEG_LEG,
        ),
        Part::swinging(
            [0.05, 0.0, -0.1],
            [0.25, 0.25, 0.1],
            KEG_HIP,
            -swing,
            KEG_LEG,
        ),
        Part::fixed([-0.4, 0.25, -0.4], [0.4, 1.05, 0.4], RED_PAINT),
        Part::fixed([-0.42, 0.38, -0.42], [0.42, 0.46, 0.42], IRON),
        Part::fixed([-0.42, 0.84, -0.42], [0.42, 0.92, 0.42], IRON),
        Part::fixed([-0.03, 1.05, -0.03], [0.03, 1.2, 0.03], FUSE),
        Part::glowing([-0.2, 0.6, -0.42], [-0.1, 0.7, -0.4], KEG_EYE),
        Part::glowing([0.1, 0.6, -0.42], [0.2, 0.7, -0.4], KEG_EYE),
    ]
}

/// 剑的 3 个部件，剑自己的坐标：握柄上端（护手底面中心）是原点，剑刃朝 +Y。
fn sword_parts() -> [Part; 3] {
    [
        Part::fixed([-0.02, -0.14, -0.02], [0.02, 0.0, 0.02], HANDLE),
        Part::fixed([-0.08, 0.0, -0.025], [0.08, 0.03, 0.025], GUARD),
        Part::fixed([-0.03, 0.03, -0.008], [0.03, 0.55, 0.008], BLADE),
    ]
}

/// 两种颜色各取一半。
fn mix(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (a[i] + b[i]) / 2.0)
}

/// 绕 `pivot` 这一点转：先把它移到原点、转、再移回去。
fn about(pivot: Vec3, rotation: Affine3A) -> Affine3A {
    Affine3A::from_translation(pivot) * rotation * Affine3A::from_translation(-pivot)
}

/// 右手里的剑的顶点（世界坐标）。`to_world` 是 `Camera::to_world()`；
/// `progress` 是挥砍进度（0..1），没在挥时是 `None`。挥砍的角度按 sin(π·进度) 变：
/// 从静止的位置劈下去，进度一半时劈得最深，再回到静止的位置。
pub fn sword_vertices(to_world: Affine3A, progress: Option<f32>) -> Vec<EntityVertex> {
    let chop = progress.map_or(0.0, |p| CHOP * (PI * p).sin());
    // 从右往左：先往前倾，再往中间斜，再绕握柄往前下方劈，最后搬到右下角、换到世界坐标。
    let hand = to_world
        * Affine3A::from_translation(GRIP)
        * Affine3A::from_rotation_x(-chop)
        * Affine3A::from_rotation_z(LEAN)
        * Affine3A::from_rotation_x(TILT);
    let parts = sword_parts();
    let mut out = Vec::with_capacity(parts.len() * BOX_VERTICES);
    for part in parts {
        box_vertices(part.min, part.max, hand, part.color, part.shaded, &mut out);
    }
    out
}

/// 把一个怪物的所有长方体加到 `out` 后面（世界坐标）。
pub(super) fn mob_vertices(pose: &Pose, out: &mut Vec<EntityVertex>) {
    let parts = match pose.kind {
        MobKind::Mudling => mudling(pose.swing),
        MobKind::Keg => keg(pose.swing),
    };
    // 放大、倒下、转身、搬到脚底：所有部件都一样（见模块注释）。
    let body = Affine3A::from_translation(pose.feet)
        * Affine3A::from_rotation_y(-pose.yaw)
        * about(FALL_PIVOT, Affine3A::from_rotation_z(pose.fall * FRAC_PI_2))
        * Affine3A::from_scale(Vec3::splat(pose.scale));
    for part in parts {
        let limb = about(part.pivot, Affine3A::from_rotation_x(part.angle));
        // 刚挨了一剑的红比闪白要紧：两个都有时显示红。
        let color = if pose.red {
            mix(part.color, HURT_RED)
        } else if pose.white {
            mix(part.color, FLASH_WHITE)
        } else {
            part.color
        };
        box_vertices(part.min, part.max, body * limb, color, part.shaded, out);
    }
}

/// 爆炸过了 `age` 秒时，`center` 处那个橙黄色立方体的 36 个顶点。
pub(super) fn blast_vertices(center: Vec3, age: f32, out: &mut Vec<EntityVertex>) {
    let half = (1.0 + BLAST_GROWTH * (age / BLAST_TIME).min(1.0)) / 2.0;
    box_vertices(
        center - Vec3::splat(half),
        center + Vec3::splat(half),
        Affine3A::IDENTITY,
        BLAST_ORANGE,
        false,
        out,
    );
}

/// 一个 `min`..`max` 的长方体经过 `transform` 以后的 36 个顶点：每个面两个三角形，
/// 从外面看逆时针（见模块注释）。`shaded` 时颜色乘上面的亮度，和方块一样。
fn box_vertices(
    min: Vec3,
    max: Vec3,
    transform: Affine3A,
    color: [f32; 3],
    shaded: bool,
    out: &mut Vec<EntityVertex>,
) {
    let size = max - min;
    for face in Face::ALL {
        // face_corners 是单位立方体上的角（0 或 1），按 min..max 拉伸。
        let corners = face_corners(face)
            .map(|corner| transform.transform_point3(min + Vec3::from_array(corner) * size));
        let shade = if shaded { face_shade(face) } else { 1.0 };
        let color = color.map(|c| c * shade);
        for i in QUAD_TRIANGLES {
            out.push(EntityVertex {
                position: corners[i].to_array(),
                color,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::heading;
    use crate::collision::Aabb;

    /// 脚底在原点、面朝 −Z、四肢直着、没变红也没倒下的泥巴人。
    fn standing() -> Pose {
        Pose {
            kind: MobKind::Mudling,
            feet: Vec3::ZERO,
            yaw: 0.0,
            swing: 0.0,
            red: false,
            fall: 0.0,
            white: false,
            scale: 1.0,
        }
    }

    /// 站着的火药桶（脚底在原点、面朝 −Z）。
    fn keg() -> Pose {
        Pose {
            kind: MobKind::Keg,
            ..standing()
        }
    }

    /// 脚底在原点的泥巴人。
    fn pose(yaw: f32, swing: f32) -> Vec<EntityVertex> {
        vertices_of(Pose {
            yaw,
            swing,
            ..standing()
        })
    }

    /// 脚底在原点、面朝 −Z、四肢直着，变红 / 倒下的泥巴人。
    fn pose_with(red: bool, fall: f32) -> Vec<EntityVertex> {
        vertices_of(Pose {
            red,
            fall,
            ..standing()
        })
    }

    fn vertices_of(pose: Pose) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        mob_vertices(&pose, &mut out);
        out
    }

    fn position(v: &EntityVertex) -> Vec3 {
        Vec3::from_array(v.position)
    }

    fn average(points: impl Iterator<Item = Vec3>) -> Vec3 {
        let (sum, n) = points.fold((Vec3::ZERO, 0), |(sum, n), p| (sum + p, n + 1));
        assert!(n > 0);
        sum / n as f32
    }

    /// 每个三角形（3 个顶点）和它的法线：从外面看逆时针时法线朝外。
    fn triangles(vertices: &[EntityVertex]) -> impl Iterator<Item = (Vec3, &[EntityVertex])> {
        vertices.chunks(3).map(|t| {
            let [a, b, c] = [&t[0], &t[1], &t[2]].map(position);
            ((b - a).cross(c - a), t)
        })
    }

    #[test]
    fn a_mudling_is_1_6_tall_and_stands_on_its_feet() {
        let vertices = pose(0.0, 0.0);
        assert_eq!(vertices.len(), MAX_VERTICES_PER_MOB);
        let ys = vertices.iter().map(|v| v.position[1]);
        let (low, high) = ys.fold((f32::MAX, f32::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
        assert!(low.abs() < 1e-5, "{low}");
        assert!((high - 1.6).abs() < 1e-5, "{high}");
    }

    #[test]
    fn a_mudling_looks_where_it_is_heading() {
        for yaw in [0.0, 1.0, -2.5] {
            let vertices = pose(yaw, 0.0);
            let eyes = average(vertices.iter().filter(|v| v.color == EYE).map(position));
            assert!(
                eyes.with_y(0.0).dot(heading(yaw)) > 0.2,
                "yaw {yaw}: {eyes}"
            );
        }
    }

    #[test]
    fn every_triangle_faces_away_from_its_box() {
        let min = Vec3::new(-0.3, 0.2, -0.1);
        let max = Vec3::new(0.5, 1.0, 0.4);
        let transform = Affine3A::from_rotation_y(0.7) * Affine3A::from_rotation_x(0.3);
        let center = transform.transform_point3((min + max) / 2.0);
        let mut out = Vec::new();
        box_vertices(min, max, transform, MUD, true, &mut out);
        assert_eq!(out.len(), BOX_VERTICES);
        for (normal, triangle) in triangles(&out) {
            let middle = average(triangle.iter().map(position));
            assert!(normal.dot(middle - center) > 0.0, "{middle}");
        }
    }

    #[test]
    fn every_box_of_a_turned_swinging_mudling_is_closed_and_faces_outward() {
        let vertices = pose(0.7, 0.4);
        for part in vertices.chunks(BOX_VERTICES) {
            let center = average(part.iter().map(position));
            for (normal, triangle) in triangles(part) {
                let middle = average(triangle.iter().map(position));
                // 盒子翻过来（min > max）时法线朝里，压扁了（min = max）时法线是 0。
                assert!(normal.dot(middle - center) > 1e-6, "{middle}");
            }
        }
    }

    #[test]
    fn a_standing_mudling_is_left_right_symmetric() {
        // 不同的（位置取到 0.0001 格，颜色）组合；x 取反以后还是同一组。
        // 要去重：镜像以后每个面用另一条对角线分成两个三角形，同一个角出现的次数会变。
        let key = |v: &EntityVertex, mirror: f32| {
            let p = Vec3::from_array(v.position) * Vec3::new(mirror, 1.0, 1.0);
            let round = |f: f32| (f * 10_000.0).round() as i64;
            let color = v.color.map(|c| (c * 10_000.0).round() as i64);
            (round(p.x), round(p.y), round(p.z), color)
        };
        let vertices = pose(0.0, 0.0);
        let sorted = |mirror: f32| {
            let mut keys: Vec<_> = vertices.iter().map(|v| key(v, mirror)).collect();
            keys.sort();
            keys.dedup();
            keys
        };
        assert_eq!(sorted(1.0), sorted(-1.0));
    }

    #[test]
    fn legs_swing_opposite_each_other() {
        let vertices = pose(0.0, 0.5);
        // 身体从 y = 0.5 开始，手臂的下端摆起来也在 0.6 左右：y < 0.25 的只有腿的下半截。
        // （不能按颜色 LEG 挑：侧面按朝向变暗了，只有顶面正好等于 LEG。）
        let feet: Vec<Vec3> = vertices
            .iter()
            .map(position)
            .filter(|p| p.y < 0.25)
            .collect();
        let left = average(feet.iter().copied().filter(|p| p.x < 0.0));
        let right = average(feet.iter().copied().filter(|p| p.x > 0.0));
        // 面朝 −Z：左脚往前（z < 0），右脚往后。
        assert!(left.z < 0.0, "{left}");
        assert!(right.z > 0.0, "{right}");
    }

    #[test]
    fn each_arm_swings_against_the_leg_on_its_side() {
        let vertices = pose(0.0, 0.5);
        // 手臂在 |x| > 0.26 的地方（身体只到 0.26），下半截在 y < 0.8。
        let hand = |side: f32| {
            average(
                vertices
                    .iter()
                    .map(position)
                    .filter(|p| p.x * side > 0.3 && p.y < 0.8),
            )
        };
        // 左腿往前（见上一个测试），左臂往后；右边反过来。
        assert!(hand(-1.0).z > 0.0, "{}", hand(-1.0));
        assert!(hand(1.0).z < 0.0, "{}", hand(1.0));
    }

    #[test]
    fn eyes_glow_and_the_body_is_shaded_by_face() {
        let vertices = pose(0.0, 0.0);
        // 眼睛不变暗：每个面都正好是 EYE。
        assert_eq!(
            vertices.iter().filter(|v| v.color == EYE).count(),
            2 * BOX_VERTICES
        );
        // 头（y 在 1.1 以上，都是泥的颜色）：顶面等于 MUD，侧面比 MUD 暗。
        let (mut tops, mut sides) = (0, 0);
        for (normal, triangle) in triangles(&vertices) {
            let color = triangle[0].color;
            let on_head = triangle.iter().all(|v| v.position[1] > 1.1 - 1e-5);
            if color == EYE || !on_head {
                continue;
            }
            let normal = normal.normalize();
            if normal.y > 0.99 {
                assert_eq!(color, MUD);
                tops += 1;
            } else if normal.y.abs() < 0.01 {
                assert!((0..3).all(|i| color[i] < MUD[i]), "{color:?}");
                sides += 1;
            }
        }
        assert!(tops > 0 && sides > 0);
    }

    /// 线性颜色换回 sRGB 的 0..255（surface 输出时 GPU 做的就是这个换算）。
    fn srgb(linear: [f32; 3]) -> [i32; 3] {
        linear.map(|c| {
            let s = if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0).round() as i32
        })
    }

    /// `color` 的每个通道和 sRGB 的 `expected` 最多差 1。
    fn assert_srgb(color: [f32; 3], expected: [i32; 3]) {
        let actual = srgb(color);
        assert!(
            (0..3).all(|i| (actual[i] - expected[i]).abs() <= 1),
            "sRGB {actual:?}, expected {expected:?}"
        );
    }

    /// 部件用哪个颜色常量，别的测试已经核对过（头顶等于 `MUD`、桶身顶面等于 `RED_PAINT`）；
    /// 这里只管常量本身在屏幕上是什么颜色。
    #[test]
    fn mudlings_are_dark_grey_with_orange_eyes() {
        assert_srgb(MUD, [60, 58, 62]);
        assert_srgb(LEG, [40, 38, 42]);
        assert_srgb(EYE, [255, 150, 30]);
    }

    #[test]
    fn a_red_mudling_is_red_all_over() {
        let reddish =
            |v: &EntityVertex| v.color[0] > 5.0 * v.color[1] && v.color[0] > 5.0 * v.color[2];
        assert!(pose_with(true, 0.0).iter().all(reddish));
        // 对照：不红的时候，黑灰色的身体三个通道差不多，橙色的眼睛红绿也只差三倍多，都不满足。
        assert!(!pose_with(false, 0.0).iter().all(reddish));
    }

    #[test]
    fn a_fallen_mudling_lies_on_its_left_side_above_the_ground() {
        let vertices = pose_with(false, 1.0);
        for v in &vertices {
            let p = position(v);
            assert!(p.y >= -1e-5 && p.y <= 0.9, "{p}");
        }
        // 面朝 −Z 时它自己的左边是 −X。
        let center = average(vertices.iter().map(position));
        assert!(center.x < -0.5, "{center}");
    }

    // ---- 火药桶 ----

    #[test]
    fn a_keg_is_a_barrel_on_short_legs_1_2_high_with_a_fuse_on_top() {
        let vertices = vertices_of(keg());
        assert_eq!(vertices.len(), 8 * BOX_VERTICES);
        for v in &vertices {
            let p = position(v);
            assert!(p.y >= -1e-5 && p.y <= 1.2 + 1e-5, "{p}");
            if p.y > 1.2 - 1e-5 {
                assert!(p.x.abs() <= 0.03 + 1e-5 && p.z.abs() <= 0.03 + 1e-5, "{p}");
            }
        }
    }

    #[test]
    fn a_keg_has_two_white_eyes_on_its_front() {
        let eyes: Vec<Vec3> = vertices_of(keg())
            .iter()
            .filter(|v| v.color == [1.0, 1.0, 1.0])
            .map(position)
            .collect();
        assert_eq!(eyes.len(), 2 * BOX_VERTICES);
        assert!(eyes.iter().all(|p| p.z <= -0.4 + 1e-5), "{eyes:?}");
        assert_eq!(eyes.iter().filter(|p| p.x < 0.0).count(), BOX_VERTICES);
    }

    #[test]
    fn kegs_are_painted_red_with_dark_iron_hoops() {
        assert_srgb(RED_PAINT, [180, 35, 30]);
        assert_srgb(KEG_LEG, [110, 25, 22]);
        assert_srgb(IRON, [60, 60, 65]);
    }

    #[test]
    fn a_flashing_keg_is_mixed_half_with_white_and_red_wins() {
        let top = face_shade(Face::PosY);
        let plain = vertices_of(keg());
        let white = vertices_of(Pose {
            white: true,
            ..keg()
        });
        // 桶身的顶面：只有它是红漆乘顶面的亮度。
        let barrel_top: Vec<usize> = (0..plain.len())
            .filter(|&i| plain[i].color == RED_PAINT.map(|c| c * top))
            .collect();
        assert_eq!(barrel_top.len(), 6);
        for i in barrel_top {
            let expected = RED_PAINT.map(|c| (c + 1.0) / 2.0 * top);
            assert!(
                (0..3).all(|k| (white[i].color[k] - expected[k]).abs() < 1e-6),
                "{:?}",
                white[i].color
            );
        }
        assert_eq!(
            vertices_of(Pose {
                red: true,
                white: true,
                ..keg()
            }),
            vertices_of(Pose { red: true, ..keg() })
        );
    }

    #[test]
    fn a_swelling_keg_grows_from_its_feet() {
        let bounds = |pose: Pose| Aabb::enclosing(vertices_of(pose).iter().map(position)).unwrap();
        let width = |aabb: Aabb| aabb.max.x - aabb.min.x;
        let normal = bounds(keg());
        let swollen = bounds(Pose {
            scale: 1.2,
            ..keg()
        });
        assert!(swollen.min.y.abs() < 1e-5, "{swollen:?}");
        assert!((swollen.max.y - 1.44).abs() < 1e-4, "{swollen:?}");
        assert!(
            (width(swollen) - width(normal) * 1.2).abs() < 1e-4,
            "{swollen:?} vs {normal:?}"
        );
    }

    // ---- 剑 ----

    /// 相机坐标里的剑（相机在原点，看向 −Z）。
    fn sword(progress: Option<f32>) -> Vec<EntityVertex> {
        sword_vertices(Affine3A::IDENTITY, progress)
    }

    /// 这个顶点是剑的哪个部件：颜色是 BLADE、GUARD、HANDLE 之一乘上某个面的亮度。
    fn part_color(v: &EntityVertex) -> [f32; 3] {
        *[BLADE, GUARD, HANDLE]
            .iter()
            .find(|base| {
                Face::ALL.iter().any(|&face| {
                    let shade = face_shade(face);
                    (0..3).all(|i| (v.color[i] - base[i] * shade).abs() < 1e-6)
                })
            })
            .unwrap_or_else(|| panic!("not a sword colour: {:?}", v.color))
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
        let to_world = crate::camera::Camera::new(Vec3::new(3.0, 70.0, -2.0), 1.0, -0.3).to_world();
        let moved: Vec<EntityVertex> = sword(None)
            .into_iter()
            .map(|v| EntityVertex {
                position: to_world.transform_point3(position(&v)).to_array(),
                ..v
            })
            .collect();
        assert!(same_positions(
            &sword_vertices(to_world, None),
            &moved,
            1e-4
        ));
    }
}
