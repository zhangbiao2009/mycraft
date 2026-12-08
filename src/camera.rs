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

use glam::camera::rh;
use glam::{Affine3A, Mat4, Vec3};

/// 鼠标灵敏度：鼠标移动 1 个单位，视角转多少弧度。手感参数，可以随意调。
const MOUSE_SENSITIVITY: f32 = 0.002;
/// 垂直视角。
const FOV_Y: f32 = 70f32.to_radians();
/// 近裁剪面和远裁剪面：比 near 更近、比 far 更远的东西都不画。
const Z_NEAR: f32 = 0.1;
const Z_FAR: f32 = 1000.0;
/// pitch 的上下限。到了正 90° 时，视线和"上"方向（+Y）平行，
/// view 矩阵就算不出哪边是左、哪边是右，画面会突然翻转。所以停在 89°。
const MAX_PITCH: f32 = 89f32.to_radians();

/// 水平转角 `yaw` 朝向的水平方向（单位向量）：yaw = 0 时是 -Z，yaw 增大向右转（yaw = 90° 时是 +X）。
/// 相机的视线和玩家走路的方向都从这里算，两边的约定才不会对不上。
pub fn heading(yaw: f32) -> Vec3 {
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    Vec3::new(sin_yaw, 0.0, -cos_yaw)
}

pub struct Camera {
    position: Vec3,
    /// 水平转角（弧度）。0 表示看向 -Z，增大表示向右转。
    yaw: f32,
    /// 俯仰角（弧度）。0 表示平视，正值抬头，负值低头。
    pitch: f32,
}

impl Camera {
    pub fn new(position: Vec3, yaw: f32, pitch: f32) -> Camera {
        Camera {
            position,
            yaw,
            pitch: pitch.clamp(-MAX_PITCH, MAX_PITCH),
        }
    }

    /// 按鼠标位移转动视角。dx > 0 向右转；dy > 0（鼠标往下）低头。
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * MOUSE_SENSITIVITY;
        self.pitch = (self.pitch - dy * MOUSE_SENSITIVITY).clamp(-MAX_PITCH, MAX_PITCH);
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
        let view = rh::view::look_to_mat4(self.position, self.forward(), Vec3::Y);
        // wgpu 的 NDC 约定：深度范围 0..1，Y 轴向上。glam 0.34 按图形 API 提供了三种投影矩阵：
        // - `opengl`：深度 -1..1。用在 wgpu 上，近处的一半深度范围会被裁掉；
        // - `vulkan`：深度 0..1，但 Y 向下。wgpu 已经在内部替 Vulkan 翻转了 Y，再用它画面会上下颠倒；
        // - `directx`：深度 0..1，Y 向上，正好是 wgpu 要的（等同于旧版 glam 的 `Mat4::perspective_rh`）。
        // 所以即使在 Vulkan 或 Metal 上运行，这里也用 `directx`。
        let projection = rh::proj::directx::perspective(FOV_Y, aspect, Z_NEAR, Z_FAR);
        projection * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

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
}
