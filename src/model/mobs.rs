//! 怪物（泥巴人、火药桶、紫蘑菇）、孢子球和爆炸的长方体模型（部件、层级变换见 model/mod.rs）。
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

use std::f32::consts::FRAC_PI_2;

use glam::{Affine3A, Vec3};

use super::{BOX_VERTICES, EntityVertex, Part, about, glowing_cube, mix, parts_vertices};
use crate::mobs::{BLAST_TIME, MobKind, Pose, SPORE_RADIUS};

/// 一个怪物最多几个顶点：泥巴人 8 个长方体（两条腿、身体、两条手臂、头、两只眼睛），
/// 火药桶也是 8 个（两条腿、桶身、两圈铁箍、引信、两只眼睛），
/// 紫蘑菇还是 8 个（两条腿、菌柄、盖沿、盖顶、两只眼睛、嘴）。
const MAX_VERTICES_PER_MOB: usize = 8 * BOX_VERTICES;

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

/// 紫蘑菇的颜色（线性值）：菌柄和腿奶白色 sRGB (235, 225, 205)，盖沿紫色 (130, 50, 170)，
/// 盖顶浅一点的紫 (155, 75, 195)，眼睛发光的黄色 (255, 220, 90)（不变暗），嘴深紫 (45, 15, 55)。
/// 地上没有紫色的方块，菌盖又比身体宽一圈，远处一眼就能认出来。
const STEM: [f32; 3] = [0.8308, 0.7529, 0.6105];
const CAP: [f32; 3] = [0.2232, 0.0319, 0.402];
const CROWN: [f32; 3] = [0.3278, 0.0704, 0.5457];
const MUSHROOM_EYE: [f32; 3] = [1.0, 0.7157, 0.1022];
const MOUTH: [f32; 3] = [0.0262, 0.0048, 0.0382];
/// 紫蘑菇的腿绕这条（平行于 X 轴的）线摆：菌柄底。
const MUSHROOM_HIP: Vec3 = Vec3::new(0.0, 0.3, 0.0);
/// 孢子球的颜色（线性值）：发光的粉紫色 sRGB (230, 150, 255)，不变暗。
/// 比菌盖亮得多，在草地和天空前面都看得清楚。
const SPORE: [f32; 3] = [0.7913, 0.305, 1.0];

/// 爆炸处的立方体：橙黄色 sRGB (255, 190, 40)，不变暗；0.25 秒内边长从 1 格涨到 4 格，然后消失。
const BLAST_ORANGE: [f32; 3] = [1.0, 0.515, 0.021];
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

/// 紫蘑菇的 8 个部件：两条腿、菌柄、盖沿、盖顶、两只眼睛、嘴（眼睛和嘴比菌柄正面往前凸 0.02 格）。
/// 菌盖（1.1 格宽）比碰撞盒（0.8）宽一圈，像伞一样罩在头上；砍和射还是按碰撞盒算。
fn mushroom(swing: f32) -> [Part; 8] {
    [
        Part::swinging(
            [-0.26, 0.0, -0.12],
            [-0.04, 0.3, 0.12],
            MUSHROOM_HIP,
            swing,
            STEM,
        ),
        Part::swinging(
            [0.04, 0.0, -0.12],
            [0.26, 0.3, 0.12],
            MUSHROOM_HIP,
            -swing,
            STEM,
        ),
        Part::fixed([-0.3, 0.3, -0.3], [0.3, 0.95, 0.3], STEM),
        Part::fixed([-0.55, 0.95, -0.55], [0.55, 1.15, 0.55], CAP),
        Part::fixed([-0.4, 1.15, -0.4], [0.4, 1.4, 0.4], CROWN),
        Part::glowing([-0.2, 0.72, -0.32], [-0.08, 0.82, -0.3], MUSHROOM_EYE),
        Part::glowing([0.08, 0.72, -0.32], [0.2, 0.82, -0.3], MUSHROOM_EYE),
        Part::fixed([-0.08, 0.5, -0.32], [0.08, 0.6, -0.3], MOUTH),
    ]
}

/// 怪物、爆炸的立方体和孢子球的顶点（世界坐标），加到 `out` 后面，和箭、别的玩家拼成一个顶点数组，一次 draw call 画完。
/// 主机画自己的怪物（`Mobs::poses`、`Mobs::blasts`、`Mobs::spores`），加入的人画主机发来的样子（net/remote.rs），
/// 都走这一个函数，先后也一样：先怪物，再爆炸，最后孢子球。
pub fn vertices(
    poses: impl Iterator<Item = Pose>,
    blasts: impl Iterator<Item = (Vec3, f32)>,
    spores: impl Iterator<Item = Vec3>,
    out: &mut Vec<EntityVertex>,
) {
    out.reserve(
        poses.size_hint().0 * MAX_VERTICES_PER_MOB
            + (blasts.size_hint().0 + spores.size_hint().0) * BOX_VERTICES,
    );
    for pose in poses {
        mob_vertices(&pose, out);
    }
    for (center, age) in blasts {
        blast_vertices(center, age, out);
    }
    for position in spores {
        spore_vertices(position, out);
    }
}

/// 把一个怪物的所有长方体加到 `out` 后面（世界坐标）。
fn mob_vertices(pose: &Pose, out: &mut Vec<EntityVertex>) {
    let parts = match pose.kind {
        MobKind::Mudling => mudling(pose.swing),
        MobKind::Keg => keg(pose.swing),
        MobKind::Mushroom => mushroom(pose.swing),
    };
    // 放大、倒下、转身、搬到脚底：所有部件都一样（见模块注释）。
    let body = Affine3A::from_translation(pose.feet)
        * Affine3A::from_rotation_y(-pose.yaw)
        * about(FALL_PIVOT, Affine3A::from_rotation_z(pose.fall * FRAC_PI_2))
        * Affine3A::from_scale(Vec3::splat(pose.scale));
    // 刚挨了一剑的红比闪白要紧：两个都有时显示红。
    let tint = |color| {
        if pose.red {
            mix(color, HURT_RED)
        } else if pose.white {
            mix(color, FLASH_WHITE)
        } else {
            color
        }
    };
    let parts = parts.map(|part| Part {
        color: tint(part.color),
        ..part
    });
    parts_vertices(parts, body, out);
}

/// 一个孢子球的 36 个顶点：`center` 处的发光粉紫色小方块，边长 0.3。
/// 画的大小和打中玩家时用的半径（`spore::RADIUS`）是同一个数，看起来擦到了就是打中了。
fn spore_vertices(center: Vec3, out: &mut Vec<EntityVertex>) {
    glowing_cube(center, SPORE_RADIUS, SPORE, out);
}

/// 爆炸过了 `age` 秒时，`center` 处那个橙黄色立方体的 36 个顶点。
fn blast_vertices(center: Vec3, age: f32, out: &mut Vec<EntityVertex>) {
    let half = (1.0 + BLAST_GROWTH * (age / BLAST_TIME).min(1.0)) / 2.0;
    glowing_cube(center, half, BLAST_ORANGE, out);
}

#[cfg(test)]
mod tests {
    use super::super::box_vertices;
    use super::super::testing::{assert_srgb, average, base_of, position};
    use super::*;
    use crate::camera::heading;
    use crate::collision::Aabb;
    use crate::world::block::Face;
    use crate::world::mesher::face_shade;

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
        assert_two_eyes_in_front(keg(), [1.0, 1.0, 1.0], -0.4);
    }

    /// `pose` 上颜色是 `color` 的正好是两个方块（两只眼睛）：都在 `front_z` 前面（面朝 −Z），一左一右。
    fn assert_two_eyes_in_front(pose: Pose, color: [f32; 3], front_z: f32) {
        let eyes: Vec<Vec3> = vertices_of(pose)
            .iter()
            .filter(|v| v.color == color)
            .map(position)
            .collect();
        assert_eq!(eyes.len(), 2 * BOX_VERTICES);
        assert!(eyes.iter().all(|p| p.z <= front_z + 1e-5), "{eyes:?}");
        assert_eq!(eyes.iter().filter(|p| p.x < 0.0).count(), BOX_VERTICES);
    }

    #[test]
    fn kegs_are_painted_red_with_dark_iron_hoops() {
        assert_srgb(RED_PAINT, [180, 35, 30]);
        assert_srgb(KEG_LEG, [110, 25, 22]);
        assert_srgb(IRON, [60, 60, 65]);
    }

    // ---- 紫蘑菇 ----

    /// 脚底在原点、面朝 −Z、站着的紫蘑菇。
    fn mushroom_pose() -> Pose {
        Pose {
            kind: MobKind::Mushroom,
            ..standing()
        }
    }

    #[test]
    fn a_mushroom_is_1_4_tall_and_stands_on_its_feet() {
        let vertices = vertices_of(mushroom_pose());
        assert_eq!(vertices.len(), 8 * BOX_VERTICES);
        let bounds = Aabb::enclosing(vertices.iter().map(position)).unwrap();
        assert!(bounds.min.y.abs() < 1e-5, "{bounds:?}");
        assert!((bounds.max.y - 1.4).abs() < 1e-5, "{bounds:?}");
    }

    #[test]
    fn a_mushroom_cap_overhangs_its_stem() {
        let vertices = vertices_of(mushroom_pose());
        // 眼睛不变暗，先挑出去；剩下的按颜色分成菌柄（和腿）、盖沿、盖顶、嘴。
        let width = |base| {
            let points = vertices
                .iter()
                .filter(|v| v.color != MUSHROOM_EYE)
                .filter(|v| base_of(v, &[STEM, CAP, CROWN, MOUTH]) == base)
                .map(position);
            let bounds = Aabb::enclosing(points).unwrap();
            bounds.max.x - bounds.min.x
        };
        assert!(width(CAP) >= 1.0, "{}", width(CAP));
        assert!(width(STEM) <= 0.6 + 1e-5, "{}", width(STEM));
    }

    #[test]
    fn a_mushroom_has_two_glowing_eyes_on_its_front() {
        assert_two_eyes_in_front(mushroom_pose(), MUSHROOM_EYE, -0.3);
    }

    #[test]
    fn a_mushroom_s_legs_swing_opposite_ways() {
        let vertices = vertices_of(Pose {
            swing: 0.5,
            ..mushroom_pose()
        });
        let leg = |i: usize| {
            average(
                vertices[i * BOX_VERTICES..(i + 1) * BOX_VERTICES]
                    .iter()
                    .map(position),
            )
        };
        // 正角度让下端往前（−Z）：左腿往前，右腿往后。
        assert!(leg(0).z < 0.0, "{}", leg(0));
        assert!(leg(1).z > 0.0, "{}", leg(1));
    }

    #[test]
    fn mushrooms_have_a_purple_cap_on_a_cream_stem() {
        assert_srgb(STEM, [235, 225, 205]);
        assert_srgb(CAP, [130, 50, 170]);
        assert_srgb(CROWN, [155, 75, 195]);
        assert_srgb(MUSHROOM_EYE, [255, 220, 90]);
        assert_srgb(MOUTH, [45, 15, 55]);
        assert_srgb(SPORE, [230, 150, 255]);
    }

    #[test]
    fn a_spore_is_a_glowing_0_3_cube_around_its_centre() {
        let center = Vec3::new(3.0, 70.0, -2.0);
        let mut out = Vec::new();
        spore_vertices(center, &mut out);
        assert_eq!(out.len(), BOX_VERTICES);
        let bounds = Aabb::enclosing(out.iter().map(position)).unwrap();
        assert!(bounds.min.abs_diff_eq(center - Vec3::splat(0.15), 1e-5));
        assert!(bounds.max.abs_diff_eq(center + Vec3::splat(0.15), 1e-5));
        assert!(out.iter().all(|v| v.color == SPORE));
    }

    /// 爆炸是一个橙黄色、不按面的朝向变暗的立方体，中心在炸的地方：边长从 1 格开始，
    /// 0.25 秒（`BLAST_TIME`）里长到 4 格。
    #[test]
    fn a_blast_is_an_orange_cube_growing_from_1_to_4_blocks_in_a_quarter_second() {
        let center = Vec3::new(3.0, 70.0, -2.0);
        let cube = |age| {
            let mut out = Vec::new();
            blast_vertices(center, age, &mut out);
            out
        };
        let start = cube(0.0);
        assert_eq!(start.len(), BOX_VERTICES);
        assert!(start.iter().all(|v| v.color == [1.0, 0.515, 0.021]));
        for (age, side) in [(0.0, 1.0), (0.1, 2.2), (BLAST_TIME, 4.0)] {
            let bounds = Aabb::enclosing(cube(age).iter().map(position)).unwrap();
            let size = bounds.max - bounds.min;
            assert!(size.abs_diff_eq(Vec3::splat(side), 1e-4), "{age}: {size}");
            assert!(
                bounds.center().abs_diff_eq(center, 1e-4),
                "{age}: {bounds:?}"
            );
        }
    }

    /// `vertices` 按主机、加入的人都一样的先后拼：先每个怪物，再爆炸，最后孢子球，都接在 `out` 已有的后面。
    #[test]
    fn vertices_draws_mobs_then_blasts_then_spores() {
        let poses = [standing(), keg()];
        let blast = (Vec3::new(0.0, 70.0, 5.0), 0.1);
        let spore = Vec3::new(2.0, 66.0, 0.0);
        let mut out = vertices_of(standing());
        let before = out.len();
        vertices(
            poses.into_iter(),
            [blast].into_iter(),
            [spore].into_iter(),
            &mut out,
        );
        let mut expected = Vec::new();
        for pose in [standing(), keg()] {
            mob_vertices(&pose, &mut expected);
        }
        blast_vertices(blast.0, blast.1, &mut expected);
        spore_vertices(spore, &mut expected);
        assert_eq!(out[before..], expected[..]);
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
}
