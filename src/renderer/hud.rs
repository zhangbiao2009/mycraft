//! 屏幕上的心（生命值）和闪屏（受伤闪红、死了以后一直是红的；爆炸时闪白）。
//!
//! 上半部分是纯几何（顶点坐标和颜色怎么算），有单元测试；下半部分是 GPU 部分。

use crate::health::{HEART_COUNT, Heart};
use crate::renderer::pipeline::{PipelineDesc, create_pipeline, vertex_buffer};

/// HUD 的一个顶点：位置是 NDC（-1..1，y 向上），颜色是线性空间的 RGBA。
///
/// 颜色为什么要写线性值：surface 是 sRGB 格式，GPU 写进去时会把线性值换算成 sRGB 编码
/// （见 `renderer/mod.rs` 里 `SKY_COLOR` 的注释）。所以 sRGB 里的 (220, 30, 30)
/// 要先换算成线性的 (0.716, 0.013, 0.013) 再交给 GPU，不然画出来会偏亮、偏淡。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct HudVertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
}

/// 一颗心的像素画，第 0 行在上。`B` 是描边，`R` 是填充（满心红、空心灰），`.` 是透明。
const HEART_PATTERN: [&[u8; PATTERN_WIDTH]; PATTERN_HEIGHT] = [
    b".BB...BB.",
    b"BRRB.BRRB",
    b"BRRRBRRRB",
    b"BRRRRRRRB",
    b".BRRRRRB.",
    b"..BRRRB..",
    b"...BRB...",
    b"....B....",
];
const PATTERN_WIDTH: usize = 9;
const PATTERN_HEIGHT: usize = 8;
/// 一颗心里不透明（不是 `.`）的像素有几个：每个画成一个小矩形。
/// 改了图案要跟着改；测试 `the_heart_buffer_fits_every_possible_row_exactly` 会核对。
const PIXELS_PER_HEART: usize = 46;
/// 一排心有多少个顶点：每个像素 2 个三角形、6 个顶点。GPU 的顶点缓冲按这个大小建。
const MAX_HEART_VERTICES: usize = HEART_COUNT * PIXELS_PER_HEART * 6;

/// 一个图案像素是多少逻辑像素（边长）。一颗心是 18 × 16 逻辑像素。
const PIXEL_SIZE: f32 = 2.0;
/// 心和心之间空几列图案像素。
const GAP: usize = 1;
/// 一排一共多少列图案像素：10 颗心各 9 列，中间 9 个空隙各 1 列，共 99 列（198 逻辑像素）。
const ROW_COLUMNS: usize = HEART_COUNT * (PATTERN_WIDTH + GAP) - GAP;
/// 心的底边离窗口底边多少逻辑像素。
const BOTTOM_MARGIN: f32 = 12.0;
/// 半心：前几列（第 0–4 列）的填充是红的，后面的是灰的。
const HALF_RED_COLUMNS: usize = 5;

/// 描边：接近黑色。
const OUTLINE: [f32; 4] = [0.01, 0.01, 0.01, 1.0];
/// 满的部分：sRGB (220, 30, 30) 的线性值。
const RED: [f32; 4] = [0.716, 0.013, 0.013, 1.0];
/// 空的部分：sRGB (70, 70, 70) 的线性值。
const GREY: [f32; 4] = [0.061, 0.061, 0.061, 1.0];

/// 一排 10 颗心的顶点，屏幕下方居中。每个不透明的图案像素一个矩形（6 个顶点，颜色相同）。
///
/// 坐标先按**物理像素**算，取整，再换成 NDC：
///
/// ```text
///   第 0 颗心         空隙  第 1 颗心
///   列 0 1 2 … 8       9    10 11 … 18    …   一共 99 列 × 8 行，每格边长 p = 2 × scale 物理像素
///   ┌─┬─┬─┬─┬─┐            ┌─┬─┬─┬─┐
///   │ │ │ │ │ │            │ │ │ │ │
///   ↑                                         第 k 条竖线在 round(left + k·p)，
///   left = (窗口宽 − 99p) / 2                  第 k 条横线在 round(bottom + k·p)（从下往上数）
/// ```
///
/// 为什么要取整：缩放比例是 1.25 时，p = 2.5 个物理像素。不取整的话，矩形的边落在半个像素上，
/// 光栅化时有的格子被画成 2 个像素宽、有的 3 个，像素画会显得歪歪扭扭。
/// 每条格线取整到最近的物理像素，相邻两格共用同一条线，格子之间既不会有缝也不会重叠。
///
/// 物理像素换成 NDC：`x_ndc = x × 2 / width − 1`，`y_ndc = y × 2 / height − 1`
/// （x 从窗口左边、y 从窗口底边数起）。和准星一样按像素定大小，窗口宽高比再怎么变也不会被拉伸。
pub fn heart_row_vertices(
    hearts: &[Heart; HEART_COUNT],
    width: u32,
    height: u32,
    scale: f32,
) -> Vec<HudVertex> {
    let (width, height) = (width as f32, height as f32);
    let p = PIXEL_SIZE * scale;
    let left = (width - ROW_COLUMNS as f32 * p) / 2.0;
    let bottom = BOTTOM_MARGIN * scale;
    let x_line = |k: usize| (left + k as f32 * p).round();
    let y_line = |k: usize| (bottom + k as f32 * p).round();
    let to_ndc = |x: f32, y: f32| [x * 2.0 / width - 1.0, y * 2.0 / height - 1.0];

    let mut vertices = Vec::with_capacity(MAX_HEART_VERTICES);
    for (i, &heart) in hearts.iter().enumerate() {
        for (row, cells) in HEART_PATTERN.iter().enumerate() {
            for (col, &cell) in cells.iter().enumerate() {
                let Some(color) = pixel_color(heart, cell, col) else {
                    continue;
                };
                let column = i * (PATTERN_WIDTH + GAP) + col;
                let row_from_bottom = PATTERN_HEIGHT - 1 - row;
                let lo = to_ndc(x_line(column), y_line(row_from_bottom));
                let hi = to_ndc(x_line(column + 1), y_line(row_from_bottom + 1));
                vertices.extend(rect(lo, hi, color));
            }
        }
    }
    vertices
}

/// 图案里的一格画成什么颜色；透明的格子返回 `None`。
fn pixel_color(heart: Heart, cell: u8, col: usize) -> Option<[f32; 4]> {
    match cell {
        b'B' => Some(OUTLINE),
        b'R' => Some(match heart {
            Heart::Full => RED,
            Heart::Half if col < HALF_RED_COLUMNS => RED,
            Heart::Half | Heart::Empty => GREY,
        }),
        _ => None,
    }
}

/// 盖住整个屏幕的矩形（闪红、闪白）。`color` 的 alpha 就是它有多不透明。
pub fn tint_vertices(color: [f32; 4]) -> [HudVertex; 6] {
    rect([-1.0, -1.0], [1.0, 1.0], color)
}

/// 从 `lo`（左下）到 `hi`（右上）的矩形，2 个三角形。
fn rect(lo: [f32; 2], hi: [f32; 2], color: [f32; 4]) -> [HudVertex; 6] {
    [
        [lo[0], lo[1]],
        [hi[0], lo[1]],
        [hi[0], hi[1]],
        [lo[0], lo[1]],
        [hi[0], hi[1]],
        [lo[0], hi[1]],
    ]
    .map(|position| HudVertex { position, color })
}

// ───────────────────────── 下面是 GPU 部分 ─────────────────────────

/// 一层盖住整个屏幕的颜色（闪屏）：自己的 6 个顶点，不透明度变了才重写；0 时不画。
struct Tint {
    /// 颜色（不含 alpha）。
    rgb: [f32; 3],
    buffer: wgpu::Buffer,
    opacity: f32,
}

impl Tint {
    fn new(device: &wgpu::Device, label: &str, rgb: [f32; 3]) -> Tint {
        Tint {
            rgb,
            buffer: vertex_buffer(device, label, 6 * size_of::<HudVertex>()),
            opacity: 0.0,
        }
    }

    fn set(&mut self, queue: &wgpu::Queue, opacity: f32) {
        if opacity != self.opacity {
            self.opacity = opacity;
            let [r, g, b] = self.rgb;
            let vertices = tint_vertices([r, g, b, opacity]);
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&vertices));
        }
    }

    /// 管线已经设好（见 `Hud::draw`）。
    fn draw(&self, pass: &mut wgpu::RenderPass) {
        if self.opacity > 0.0 {
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, 0..1);
        }
    }
}

/// 心和闪屏的管线、顶点缓冲，以及上一次写进缓冲的内容（没变就不重写）。
pub struct Hud {
    pipeline: wgpu::RenderPipeline,
    /// 一排心的顶点：不管心是满、半还是空，一排总是 `MAX_HEART_VERTICES` 个。
    /// 窗口大小定下来以前里面全是 0（所有顶点都在同一点上，什么也画不出来）。
    hearts_buffer: wgpu::Buffer,
    /// 上一次画心用的心、窗口尺寸（宽、高、缩放比例）：变了才重写心的缓冲。
    hearts: [Heart; HEART_COUNT],
    size: (u32, u32, f32),
    /// 受伤闪红（纯红）、爆炸闪白（纯白）。
    red: Tint,
    white: Tint,
}

impl Hud {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> Hud {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/hud.wgsl"));
        // 不用相机矩阵也不用贴图：管线布局里没有 bind group。
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud pipeline layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        // 和其他管线共用一个建管线的函数（见 pipeline.rs），这里只写不一样的地方：
        // - 顶点是位置（2 个 f32，NDC）+ 颜色（4 个 f32）；
        // - 不做深度测试（Always）、不写深度：永远画在最上层；
        // - 不剔除、画实心：心和闪屏没有"背面"，F1、F2 的调试开关也不该影响它们；
        // - alpha 混合：最终颜色 = 输出 × α + 背景 × (1 − α)。
        //   闪屏的 α 是 0.35 或 0.45，后面的画面透过来，只是偏红；
        //   心的 α 是 1，结果就是心自己的颜色，正好盖住后面。
        let pipeline = create_pipeline(
            device,
            surface_format,
            &layout,
            &shader,
            PipelineDesc {
                label: "hud pipeline",
                vs_entry: "vs_main",
                fs_entry: "fs_main",
                vertex: wgpu::VertexBufferLayout {
                    array_stride: size_of::<HudVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
                },
                topology: wgpu::PrimitiveTopology::TriangleList,
                depth_compare: wgpu::CompareFunction::Always,
                depth_write: false,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            },
        );
        let vertices = |count: usize| count * size_of::<HudVertex>();
        Hud {
            pipeline,
            hearts_buffer: vertex_buffer(device, "heart vertices", vertices(MAX_HEART_VERTICES)),
            hearts: [Heart::Full; HEART_COUNT],
            size: (0, 0, 0.0),
            red: Tint::new(device, "red tint vertices", [1.0, 0.0, 0.0]),
            white: Tint::new(device, "white flash vertices", [1.0, 1.0, 1.0]),
        }
    }

    /// 窗口大小或缩放比例变了：按新的尺寸重画心。surface 重新配置但尺寸没变时
    /// （比如 F4 切换 VSync）什么也不做。
    pub fn resize(&mut self, queue: &wgpu::Queue, width: u32, height: u32, scale: f32) {
        if (width, height, scale) == self.size {
            return;
        }
        self.size = (width, height, scale);
        self.write_hearts(queue);
    }

    /// 生命值变了（心的满 / 半 / 空，或者闪屏的不透明度），才重写对应的缓冲。
    pub fn set_health(&mut self, queue: &wgpu::Queue, hearts: [Heart; HEART_COUNT], tint: f32) {
        if hearts != self.hearts {
            self.hearts = hearts;
            self.write_hearts(queue);
        }
        self.red.set(queue, tint);
    }

    /// 爆炸闪白的不透明度变了，才重写它的缓冲。
    pub fn set_flash(&mut self, queue: &wgpu::Queue, opacity: f32) {
        self.white.set(queue, opacity);
    }

    /// 按现在的心和窗口尺寸重写心的缓冲。窗口尺寸还不知道（0）时先不写。
    fn write_hearts(&self, queue: &wgpu::Queue) {
        let (width, height, scale) = self.size;
        if width == 0 || height == 0 {
            return;
        }
        let vertices = heart_row_vertices(&self.hearts, width, height, scale);
        queue.write_buffer(&self.hearts_buffer, 0, bytemuck::cast_slice(&vertices));
    }

    /// 在所有东西都画完以后调用：先画闪红、再画闪白，最后画心，心不会被染色。
    pub fn draw(&self, pass: &mut wgpu::RenderPass) {
        pass.set_pipeline(&self.pipeline);
        self.red.draw(pass);
        self.white.draw(pass);
        pass.set_vertex_buffer(0, self.hearts_buffer.slice(..));
        pass.draw(0..MAX_HEART_VERTICES as u32, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;
    use std::collections::HashSet;

    /// NDC 换回物理像素，原点在窗口左下角。
    fn to_pixels(vertices: &[HudVertex], width: u32, height: u32) -> Vec<Vec2> {
        vertices
            .iter()
            .map(|v| {
                Vec2::new(
                    (v.position[0] + 1.0) * width as f32 / 2.0,
                    (v.position[1] + 1.0) * height as f32 / 2.0,
                )
            })
            .collect()
    }

    /// 包住所有点的矩形：（左下角，右上角）。
    fn bounds(points: &[Vec2]) -> (Vec2, Vec2) {
        let min = points.iter().fold(Vec2::splat(f32::MAX), |a, &b| a.min(b));
        let max = points.iter().fold(Vec2::splat(f32::MIN), |a, &b| a.max(b));
        (min, max)
    }

    /// f32 不能直接放进 HashSet：按位变成整数再比较。
    fn color_key(color: [f32; 4]) -> [u32; 4] {
        color.map(f32::to_bits)
    }

    fn distinct_colors(vertices: &[HudVertex]) -> HashSet<[u32; 4]> {
        vertices.iter().map(|v| color_key(v.color)).collect()
    }

    /// GPU 的顶点缓冲按 `MAX_HEART_VERTICES` 建；任何一排心（满、半、空）都必须正好装得下，
    /// 否则写缓冲时 wgpu 会报错退出。
    #[test]
    fn the_heart_buffer_fits_every_possible_row_exactly() {
        for heart in [Heart::Full, Heart::Half, Heart::Empty] {
            let v = heart_row_vertices(&[heart; HEART_COUNT], 1280, 720, 1.0);
            assert_eq!(v.len(), MAX_HEART_VERTICES, "{heart:?}");
        }
    }

    #[test]
    fn the_row_is_centered_at_the_bottom_and_198_logical_pixels_wide_in_any_window() {
        for (width, height, scale) in [
            (1280, 720, 1.0),
            (1281, 721, 1.0),
            (2560, 1440, 2.0),
            (1000, 800, 1.25),
        ] {
            let v = heart_row_vertices(&[Heart::Full; HEART_COUNT], width, height, scale);
            let (min, max) = bounds(&to_pixels(&v, width, height));
            assert!(
                (min.x - (width as f32 - max.x)).abs() <= 1.0,
                "centered in {width}x{height}"
            );
            assert!(((max.x - min.x) - 198.0 * scale).abs() <= 1.0);
            assert!((min.y - 12.0 * scale).abs() <= 1.0);
            assert!(
                ((max.y - min.y) - 16.0 * scale).abs() <= 1.0,
                "not stretched"
            );
        }
    }

    #[test]
    fn every_vertex_sits_on_a_whole_physical_pixel() {
        let v = heart_row_vertices(&[Heart::Half; HEART_COUNT], 1001, 777, 1.25);
        for p in to_pixels(&v, 1001, 777) {
            assert!(
                (p.x - p.x.round()).abs() < 1e-3 && (p.y - p.y.round()).abs() < 1e-3,
                "{p}"
            );
        }
    }

    #[test]
    fn full_hearts_are_red_and_empty_hearts_are_grey_inside_a_dark_outline() {
        let colors =
            |heart| distinct_colors(&heart_row_vertices(&[heart; HEART_COUNT], 1280, 720, 1.0));
        assert_eq!(
            colors(Heart::Full),
            HashSet::from([color_key(OUTLINE), color_key(RED)])
        );
        assert_eq!(
            colors(Heart::Empty),
            HashSet::from([color_key(OUTLINE), color_key(GREY)])
        );
    }

    #[test]
    fn a_half_heart_is_red_on_the_left_and_grey_on_the_right() {
        let mut hearts = [Heart::Empty; HEART_COUNT];
        hearts[0] = Heart::Half;
        let v = heart_row_vertices(&hearts, 1280, 720, 1.0);
        let px = to_pixels(&v, 1280, 720);
        let first_heart_center = bounds(&px).0.x + 9.0; // 一颗心 18 像素宽
        for (quad, colors) in px.chunks(6).zip(v.chunks(6)) {
            let center_x = quad.iter().map(|p| p.x).sum::<f32>() / 6.0;
            let color = colors[0].color;
            if color == OUTLINE {
                continue;
            }
            if center_x < first_heart_center - 1.5 {
                assert_eq!(color, RED);
            } else if center_x > first_heart_center + 1.5 && center_x < first_heart_center + 9.0 {
                assert_eq!(color, GREY);
            }
        }
    }

    #[test]
    fn the_tint_covers_the_whole_screen_with_its_color() {
        let v = tint_vertices([1.0, 0.0, 0.0, 0.35]);
        let (min, max) = bounds(&v.map(|v| Vec2::from(v.position)));
        assert_eq!((min, max), (Vec2::splat(-1.0), Vec2::splat(1.0)));
        assert!(v.iter().all(|v| v.color == [1.0, 0.0, 0.0, 0.35]));
    }
}
