//! 长方体模型 → 顶点：怪物、孢子球和爆炸（mobs.rs），剑、弓和箭（weapons.rs），玩家的手和人形（figure.rs）。
//! 这个文件是它们共用的：部件 `Part`、层级变换、一个长方体的 36 个顶点。
//! 规则模块只说"有什么、在哪、什么姿势"（`mobs::Pose`、`Arrows::shown`），这里把它们算成顶点，规则不用这里。
//! 纯函数，不碰 GPU（GPU 那边见 renderer/entity.rs）。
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
//! ## 绕序和背面剔除
//!
//! 每个面的 4 个角和方块用同一张表（`mesher::face_corners`），也一样拆成 0-1-2、0-2-3
//! 两个三角形（`mesher::QUAD_TRIANGLES`），从外面看是逆时针。
//! 旋转和平移不会把盒子翻成镜像，变换以后从外面看还是逆时针，
//! 所以背面剔除照样对。（只有缩放成负数这种"照镜子"的变换才会翻转绕序；
//! 这里只把单位立方体按 min..max 正向拉伸。）

use glam::{Affine3A, Vec3};

use crate::world::block::Face;
use crate::world::mesher::{QUAD_TRIANGLES, face_corners, face_shade};

mod figure;
pub mod mobs;
pub mod weapons;

pub use figure::{Figure, JACKETS, figure_vertices, hand_vertices};

/// 一个长方体的顶点数：6 个面 × 2 个三角形 × 3 个顶点。
const BOX_VERTICES: usize = 36;

/// 怪物的一个顶点：世界坐标和颜色（已经按面的朝向变暗）。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct EntityVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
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

/// 把部件（各自绕自己的转轴转好）经过 `transform` 加到 `out` 后面。
fn parts_vertices(
    parts: impl IntoIterator<Item = Part>,
    transform: Affine3A,
    out: &mut Vec<EntityVertex>,
) {
    for part in parts {
        let limb = about(part.pivot, Affine3A::from_rotation_x(part.angle));
        box_vertices(
            part.min,
            part.max,
            transform * limb,
            part.color,
            part.shaded,
            out,
        );
    }
}

/// 两种颜色各取一半。
fn mix(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (a[i] + b[i]) / 2.0)
}

/// 绕 `pivot` 这一点转：先把它移到原点、转、再移回去。
fn about(pivot: Vec3, rotation: Affine3A) -> Affine3A {
    Affine3A::from_translation(pivot) * rotation * Affine3A::from_translation(-pivot)
}

/// 以 `center` 为中心、半边长 `half` 的发光（不按面变暗）立方体的 36 个顶点，直接在世界坐标里。
fn glowing_cube(center: Vec3, half: f32, color: [f32; 3], out: &mut Vec<EntityVertex>) {
    let half = Vec3::splat(half);
    box_vertices(
        center - half,
        center + half,
        Affine3A::IDENTITY,
        color,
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

/// 几个文件的测试共用的小工具：顶点的位置、平均、颜色换算、按颜色认部件、相机坐标里的剑和弓。
#[cfg(test)]
mod testing {
    use glam::{Affine3A, Vec3};

    use super::EntityVertex;
    use super::weapons::{bow_vertices, sword_vertices};
    use crate::world::block::Face;
    use crate::world::mesher::face_shade;

    pub(super) fn position(v: &EntityVertex) -> Vec3 {
        Vec3::from_array(v.position)
    }

    pub(super) fn average(points: impl Iterator<Item = Vec3>) -> Vec3 {
        let (sum, n) = points.fold((Vec3::ZERO, 0), |(sum, n), p| (sum + p, n + 1));
        assert!(n > 0);
        sum / n as f32
    }

    /// 线性颜色换回 sRGB 的 0..255（surface 输出时 GPU 做的就是这个换算）。
    pub(super) fn srgb(linear: [f32; 3]) -> [i32; 3] {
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
    pub(super) fn assert_srgb(color: [f32; 3], expected: [i32; 3]) {
        let actual = srgb(color);
        assert!(
            (0..3).all(|i| (actual[i] - expected[i]).abs() <= 1),
            "sRGB {actual:?}, expected {expected:?}"
        );
    }

    /// 相机坐标里的剑（相机在原点，看向 −Z）。
    pub(super) fn sword(progress: Option<f32>) -> Vec<EntityVertex> {
        sword_at(Affine3A::IDENTITY, progress)
    }

    /// 相机的 `to_world` 是 `to_world` 时的剑。
    pub(super) fn sword_at(to_world: Affine3A, progress: Option<f32>) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        sword_vertices(to_world, progress, &mut out);
        out
    }

    /// 这个顶点是哪个部件的：颜色是 `bases` 之一乘上某个面的亮度，返回那个基础颜色。
    pub(super) fn base_of(v: &EntityVertex, bases: &[[f32; 3]]) -> [f32; 3] {
        *bases
            .iter()
            .find(|base| {
                Face::ALL.iter().any(|&face| {
                    let shade = face_shade(face);
                    (0..3).all(|i| (v.color[i] - base[i] * shade).abs() < 1e-6)
                })
            })
            .unwrap_or_else(|| panic!("not one of {bases:?}: {:?}", v.color))
    }

    /// 相机坐标里的弓（相机在原点，看向 −Z）。
    pub(super) fn bow(draw: Option<f32>) -> Vec<EntityVertex> {
        bow_at(Affine3A::IDENTITY, draw)
    }

    /// 相机的 `to_world` 是 `to_world` 时的弓。
    pub(super) fn bow_at(to_world: Affine3A, draw: Option<f32>) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        bow_vertices(to_world, draw, &mut out);
        out
    }
}
