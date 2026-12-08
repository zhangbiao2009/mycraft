//! 准星和选中框。
//!
//! 上半部分是纯几何（顶点坐标怎么算），有单元测试；下半部分是 GPU 部分。

use glam::{BVec3, IVec3, Vec2, Vec3};

use crate::renderer::texture::DEPTH_FORMAT;

/// 准星每条臂从中心伸出多长、条有多粗的一半，单位：逻辑像素。
/// 整个十字是 20 × 2 的两根细条。
const CROSSHAIR_HALF_LENGTH: f32 = 10.0;
const CROSSHAIR_HALF_THICKNESS: f32 = 1.0;
/// 选中框的边长是方块的多少倍。
const SELECTION_SCALE: f32 = 1.002;

/// 准星的顶点数：3 个矩形，每个 2 个三角形。
const CROSSHAIR_VERTICES: usize = 18;
/// 选中框的顶点数：12 条棱，每条 2 个端点。
const SELECTION_VERTICES: usize = 24;

/// 准星的顶点：一根完整的横条，加上竖条在横条上面、下面的两段，每段一个矩形、2 个三角形。
/// 坐标是 NDC（-1..1，y 向上）。
///
/// 竖条拆成两段，是为了不和横条重叠：准星用反色混合（见 `Overlay::new`），
/// 同一个像素反两次就变回原色，中心会出现一个小洞。
///
/// 为什么按像素算，而不是直接在 NDC 里写一个固定大小的十字：NDC 的 x、y 都是 -1..1，
/// 但窗口的宽和高不一样。1280 × 720 的窗口里，NDC 的 0.1 在 x 方向是 64 像素，
/// 在 y 方向只有 36 像素，一个"正方形"的十字会被拉成扁的。所以先定好像素大小，
/// 再按宽、高分别换算：`x_ndc = 像素 × 2 / width`，`y_ndc = 像素 × 2 / height`。
///
/// `scale` 是窗口的缩放比例（Retina 屏上是 2）：尺寸按逻辑像素给，乘上它才是物理像素，
/// 这样在高分辨率屏幕上准星不会变得很小。
pub fn crosshair_vertices(width: u32, height: u32, scale: f32) -> [[f32; 2]; CROSSHAIR_VERTICES] {
    let pixel_to_ndc = Vec2::new(2.0 / width as f32, 2.0 / height as f32) * scale;
    // 从 `min` 到 `max`（逻辑像素，以屏幕中心为原点）的矩形。
    let rect = |min: Vec2, max: Vec2| {
        let (lo, hi) = (min * pixel_to_ndc, max * pixel_to_ndc);
        [
            [lo.x, lo.y],
            [hi.x, lo.y],
            [hi.x, hi.y],
            [lo.x, lo.y],
            [hi.x, hi.y],
            [lo.x, hi.y],
        ]
    };
    let (long, thick) = (CROSSHAIR_HALF_LENGTH, CROSSHAIR_HALF_THICKNESS);
    let horizontal = rect(Vec2::new(-long, -thick), Vec2::new(long, thick));
    let top = rect(Vec2::new(-thick, thick), Vec2::new(thick, long));
    let bottom = rect(Vec2::new(-thick, -long), Vec2::new(thick, -thick));
    let mut vertices = [[0.0; 2]; CROSSHAIR_VERTICES];
    vertices.copy_from_slice([horizontal, top, bottom].as_flattened());
    vertices
}

/// 选中框的 24 个顶点：立方体的 12 条棱，每条 2 个端点（`LineList` 每两个顶点画一条线）。
/// 坐标是世界坐标。
///
/// 框比方块稍大一点（`SELECTION_SCALE` 倍，每边向外 0.001 格）：线要是正好画在方块表面上，
/// 线和表面一样远，两者的深度值只差一点点浮点误差，谁在前面每个像素、每一帧都不一样，
/// 线会断断续续地闪（z-fighting）。往外挪一点，线就稳稳地在表面前面。
pub fn selection_box_vertices(block: IVec3) -> [[f32; 3]; SELECTION_VERTICES] {
    let margin = (SELECTION_SCALE - 1.0) / 2.0;
    let lo = block.as_vec3() - margin;
    let hi = block.as_vec3() + 1.0 + margin;
    // 8 个角按二进制编号：第 0、1、2 位分别表示 x、y、z 取高的一边还是低的一边。
    let corner = |i: usize| {
        let high = BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0);
        Vec3::select(high, hi, lo).to_array()
    };
    // 沿某个轴的棱：从这个轴取低的角出发，到只把这个轴换成高的那个角。每个轴 4 条，共 12 条。
    let mut vertices = [[0.0; 3]; SELECTION_VERTICES];
    let mut n = 0;
    for axis in 0..3 {
        for i in (0..8).filter(|i| i >> axis & 1 == 0) {
            vertices[n] = corner(i);
            vertices[n + 1] = corner(i | 1 << axis);
            n += 2;
        }
    }
    vertices
}

// ───────────────────────── 下面是 GPU 部分 ─────────────────────────

/// 准星和选中框的管线、顶点缓冲。
pub struct Overlay {
    crosshair_pipeline: wgpu::RenderPipeline,
    selection_pipeline: wgpu::RenderPipeline,
    /// 准星的顶点（NDC）。只在窗口大小或缩放比例变了时重写。
    crosshair_buffer: wgpu::Buffer,
    /// 选中框的顶点（世界坐标）。只在选中的方块变了时重写。
    selection_buffer: wgpu::Buffer,
    /// 当前选中的方块。`None` 时不画选中框。
    selection: Option<IVec3>,
}

impl Overlay {
    /// `bind_group_layout` 用方块的那个：画完方块以后 bind group 0 还在，不用重新设置。
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Overlay {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/overlay.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay pipeline layout"),
            bind_group_layouts: &[Some(bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline =
            |desc: OverlayPipeline| create_pipeline(device, surface_format, &layout, &shader, desc);

        // 准星：
        // - 不做深度测试（Always）、不写深度：准星永远画在最上层，不会被方块挡住；
        // - 反色混合：最终颜色 = 输出 × (1 - 背景) + 背景 × 0。输出是白色 1，结果就是 1 - 背景，
        //   也就是背景的反色：天空上偏橙、草地上偏粉、深色的石头上偏亮，在哪儿都看得清。
        //   （surface 是 sRGB 格式，混合在线性空间里进行，所以不是字面上的"255 - 字节值"。）
        let crosshair_pipeline = pipeline(OverlayPipeline {
            label: "crosshair pipeline",
            vs_entry: "vs_crosshair",
            fs_entry: "fs_crosshair",
            vertex: position_only(&wgpu::vertex_attr_array![0 => Float32x2]),
            topology: wgpu::PrimitiveTopology::TriangleList,
            depth_compare: wgpu::CompareFunction::Always,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::OneMinusDst,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            }),
        });
        // 选中框：
        // - LineList：每两个顶点画一条 1 像素宽的线；
        // - 要做深度测试：被前面的方块挡住的棱不画。用 LessEqual 而不是方块的 Less，
        //   深度正好相等的线也能画上去；
        // - 不写深度：线不该挡住后面画的东西。
        let selection_pipeline = pipeline(OverlayPipeline {
            label: "selection pipeline",
            vs_entry: "vs_selection",
            fs_entry: "fs_selection",
            vertex: position_only(&wgpu::vertex_attr_array![0 => Float32x3]),
            topology: wgpu::PrimitiveTopology::LineList,
            depth_compare: wgpu::CompareFunction::LessEqual,
            blend: None,
        });

        Overlay {
            crosshair_pipeline,
            selection_pipeline,
            crosshair_buffer: vertex_buffer(
                device,
                "crosshair vertices",
                size_of::<[[f32; 2]; CROSSHAIR_VERTICES]>(),
            ),
            selection_buffer: vertex_buffer(
                device,
                "selection vertices",
                size_of::<[[f32; 3]; SELECTION_VERTICES]>(),
            ),
            selection: None,
        }
    }

    /// 窗口大小或缩放比例变了：按新的尺寸重写准星的顶点。
    pub fn resize(&self, queue: &wgpu::Queue, width: u32, height: u32, scale: f32) {
        let vertices = crosshair_vertices(width, height, scale);
        queue.write_buffer(&self.crosshair_buffer, 0, bytemuck::cast_slice(&vertices));
    }

    /// 设置选中的方块；`None` 表示什么也没瞄准，不画选中框。
    pub fn set_selection(&mut self, queue: &wgpu::Queue, block: Option<IVec3>) {
        if block == self.selection {
            return;
        }
        if let Some(block) = block {
            let vertices = selection_box_vertices(block);
            queue.write_buffer(&self.selection_buffer, 0, bytemuck::cast_slice(&vertices));
        }
        self.selection = block;
    }

    /// 在方块画完以后调用：先画选中框（它要和方块比深度），再画准星（盖在最上面）。
    pub fn draw(&self, pass: &mut wgpu::RenderPass) {
        if self.selection.is_some() {
            pass.set_pipeline(&self.selection_pipeline);
            pass.set_vertex_buffer(0, self.selection_buffer.slice(..));
            pass.draw(0..SELECTION_VERTICES as u32, 0..1);
        }
        pass.set_pipeline(&self.crosshair_pipeline);
        pass.set_vertex_buffer(0, self.crosshair_buffer.slice(..));
        pass.draw(0..CROSSHAIR_VERTICES as u32, 0..1);
    }
}

/// 画在方块上面的东西（准星、选中框，还有 hud.rs 里的心和闪屏）的管线只有这几处不一样。
pub(super) struct OverlayPipeline<'a> {
    pub(super) label: &'static str,
    pub(super) vs_entry: &'static str,
    pub(super) fs_entry: &'static str,
    /// 顶点缓冲的布局。准星是 2 个 f32（NDC），选中框是 3 个（世界坐标），心是位置 + 颜色。
    pub(super) vertex: wgpu::VertexBufferLayout<'a>,
    pub(super) topology: wgpu::PrimitiveTopology,
    pub(super) depth_compare: wgpu::CompareFunction,
    pub(super) blend: Option<wgpu::BlendState>,
}

/// 顶点只有一个属性（位置）时的布局：一个顶点就是这个属性那么大。
fn position_only(attribute: &[wgpu::VertexAttribute; 1]) -> wgpu::VertexBufferLayout<'_> {
    wgpu::VertexBufferLayout {
        array_stride: attribute[0].format.size(),
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: attribute,
    }
}

/// 一个 `size` 字节、之后用 `write_buffer` 填写的顶点缓冲。
pub(super) fn vertex_buffer(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) fn create_pipeline(
    device: &wgpu::Device,
    surface_format: wgpu::TextureFormat,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    desc: OverlayPipeline,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(desc.label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(desc.vs_entry),
            compilation_options: Default::default(),
            buffers: &[Some(desc.vertex)],
        },
        // 不剔除：准星、选中框和心都没有"背面"，F2 的背面剔除开关也不该影响它们。
        primitive: wgpu::PrimitiveState {
            topology: desc.topology,
            ..Default::default()
        },
        // render pass 带着深度缓冲，管线就必须声明同样的深度格式，哪怕根本不做深度测试。
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(desc.depth_compare),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(desc.fs_entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: desc.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// NDC 坐标换回像素（以窗口中心为原点）。
    fn to_pixels(v: [f32; 2], width: u32, height: u32) -> Vec2 {
        Vec2::new(v[0] * width as f32 / 2.0, v[1] * height as f32 / 2.0)
    }

    #[test]
    fn the_crosshair_is_a_centered_plus_of_the_same_pixel_size_in_any_window() {
        for (width, height) in [(1280, 720), (500, 800), (1920, 1080)] {
            let pixels =
                crosshair_vertices(width, height, 1.0).map(|v| to_pixels(v, width, height));
            // 每个顶点要么在横条上（|x| ≤ 10、|y| ≤ 1），要么在竖条上（|x| ≤ 1、|y| ≤ 10）。
            for p in pixels {
                let in_bar = |long: f32, short: f32| long.abs() <= 10.001 && short.abs() <= 1.001;
                assert!(
                    in_bar(p.x, p.y) || in_bar(p.y, p.x),
                    "{p} in {width}x{height}"
                );
            }
            // 四个方向都伸到 10 像素：十字在正中，没有被拉伸。
            let reach = |f: fn(Vec2) -> f32| pixels.iter().map(|&p| f(p)).fold(f32::MIN, f32::max);
            for r in [
                reach(|p| p.x),
                reach(|p| -p.x),
                reach(|p| p.y),
                reach(|p| -p.y),
            ] {
                assert!((r - 10.0).abs() < 1e-3, "{width}x{height}");
            }
        }
    }

    /// 反色混合做两次就变回原色：两根条要是在中心重叠，中心那几个像素会被反两次，看起来是个洞。
    /// 所以三角形加起来的面积必须正好是十字的面积（20 × 2 的横条 + 上下两段 2 × 9 的竖条），
    /// 没有一块被画两次。
    #[test]
    fn no_part_of_the_crosshair_is_drawn_twice() {
        let pixels = crosshair_vertices(1280, 720, 1.0).map(|v| to_pixels(v, 1280, 720));
        let area: f32 = pixels
            .chunks(3)
            .map(|t| ((t[1] - t[0]).perp_dot(t[2] - t[0]) / 2.0).abs())
            .sum();
        assert!(
            (area - (20.0 * 2.0 + 2.0 * 2.0 * 9.0)).abs() < 1e-2,
            "area {area}"
        );
    }

    #[test]
    fn the_crosshair_grows_with_the_display_scale_factor() {
        let pixels = crosshair_vertices(2560, 1440, 2.0).map(|v| to_pixels(v, 2560, 1440));
        let reach = pixels.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        assert!((reach - 20.0).abs() < 1e-3);
    }

    #[test]
    fn the_selection_box_is_slightly_larger_than_the_block() {
        let block = IVec3::new(-3, 64, 5);
        let (lo, hi) = (block.as_vec3() - 0.001, block.as_vec3() + 1.001);
        for v in selection_box_vertices(block) {
            for axis in 0..3 {
                let near = |bound: Vec3| (v[axis] - bound[axis]).abs() < 1e-4;
                assert!(near(lo) || near(hi), "{v:?}");
            }
        }
    }

    #[test]
    fn the_selection_box_is_the_twelve_edges_of_the_cube() {
        // 把每个端点换成"在低的一边还是高的一边"（0 或 1），每条棱就是两个只差一个轴的角。
        let corner = |v: [f32; 3]| IVec3::from_array(v.map(|c| i32::from(c > 0.5)));
        let edges: HashSet<(IVec3, IVec3)> = selection_box_vertices(IVec3::ZERO)
            .chunks(2)
            .map(|pair| {
                let (a, b) = (corner(pair[0]), corner(pair[1]));
                assert_eq!((a - b).abs().element_sum(), 1, "{a} {b} is not an edge");
                if a.to_array() < b.to_array() {
                    (a, b)
                } else {
                    (b, a)
                }
            })
            .collect();
        assert_eq!(edges.len(), 12);
    }
}
