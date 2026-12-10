//! 玩家自己的样子（M9g）：第一人称右下角的那只手，第三人称里的整个人。
//!
//! ## 为什么放在 model 下面
//!
//! 手和人形用的是怪物、剑、弓那一套长方体部件（`Part`、`parts_vertices`、`sword_parts`……），
//! 它们都是 model/mod.rs 里的私有项。Rust 的规矩是：私有项在定义它的模块**和它的子模块**里都看得见。
//! 所以把这个文件做成 model 的子模块，就能直接用它们，不用为了它把一堆东西改成 `pub`。
//!
//! ## 第一人称的手
//!
//! 拳头握在武器的握柄上，袖子从拳头往右下方、往回（朝着眼睛）伸，伸出屏幕的右下角，
//! 所以看起来就是从屏幕外面伸进来的一只手。拳头和袖子挂在和武器同一个"手"的坐标系上
//! （`sword_hand` / `bow_hand`），挥剑时整只手跟着剑一起劈。
//!
//! 只画拿武器的这一只手：拉弓时弓弦自己往后退，拉弦的那只手不画。
//!
//! ## 第三人称的整个人
//!
//! 和怪物一样：长方体先在本地坐标里摆好（脚底中心是原点，面朝 −Z，右手在 +X），
//! 四肢绕髋、肩摆，头绕脖子跟着 pitch 上下转，整个人绕 Y 轴转到 yaw，再搬到脚底。
//! 走路时左腿和右臂一起往前（`limb_swing`，和怪物同一个公式）。
//!
//! 右臂拿着武器，不跟着走路摆：
//! - 拿剑时往前伸一点（0.3 弧度），剑朝前上方、往外斜着伸出拳头；挥剑时右臂往前上方甩一下再回来；
//! - 拿弓时平举向前（90°）、再往外转一点，弓竖着拿在身体右前方，拉弓时弦往后拉、搭着箭
//!   （和第一人称同一套部件）。
//!
//! 相机在正后方，身体正前方的东西从背后是看不见的：剑要是直直朝前、弓要是在正前方，
//! 第三人称里就看不出手里拿着什么。所以剑往外斜、弓往外放，都伸到右臂外面去。

use std::f32::consts::FRAC_PI_2;

use glam::{Affine3A, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::{
    ARROW_VERTICES, BOW_BOXES, BOX_VERTICES, EntityVertex, HANDLE_LENGTH, Part, about, bow_hand,
    bow_vertices, bow_with_arrow, parts_vertices, swing_arc, sword_hand, sword_parts, sword_tilt,
    sword_vertices,
};

/// 人形的颜色（线性值，和怪物一样，见 model/mod.rs）。配色是这个项目自己的：
/// 外套见 `JACKETS`，深蓝灰的裤子 sRGB (56, 66, 92)，深棕色的靴子 (77, 48, 28)，
/// 肤色 (237, 191, 153)，深棕色的头发 (43, 28, 18)，深色的眼睛。
///
/// 外套有四种颜色，联机时每人一件，按编号（M11，见 spec「几个人，谁穿什么」）：
/// 0 号（主机，一个人玩时也是 0 号）芥末黄 sRGB (219, 163, 43)，1 号蓝 (52, 120, 220)，
/// 2 号红 (200, 50, 50)，3 号绿 (60, 160, 70)。裤子、靴子、头发都一样，只看外套就分得出谁是谁。
pub const JACKETS: [[f32; 3]; 4] = [
    [0.71, 0.367, 0.025],
    [0.034, 0.188, 0.716],
    [0.578, 0.032, 0.032],
    [0.045, 0.352, 0.061],
];
const TROUSERS: [f32; 3] = [0.040, 0.055, 0.107];
const BOOTS: [f32; 3] = [0.073, 0.030, 0.012];
const SKIN: [f32; 3] = [0.848, 0.522, 0.319];
const HAIR: [f32; 3] = [0.025, 0.012, 0.006];
const PUPIL: [f32; 3] = [0.01, 0.01, 0.02];

/// 第三人称的人形有几个长方体：`body_parts` 的 12 个（两条腿、两只靴子、身体、左袖、左手、头、
/// 两块头发、两只眼睛），再加 `right_arm_parts` 的右袖、右手。
const FIGURE_BOXES: usize = 14;
/// 髋、左肩（本地坐标）：腿、左臂绕过这两点的 X 轴转。
const HIP: Vec3 = Vec3::new(0.0, 0.75, 0.0);
const SHOULDER: Vec3 = Vec3::new(0.0, 1.35, 0.0);
/// 脖子和肩膀一样高：头绕它跟着 pitch 上下转。
const NECK: Vec3 = SHOULDER;
/// 右肩关节（本地坐标）：右臂绕它往前抬，拿弓时再往外转。往外转是绕竖直轴，
/// 转轴得放在关节上（x = 0.33），放在身体中线上的话整条手臂会绕着身体滑到后面去。
const RIGHT_SHOULDER: Vec3 = Vec3::new(0.33, SHOULDER.y, 0.0);
/// 右手的中心（本地坐标，手臂垂着时）：弓拿在这里。
const RIGHT_HAND: Vec3 = Vec3::new(0.33, 0.81, 0.0);
/// 拿剑时右臂往前伸多少（弧度），挥剑时再往前上方甩多少。
const SWORD_ARM: f32 = 0.3;
const SWING_LIFT: f32 = 1.2;
/// 剑在拳头里的样子：护手在拳头顶上靠前一点，剑往前倒 0.7、往外（右）倒 0.45 弧度。
/// 剑要是直直朝前，从背后看就被身体整个挡住了；朝前上方、往外斜，剑身伸到右臂外面，从背后也看得到。
const SWORD_GRIP: Vec3 = Vec3::new(0.33, 0.87, -0.04);
const SWORD_FORWARD: f32 = 0.7;
const SWORD_OUT: f32 = 0.45;
/// `body_parts` 里头以外的部件有几个：前 7 个，后面 5 个是头、两块头发、两只眼睛。
const BELOW_HEAD: usize = 7;
/// 相机离眼睛不到这么远（格）时不画头（见 `Figure::camera_back`）。
const HEAD_HIDDEN_WITHIN: f32 = 1.0;
/// 拿弓时右臂往外（往右）转多少（弧度）：弓在身体的右前方。在正前方的话，从背后看
/// 弓被手臂挡住，又是侧对着我们，只剩一条线。
const BOW_SPREAD: f32 = 0.4;

/// 第一人称的手有几个长方体：拳头、袖子（`forearm_parts`）。
const FOREARM_BOXES: usize = 2;
/// 拳头是边长 0.12 的方块，袖子粗 0.13（比拳头粗一点，侧面才不会和拳头贴在同一个平面上）。
const FIST_HALF: f32 = 0.06;
const SLEEVE_HALF: f32 = 0.065;
/// 从拳头到手肘（相机坐标）：往右、往下、往回（朝着眼睛）。手肘在屏幕右下角外面，
/// 所以袖子是从屏幕外面伸进来的。
const FOREARM: Vec3 = Vec3::new(0.35, -0.55, 0.45);
/// 剑柄的中间（剑自己的坐标，握柄从 0 往下到 −HANDLE_LENGTH）：拳头握在这里。
const HANDLE_MIDDLE: Vec3 = Vec3::new(0.0, -HANDLE_LENGTH / 2.0, 0.0);

/// 手里拿着什么，拿着的东西在干什么：剑的挥砍进度（0..1，没在挥时是 `None`），
/// 或者弓拉了多少（0..=1，没在拉时是 `None`）。
///
/// 联机时它也在消息里（`net::protocol::PlayerState`），所以能序列化。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Held {
    Sword(Option<f32>),
    Bow(Option<f32>),
}

/// 第一人称右下角的武器和握着它的手（世界坐标）。`to_world` 是 `Camera::to_world()`。
/// 先是武器（和 `sword_vertices` / `bow_vertices` 一样），后面接着拳头和袖子；
/// 袖子是自己那件外套（`jacket`）的颜色。
pub fn hand_vertices(to_world: Affine3A, held: Held, jacket: [f32; 3]) -> Vec<EntityVertex> {
    // 弓的长方体比剑多，按弓（加上搭着的箭）留够地方，一帧只分配一次。
    let mut out = Vec::with_capacity((BOW_BOXES + FOREARM_BOXES) * BOX_VERTICES + ARROW_VERTICES);
    // 拳头的中心：剑是剑柄的中间（跟着剑一起前倾、斜过来），弓是握把的中间（手的原点）。
    let fist = match held {
        Held::Sword(progress) => {
            sword_vertices(to_world, progress, &mut out);
            sword_hand(to_world, progress)
                * Affine3A::from_translation(sword_tilt().transform_point3(HANDLE_MIDDLE))
        }
        Held::Bow(draw) => {
            bow_vertices(to_world, draw, &mut out);
            bow_hand(to_world)
        }
    };
    parts_vertices(forearm_parts(jacket), forearm(fist), &mut out);
    out
}

/// 第一人称手臂自己的坐标 → `fist` 的坐标：拳头的中心是原点，袖子沿 +Z 伸出去，
/// 转到 FOREARM 的方向上。
fn forearm(fist: Affine3A) -> Affine3A {
    fist * Affine3A::from_quat(Quat::from_rotation_arc(Vec3::Z, FOREARM.normalize()))
}

/// 第三人称里一个人的姿势：脚底在哪（已经插值）、面朝哪（yaw）、头抬多高（pitch）、
/// 走路时手脚摆多少（`limb_swing`）、手里拿着什么、穿哪件外套，还有相机在眼睛后面多远。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub feet: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub swing: f32,
    pub held: Held,
    /// 外套的颜色（`JACKETS` 里的一种，按这个人的编号）。
    pub jacket: [f32; 3],
    /// 相机在眼睛后面多远（格，`Camera::back`）。不到 1 格时不画头：
    /// 相机就在头里面或者紧贴着后脑勺，画出来只有挡住大半个屏幕的后脑勺，
    /// 或者从头里面看到的头发底面、眼睛背面（几块黑方块）。
    pub camera_back: f32,
}

/// 第三人称里整个人的顶点（世界坐标）加到 `out` 后面：先是身体的 14 个长方体
/// （相机离眼睛太近时少了头上的 5 个），再是手里的武器。
pub fn figure_vertices(figure: &Figure, out: &mut Vec<EntityVertex>) {
    // 转身、搬到脚底：和怪物一样，转 −yaw 才正好面朝 heading(yaw)。
    let body = Affine3A::from_translation(figure.feet) * Affine3A::from_rotation_y(-figure.yaw);
    out.reserve((FIGURE_BOXES + BOW_BOXES) * BOX_VERTICES + ARROW_VERTICES);
    // 相机离眼睛太近时不画头（见 `Figure::camera_back`）：头的 5 个部件排在最后，少拿几个就行。
    let parts = body_parts(figure.swing, figure.pitch, figure.jacket);
    let shown = if figure.camera_back < HEAD_HIDDEN_WITHIN {
        BELOW_HEAD
    } else {
        parts.len()
    };
    parts_vertices(parts.into_iter().take(shown), body, out);
    // 右臂拿着武器，不跟着走路摆：右袖、右手和武器都挂在右臂的坐标系上。
    let arm = body * right_arm(figure.held);
    parts_vertices(right_arm_parts(figure.jacket), arm, out);
    match figure.held {
        // 剑从竖着（+Y）往前、往外倒，护手在拳头顶上。
        Held::Sword(_) => parts_vertices(
            sword_parts(),
            arm * Affine3A::from_translation(SWORD_GRIP)
                * Affine3A::from_rotation_x(-SWORD_FORWARD)
                * Affine3A::from_rotation_z(-SWORD_OUT),
            out,
        ),
        // 手臂往前抬了 90°，弓再往回转 90°：弓还是竖着的，箭朝着手臂指的方向。
        Held::Bow(draw) => bow_with_arrow(
            arm * Affine3A::from_translation(RIGHT_HAND) * Affine3A::from_rotation_x(-FRAC_PI_2),
            draw,
            out,
        ),
    }
}

/// 右臂怎么摆（本地坐标里的变换）：拿剑时往前伸一点，挥剑时往前上方甩一下再回来；
/// 拿弓时往前平举，再往外转一点。
fn right_arm(held: Held) -> Affine3A {
    let rotation = match held {
        Held::Sword(progress) => {
            Affine3A::from_rotation_x(SWORD_ARM + SWING_LIFT * swing_arc(progress))
        }
        Held::Bow(_) => {
            Affine3A::from_rotation_y(-BOW_SPREAD) * Affine3A::from_rotation_x(FRAC_PI_2)
        }
    };
    about(RIGHT_SHOULDER, rotation)
}

/// 右袖和右手（本地坐标，手臂垂着时），由 `right_arm` 摆到位置上。袖子是 `jacket` 的颜色。
fn right_arm_parts(jacket: [f32; 3]) -> [Part; 2] {
    [
        Part::fixed([0.25, 0.87, -0.1], [0.41, 1.35, 0.1], jacket),
        Part::fixed([0.26, 0.75, -0.09], [0.4, 0.87, 0.09], SKIN),
    ]
}

/// 人形身体除了右臂以外的 12 个长方体（本地坐标）。左边是 −X。`swing` 是走路时四肢摆的角度，
/// `pitch` 是头上下转的角度。正角度让下端往前（−Z），所以头转 `pitch` 时正值抬头。
/// 身体和左袖是 `jacket` 的颜色。
fn body_parts(swing: f32, pitch: f32, jacket: [f32; 3]) -> [Part; 12] {
    [
        // 左腿、左靴，右腿、右靴（靴尖往前多出一点）。
        Part::swinging(
            [-0.24, 0.15, -0.12],
            [-0.01, 0.75, 0.12],
            HIP,
            swing,
            TROUSERS,
        ),
        Part::swinging([-0.24, 0.0, -0.15], [-0.01, 0.15, 0.12], HIP, swing, BOOTS),
        Part::swinging(
            [0.01, 0.15, -0.12],
            [0.24, 0.75, 0.12],
            HIP,
            -swing,
            TROUSERS,
        ),
        Part::swinging([0.01, 0.0, -0.15], [0.24, 0.15, 0.12], HIP, -swing, BOOTS),
        Part::fixed([-0.25, 0.75, -0.14], [0.25, 1.35, 0.14], jacket),
        // 左袖、左手（和右腿一起往前）。
        Part::swinging(
            [-0.41, 0.87, -0.1],
            [-0.25, 1.35, 0.1],
            SHOULDER,
            -swing,
            jacket,
        ),
        Part::swinging(
            [-0.4, 0.75, -0.09],
            [-0.26, 0.87, 0.09],
            SHOULDER,
            -swing,
            SKIN,
        ),
        // 头、头顶和后脑勺的头发、两只眼睛（比脸往前凸 0.02 格，免得 z-fighting）。
        Part::swinging([-0.22, 1.35, -0.22], [0.22, 1.71, 0.22], NECK, pitch, SKIN),
        Part::swinging([-0.23, 1.71, -0.23], [0.23, 1.8, 0.23], NECK, pitch, HAIR),
        Part::swinging([-0.23, 1.45, 0.22], [0.23, 1.71, 0.25], NECK, pitch, HAIR),
        Part::swinging(
            [-0.15, 1.58, -0.24],
            [-0.05, 1.65, -0.22],
            NECK,
            pitch,
            PUPIL,
        ),
        Part::swinging([0.05, 1.58, -0.24], [0.15, 1.65, -0.22], NECK, pitch, PUPIL),
    ]
}

/// 拳头（中心在原点）和袖子（从拳头沿 +Z 一直伸到手肘），手臂自己的坐标。袖子是 `jacket` 的颜色。
fn forearm_parts(jacket: [f32; 3]) -> [Part; FOREARM_BOXES] {
    let (fist, sleeve) = (FIST_HALF, SLEEVE_HALF);
    [
        Part::fixed([-fist, -fist, -fist], [fist, fist, fist], SKIN),
        Part::fixed(
            [-sleeve, -sleeve, fist],
            [sleeve, sleeve, FOREARM.length()],
            jacket,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::BOW_GRIP;
    use super::super::tests::{average, bow, position, sword};
    use super::*;
    use crate::collision::Aabb;

    /// 一串顶点的平均位置。一个长方体的 36 个顶点的平均位置就是它的中心。
    fn centre(vertices: &[EntityVertex]) -> Vec3 {
        average(vertices.iter().map(position))
    }

    /// 第一人称（相机在原点）拿着 `held` 时，拳头的中心和袖子的顶点。
    fn fist_and_sleeve(held: Held) -> (Vec3, Vec<EntityVertex>) {
        let hand = hand_vertices(Affine3A::IDENTITY, held, JACKETS[0]);
        let arm = &hand[hand.len() - FOREARM_BOXES * BOX_VERTICES..];
        (centre(&arm[..BOX_VERTICES]), arm[BOX_VERTICES..].to_vec())
    }

    const ALL_HELD: [Held; 4] = [
        Held::Sword(None),
        Held::Sword(Some(0.5)),
        Held::Bow(None),
        Held::Bow(Some(1.0)),
    ];

    // ---- 第三人称的整个人 ----

    const FEET: Vec3 = Vec3::new(10.0, 64.0, -3.0);

    /// 脚底在 FEET、面朝 −Z、平视、站着、拿着 `held` 的人形的顶点。
    fn figure(held: Held) -> Vec<EntityVertex> {
        posed(Figure {
            held,
            ..figure_pose()
        })
    }

    fn posed(figure: Figure) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        figure_vertices(&figure, &mut out);
        out
    }

    /// 脚底在 FEET、面朝 −Z、平视、站着、拿着剑的姿势：给只改一个字段的测试用。
    fn figure_pose() -> Figure {
        Figure {
            feet: FEET,
            yaw: 0.0,
            pitch: 0.0,
            swing: 0.0,
            held: Held::Sword(None),
            camera_back: 4.0,
            jacket: JACKETS[0],
        }
    }

    /// 第 `index` 个长方体的中心（身体的部件顺序见 `body_parts`，后面接着右袖、右手）。
    fn part(vertices: &[EntityVertex], index: usize) -> Vec3 {
        centre(&vertices[index * BOX_VERTICES..(index + 1) * BOX_VERTICES])
    }

    /// 两只眼睛的中心。
    fn pupils(vertices: &[EntityVertex]) -> Vec3 {
        centre(&vertices[10 * BOX_VERTICES..12 * BOX_VERTICES])
    }

    /// 身体后面的武器（和箭）的顶点。
    fn weapon(vertices: &[EntityVertex]) -> &[EntityVertex] {
        &vertices[FIGURE_BOXES * BOX_VERTICES..]
    }

    #[test]
    fn the_figure_stands_on_its_feet_and_is_1_8_tall() {
        let vertices = figure(Held::Sword(None));
        let body = &vertices[..FIGURE_BOXES * BOX_VERTICES];
        let bounds = Aabb::enclosing(body.iter().map(position)).unwrap();
        assert!((bounds.min.y - FEET.y).abs() < 1e-4, "{bounds:?}");
        assert!((bounds.max.y - (FEET.y + 1.8)).abs() < 1e-4, "{bounds:?}");
    }

    #[test]
    fn the_figure_faces_its_yaw() {
        let vertices = posed(Figure {
            yaw: FRAC_PI_2,
            ..figure_pose()
        });
        assert!(pupils(&vertices).x > FEET.x + 0.2, "{}", pupils(&vertices));
    }

    #[test]
    fn the_head_turns_with_pitch_about_the_neck() {
        let at = |pitch| {
            posed(Figure {
                pitch,
                ..figure_pose()
            })
        };
        let level = pupils(&at(0.0)).y;
        assert!(pupils(&at(0.8)).y > level);
        assert!(pupils(&at(-0.8)).y < level);
        let neck = FEET + NECK;
        for pitch in [1.55, -1.55] {
            let vertices = at(pitch);
            let head = &vertices[7 * BOX_VERTICES..12 * BOX_VERTICES];
            assert!(head.iter().all(|v| position(v).distance(neck) < 0.6));
        }
    }

    #[test]
    fn a_camera_squeezed_up_behind_the_eye_hides_the_head() {
        // 相机离眼睛不到 1 格：头、两块头发、两只眼睛（第 7–11 个长方体）不画，别的照常。
        let full = figure(Held::Sword(None));
        let close = posed(Figure {
            camera_back: 0.5,
            ..figure_pose()
        });
        assert_eq!(close.len(), full.len() - 5 * BOX_VERTICES);
        assert_eq!(close[..7 * BOX_VERTICES], full[..7 * BOX_VERTICES]);
        assert_eq!(close[7 * BOX_VERTICES..], full[12 * BOX_VERTICES..]);
        let at_one = posed(Figure {
            camera_back: 1.0,
            ..figure_pose()
        });
        assert_eq!(at_one, full);
    }

    #[test]
    fn walking_swings_the_legs_opposite_ways() {
        let vertices = posed(Figure {
            swing: 0.5,
            ..figure_pose()
        });
        // 第 1 个是左脚的靴子，第 3 个是右脚的。
        assert!(part(&vertices, 1).z < FEET.z);
        assert!(part(&vertices, 3).z > FEET.z);
    }

    #[test]
    fn the_sword_sticks_up_and_out_of_the_right_hand() {
        // 从背后看：剑尖要伸到右臂外面（右臂最外边 x = 0.41），而且比手高。
        let vertices = figure(Held::Sword(None));
        let sword = weapon(&vertices);
        let top = sword
            .iter()
            .map(position)
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        assert!(top.x > FEET.x + 0.45, "{top}");
        assert!(top.y > FEET.y + 1.2, "{top}");
        assert!(centre(sword).z < FEET.z, "{}", centre(sword));
    }

    #[test]
    fn swinging_the_sword_lifts_the_right_arm() {
        // 第 13 个是右手。
        let resting = part(&figure(Held::Sword(None)), 13);
        let swinging = part(&figure(Held::Sword(Some(0.5))), 13);
        assert!(swinging.y > resting.y + 0.2, "{resting} → {swinging}");
    }

    #[test]
    fn the_bow_is_held_out_front_right_at_shoulder_height() {
        // 弓在身体的右前方（从背后看不会被身体、手臂挡住），和肩膀一样高。
        let vertices = figure(Held::Bow(None));
        let bow = centre(weapon(&vertices));
        assert!((bow.y - (FEET.y + SHOULDER.y)).abs() < 0.1, "{bow}");
        assert!(bow.x > FEET.x + 0.45, "{bow}");
        assert!(bow.z < FEET.z - 0.3, "{bow}");
    }

    #[test]
    fn a_drawn_bow_carries_an_arrow() {
        assert_eq!(
            figure(Held::Bow(Some(1.0))).len(),
            figure(Held::Bow(None)).len() + ARROW_VERTICES
        );
    }

    #[test]
    fn the_hand_adds_a_fist_and_a_sleeve_to_the_weapon() {
        for held in ALL_HELD {
            let weapon = match held {
                Held::Sword(progress) => sword(progress),
                Held::Bow(draw) => bow(draw),
            };
            let hand = hand_vertices(Affine3A::IDENTITY, held, JACKETS[0]);
            assert_eq!(hand.len(), weapon.len() + FOREARM_BOXES * BOX_VERTICES);
            assert_eq!(hand[..weapon.len()], weapon[..]);
        }
    }

    #[test]
    fn the_fist_holds_the_sword_handle() {
        for progress in [None, Some(0.5)] {
            // 剑的第一个部件是握柄。
            let handle = centre(&sword(progress)[..BOX_VERTICES]);
            let (fist, _) = fist_and_sleeve(Held::Sword(progress));
            assert!(fist.distance(handle) < 0.01, "{fist} vs {handle}");
        }
    }

    #[test]
    fn the_fist_holds_the_bow_grip() {
        let (fist, _) = fist_and_sleeve(Held::Bow(None));
        assert!(fist.distance(BOW_GRIP) < 0.01, "{fist}");
    }

    #[test]
    fn the_lower_bow_limb_shows_below_the_fist() {
        use super::super::{bow_hand, bow_pose, upper_tip};
        use crate::combat::ray_aabb;
        // 下弓臂（弓的第 3 个部件）画出来的中间，和下弓梢（和上弓梢上下对称），相机坐标。
        let middle = centre(&bow(None)[2 * BOX_VERTICES..3 * BOX_VERTICES]);
        let tip =
            bow_pose(Affine3A::IDENTITY).transform_point3(upper_tip() * Vec3::new(1.0, -1.0, 1.0));
        // 垂直视角 70°，最窄的 4:3 窗口，离屏幕边至少留 10%。
        let half_height = 35f32.to_radians().tan() * 0.9;
        let half_width = half_height * 4.0 / 3.0;
        // 拳头和袖子：画的就是这两个盒子（手臂自己的坐标），从眼睛看过去会不会挡住。
        let to_arm = forearm(bow_hand(Affine3A::IDENTITY)).inverse();
        let boxes = forearm_parts(JACKETS[0]).map(|part| Aabb {
            min: part.min,
            max: part.max,
        });
        for (what, p) in [("middle", middle), ("tip", tip)] {
            let (x, y) = (p.x / -p.z, p.y / -p.z);
            assert!(
                x.abs() < half_width && y.abs() < half_height,
                "{what}: off screen ({x}, {y})"
            );
            let (eye, point) = (
                to_arm.transform_point3(Vec3::ZERO),
                to_arm.transform_point3(p),
            );
            let distance = eye.distance(point);
            let dir = (point - eye) / distance;
            for (name, part) in ["fist", "sleeve"].into_iter().zip(&boxes) {
                let hit = ray_aabb(eye, dir, part);
                assert!(
                    hit.is_none_or(|t| t >= distance),
                    "{what}: behind the {name} ({hit:?} < {distance})"
                );
            }
        }
    }

    #[test]
    fn the_sleeve_runs_off_the_lower_right_of_the_screen() {
        // 相机坐标里屏幕的下边：y / 距离 = −tan(35°)（垂直视角 70°）。
        let bottom_edge = -(35f32.to_radians().tan());
        for held in ALL_HELD {
            let (fist, sleeve) = fist_and_sleeve(held);
            assert!(sleeve.iter().all(|v| v.position[0] > 0.0), "{held:?}");
            let far = sleeve
                .iter()
                .map(position)
                .max_by(|a, b| a.distance(fist).total_cmp(&b.distance(fist)))
                .unwrap();
            assert!(
                far.z < 0.0 && far.y / -far.z < bottom_edge,
                "{held:?}: {far}"
            );
        }
    }

    #[test]
    fn the_four_jackets_differ_and_the_first_is_the_old_one() {
        assert_eq!(JACKETS[0], [0.71, 0.367, 0.025]);
        for (i, a) in JACKETS.iter().enumerate() {
            for b in &JACKETS[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn the_figure_wears_its_jacket() {
        // 顶面的亮度是 1：外套顶面的顶点颜色就是外套的颜色。
        let vertices = posed(Figure {
            jacket: JACKETS[2],
            ..figure_pose()
        });
        assert!(vertices.iter().any(|v| v.color == JACKETS[2]));
        assert!(!vertices.iter().any(|v| v.color == JACKETS[0]));
    }

    #[test]
    fn the_first_person_sleeve_wears_the_jacket() {
        let hand = hand_vertices(Affine3A::IDENTITY, Held::Sword(None), JACKETS[3]);
        assert!(hand.iter().any(|v| v.color == JACKETS[3]));
        assert!(!hand.iter().any(|v| v.color == JACKETS[0]));
    }
}
