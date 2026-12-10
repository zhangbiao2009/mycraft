//! 怪物（泥巴人、火药桶、紫蘑菇）、孢子球、剑、弓和箭的长方体模型 → 顶点（玩家的手和人形在子模块 figure.rs 里）。纯函数，不碰 GPU（GPU 那边见 renderer/entity.rs）。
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
//!
//! ## 绕序和背面剔除
//!
//! 每个面的 4 个角和方块用同一张表（`mesher::face_corners`），也一样拆成 0-1-2、0-2-3
//! 两个三角形（`mesher::QUAD_TRIANGLES`），从外面看是逆时针。
//! 旋转和平移不会把盒子翻成镜像，变换以后从外面看还是逆时针，
//! 所以背面剔除照样对。（只有缩放成负数这种"照镜子"的变换才会翻转绕序；
//! 这里只把单位立方体按 min..max 正向拉伸。）

use std::f32::consts::{FRAC_PI_2, PI};

use glam::{Affine3A, Quat, Vec3};

use super::MobKind;
use super::spore::RADIUS as SPORE_RADIUS;
use crate::world::block::Face;
use crate::world::mesher::{QUAD_TRIANGLES, face_corners, face_shade};

mod figure;
pub use figure::{Figure, Held, JACKETS, figure_vertices, hand_vertices};

/// 一个长方体的顶点数：6 个面 × 2 个三角形 × 3 个顶点。
pub(super) const BOX_VERTICES: usize = 36;
/// 一个怪物最多几个顶点：泥巴人 8 个长方体（两条腿、身体、两条手臂、头、两只眼睛），
/// 火药桶也是 8 个（两条腿、桶身、两圈铁箍、引信、两只眼睛），
/// 紫蘑菇还是 8 个（两条腿、菌柄、盖沿、盖顶、两只眼睛、嘴）。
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
const HANDLE_LENGTH: f32 = 0.14;

/// 弓的颜色（线性值）：弓身棕色 sRGB (140, 90, 45)，弓弦浅灰 (220, 220, 220)。
const BOW_WOOD: [f32; 3] = [0.262, 0.102, 0.026];
const STRING: [f32; 3] = [0.716, 0.716, 0.716];
/// 握把中心在相机坐标里的位置：右下角，眼睛前方 0.9 格。比剑的握柄高一点：
/// 下弓臂有 0.3 格长，握得太低，下弓梢就贴着屏幕下边了。
const BOW_GRIP: Vec3 = Vec3::new(0.38, -0.2, -0.9);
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
const BOW_BOXES: usize = 5;
pub const ARROW_VERTICES: usize = ARROW_BOXES * BOX_VERTICES;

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

/// 一步里水平移动超过这么多格才算"在走"（四肢摆不摆用它判断）。
const MOVING_EPSILON: f32 = 1e-4;
/// 走路时四肢最多摆多少（弧度）。
const MAX_SWING: f32 = 0.6;
/// 走多远（格）四肢摆半个周期（从往前摆到往后摆）。脚步声也按它响（见 `sound::footstep`）。
pub(crate) const SWING_STRIDE: f32 = 1.0;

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

/// 剑的 3 个部件，剑自己的坐标：握柄上端（护手底面中心）是原点，剑刃朝 +Y。
fn sword_parts() -> [Part; 3] {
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
fn upper_tip() -> Vec3 {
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

/// 走路时四肢摆多少（弧度）：`walked` 是一共走过的水平距离，`step` 是这一步走了多远。
/// 摆动的相位跟着走过的距离走，所以走得快摆得也快；这一步没动（不到 0.0001 格，比如顶着墙走）
/// 就算站着，四肢是直的。怪物和玩家（第三人称）都用它。
pub fn limb_swing(walked: f32, step: f32) -> f32 {
    if step > MOVING_EPSILON {
        MAX_SWING * (walked * PI / SWING_STRIDE).sin()
    } else {
        0.0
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

/// 右手里的剑的顶点（世界坐标）加到 `out` 后面。`to_world` 是 `Camera::to_world()`；
/// `progress` 是挥砍进度（0..1），没在挥时是 `None`。挥砍的角度按 `swing_arc` 变：
/// 从静止的位置劈下去，进度一半时劈得最深，再回到静止的位置。
fn sword_vertices(to_world: Affine3A, progress: Option<f32>, out: &mut Vec<EntityVertex>) {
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
fn bow_vertices(to_world: Affine3A, draw: Option<f32>, out: &mut Vec<EntityVertex>) {
    bow_with_arrow(bow_pose(to_world), draw, out);
}

/// 第一人称的弓自己的坐标 → 世界坐标。
fn bow_pose(to_world: Affine3A) -> Affine3A {
    // 从右往左：先转一点露出弓弦，再斜过来，再搬到右下角、换到世界坐标。
    bow_hand(to_world) * Affine3A::from_rotation_z(BOW_LEAN) * Affine3A::from_rotation_y(BOW_TURN)
}

/// 挥一下剑的弧线：挥砍进度 `progress`（0..1）从 0 变到 1 再回到 0，按 sin(π·进度) 变，
/// 进度一半时最大；没在挥（`None`）时是 0。第一人称剑往下劈多少、第三人称右臂往上甩多少
/// （见 figure.rs）都按它变，两边才对得上。
fn swing_arc(progress: Option<f32>) -> f32 {
    progress.map_or(0.0, |p| (PI * p).sin())
}

/// 第一人称握剑的那只手的坐标系（相机坐标里，原点在握柄上端）：搬到右下角，再跟着挥砍绕握柄转。
/// 剑和手臂（见 figure.rs）都挂在它上面，所以挥剑时手和剑一起劈。
fn sword_hand(to_world: Affine3A, progress: Option<f32>) -> Affine3A {
    to_world
        * Affine3A::from_translation(GRIP)
        * Affine3A::from_rotation_x(-CHOP * swing_arc(progress))
}

/// 剑在手里的姿势：先往前倾，再往屏幕中间斜。
fn sword_tilt() -> Affine3A {
    Affine3A::from_rotation_z(LEAN) * Affine3A::from_rotation_x(TILT)
}

/// 第一人称握弓的那只手的坐标系：原点在握把中间，搬到右下角。
fn bow_hand(to_world: Affine3A) -> Affine3A {
    to_world * Affine3A::from_translation(BOW_GRIP)
}

/// 弓（拉到 `draw`）的部件经过 `transform` 加到 `out` 后面；拉着的时候弦上再搭一支箭。
/// 第一人称（`bow_vertices`）和第三人称（figure.rs）都用它。
fn bow_with_arrow(transform: Affine3A, draw: Option<f32>, out: &mut Vec<EntityVertex>) {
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

/// 一支箭的顶点（世界坐标）加到 `out` 后面：箭尖在 `tip`，朝着 `dir`（不用是单位向量）。
/// `dir` 是 0（直直往上射，正好在最高点停住的那一刻）时箭头朝下。
pub fn arrow_vertices(tip: Vec3, dir: Vec3, out: &mut Vec<EntityVertex>) {
    let turn = Quat::from_rotation_arc(Vec3::NEG_Z, dir.normalize_or(Vec3::NEG_Y));
    parts_vertices(
        arrow_parts(),
        Affine3A::from_rotation_translation(turn, tip),
        out,
    );
}

/// 把一个怪物的所有长方体加到 `out` 后面（世界坐标）。
pub(super) fn mob_vertices(pose: &Pose, out: &mut Vec<EntityVertex>) {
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
pub(super) fn spore_vertices(center: Vec3, out: &mut Vec<EntityVertex>) {
    glowing_cube(center, SPORE_RADIUS, SPORE, out);
}

/// 爆炸过了 `age` 秒时，`center` 处那个橙黄色立方体的 36 个顶点。
pub(super) fn blast_vertices(center: Vec3, age: f32, out: &mut Vec<EntityVertex>) {
    let half = (1.0 + BLAST_GROWTH * (age / BLAST_TIME).min(1.0)) / 2.0;
    glowing_cube(center, half, BLAST_ORANGE, out);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::heading;
    use crate::collision::Aabb;

    #[test]
    fn limbs_hold_still_when_the_step_did_not_move() {
        assert_eq!(limb_swing(0.5, 0.0), 0.0);
        assert_eq!(limb_swing(0.5, 1e-5), 0.0);
    }

    #[test]
    fn limbs_swing_with_the_distance_walked() {
        assert!((limb_swing(0.5, 0.07) - MAX_SWING).abs() < 1e-5);
        assert!(limb_swing(1.0, 0.07).abs() < 1e-5);
    }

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

    pub(super) fn position(v: &EntityVertex) -> Vec3 {
        Vec3::from_array(v.position)
    }

    pub(super) fn average(points: impl Iterator<Item = Vec3>) -> Vec3 {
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
    pub(super) fn sword(progress: Option<f32>) -> Vec<EntityVertex> {
        sword_at(Affine3A::IDENTITY, progress)
    }

    /// 相机的 `to_world` 是 `to_world` 时的剑。
    fn sword_at(to_world: Affine3A, progress: Option<f32>) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        sword_vertices(to_world, progress, &mut out);
        out
    }

    /// 这个顶点是哪个部件的：颜色是 `bases` 之一乘上某个面的亮度，返回那个基础颜色。
    fn base_of(v: &EntityVertex, bases: &[[f32; 3]]) -> [f32; 3] {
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

    /// 相机坐标里的弓（相机在原点，看向 −Z）。
    pub(super) fn bow(draw: Option<f32>) -> Vec<EntityVertex> {
        bow_at(Affine3A::IDENTITY, draw)
    }

    /// 相机的 `to_world` 是 `to_world` 时的弓。
    fn bow_at(to_world: Affine3A, draw: Option<f32>) -> Vec<EntityVertex> {
        let mut out = Vec::new();
        bow_vertices(to_world, draw, &mut out);
        out
    }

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
