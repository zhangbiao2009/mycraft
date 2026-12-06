//! 网格生成：把方块变成 GPU 能画的三角形。
//!
//! 这里是纯逻辑代码，不碰 wgpu：输出普通的 `Vec<Vertex>` 和 `Vec<u32>`，由渲染器上传到 GPU。
//!
//! 一个方块面是一个正方形，由两个三角形组成。正方形只有 4 个角，但两个三角形一共要 6 个顶点，
//! 其中有两个是重复的。所以用**索引缓冲**：顶点只存 4 个，再用 6 个索引说明三角形由哪几个顶点组成：
//!
//! ```text
//!   3 ────── 2        三角形 1：0 → 1 → 2
//!   │      ╱ │        三角形 2：0 → 2 → 3
//!   │    ╱   │
//!   │  ╱     │        （从方块外面看，两个三角形都是逆时针）
//!   0 ────── 1
//! ```

use glam::IVec3;

/// 一个顶点的数据，内存布局和 shader 里的顶点输入一一对应。
///
/// `#[repr(C)]` 保证字段按声明顺序紧密排列；`Pod` 让我们可以把 `&[Vertex]` 直接当成字节上传给 GPU。
/// 对应的 GPU 顶点布局写在 `renderer/pipeline.rs` 里。
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// 世界坐标。
    pub position: [f32; 3],
    /// 贴图坐标：u 从左到右、v 从上到下，范围 0..1。
    pub uv: [f32; 2],
    /// 用纹理数组里的哪一层贴图。
    pub layer: u32,
    /// 亮度系数，乘到贴图颜色上。
    pub shade: f32,
}

/// 方块的 6 个面，用朝外的坐标轴方向命名。
#[derive(Clone, Copy, Debug)]
pub enum Face {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl Face {
    pub const ALL: [Face; 6] = [
        Face::PosX,
        Face::NegX,
        Face::PosY,
        Face::NegY,
        Face::PosZ,
        Face::NegZ,
    ];

    /// 面的亮度。还没有光照，就按朝向写死几个值，让相邻的面明暗不同，看得出立体感。
    fn shade(self) -> f32 {
        match self {
            Face::PosY => 1.0,
            Face::PosZ | Face::NegZ => 0.8,
            Face::PosX | Face::NegX => 0.65,
            Face::NegY => 0.5,
        }
    }

    /// 面的 4 个角（相对方块的最小角），按从外面看"左下、右下、右上、左上"的顺序。
    ///
    /// 侧面以 +Y 为"上"；顶面从上往下看，以 -Z 为"上"；底面从下往上看，以 +Z 为"上"。
    fn corners(self) -> [[f32; 3]; 4] {
        match self {
            Face::PosX => [[1., 0., 1.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]],
            Face::NegX => [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
            Face::PosY => [[0., 1., 1.], [1., 1., 1.], [1., 1., 0.], [0., 1., 0.]],
            Face::NegY => [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
            Face::PosZ => [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
            Face::NegZ => [[1., 0., 0.], [0., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
        }
    }
}

/// 左下、右下、右上、左上 4 个角对应的贴图坐标。v = 0 是贴图的顶边。
const CORNER_UVS: [[f32; 2]; 4] = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];

/// 给方块 `block` 的 `face` 面加上 4 个顶点和 6 个索引（两个三角形）。
///
/// 三角形的顶点顺序（绕序）很重要：GPU 用它判断看到的是正面还是背面。
/// 我们约定从方块外面看是逆时针；开了背面剔除以后，从里面看（顺时针）的三角形直接不画，
/// 被挡住的背面就省掉了。
pub fn push_face(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    block: IVec3,
    face: Face,
    layer: u32,
) {
    let base = vertices.len() as u32;
    let origin = block.as_vec3();
    for (corner, uv) in face.corners().into_iter().zip(CORNER_UVS) {
        vertices.push(Vertex {
            position: (origin + glam::Vec3::from(corner)).to_array(),
            uv,
            layer,
            shade: face.shade(),
        });
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{IVec3, Vec3};

    /// 面的法线：垂直于这个面、指向方块外面的方向。
    /// 目前只有测试用到；M2 做相邻方块的面剔除时再挪回 `Face` 上。
    fn normal(face: Face) -> IVec3 {
        match face {
            Face::PosX => IVec3::X,
            Face::NegX => IVec3::NEG_X,
            Face::PosY => IVec3::Y,
            Face::NegY => IVec3::NEG_Y,
            Face::PosZ => IVec3::Z,
            Face::NegZ => IVec3::NEG_Z,
        }
    }

    const BLOCK: IVec3 = IVec3::new(2, 3, -4);

    fn one_face(face: Face) -> (Vec<Vertex>, Vec<u32>) {
        let (mut v, mut i) = (Vec::new(), Vec::new());
        push_face(&mut v, &mut i, BLOCK, face, 7);
        (v, i)
    }

    fn pos(v: &Vertex) -> Vec3 {
        Vec3::from(v.position)
    }

    fn at_uv(vs: &[Vertex], u: f32, v: f32) -> Vec3 {
        pos(vs
            .iter()
            .find(|x| x.uv == [u, v])
            .expect("missing uv corner"))
    }

    #[test]
    fn a_face_is_four_vertices_and_two_triangles() {
        let (v, i) = one_face(Face::PosY);
        assert_eq!(v.len(), 4);
        assert_eq!(i.len(), 6);
        assert!(i.iter().all(|&k| k < 4));
    }

    #[test]
    fn indices_point_at_the_face_just_added() {
        let (mut v, mut i) = (Vec::new(), Vec::new());
        push_face(&mut v, &mut i, BLOCK, Face::PosX, 0);
        push_face(&mut v, &mut i, BLOCK, Face::NegX, 0);
        assert!(i[6..].iter().all(|k| (4..8).contains(k)));
    }

    #[test]
    fn vertices_lie_on_the_matching_side_of_the_block() {
        let center = BLOCK.as_vec3() + Vec3::splat(0.5);
        for face in Face::ALL {
            for v in one_face(face).0 {
                let offset = pos(&v) - BLOCK.as_vec3();
                assert!(
                    offset.to_array().iter().all(|&c| c == 0.0 || c == 1.0),
                    "{face:?}"
                );
                assert_eq!(
                    (pos(&v) - center).dot(normal(face).as_vec3()),
                    0.5,
                    "{face:?}"
                );
            }
        }
    }

    #[test]
    fn triangles_are_counter_clockwise_seen_from_outside() {
        for face in Face::ALL {
            let (v, i) = one_face(face);
            for tri in i.chunks(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|k| pos(&v[k as usize]));
                let n = (b - a).cross(c - a).normalize();
                assert!(n.abs_diff_eq(normal(face).as_vec3(), 1e-6), "{face:?}");
            }
        }
    }

    #[test]
    fn textures_are_not_mirrored() {
        // 从外面看 u 向右、v 向下：u 方向 × v 方向 指向方块里面
        for face in Face::ALL {
            let (v, _) = one_face(face);
            let du = at_uv(&v, 1.0, 0.0) - at_uv(&v, 0.0, 0.0);
            let dv = at_uv(&v, 0.0, 1.0) - at_uv(&v, 0.0, 0.0);
            assert!(
                du.cross(dv).abs_diff_eq(-normal(face).as_vec3(), 1e-6),
                "{face:?}"
            );
        }
    }

    #[test]
    fn side_faces_have_the_texture_top_at_the_top() {
        for face in [Face::PosX, Face::NegX, Face::PosZ, Face::NegZ] {
            for v in one_face(face).0 {
                let expected_y = if v.uv[1] == 0.0 { 4.0 } else { 3.0 };
                assert_eq!(v.position[1], expected_y, "{face:?}");
            }
        }
    }

    #[test]
    fn shade_and_layer_follow_the_face() {
        let expected = [
            (Face::PosY, 1.0),
            (Face::PosZ, 0.8),
            (Face::NegZ, 0.8),
            (Face::PosX, 0.65),
            (Face::NegX, 0.65),
            (Face::NegY, 0.5),
        ];
        for (face, shade) in expected {
            assert!(
                one_face(face)
                    .0
                    .iter()
                    .all(|v| v.shade == shade && v.layer == 7),
                "{face:?}"
            );
        }
    }
}
