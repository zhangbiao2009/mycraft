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
//!
//! ## 面剔除：只画露在外面的面
//!
//! 一个区块有 32768 格，如果每个方块都画 6 个面，三角形多得画不动。但实心方块挤在一起时，
//! 两个方块中间的那对面互相贴着，从哪个角度都看不见。所以只为"旁边那一格是透明的"面生成网格：
//!
//! ```text
//!   侧视图（# 是实心方块，| 和 ─ 是生成的面）
//!
//!    ─ ─ ─         顶上挨着空气：生成
//!   |# # #|        左右两端挨着空气：生成
//!   |# # #|        方块之间互相挨着：不生成
//!                  底下挨着 y < 0（当作实心）：不生成
//! ```
//!
//! 判断区块边上的方块时，要看隔壁区块里紧挨着的那一格。所以网格生成器的输入是 3×3 个区块：
//! 中间是要生成网格的区块，周围 8 个是邻居。这就是 spec 说的"数据区比网格区大一圈"：
//! 一个区块的网格，要等它和周围邻居的方块数据都准备好了才生成，不用猜邻居里有什么。
//! 四个对角邻居现在用不到，留给 M7 的环境光遮蔽（AO）。

use glam::{IVec2, IVec3};

use crate::world::block::{Block, Face};
use crate::world::chunk::{CHUNK_HEIGHT, CHUNK_SIZE, Chunk, chunk_origin, split_block_pos};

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

/// 面的亮度。还没有光照，就按朝向写死几个值，让相邻的面明暗不同，看得出立体感。
pub fn face_shade(face: Face) -> f32 {
    match face {
        Face::PosY => 1.0,
        Face::PosZ | Face::NegZ => 0.8,
        Face::PosX | Face::NegX => 0.65,
        Face::NegY => 0.5,
    }
}

/// 面的 4 个角（相对方块的最小角），按从外面看"左下、右下、右上、左上"的顺序。
///
/// 侧面以 +Y 为"上"；顶面从上往下看，以 -Z 为"上"；底面从下往上看，以 +Z 为"上"。
pub fn face_corners(face: Face) -> [[f32; 3]; 4] {
    match face {
        Face::PosX => [[1., 0., 1.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]],
        Face::NegX => [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
        Face::PosY => [[0., 1., 1.], [1., 1., 1.], [1., 1., 0.], [0., 1., 0.]],
        Face::NegY => [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
        Face::PosZ => [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
        Face::NegZ => [[1., 0., 0.], [0., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
    }
}

/// 一个面（`face_corners` 的 4 个角）拆成两个三角形：0-1-2 和 0-2-3，从外面看都是逆时针。
/// 方块的网格和怪物的长方体（mobs/model/mod.rs）都按这个拆。
pub const QUAD_TRIANGLES: [usize; 6] = [0, 1, 2, 0, 2, 3];

/// 左下、右下、右上、左上 4 个角对应的贴图坐标。v = 0 是贴图的顶边。
const CORNER_UVS: [[f32; 2]; 4] = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];

/// 给方块 `block` 的 `face` 面加上 4 个顶点和 6 个索引（两个三角形）。
///
/// 三角形的顶点顺序（绕序）很重要：GPU 用它判断看到的是正面还是背面。
/// 我们约定从方块外面看是逆时针；开了背面剔除以后，从里面看（顺时针）的三角形直接不画，
/// 被挡住的背面就省掉了。
fn push_face(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    block: IVec3,
    face: Face,
    layer: u32,
) {
    let base = vertices.len() as u32;
    let origin = block.as_vec3();
    for (corner, uv) in face_corners(face).into_iter().zip(CORNER_UVS) {
        vertices.push(Vertex {
            position: (origin + glam::Vec3::from(corner)).to_array(),
            uv,
            layer,
            shade: face_shade(face),
        });
    }
    indices.extend(QUAD_TRIANGLES.map(|i| base + i as u32));
}

/// 为中间的区块生成网格，只保留露在外面的面。顶点里写的是世界坐标。
///
/// `chunks` 是以这个区块为中心的 3×3 个区块：偏移 `(dx, dz)` 的区块是
/// `chunks[(dz + 1) * 3 + (dx + 1)]`，dx、dz ∈ {-1, 0, 1}。中间的区块下标是 4：
///
/// ```text
///          dx = -1   0   +1
///   dz = -1    0     1    2
///   dz =  0    3    [4]   5
///   dz = +1    6     7    8
/// ```
pub fn mesh_chunk(chunk_pos: IVec2, chunks: [&Chunk; 9]) -> (Vec<Vertex>, Vec<u32>) {
    let center = chunks[neighbor_index(IVec2::ZERO)];
    let origin = chunk_origin(chunk_pos);
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for y in 0..CHUNK_HEIGHT {
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let local = IVec3::new(x, y, z);
                let block = center.get(local);
                // 只跳过空气。树叶虽然"透明"，但它自己也要画出来；
                // 透明只决定"挨着它的面要不要画"（见 `is_face_visible`）。
                if block == Block::Air {
                    continue;
                }
                for face in Face::ALL {
                    if is_face_visible(&chunks, local + face.normal()) {
                        let layer = block.face_texture(face) as u32;
                        push_face(&mut vertices, &mut indices, origin + local, face, layer);
                    }
                }
            }
        }
    }
    (vertices, indices)
}

/// 面挨着的那一格 `neighbor` 是透明的，这个面才看得见。`neighbor` 是相对中间区块最小角的坐标，
/// x、z 可能超出 0..16 一格，落到邻居区块里。
fn is_face_visible(chunks: &[&Chunk; 9], neighbor: IVec3) -> bool {
    // 世界底部以下当作实心，所以最底层方块的底面不生成；世界顶部以上当作空气。
    if neighbor.y < 0 {
        return false;
    }
    if neighbor.y >= CHUNK_HEIGHT {
        return true;
    }
    // 区块坐标 offset 的 x、z 都在 -1..=1 里，正好对应 3×3 里的一个区块。
    let (offset, local) = split_block_pos(neighbor);
    chunks[neighbor_index(offset)].get(local).is_transparent()
}

/// 偏移为 `offset`（x 是 dx，y 是 dz）的区块在 3×3 数组里的下标，见 `mesh_chunk` 的说明。
pub fn neighbor_index(offset: IVec2) -> usize {
    ((offset.y + 1) * 3 + (offset.x + 1)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{Block, TextureLayer};
    use crate::world::chunk::Chunk;
    use glam::{IVec2, IVec3, Vec3};

    /// 给一个四周全是空气的区块生成网格：8 个邻居都用同一个空区块代替，
    /// 所以区块的四个侧面也会生成面。
    fn mesh_isolated(chunk_pos: IVec2, chunk: &Chunk) -> (Vec<Vertex>, Vec<u32>) {
        let empty = Chunk::new();
        let mut chunks = [&empty; 9];
        chunks[neighbor_index(IVec2::ZERO)] = chunk;
        mesh_chunk(chunk_pos, chunks)
    }

    /// 一个区块，里面只有给出的这些方块。
    fn chunk_with(blocks: &[(IVec3, Block)]) -> Chunk {
        let mut chunk = Chunk::new();
        for &(pos, block) in blocks {
            chunk.set(pos, block);
        }
        chunk
    }

    /// 每个面是 2 个三角形，6 个索引。
    fn faces(indices: &[u32]) -> usize {
        indices.len() / 6
    }

    #[test]
    fn an_empty_chunk_has_no_faces() {
        let (vertices, indices) = mesh_isolated(IVec2::ZERO, &Chunk::new());
        assert!(vertices.is_empty() && indices.is_empty());
    }

    #[test]
    fn an_isolated_block_has_6_faces() {
        let (vertices, indices) = mesh_isolated(
            IVec2::ZERO,
            &chunk_with(&[(IVec3::new(5, 10, 5), Block::Stone)]),
        );
        assert_eq!(faces(&indices), 6);
        assert_eq!(vertices.len(), 24);
    }

    #[test]
    fn two_adjacent_blocks_have_10_faces() {
        let chunk = chunk_with(&[
            (IVec3::new(5, 10, 5), Block::Stone),
            (IVec3::new(6, 10, 5), Block::Stone),
        ]);
        assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 10);
    }

    #[test]
    fn blocks_on_the_bottom_layer_have_no_bottom_face() {
        let chunk = chunk_with(&[(IVec3::new(5, 0, 5), Block::Stone)]);
        assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 5);
    }

    #[test]
    fn blocks_on_the_top_layer_keep_their_top_face() {
        let chunk = chunk_with(&[(IVec3::new(5, 127, 5), Block::Stone)]);
        assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 6);
    }

    #[test]
    fn leaves_next_to_leaves_keep_the_faces_between_them() {
        let chunk = chunk_with(&[
            (IVec3::new(5, 10, 5), Block::Leaves),
            (IVec3::new(6, 10, 5), Block::Leaves),
        ]);
        assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 12);
    }

    /// 石头朝树叶的那一面要画（透过树叶的洞能看到它），石头 6 个面全在；
    /// 树叶朝石头的那一面贴着不透明的石头，谁也看不到，照样剔除，树叶剩 5 个面。
    #[test]
    fn a_solid_block_next_to_leaves_keeps_that_face() {
        let chunk = chunk_with(&[
            (IVec3::new(5, 10, 5), Block::Stone),
            (IVec3::new(6, 10, 5), Block::Leaves),
        ]);
        assert_eq!(faces(&mesh_isolated(IVec2::ZERO, &chunk).1), 11);
    }

    /// 下标写死，不用 `neighbor_index` 自己算：这张表就是 `mesh_chunk` 文档里的布局，
    /// 是调用方拼 3×3 数组时要遵守的约定。
    #[test]
    fn neighbor_index_follows_the_documented_3x3_layout() {
        let layout = [
            (IVec2::new(-1, -1), 0),
            (IVec2::new(0, -1), 1),
            (IVec2::new(1, -1), 2),
            (IVec2::new(-1, 0), 3),
            (IVec2::new(0, 0), 4),
            (IVec2::new(1, 0), 5),
            (IVec2::new(-1, 1), 6),
            (IVec2::new(0, 1), 7),
            (IVec2::new(1, 1), 8),
        ];
        for (offset, index) in layout {
            assert_eq!(neighbor_index(offset), index, "offset {offset}");
        }
    }

    #[test]
    fn faces_against_blocks_in_neighbor_chunks_are_culled() {
        // (中间区块里的方块, 邻居区块的偏移 (dx, dz), 邻居区块里紧挨着它的方块)
        let cases = [
            (IVec3::new(15, 10, 5), IVec2::X, IVec3::new(0, 10, 5)), // +X 邻居
            (IVec3::new(0, 10, 5), IVec2::NEG_X, IVec3::new(15, 10, 5)), // -X 邻居
            (IVec3::new(5, 10, 15), IVec2::Y, IVec3::new(5, 10, 0)), // +Z 邻居
            (IVec3::new(5, 10, 0), IVec2::NEG_Y, IVec3::new(5, 10, 15)), // -Z 邻居
        ];
        for (inner, offset, outer) in cases {
            let center = chunk_with(&[(inner, Block::Stone)]);
            let neighbor = chunk_with(&[(outer, Block::Stone)]);
            let empty = Chunk::new();
            let mut chunks = [&empty; 9];
            chunks[neighbor_index(IVec2::ZERO)] = &center;
            chunks[neighbor_index(offset)] = &neighbor;
            assert_eq!(faces(&mesh_chunk(IVec2::ZERO, chunks).1), 5, "{inner}");
        }
    }

    #[test]
    fn vertices_are_in_world_coordinates() {
        // 区块 (1, -2) 的原点是 (16, 0, -32)，区块内坐标 (3, 5, 7) 的方块在世界里是 (19, 5, -25)。
        let center = chunk_with(&[(IVec3::new(3, 5, 7), Block::Stone)]);
        let (vertices, _) = mesh_isolated(IVec2::new(1, -2), &center);
        for v in &vertices {
            let [x, y, z] = v.position;
            assert!((19.0..=20.0).contains(&x), "{:?}", v.position);
            assert!((5.0..=6.0).contains(&y), "{:?}", v.position);
            assert!((-25.0..=-24.0).contains(&z), "{:?}", v.position);
        }
    }

    /// 两块叠在一起：夹在中间的两个面都不画，下面那块的底面、上面那块的顶面要画。
    /// 只数面数看不出剔掉的是哪一面（剔错了总数也可能一样），要看面在哪个高度。
    #[test]
    fn stacked_blocks_hide_the_faces_between_them() {
        let chunk = chunk_with(&[
            (IVec3::new(5, 10, 5), Block::Stone),
            (IVec3::new(5, 11, 5), Block::Stone),
        ]);
        let (vertices, _) = mesh_isolated(IVec2::ZERO, &chunk);
        // 每个面 4 个顶点；水平的面 4 个顶点的 y 都一样。
        let horizontal_faces_at = |y: f32| {
            vertices
                .chunks(4)
                .filter(|face| face.iter().all(|v| v.position[1] == y))
                .count()
        };
        assert_eq!(horizontal_faces_at(10.0), 1);
        assert_eq!(horizontal_faces_at(11.0), 0);
        assert_eq!(horizontal_faces_at(12.0), 1);
    }

    #[test]
    fn each_face_uses_the_texture_of_its_block() {
        let (vertices, _) = mesh_isolated(
            IVec2::ZERO,
            &chunk_with(&[(IVec3::new(5, 10, 5), Block::Grass)]),
        );
        for v in &vertices {
            // 按亮度认出是哪个面：1.0 是 +Y 面，0.5 是 -Y 面，其余是侧面
            let expected = if v.shade == 1.0 {
                TextureLayer::GrassTop
            } else if v.shade == 0.5 {
                TextureLayer::Dirt
            } else {
                TextureLayer::GrassSide
            };
            assert_eq!(v.layer, expected as u32);
        }
    }

    #[test]
    fn a_flat_chunk_only_draws_its_surface() {
        // 一块 64 层厚的实心平板。顶面 16 × 16 = 256 个；四个侧面各 16 列 × 64 层；
        // 底面挨着 y < 0（当作实心），不生成。如果每个方块都画 6 个面，会是 16 × 16 × 64 × 6 = 98304 个。
        let mut slab = Chunk::new();
        for y in 0..64 {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    slab.set(IVec3::new(x, y, z), Block::Stone);
                }
            }
        }
        let (_, indices) = mesh_isolated(IVec2::ZERO, &slab);
        assert_eq!(faces(&indices), 256 + 4 * 16 * 64);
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
                    (pos(&v) - center).dot(face.normal().as_vec3()),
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
                assert!(n.abs_diff_eq(face.normal().as_vec3(), 1e-6), "{face:?}");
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
                du.cross(dv).abs_diff_eq(-face.normal().as_vec3(), 1e-6),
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
