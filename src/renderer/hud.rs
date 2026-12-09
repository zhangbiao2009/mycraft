//! 屏幕上的心（生命值）、闪屏（受伤闪红、死了以后一直是红的；爆炸时闪白）和死亡画面
//! （碎掉的心、提示点击的鼠标；不写字，全是像素画）。
//!
//! 上半部分是纯几何（顶点坐标和颜色怎么算），有单元测试；下半部分是 GPU 部分。

use crate::health::{DeathScreen, HEART_COUNT, Health, Heart};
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
const PIXELS_PER_HEART: usize = opaque_cells(&HEART_PATTERN);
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

/// 死亡画面上碎掉的大心，第 0 行在上。`B` 是描边（中间那道裂缝也是），`R` 是红色，`.` 是透明。
const BROKEN_HEART: [&[u8; 13]; 11] = [
    b"..BBB...BBB..",
    b".BRRRB.BRRRB.",
    b"BRRRRRBRRRRRB",
    b"BRRRRRBRRRRRB",
    b"BRRRRBRRRRRRB",
    b".BRRRRBRRRRB.",
    b"..BRRRRBRRB..",
    b"...BRRBRRB...",
    b"....BRBRB....",
    b".....BBB.....",
    b"......B......",
];
/// 死亡画面上提示"点一下"的鼠标，第 0 行在上。`B` 描边，`W` 白色的身体，`L` 左键（一闪一闪），`.` 透明。
const MOUSE: [&[u8; 9]; 12] = [
    b".BBBBBBB.",
    b"BLLLBWWWB",
    b"BLLLBWWWB",
    b"BLLLBWWWB",
    b"BBBBBBBBB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b"BWWWWWWWB",
    b".BWWWWWB.",
    b"..BBBBB..",
];
/// 大心、鼠标的一个图案像素各是多少逻辑像素：大心 13 × 11 格是 104 × 88，鼠标 9 × 12 格是 36 × 48。
const BIG_HEART_PIXEL: f32 = 8.0;
const MOUSE_PIXEL: f32 = 4.0;
/// 大心的底边在屏幕中线以上、鼠标的顶边在中线以下多少逻辑像素。准星半长 10，两样都压不到它。
const HEART_ABOVE_MIDDLE: f32 = 16.0;
const MOUSE_BELOW_MIDDLE: f32 = 24.0;
/// 死亡画面最多有多少个顶点（大心和鼠标都画时）。GPU 的顶点缓冲按这个大小建。
const MAX_DEATH_VERTICES: usize = (opaque_cells(&BROKEN_HEART) + opaque_cells(&MOUSE)) * 6;

/// 描边：接近黑色。
const OUTLINE: [f32; 4] = [0.01, 0.01, 0.01, 1.0];
/// 满的部分：sRGB (220, 30, 30) 的线性值。
const RED: [f32; 4] = [0.716, 0.013, 0.013, 1.0];
/// 空的部分：sRGB (70, 70, 70) 的线性值。
const GREY: [f32; 4] = [0.061, 0.061, 0.061, 1.0];
/// 鼠标的身体：sRGB (231, 231, 231) 的线性值。
const MOUSE_WHITE: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
/// 亮着的左键：sRGB (255, 220, 60) 的线性值。暗着时左键和身体一样白。
const BUTTON_LIT: [f32; 4] = [1.0, 0.716, 0.045, 1.0];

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
    let screen = (width as f32, height as f32);
    let p = PIXEL_SIZE * scale;
    let left = (screen.0 - ROW_COLUMNS as f32 * p) / 2.0;
    let bottom = BOTTOM_MARGIN * scale;
    let mut vertices = Vec::with_capacity(MAX_HEART_VERTICES);
    for (i, &heart) in hearts.iter().enumerate() {
        let heart_left = left + (i * (PATTERN_WIDTH + GAP)) as f32 * p;
        draw_pattern(
            &HEART_PATTERN,
            (heart_left, bottom),
            p,
            screen,
            |cell, col| pixel_color(heart, cell, col),
            &mut vertices,
        );
    }
    vertices
}

/// 死亡画面的顶点：屏幕正中偏上一颗碎掉的大心；可以点击复活以后，正中偏下再加一个鼠标，
/// 左键亮着是黄色、暗着是白色。活着时没有顶点。大小、取整和心一样（见 `heart_row_vertices`）。
pub fn death_screen_vertices(
    death: DeathScreen,
    width: u32,
    height: u32,
    scale: f32,
) -> Vec<HudVertex> {
    if death == DeathScreen::Hidden {
        return Vec::new();
    }
    let screen = (width as f32, height as f32);
    let middle = screen.1 / 2.0;
    let mut vertices = Vec::with_capacity(MAX_DEATH_VERTICES);

    let p = BIG_HEART_PIXEL * scale;
    let left = (screen.0 - BROKEN_HEART[0].len() as f32 * p) / 2.0;
    let bottom = middle + HEART_ABOVE_MIDDLE * scale;
    // 大心和满心的配色一样：描边、红色。
    let heart_color = |cell, col| pixel_color(Heart::Full, cell, col);
    draw_pattern(
        &BROKEN_HEART,
        (left, bottom),
        p,
        screen,
        heart_color,
        &mut vertices,
    );

    if let DeathScreen::Click { lit } = death {
        let p = MOUSE_PIXEL * scale;
        let left = (screen.0 - MOUSE[0].len() as f32 * p) / 2.0;
        let bottom = middle - MOUSE_BELOW_MIDDLE * scale - MOUSE.len() as f32 * p;
        let mouse_color = |cell, _| match cell {
            b'B' => Some(OUTLINE),
            b'W' => Some(MOUSE_WHITE),
            b'L' => Some(if lit { BUTTON_LIT } else { MOUSE_WHITE }),
            _ => None,
        };
        draw_pattern(
            &MOUSE,
            (left, bottom),
            p,
            screen,
            mouse_color,
            &mut vertices,
        );
    }
    vertices
}

/// 把一个像素图案画成一个个小矩形，加到 `out` 后面。图案的第 0 行在上。
///
/// `(left, bottom)` 是图案左下角、`p` 是一格的边长，都是物理像素；`screen` 是窗口的宽、高。
/// 第 k 条竖线在 round(left + k·p)，第 k 条横线在 round(bottom + k·p)（从下往上数），
/// 为什么取整见 `heart_row_vertices`。`color(格子, 列)` 决定一格画什么颜色，`None` 是透明、不画。
fn draw_pattern<const W: usize>(
    pattern: &[&[u8; W]],
    (left, bottom): (f32, f32),
    p: f32,
    (width, height): (f32, f32),
    color: impl Fn(u8, usize) -> Option<[f32; 4]>,
    out: &mut Vec<HudVertex>,
) {
    let x_line = |k: usize| (left + k as f32 * p).round();
    let y_line = |k: usize| (bottom + k as f32 * p).round();
    let to_ndc = |x: f32, y: f32| [x * 2.0 / width - 1.0, y * 2.0 / height - 1.0];
    for (row, cells) in pattern.iter().enumerate() {
        let row_from_bottom = pattern.len() - 1 - row;
        for (col, &cell) in cells.iter().enumerate() {
            let Some(color) = color(cell, col) else {
                continue;
            };
            let lo = to_ndc(x_line(col), y_line(row_from_bottom));
            let hi = to_ndc(x_line(col + 1), y_line(row_from_bottom + 1));
            out.extend(rect(lo, hi, color));
        }
    }
}

/// 图案里不透明（不是 `.`）的格子有几个。`const fn`：GPU 缓冲的大小在编译时就从图案数出来，
/// 改了图案不用再手算。
const fn opaque_cells<const W: usize>(pattern: &[&[u8; W]]) -> usize {
    let mut count = 0;
    let mut row = 0;
    while row < pattern.len() {
        let mut col = 0;
        while col < W {
            if pattern[row][col] != b'.' {
                count += 1;
            }
            col += 1;
        }
        row += 1;
    }
    count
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

/// 心、闪屏和死亡画面的管线、顶点缓冲，以及上一次写进缓冲的内容（没变就不重写）。
pub struct Hud {
    pipeline: wgpu::RenderPipeline,
    /// 一排心的顶点：不管心是满、半还是空，一排总是 `MAX_HEART_VERTICES` 个。
    /// 窗口大小定下来以前里面全是 0（所有顶点都在同一点上，什么也画不出来）。
    hearts_buffer: wgpu::Buffer,
    /// 上一次画心用的心、窗口尺寸（宽、高、缩放比例）：变了才重写心的缓冲。
    hearts: [Heart; HEART_COUNT],
    size: (u32, u32, f32),
    /// 死亡画面的顶点（最多 `MAX_DEATH_VERTICES` 个），上一次画的是哪一种，以及这次要画几个顶点。
    death_buffer: wgpu::Buffer,
    death: DeathScreen,
    death_count: u32,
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
        //   闪屏的 α 小于 1（受伤 0.35、死了 0.45、闪白最多 0.8），后面的画面透过来，只是偏红或偏白；
        //   心和死亡画面的 α 是 1，结果就是它们自己的颜色，正好盖住后面。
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
            death_buffer: vertex_buffer(
                device,
                "death screen vertices",
                vertices(MAX_DEATH_VERTICES),
            ),
            death: DeathScreen::Hidden,
            death_count: 0,
            red: Tint::new(device, "red tint vertices", [1.0, 0.0, 0.0]),
            white: Tint::new(device, "white flash vertices", [1.0, 1.0, 1.0]),
        }
    }

    /// 窗口大小或缩放比例变了：按新的尺寸重画心和死亡画面。surface 重新配置但尺寸没变时
    /// （比如 F4 切换 VSync）什么也不做。
    pub fn resize(&mut self, queue: &wgpu::Queue, width: u32, height: u32, scale: f32) {
        if (width, height, scale) == self.size {
            return;
        }
        self.size = (width, height, scale);
        self.write_hearts(queue);
        self.write_death(queue);
    }

    /// 生命值变了（心的满 / 半 / 空、闪屏的不透明度、死亡画面），才重写对应的缓冲。
    pub fn set_health(&mut self, queue: &wgpu::Queue, health: &Health) {
        let (hearts, death) = (health.hearts(), health.death_screen());
        if hearts != self.hearts {
            self.hearts = hearts;
            self.write_hearts(queue);
        }
        if death != self.death {
            self.death = death;
            self.write_death(queue);
        }
        self.red.set(queue, health.screen_tint());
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

    /// 按现在的死亡画面和窗口尺寸重写它的缓冲，记下要画几个顶点。
    /// 窗口尺寸还不知道（0）时先不写（`resize` 时会补上）。活着时没有顶点，什么也不写。
    fn write_death(&mut self, queue: &wgpu::Queue) {
        let (width, height, scale) = self.size;
        if width == 0 || height == 0 {
            return;
        }
        let vertices = death_screen_vertices(self.death, width, height, scale);
        if !vertices.is_empty() {
            queue.write_buffer(&self.death_buffer, 0, bytemuck::cast_slice(&vertices));
        }
        self.death_count = vertices.len() as u32;
    }

    /// 在所有东西都画完以后调用：先画闪红、再画闪白，然后是死亡画面，最后画心：
    /// 死亡画面和心都不会被染色。
    pub fn draw(&self, pass: &mut wgpu::RenderPass) {
        pass.set_pipeline(&self.pipeline);
        self.red.draw(pass);
        self.white.draw(pass);
        if self.death_count > 0 {
            pass.set_vertex_buffer(0, self.death_buffer.slice(..));
            pass.draw(0..self.death_count, 0..1);
        }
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

    /// 每个顶点都落在整的物理像素上。
    fn assert_on_whole_pixels(vertices: &[HudVertex], width: u32, height: u32) {
        for p in to_pixels(vertices, width, height) {
            assert!(
                (p.x - p.x.round()).abs() < 1e-3 && (p.y - p.y.round()).abs() < 1e-3,
                "{p}"
            );
        }
    }

    #[test]
    fn every_vertex_sits_on_a_whole_physical_pixel() {
        let v = heart_row_vertices(&[Heart::Half; HEART_COUNT], 1001, 777, 1.25);
        assert_on_whole_pixels(&v, 1001, 777);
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

    // ---- 死亡画面 ----

    #[test]
    fn nothing_is_drawn_while_alive() {
        assert!(death_screen_vertices(DeathScreen::Hidden, 1280, 720, 1.0).is_empty());
    }

    #[test]
    fn the_broken_heart_is_centered_just_above_the_middle_in_any_window() {
        for (width, height, scale) in [(1280, 720, 1.0), (1001, 777, 1.25), (2560, 1440, 2.0)] {
            let v = death_screen_vertices(DeathScreen::Heart, width, height, scale);
            let (min, max) = bounds(&to_pixels(&v, width, height));
            assert!(
                (min.x - (width as f32 - max.x)).abs() <= 1.0,
                "centered in {width}x{height}"
            );
            assert!(((max.x - min.x) - 104.0 * scale).abs() <= 1.0);
            assert!(
                ((max.y - min.y) - 88.0 * scale).abs() <= 1.0,
                "not stretched"
            );
            assert!((min.y - (height as f32 / 2.0 + 16.0 * scale)).abs() <= 1.0);
        }
    }

    #[test]
    fn the_mouse_appears_centered_just_below_the_middle() {
        let (width, height, scale) = (1001, 777, 1.25);
        let heart = death_screen_vertices(DeathScreen::Heart, width, height, scale);
        let both = death_screen_vertices(DeathScreen::Click { lit: true }, width, height, scale);
        assert_eq!(&both[..heart.len()], &heart[..]);
        let (min, max) = bounds(&to_pixels(&both[heart.len()..], width, height));
        assert!((min.x - (width as f32 - max.x)).abs() <= 1.0);
        assert!(((max.x - min.x) - 36.0 * scale).abs() <= 1.0);
        assert!(((max.y - min.y) - 48.0 * scale).abs() <= 1.0);
        assert!((max.y - (height as f32 / 2.0 - 24.0 * scale)).abs() <= 1.0);
    }

    #[test]
    fn only_a_lit_mouse_has_a_yellow_button_and_both_fill_the_buffer_exactly() {
        let lit = death_screen_vertices(DeathScreen::Click { lit: true }, 1280, 720, 1.0);
        let dim = death_screen_vertices(DeathScreen::Click { lit: false }, 1280, 720, 1.0);
        assert!(distinct_colors(&lit).contains(&color_key(BUTTON_LIT)));
        assert!(!distinct_colors(&dim).contains(&color_key(BUTTON_LIT)));
        assert_eq!(lit.len(), MAX_DEATH_VERTICES);
        assert_eq!(dim.len(), MAX_DEATH_VERTICES);
    }

    #[test]
    fn the_death_screen_sits_on_whole_physical_pixels() {
        let v = death_screen_vertices(DeathScreen::Click { lit: true }, 1001, 777, 1.25);
        assert_on_whole_pixels(&v, 1001, 777);
    }
}
