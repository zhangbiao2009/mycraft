//! 相机：位置、朝向（yaw / pitch），以及把世界坐标变到屏幕上的矩阵。
//!
//! 一个顶点要经过两次矩阵变换才能画到屏幕上：
//!
//! ```text
//! 世界坐标 ──view──► 相机坐标 ──projection──► 裁剪坐标 ──÷w──► NDC（屏幕上的位置 + 深度）
//!                  （相机在原点，              （近大远小）        x, y ∈ [-1, 1]
//!                    看向 -Z）                                    z ∈ [0, 1]
//! ```
//!
//! - **view 矩阵**把整个世界挪动、旋转，让相机落在原点、看向 -Z。
//!   与其说"相机在动"，不如说"世界朝相反方向动"。
//! - **projection 矩阵**做透视：离得越远，x、y 被缩得越小。
//!   GPU 会自动把结果除以 w（透视除法），得到 NDC。
//!
//! 两个矩阵乘在一起就是 `view_proj`，每帧传给 shader 一次。
//!
//! ## 第三人称（M9g）
//!
//! 按 V 切到第三人称：相机退到眼睛正后方（沿视线的反方向）4 格，从背后看着整个人。
//!
//! ```text
//!   相机 ●─ ─ ─ ─ ─ ─ ─ ─●眼睛 ─────────► 视线
//!         ←── back = 4 ──→
//! ```
//!
//! 相机的 `position` 还是**眼睛**，只是画画面时从 `position − 视线 × back` 看过去。
//! 这样挖方块、放方块、砍怪、射箭这些"从眼睛沿视线"的事一行都不用改；
//! 相机又正好在这条视线上，所以屏幕中间还是对着同一个地方。
//! 不过这样屏幕中间的准星总是落在自己的后脑勺上，所以 M9j 起第三人称不画准星（见 `View::shows_crosshair`）。
//!
//! 身后有墙时，相机不能退到墙后面去，分两步：
//! 1. 从眼睛往身后打一条射线（和准星选方块是同一个 DDA），碰到实心方块就先停在它的表面上；
//! 2. 再一点一点往眼睛拉（每次 0.05 格），直到相机周围边长 0.5 的小方盒（往各个方向 0.25 格）
//!    里一个实心方块也没有。最近拉到眼睛上。
//!
//! 只沿射线留一段距离不够：斜着贴墙、在 1 格宽的隧道里斜着看时，射线擦着墙走，
//! 停下的地方离墙面其实只有几厘米。近裁剪面在相机前面 0.1 格，它的四个角往旁边、往上下
//! 还要伸出去 0.17 格左右（宽屏更多），就伸进墙里了：屏幕上一大块是墙后面的天空和山洞。
//! 小方盒把近裁剪面整个包在里面（21:9 的宽屏，四个角离相机也只有 0.2 格），
//! 方盒里没有实心方块，近裁剪面就不会碰到墙，不管从哪个方向看。

use glam::camera::rh;
use glam::{Affine3A, IVec3, Mat4, Vec3};

use crate::collision::{Aabb, overlaps_solid};
use crate::raycast::raycast_with_distance;

/// 鼠标灵敏度：鼠标移动 1 个单位，视角转多少弧度。手感参数，可以随意调。
const MOUSE_SENSITIVITY: f32 = 0.002;
/// 垂直视角。
const FOV_Y: f32 = 70f32.to_radians();
/// 跑的时候视野放宽到几倍（M14b）：70° → 77°。
const RUN_FOV: f32 = 1.1;
/// 视野变宽、变回来有多快：时间常数（秒）。每过这么久，离目标还差的剩下 1/e（约 37%），
/// 0.15 秒（三个时间常数）以后只差 5%，看起来是"一下子慢慢变过去"。
const FOV_EASE: f32 = 0.05;
/// 近裁剪面和远裁剪面：比 near 更近、比 far 更远的东西都不画。
const Z_NEAR: f32 = 0.1;
const Z_FAR: f32 = 1000.0;
/// 第三人称时相机在眼睛后面多远（格）。
const THIRD_PERSON_BACK: f32 = 4.0;
/// 相机周围要空出多大（格，往各个方向）：近裁剪面的四个角都在这个范围里（见模块注释"第三人称"）。
const CLEARANCE: f32 = 0.25;
/// 相机碰到墙以后，每次往眼睛拉多少（格）。
const PULL_STEP: f32 = 0.05;
/// pitch 的上下限。到了正 90° 时，视线和"上"方向（+Y）平行，
/// view 矩阵就算不出哪边是左、哪边是右，画面会突然翻转。所以停在 89°。
const MAX_PITCH: f32 = 89f32.to_radians();

/// 水平转角 `yaw` 朝向的水平方向（单位向量）：yaw = 0 时是 -Z，yaw 增大向右转（yaw = 90° 时是 +X）。
/// 相机的视线和玩家走路的方向都从这里算，两边的约定才不会对不上。
pub fn heading(yaw: f32) -> Vec3 {
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    Vec3::new(sin_yaw, 0.0, -cos_yaw)
}

/// 反过来：水平方向 `dir` 朝着的 yaw。heading(yaw) = (sin, 0, −cos)，所以 yaw = atan2(x, −z)。
/// 结果在 −π..π 里；`dir` 不必是单位向量（atan2 只看比例），但不能是 0。
pub fn yaw_toward(dir: Vec3) -> f32 {
    dir.x.atan2(-dir.z)
}

/// 从哪儿看：第一人称（从眼睛看，开局）还是第三人称（从身后看）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    First,
    Third,
}

impl View {
    /// 按 V：换成另一种。
    pub fn toggle(self) -> View {
        match self {
            View::First => View::Third,
            View::Third => View::First,
        }
    }

    /// 画不画屏幕中间的准星：第一人称画，第三人称不画（M9j）。
    ///
    /// 第三人称的相机就在视线上、眼睛正后方（见模块注释），准星总是落在人的后脑勺上：
    /// 挡着人，也看不出对着哪里。所以和常见的做法一样，第三人称不画准星，
    /// 要看挖的是哪一块就看选中框；真要瞄准，切回第一人称。
    pub fn shows_crosshair(self) -> bool {
        self == View::First
    }

    /// 日志里用的名字。
    pub fn name(self) -> &'static str {
        match self {
            View::First => "first person",
            View::Third => "third person",
        }
    }
}

/// 第三人称时相机该退到眼睛后面多远（见模块注释"第三人称"）：身后什么都没有就是 4 格；
/// 有实心方块挡着，就从它的表面往眼睛拉，直到相机周围 0.25 格以内没有实心方块（最近就在眼睛上）。
/// `look` 是视线方向。
fn third_person_back(eye: Vec3, look: Vec3, is_solid: impl Fn(IVec3) -> bool) -> f32 {
    let mut back = raycast_with_distance(eye, -look, THIRD_PERSON_BACK, &is_solid)
        .map_or(THIRD_PERSON_BACK, |(_, distance)| distance);
    let crowded = |back: f32| {
        let camera = eye - look * back;
        let room = Aabb {
            min: camera,
            max: camera,
        }
        .expand(CLEARANCE);
        overlaps_solid(&room, &is_solid)
    };
    while back > 0.0 && crowded(back) {
        back = (back - PULL_STEP).max(0.0);
    }
    back
}

pub struct Camera {
    /// 眼睛的位置。第三人称时画面从它后面 `back` 格看过来，但瞄准还是从这里。
    position: Vec3,
    /// 水平转角（弧度）。0 表示看向 -Z，增大表示向右转。
    yaw: f32,
    /// 俯仰角（弧度）。0 表示平视，正值抬头，负值低头。
    pitch: f32,
    /// 画画面时相机在眼睛后面多远（格）：第一人称是 0。
    back: f32,
    /// 视野是平常的几倍：平常 1，跑的时候慢慢变到 `RUN_FOV`（M14b，见 `ease_fov`）。
    fov_scale: f32,
}

impl Camera {
    pub fn new(position: Vec3, yaw: f32, pitch: f32) -> Camera {
        Camera {
            position,
            yaw,
            pitch: pitch.clamp(-MAX_PITCH, MAX_PITCH),
            back: 0.0,
            fov_scale: 1.0,
        }
    }

    /// 按鼠标位移转动视角。dx > 0 向右转；dy > 0（鼠标往下）低头。
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * MOUSE_SENSITIVITY;
        self.pitch = (self.pitch - dy * MOUSE_SENSITIVITY).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// 过了 `dt` 秒：视野往"跑的时候宽、不跑时平常"慢慢变过去（M14b）。
    ///
    /// 每次走掉还差的 `1 − e^(−dt/τ)`：这样不管一帧是长是短，变得一样快（帧率高时每帧走得少、帧数多），
    /// 而且永远不会冲过头。`τ` 是 `FOV_EASE`。
    pub fn ease_fov(&mut self, running: bool, dt: f32) {
        let target = if running { RUN_FOV } else { 1.0 };
        self.fov_scale += (target - self.fov_scale) * (1.0 - (-dt / FOV_EASE).exp());
    }

    /// 现在的垂直视角（弧度）。
    pub fn fov_y(&self) -> f32 {
        FOV_Y * self.fov_scale
    }

    /// 相机（眼睛）的位置。
    pub fn position(&self) -> Vec3 {
        self.position
    }

    /// 把相机放到眼睛的位置 `eye`。相机自己不移动，每帧跟着玩家的眼睛走。
    pub fn set_position(&mut self, eye: Vec3) {
        self.position = eye;
    }

    /// 水平转角（弧度）。玩家走路的方向只看它。
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// 俯仰角（弧度）。第三人称里人形的头跟着它上下转。
    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    /// 画画面时相机在眼睛后面多远（格）：第一人称是 0。
    pub fn back(&self) -> f32 {
        self.back
    }

    /// 按 `view` 决定画画面时相机退到眼睛后面多远（见模块注释"第三人称"）：
    /// 第一人称不退，第三人称往身后退，碰到 `is_solid` 的方块就停在它前面。
    /// 眼睛（`set_position`）或视线（`rotate`）变了以后、画画面以前调用。
    pub fn set_view(&mut self, view: View, is_solid: impl Fn(IVec3) -> bool) {
        self.back = match view {
            View::First => 0.0,
            View::Third => third_person_back(self.position, self.forward(), is_solid),
        };
    }

    /// 视线方向（单位向量）。射线拾取也沿这个方向。
    ///
    /// 先在水平面上按 yaw 转（yaw = 0 时是 (0, 0, -1)），再按 pitch 抬高或压低。
    pub fn forward(&self) -> Vec3 {
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        heading(self.yaw) * cos_pitch + Vec3::Y * sin_pitch
    }

    /// 相机坐标 → 世界坐标：相机坐标里相机在原点，x 向右、y 向上、看向 −Z（和 view 矩阵变过去的一样）。
    /// 先绕 X 转 pitch（抬头、低头），再绕 Y 转 −yaw（转身），最后搬到相机的位置；
    /// 所以它正好是 view 矩阵的逆：view 把世界搬到相机面前，它把相机面前的东西搬回世界。
    /// 剑在相机坐标里摆好（右下角），用它换到世界坐标，就能和怪物用同一个相机矩阵画。
    pub fn to_world(&self) -> Affine3A {
        Affine3A::from_translation(self.position)
            * Affine3A::from_rotation_y(-self.yaw)
            * Affine3A::from_rotation_x(self.pitch)
    }

    /// view 矩阵和 projection 矩阵的乘积。`aspect` 是窗口的宽 / 高。
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        // 第三人称时从眼睛后面 `back` 格看过来，看的方向不变。
        let forward = self.forward();
        let view = rh::view::look_to_mat4(self.position - forward * self.back, forward, Vec3::Y);
        // wgpu 的 NDC 约定：深度范围 0..1，Y 轴向上。glam 0.34 按图形 API 提供了三种投影矩阵：
        // - `opengl`：深度 -1..1。用在 wgpu 上，近处的一半深度范围会被裁掉；
        // - `vulkan`：深度 0..1，但 Y 向下。wgpu 已经在内部替 Vulkan 翻转了 Y，再用它画面会上下颠倒；
        // - `directx`：深度 0..1，Y 向上，正好是 wgpu 要的（等同于旧版 glam 的 `Mat4::perspective_rh`）。
        // 所以即使在 Vulkan 或 Metal 上运行，这里也用 `directx`。
        let projection = rh::proj::directx::perspective(self.fov_y(), aspect, Z_NEAR, Z_FAR);
        projection * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timestep::PHYSICS_DT;
    use glam::Vec3;

    /// 从方向算回朝向，再算方向，回到原来的 yaw（yaw 在 −π..π 里）。
    #[test]
    fn yaw_toward_undoes_heading() {
        for yaw in [-3.0, -1.0, 0.0, 0.5, 2.0, 3.1] {
            assert!((yaw_toward(heading(yaw)) - yaw).abs() < 1e-5, "{yaw}");
        }
    }

    #[test]
    fn only_first_person_shows_the_crosshair() {
        assert!(View::First.shows_crosshair());
        assert!(!View::Third.shows_crosshair());
    }

    #[test]
    fn view_toggles_between_first_and_third_person() {
        assert_eq!(View::default(), View::First);
        assert_eq!(View::First.toggle(), View::Third);
        assert_eq!(View::Third.toggle(), View::First);
        assert_eq!(View::Third.name(), "third person");
    }

    #[test]
    fn third_person_looks_at_the_eye_from_behind() {
        let eye = Vec3::new(3.0, 70.0, -2.0);
        let mut cam = Camera::new(eye, 0.7, -0.3);
        cam.set_view(View::Third, |_| false);
        assert_eq!(cam.position(), eye);
        let clip = cam.view_proj(1.6) * eye.extend(1.0);
        assert!((clip.w - 4.0).abs() < 1e-3, "{}", clip.w);
        assert!((clip.x / clip.w).abs() < 1e-4 && (clip.y / clip.w).abs() < 1e-4);
        // 切回第一人称：又从眼睛看出去，眼睛前面 1 格的点离相机 1 格。
        cam.set_view(View::First, |_| false);
        let ahead = cam.view_proj(1.6) * (eye + cam.forward()).extend(1.0);
        assert!((ahead.w - 1.0).abs() < 1e-3, "{}", ahead.w);
    }

    #[test]
    fn with_nothing_behind_the_camera_backs_off_4() {
        let back = third_person_back(Vec3::new(0.5, 70.0, 0.5), Vec3::NEG_Z, |_| false);
        assert_eq!(back, 4.0);
    }

    #[test]
    fn the_camera_stops_short_of_a_wall_behind() {
        // 往 −Z 看，身后（+Z）z = 2 那一层是墙，表面在 z = 2，离眼睛 1.5 格。
        // 相机周围要空出 0.25 格：最远退到 1.25 格（按 0.05 格一步拉回来）。
        let back = third_person_back(Vec3::new(0.5, 70.5, 0.5), Vec3::NEG_Z, |p| p.z == 2);
        assert!((1.2..=1.25 + 1e-4).contains(&back), "{back}");
    }

    #[test]
    fn a_wall_right_behind_puts_the_camera_at_the_eye() {
        let back = third_person_back(Vec3::new(0.5, 70.5, 0.8), Vec3::NEG_Z, |p| p.z == 1);
        assert_eq!(back, 0.0);
    }

    #[test]
    fn looking_up_the_camera_stops_above_the_ground() {
        // 地面的顶面在 y = 10，眼睛高出 1.62；抬头 80°，身后的方向是往下斜着的。
        let eye = Vec3::new(0.5, 11.62, 0.5);
        let cam = Camera::new(eye, 0.0, 80f32.to_radians());
        let back = third_person_back(eye, cam.forward(), |p| p.y <= 9);
        assert!(back < THIRD_PERSON_BACK);
        assert!((eye - cam.forward() * back).y >= 10.0);
    }

    /// 第三人称时近裁剪面的四个角（世界坐标），窗口的宽 / 高是 `aspect`。
    /// 眼睛的相机坐标里，真正的相机在 (0, 0, back)，近裁剪面在它前面 Z_NEAR 格。
    fn near_corners(cam: &Camera, aspect: f32) -> [Vec3; 4] {
        let half_height = Z_NEAR * (cam.fov_y() / 2.0).tan();
        let half_width = half_height * aspect;
        [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)].map(|(sx, sy)| {
            cam.to_world().transform_point3(Vec3::new(
                sx * half_width,
                sy * half_height,
                cam.back - Z_NEAR,
            ))
        })
    }

    /// 在 `is_solid` 的世界里，眼睛在 `eye`，往各个方向看（yaw、pitch 的度数）：
    /// 第三人称的近裁剪面一个角也不能在实心方块里（不然就看到墙后面去了）。
    fn assert_near_plane_stays_in_air(
        eye: Vec3,
        yaws: impl Iterator<Item = i32> + Clone,
        pitches: impl Iterator<Item = i32> + Clone,
        is_solid: impl Fn(IVec3) -> bool + Copy,
    ) {
        for yaw in yaws {
            for pitch in pitches.clone() {
                let mut cam =
                    Camera::new(eye, (yaw as f32).to_radians(), (pitch as f32).to_radians());
                cam.set_view(View::Third, is_solid);
                for corner in near_corners(&cam, 21.0 / 9.0) {
                    assert!(
                        !is_solid(corner.floor().as_ivec3()),
                        "yaw {yaw}°, pitch {pitch}°: back {}, corner {corner}",
                        cam.back
                    );
                }
            }
        }
    }

    #[test]
    fn in_a_tunnel_the_near_plane_never_enters_the_walls() {
        // 1 格宽、2 格高、沿 z 方向的隧道：只有 x = 0、y = 10 和 11 是空的。脚底在 y = 10。
        let tunnel = |p: IVec3| !(p.x == 0 && (p.y == 10 || p.y == 11));
        assert_near_plane_stays_in_air(
            Vec3::new(0.5, 11.62, 0.5),
            (-40..=40).step_by(2),
            (-60..=60).step_by(3),
            tunnel,
        );
    }

    #[test]
    fn beside_a_wall_the_near_plane_never_enters_it() {
        // x ≥ 1 是墙，y ≤ 9 是地面；人贴着墙站（身体宽 0.6，眼睛离墙 0.3 格）。
        let wall = |p: IVec3| p.x >= 1 || p.y <= 9;
        assert_near_plane_stays_in_air(
            Vec3::new(0.7, 11.62, 0.5),
            (-90..=90).step_by(1),
            (-60..=60).step_by(5),
            wall,
        );
    }

    #[test]
    fn looks_down_negative_z_by_default() {
        let cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        assert!(cam.forward().abs_diff_eq(Vec3::NEG_Z, 1e-6));
    }

    #[test]
    fn yaw_90_degrees_looks_down_positive_x() {
        let cam = Camera::new(Vec3::ZERO, 90f32.to_radians(), 0.0);
        assert!(cam.forward().abs_diff_eq(Vec3::X, 1e-6));
    }

    #[test]
    fn mouse_right_turns_right_and_mouse_down_looks_down() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(10.0, 10.0);
        assert!(cam.yaw > 0.0);
        assert!(cam.pitch < 0.0);
    }

    #[test]
    fn pitch_is_clamped_to_89_degrees() {
        let mut cam = Camera::new(Vec3::ZERO, 0.0, 0.0);
        cam.rotate(0.0, -1.0e6);
        assert_eq!(cam.pitch, 89f32.to_radians());
        cam.rotate(0.0, 1.0e6);
        assert_eq!(cam.pitch, -89f32.to_radians());
    }

    #[test]
    fn point_ahead_lands_in_screen_center_with_depth_between_0_and_1() {
        let m = Camera::new(Vec3::new(10.0, 20.0, 30.0), 0.0, 0.0).view_proj(16.0 / 9.0);
        // project_point3：乘矩阵，再除以 w，直接得到 NDC。
        let p = m.project_point3(Vec3::new(10.0, 20.0, 25.0));
        assert!(p.x.abs() < 1e-5 && p.y.abs() < 1e-5);
        assert!(p.z > 0.0 && p.z < 1.0);
        // wgpu 的深度范围是 0..1：near 平面映射到 0（OpenGL 式的矩阵会给 -1），far 平面映射到 1
        assert!(m.project_point3(Vec3::new(10.0, 20.0, 29.9)).z.abs() < 1e-4);
        assert!((m.project_point3(Vec3::new(10.0, 20.0, -970.0)).z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn to_world_puts_the_camera_s_axes_where_it_looks() {
        let cam = Camera::new(Vec3::new(3.0, 70.0, -2.0), 1.0, -0.3);
        let to_world = cam.to_world();
        assert!(
            to_world
                .transform_point3(Vec3::ZERO)
                .abs_diff_eq(cam.position(), 1e-5)
        );
        assert!(
            to_world
                .transform_vector3(Vec3::NEG_Z)
                .abs_diff_eq(cam.forward(), 1e-5)
        );
        // 相机的右边是水平的：低头、抬头不会让它歪。
        assert!(
            to_world
                .transform_vector3(Vec3::X)
                .abs_diff_eq(heading(1.0 + std::f32::consts::FRAC_PI_2), 1e-5)
        );
    }

    #[test]
    fn a_point_ahead_in_camera_space_lands_in_the_middle_of_the_screen() {
        let cam = Camera::new(Vec3::new(3.0, 70.0, -2.0), 1.0, -0.3);
        let m = cam.view_proj(16.0 / 9.0);
        let ahead = m.project_point3(cam.to_world().transform_point3(Vec3::new(0.0, 0.0, -2.0)));
        assert!(ahead.x.abs() < 1e-4 && ahead.y.abs() < 1e-4, "{ahead}");
        assert!(ahead.z > 0.0 && ahead.z < 1.0, "{ahead}");
        // 相机坐标的右下，就是屏幕的右下。
        let lower_right =
            m.project_point3(cam.to_world().transform_point3(Vec3::new(0.5, -0.3, -2.0)));
        assert!(lower_right.x > 0.0 && lower_right.y < 0.0, "{lower_right}");
    }

    #[test]
    fn vertical_field_of_view_is_70_degrees() {
        let m = Camera::new(Vec3::ZERO, 0.0, 0.0).view_proj(1.0);
        let top_edge = Vec3::new(0.0, 35f32.to_radians().tan() * 5.0, -5.0);
        assert!((m.project_point3(top_edge).y - 1.0).abs() < 1e-4);
    }

    /// 跑的时候视野慢慢变宽到 77°，不跑了慢慢变回 70°（M14b）。
    /// 最宽的时候，21:9 的宽屏上近裁剪面的四个角也还在相机周围空出来的范围里（见模块注释"第三人称"）。
    #[test]
    fn the_view_widens_while_running() {
        let mut cam = Camera::new(Vec3::new(0.5, 70.0, 0.5), 0.0, 0.0);
        assert!((cam.fov_y().to_degrees() - 70.0).abs() < 1e-3);
        cam.ease_fov(true, PHYSICS_DT);
        let first = cam.fov_y().to_degrees();
        assert!(first > 70.0 && first < 77.0, "{first}");
        for _ in 0..60 {
            cam.ease_fov(true, PHYSICS_DT);
        }
        assert!((cam.fov_y().to_degrees() - 77.0).abs() < 0.1);
        for corner in near_corners(&cam, 21.0 / 9.0) {
            assert!(corner.distance(cam.position()) < CLEARANCE, "{corner}");
        }
        for _ in 0..60 {
            cam.ease_fov(false, PHYSICS_DT);
        }
        assert!((cam.fov_y().to_degrees() - 70.0).abs() < 0.1);
    }
}
