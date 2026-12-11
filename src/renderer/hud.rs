//! 屏幕上的心（生命值）、闪屏（受伤闪红、死了以后一直是红的；爆炸时闪白）、死亡画面
//! （碎掉的心、提示点击的鼠标）和拉弓时准星下面的蓄力条，全是像素画和矩形。
//! 字（M12c）也走这条管线：每个点一个小方块，怎么排见 text.rs。
//!
//! 上半部分是纯几何（顶点坐标和颜色怎么算），有单元测试；下半部分是 GPU 部分。

use crate::health::{DeathScreen, HEART_COUNT, Health, Heart};
use crate::renderer::overlay::CROSSHAIR_HALF_LENGTH;
use crate::renderer::pipeline::{Batch, PipelineDesc, create_pipeline, vertex_buffer};
use crate::renderer::text::{Line, Place, text_vertices};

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

/// 蓄力条的槽是 40 × 4 逻辑像素，外面一圈 1 像素的深色描边，整个外框 42 × 6。
const CHARGE_WIDTH: f32 = 40.0;
const CHARGE_HEIGHT: f32 = 4.0;
const CHARGE_BORDER: f32 = 1.0;
/// 蓄力条外框的顶边在屏幕中线以下多少逻辑像素：准星的下端再往下空 6，压不到准星（一共 16）。
const CHARGE_BELOW_MIDDLE: f32 = CROSSHAIR_HALF_LENGTH + 6.0;
/// 蓄力条的顶点数：外框、槽、填的部分，3 个矩形。GPU 的顶点缓冲按这个大小建。
const MAX_CHARGE_VERTICES: usize = 3 * 6;

/// 字的缓冲一开始放得下多少个顶点（放不下时自动换大的，见 `Batch::set`）：大约 100 个字。
const TEXT_START_VERTICES: usize = 100 * 16 * 6;

/// 描边：接近黑色。上方的字的影子也用它（M12d，见 text.rs）。
pub const OUTLINE: [f32; 4] = [0.01, 0.01, 0.01, 1.0];
/// 满的部分：sRGB (220, 30, 30) 的线性值。`YOU LOST` 也是这个红（M12d）。
pub const RED: [f32; 4] = [0.716, 0.013, 0.013, 1.0];
/// 空的部分：sRGB (70, 70, 70) 的线性值。
const GREY: [f32; 4] = [0.061, 0.061, 0.061, 1.0];
/// 鼠标的身体、没拉满的蓄力条：sRGB (231, 231, 231) 的线性值。
pub const WHITE: [f32; 4] = [0.8, 0.8, 0.8, 1.0];
/// 亮着的左键、拉满的蓄力条（金黄色）：sRGB (255, 220, 60) 的线性值。暗着时左键和身体一样白。
pub const GOLD: [f32; 4] = [1.0, 0.716, 0.045, 1.0];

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
            b'W' => Some(WHITE),
            b'L' => Some(if lit { GOLD } else { WHITE }),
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

/// 蓄力条的顶点：拉弓时画在准星正下方，从左往右填 `draw`（拉弓程度 d，0..1）；
/// 没在拉弓（`None`）时没有顶点。
///
/// 三个矩形叠着画，后画的盖住先画的：
///
/// ```text
///   ┌────────────────────────────────┐  外框：深色描边，整块 42 × 6
///   │███████████████░░░░░░░░░░░░░░░░░│  槽：深灰，40 × 4
///   └────────────────────────────────┘  填的部分：从槽的左边起 40 × d，白色；拉满（d = 1）变金黄
/// ```
///
/// 每条边都落在整的物理像素上，描边四边一样粗（取整的办法见函数里的注释）。
pub fn charge_bar_vertices(
    draw: Option<f32>,
    width: u32,
    height: u32,
    scale: f32,
) -> Vec<HudVertex> {
    let Some(draw) = draw else {
        return Vec::new();
    };
    let draw = draw.clamp(0.0, 1.0);
    let screen = (width as f32, height as f32);
    // 先把描边的粗细、槽的大小和槽左上角的位置取整到整的物理像素，外框再由槽往外加一圈描边得到。
    // 要是把外框和槽的边各自取整，缩放比例 1.25 时描边是 1.25 像素，左边可能取整成 1、右边成 2，看着歪。
    let border = (CHARGE_BORDER * scale).round().max(1.0);
    let track_width = (CHARGE_WIDTH * scale).round();
    let track_height = (CHARGE_HEIGHT * scale).round();
    let left = ((screen.0 - track_width) / 2.0).round();
    let top = (screen.1 / 2.0 - CHARGE_BELOW_MIDDLE * scale).round() - border;
    let bottom = top - track_height;
    let fill = if draw >= 1.0 { GOLD } else { WHITE };
    let frame = (
        (left - border, bottom - border),
        (left + track_width + border, top + border),
    );
    [
        pixel_rect(frame.0, frame.1, screen, OUTLINE),
        pixel_rect((left, bottom), (left + track_width, top), screen, GREY),
        pixel_rect(
            (left, bottom),
            (left + track_width * draw, top),
            screen,
            fill,
        ),
    ]
    .concat()
}

/// 从 `lo`（左下）到 `hi`（右上）的矩形，单位是物理像素（从窗口左下角数起）。
/// 四条边先取整到最近的物理像素（为什么见 `heart_row_vertices`），再换成 NDC：
/// `x_ndc = x × 2 / width − 1`，`y_ndc = y × 2 / height − 1`。
pub(super) fn pixel_rect(
    (x0, y0): (f32, f32),
    (x1, y1): (f32, f32),
    (width, height): (f32, f32),
    color: [f32; 4],
) -> [HudVertex; 6] {
    let to_ndc = |x: f32, y: f32| {
        [
            x.round() * 2.0 / width - 1.0,
            y.round() * 2.0 / height - 1.0,
        ]
    };
    rect(to_ndc(x0, y0), to_ndc(x1, y1), color)
}

/// 把一个像素图案画成一个个小矩形，加到 `out` 后面。图案的第 0 行在上。
///
/// `(left, bottom)` 是图案左下角、`p` 是一格的边长，都是物理像素；`screen` 是窗口的宽、高。
/// 第 k 条竖线在 round(left + k·p)，第 k 条横线在 round(bottom + k·p)（从下往上数，取整见
/// `pixel_rect`）：相邻两格共用同一条线。`color(格子, 列)` 决定一格画什么颜色，`None` 是透明、不画。
fn draw_pattern<const W: usize>(
    pattern: &[&[u8; W]],
    (left, bottom): (f32, f32),
    p: f32,
    screen: (f32, f32),
    color: impl Fn(u8, usize) -> Option<[f32; 4]>,
    out: &mut Vec<HudVertex>,
) {
    let corner = |col: usize, row: usize| (left + col as f32 * p, bottom + row as f32 * p);
    for (row, cells) in pattern.iter().enumerate() {
        let row_from_bottom = pattern.len() - 1 - row;
        for (col, &cell) in cells.iter().enumerate() {
            let Some(color) = color(cell, col) else {
                continue;
            };
            let lo = corner(col, row_from_bottom);
            let hi = corner(col + 1, row_from_bottom + 1);
            out.extend(pixel_rect(lo, hi, screen, color));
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

/// 心、闪屏、死亡画面和蓄力条的管线、顶点缓冲，以及上一次写进缓冲的内容（没变就不重写）。
pub struct Hud {
    pipeline: wgpu::RenderPipeline,
    /// 窗口的宽、高（物理像素）和缩放比例。第一次 `resize` 以前不知道（`None`），先什么也不写、不画。
    size: Option<(u32, u32, f32)>,
    /// 上一次画的心，和一排心的顶点：不管心是满、半还是空，一排总是 `MAX_HEART_VERTICES` 个。
    hearts: [Heart; HEART_COUNT],
    heart_row: Batch,
    /// 上一次画的是哪一种死亡画面，和它的顶点（最多 `MAX_DEATH_VERTICES` 个）。
    death: DeathScreen,
    death_screen: Batch,
    /// 上一次画蓄力条用的拉弓程度（`None`：没在拉弓），和它的顶点（最多 `MAX_CHARGE_VERTICES` 个）。
    charge: Option<f32>,
    charge_bar: Batch,
    /// 受伤闪红（纯红）、爆炸闪白（纯白）。
    red: Tint,
    white: Tint,
    /// 现在要写的几行字（M12c，见 text.rs）、放在哪里（M12d），和它们的小方块。
    /// 字有多少不一定，缓冲放不下时换大的。
    text: Vec<Line>,
    text_place: Place,
    text_batch: Batch,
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
        Hud {
            pipeline,
            size: None,
            hearts: [Heart::Full; HEART_COUNT],
            heart_row: Batch::new::<HudVertex>(device, "heart vertices", MAX_HEART_VERTICES),
            death: DeathScreen::Hidden,
            death_screen: Batch::new::<HudVertex>(
                device,
                "death screen vertices",
                MAX_DEATH_VERTICES,
            ),
            charge: None,
            charge_bar: Batch::new::<HudVertex>(device, "charge bar vertices", MAX_CHARGE_VERTICES),
            red: Tint::new(device, "red tint vertices", [1.0, 0.0, 0.0]),
            white: Tint::new(device, "white flash vertices", [1.0, 1.0, 1.0]),
            text: Vec::new(),
            text_place: Place::Middle,
            text_batch: Batch::new::<HudVertex>(device, "text vertices", TEXT_START_VERTICES),
        }
    }

    /// 窗口大小或缩放比例变了：按新的尺寸重画心、死亡画面、蓄力条和字。surface 重新配置但尺寸没变时
    /// （比如 F4 切换 VSync）什么也不做。
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        scale: f32,
    ) {
        if self.size == Some((width, height, scale)) {
            return;
        }
        self.size = Some((width, height, scale));
        self.write_hearts(queue);
        self.write_death(queue);
        self.write_charge(queue);
        self.write_text(device, queue);
    }

    /// 换上要写的字（M12c），放在 `place`（M12d）；空的就什么也不写。
    /// 玩的时候每帧都调（目标的进度），字和地方都没变就不重写缓冲。
    pub fn set_text(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lines: Vec<Line>,
        place: Place,
    ) {
        if self.text != lines || self.text_place != place {
            self.text = lines;
            self.text_place = place;
            self.write_text(device, queue);
        }
    }

    /// 按现在的字和窗口尺寸重写字的缓冲。窗口尺寸还不知道时先不写（`resize` 时会补上）。
    fn write_text(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some((width, height, scale)) = self.size else {
            return;
        };
        let vertices = text_vertices(&self.text, self.text_place, width, height, scale);
        self.text_batch.set(device, queue, &vertices);
    }

    /// 只画字（选地图的画面，见 `Renderer::render_menu`）。
    pub fn draw_text(&self, pass: &mut wgpu::RenderPass) {
        pass.set_pipeline(&self.pipeline);
        self.text_batch.draw(pass);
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

    /// 拉弓程度变了（包括开始拉、松手），才重写蓄力条。拉弓的那一秒里每帧都在变，
    /// 每帧写 `MAX_CHARGE_VERTICES` 个顶点。
    pub fn set_charge(&mut self, queue: &wgpu::Queue, draw: Option<f32>) {
        if draw != self.charge {
            self.charge = draw;
            self.write_charge(queue);
        }
    }

    /// 按现在的心和窗口尺寸重写心的缓冲。窗口尺寸还不知道时先不写（`resize` 时会补上）。
    fn write_hearts(&mut self, queue: &wgpu::Queue) {
        let Some((width, height, scale)) = self.size else {
            return;
        };
        let vertices = heart_row_vertices(&self.hearts, width, height, scale);
        self.heart_row.write(queue, &vertices);
    }

    /// 按现在的死亡画面和窗口尺寸重写它的缓冲。窗口尺寸还不知道时先不写；活着时没有顶点，什么也不画。
    fn write_death(&mut self, queue: &wgpu::Queue) {
        let Some((width, height, scale)) = self.size else {
            return;
        };
        let vertices = death_screen_vertices(self.death, width, height, scale);
        self.death_screen.write(queue, &vertices);
    }

    /// 按现在的拉弓程度和窗口尺寸重写蓄力条。窗口尺寸还不知道时先不写；没在拉弓时没有顶点，什么也不画。
    fn write_charge(&mut self, queue: &wgpu::Queue) {
        let Some((width, height, scale)) = self.size else {
            return;
        };
        let vertices = charge_bar_vertices(self.charge, width, height, scale);
        self.charge_bar.write(queue, &vertices);
    }

    /// 在所有东西都画完以后调用：先画闪红、再画闪白，然后是死亡画面、心、蓄力条，最后是字：
    /// 死亡画面、心、蓄力条和字都不会被染色。
    pub fn draw(&self, pass: &mut wgpu::RenderPass) {
        pass.set_pipeline(&self.pipeline);
        self.red.draw(pass);
        self.white.draw(pass);
        self.death_screen.draw(pass);
        self.heart_row.draw(pass);
        self.charge_bar.draw(pass);
        self.text_batch.draw(pass);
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
        assert!(distinct_colors(&lit).contains(&color_key(GOLD)));
        assert!(!distinct_colors(&dim).contains(&color_key(GOLD)));
        assert_eq!(lit.len(), MAX_DEATH_VERTICES);
        assert_eq!(dim.len(), MAX_DEATH_VERTICES);
    }

    #[test]
    fn the_death_screen_sits_on_whole_physical_pixels() {
        let v = death_screen_vertices(DeathScreen::Click { lit: true }, 1001, 777, 1.25);
        assert_on_whole_pixels(&v, 1001, 777);
    }

    // ---- 蓄力条 ----

    #[test]
    fn no_bar_while_the_bow_is_not_drawn() {
        assert!(charge_bar_vertices(None, 1280, 720, 1.0).is_empty());
    }

    #[test]
    fn the_bar_is_centered_just_below_the_crosshair_in_any_window() {
        for (width, height, scale) in [(1280, 720, 1.0), (1001, 777, 1.25), (2560, 1440, 2.0)] {
            let v = charge_bar_vertices(Some(0.5), width, height, scale);
            let (min, max) = bounds(&to_pixels(&v, width, height));
            assert!(
                (min.x - (width as f32 - max.x)).abs() <= 1.0,
                "centered in {width}x{height}"
            );
            assert!(((max.x - min.x) - 42.0 * scale).abs() <= 1.0);
            assert!(
                ((max.y - min.y) - 6.0 * scale).abs() <= 1.0,
                "not stretched"
            );
            // 横条的顶边在中线以下 16，比准星的下端还低：压不到准星。
            assert!((max.y - (height as f32 / 2.0 - 16.0 * scale)).abs() <= 1.0);
            assert!(max.y < height as f32 / 2.0 - CROSSHAIR_HALF_LENGTH * scale);
        }
    }

    /// 某种颜色的部分从哪里开始（左边的 x）、有多宽，单位物理像素；没有这种颜色时是 `None`。
    fn span_of(
        vertices: &[HudVertex],
        color: [f32; 4],
        width: u32,
        height: u32,
    ) -> Option<(f32, f32)> {
        let colored: Vec<HudVertex> = vertices
            .iter()
            .copied()
            .filter(|v| v.color == color)
            .collect();
        if colored.is_empty() {
            return None;
        }
        let (min, max) = bounds(&to_pixels(&colored, width, height));
        Some((min.x, max.x - min.x))
    }

    #[test]
    fn the_fill_grows_from_the_left_with_the_draw() {
        for draw in [0.25, 0.5, 0.75] {
            let v = charge_bar_vertices(Some(draw), 1280, 720, 1.0);
            let frame_left = bounds(&to_pixels(&v, 1280, 720)).0.x;
            let (left, filled) = span_of(&v, WHITE, 1280, 720).unwrap();
            assert!((filled - 40.0 * draw).abs() <= 1.0, "draw {draw}: {filled}");
            assert!(
                (left - (frame_left + 1.0)).abs() < 1e-3,
                "starts inside the border"
            );
        }
        let just_started = charge_bar_vertices(Some(0.0), 1280, 720, 1.0);
        let filled = span_of(&just_started, WHITE, 1280, 720).map(|(_, filled)| filled);
        assert_eq!(filled, Some(0.0));
    }

    #[test]
    fn the_fill_is_white_until_full_then_gold() {
        let almost = distinct_colors(&charge_bar_vertices(Some(0.99), 1280, 720, 1.0));
        let full = distinct_colors(&charge_bar_vertices(Some(1.0), 1280, 720, 1.0));
        assert!(almost.contains(&color_key(WHITE)) && !almost.contains(&color_key(GOLD)));
        assert!(full.contains(&color_key(GOLD)) && !full.contains(&color_key(WHITE)));
        for colors in [almost, full] {
            assert!(colors.contains(&color_key(OUTLINE)) && colors.contains(&color_key(GREY)));
        }
    }

    /// 缩放比例不是整数时（1.25、1.5），描边在四边也要一样粗，不能一边 1 像素、一边 2 像素。
    #[test]
    fn the_bar_border_is_equally_thick_on_every_side() {
        for (width, height, scale) in [
            (1280, 720, 1.0),
            (1001, 777, 1.25),
            (1920, 1080, 1.5),
            (1280, 720, 1.5),
            (2560, 1440, 2.0),
        ] {
            let v = charge_bar_vertices(Some(0.5), width, height, scale);
            let only = |color| -> Vec<HudVertex> {
                v.iter().copied().filter(|v| v.color == color).collect()
            };
            let (frame_min, frame_max) = bounds(&to_pixels(&only(OUTLINE), width, height));
            let (track_min, track_max) = bounds(&to_pixels(&only(GREY), width, height));
            let sides = [
                track_min.x - frame_min.x,
                frame_max.x - track_max.x,
                track_min.y - frame_min.y,
                frame_max.y - track_max.y,
            ];
            assert!(
                sides
                    .iter()
                    .all(|&side| (side - sides[0]).abs() < 1e-3 && side >= 1.0),
                "{width}x{height} @ {scale}: {sides:?}"
            );
        }
    }

    #[test]
    fn the_charge_bar_sits_on_whole_physical_pixels() {
        let v = charge_bar_vertices(Some(0.37), 1001, 777, 1.25);
        assert_on_whole_pixels(&v, 1001, 777);
    }

    /// GPU 的顶点缓冲按 `MAX_CHARGE_VERTICES` 建：拉多满都正好装得下。
    #[test]
    fn every_bar_fills_the_charge_buffer_exactly() {
        for draw in [0.0, 0.5, 1.0] {
            let v = charge_bar_vertices(Some(draw), 1280, 720, 1.0);
            assert_eq!(v.len(), MAX_CHARGE_VERTICES, "draw {draw}");
        }
    }
}
