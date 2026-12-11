//! 方块贴图：启动时用代码生成，不读图片文件。
//!
//! 每张贴图 16×16 像素。做法很简单：每个像素用 hash 从一个小调色板里随机挑一种颜色，
//! 就得到了像素风的"噪点"质感。同样的输入永远得到同样的贴图。
//! 只有树叶有透明像素（镂空），其它贴图每个像素的 alpha 都是 255。

use crate::hash::hash;
use crate::world::block::TextureLayer;

/// 每张贴图的边长（像素）。
const TEXTURE_SIZE: u32 = 16;

// 调色板写的是 sRGB 字节值，也就是取色器里看到的数字。
// 纹理格式是 `Rgba8UnormSrgb`，shader 采样时 GPU 会把它们转成线性值（见 M0 笔记第 5 节）。
const GRASS: [[u8; 3]; 4] = [[89, 143, 48], [104, 160, 56], [76, 125, 40], [118, 175, 66]];
const DIRT: [[u8; 3]; 4] = [[134, 96, 67], [121, 85, 58], [150, 108, 75], [108, 76, 52]];
const STONE: [[u8; 3]; 4] = [
    [128, 128, 128],
    [115, 115, 115],
    [140, 140, 140],
    [104, 104, 104],
];
const SAND: [[u8; 3]; 4] = [
    [219, 207, 163],
    [206, 192, 146],
    [226, 216, 175],
    [196, 182, 136],
];
const BARK: [[u8; 3]; 4] = [[102, 76, 46], [89, 66, 40], [115, 86, 52], [78, 58, 35]];
/// 年轮的两种颜色，一圈浅一圈深。
const RINGS: [[u8; 3]; 2] = [[176, 141, 87], [150, 116, 68]];
const LEAVES: [[u8; 3]; 4] = [[58, 120, 40], [48, 104, 33], [70, 136, 48], [40, 92, 28]];
const PLANKS: [[u8; 3]; 4] = [
    [186, 150, 96],
    [176, 140, 88],
    [194, 158, 104],
    [168, 134, 82],
];
/// 硬石（M12a）：比石头暗、偏蓝的灰色，大约 1/8 的像素是浅色的斑点（见 `generate`）。
const HARDSTONE: [[u8; 3]; 4] = [[58, 62, 78], [52, 56, 71], [64, 68, 85], [47, 50, 64]];
const HARDSTONE_FLECK: [u8; 3] = [120, 126, 140];
/// 木板之间的缝，比木板本身暗。
const PLANKS_SEAM: [u8; 3] = [128, 98, 60];

// 每种图案用不同的种子，免得草、土、石头的噪点长得一模一样。
const GRASS_SEED: u32 = 1;
const DIRT_SEED: u32 = 2;
const FRINGE_SEED: u32 = 3;
const STONE_SEED: u32 = 4;
const SAND_SEED: u32 = 5;
const BARK_SEED: u32 = 6;
const LEAVES_SEED: u32 = 7;
const LEAVES_HOLE_SEED: u32 = 8;
const PLANKS_SEED: u32 = 9;
const HARDSTONE_SEED: u32 = 10;
const HARDSTONE_FLECK_SEED: u32 = 11;

/// 年轮贴图上，离中心超过这个距离（像素）的地方是树皮。
const RING_RADIUS: f32 = 6.5;

/// 生成一张贴图：RGBA8、sRGB 编码，按行从上往下排列（第 0 行是贴图的顶边，对应 v = 0）。
fn generate(layer: TextureLayer) -> Vec<u8> {
    let mut img = Vec::with_capacity((TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize);
    for y in 0..TEXTURE_SIZE {
        for x in 0..TEXTURE_SIZE {
            let grass = pick(&GRASS, GRASS_SEED, x, y);
            let dirt = pick(&DIRT, DIRT_SEED, x, y);
            // 树皮：纵向每 4 个像素共用一个颜色，看起来是一道道竖条纹。木头的侧面和年轮外圈都用它。
            let bark = pick(&BARK, BARK_SEED, x, y / 4);
            let [r, g, b] = match layer {
                TextureLayer::GrassTop => grass,
                TextureLayer::Dirt => dirt,
                // 草边：底子是土，顶上 3–4 个像素是草，每列的深度用 hash 错开，形成参差的边。
                TextureLayer::GrassSide => {
                    let fringe = 3 + hash(FRINGE_SEED, x as i32, 0) % 2;
                    if y < fringe { grass } else { dirt }
                }
                TextureLayer::Stone => pick(&STONE, STONE_SEED, x, y),
                TextureLayer::Sand => pick(&SAND, SAND_SEED, x, y),
                TextureLayer::WoodSide => bark,
                // 年轮：外面一圈是树皮，里面按到中心的距离一圈浅一圈深。
                // 像素下标 0..16 的正中间是 7.5，所以中心取 (7.5, 7.5)，图案左右上下对称。
                TextureLayer::WoodTop => {
                    let dist = (x as f32 - 7.5).hypot(y as f32 - 7.5);
                    if dist > RING_RADIUS {
                        bark
                    } else {
                        RINGS[dist as usize % 2]
                    }
                }
                TextureLayer::Leaves => pick(&LEAVES, LEAVES_SEED, x, y),
                // 木板：横着的 4 块板，每块高 4 个像素，最下面一行是深色的缝。
                TextureLayer::Planks if y % 4 == 3 => PLANKS_SEAM,
                TextureLayer::Planks => pick(&PLANKS, PLANKS_SEED, x, y),
                TextureLayer::Hardstone
                    if hash(HARDSTONE_FLECK_SEED, x as i32, y as i32).is_multiple_of(8) =>
                {
                    HARDSTONE_FLECK
                }
                TextureLayer::Hardstone => pick(&HARDSTONE, HARDSTONE_SEED, x, y),
            };
            // 树叶：大约 1/4 的像素是洞（alpha = 0），shader 里会把它们 discard 掉。
            // 洞的位置照样用上面挑好的绿色：生成 mipmap 时洞会和旁边的像素一起平均，
            // 洞要是黑色，远处的树叶就会发黑。
            let hole = layer == TextureLayer::Leaves
                && hash(LEAVES_HOLE_SEED, x as i32, y as i32).is_multiple_of(4);
            img.extend_from_slice(&[r, g, b, if hole { 0 } else { 255 }]);
        }
    }
    img
}

/// 生成 mipmap：第 0 级就是 `base`，之后每一级边长减半，直到 1×1。
///
/// 为什么需要 mipmap：方块离得很远时，一个屏幕像素会覆盖贴图上的好几个像素。
/// 如果只从原图里挑一个像素来显示，相机稍微一动挑中的像素就变了，远处会不停地闪烁。
/// mipmap 事先准备好一组越来越小的"缩略图"，GPU 按距离挑合适的一级来采样，闪烁就消失了。
///
/// 每个像素取上一级对应 2×2 四个像素的平均值（四舍五入）。严格来说应该先把 sRGB 换算到
/// 线性空间再平均，直接平均 sRGB 字节会让远处稍微偏暗；16×16 的像素风贴图基本看不出来，
/// 这里就用了简单的做法。
fn mip_chain(base: Vec<u8>, size: u32) -> Vec<Vec<u8>> {
    debug_assert!(size.is_power_of_two() && base.len() == (size * size * 4) as usize);
    let mut levels = vec![base];
    let mut size = size;
    while size > 1 {
        let prev = levels.last().unwrap();
        let half = size / 2;
        let mut next = Vec::with_capacity((half * half * 4) as usize);
        for y in 0..half {
            for x in 0..half {
                for c in 0..4 {
                    let at = |dx: u32, dy: u32| {
                        u32::from(prev[(((2 * y + dy) * size + 2 * x + dx) * 4 + c) as usize])
                    };
                    let sum = at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1);
                    next.push(((sum + 2) / 4) as u8);
                }
            }
        }
        levels.push(next);
        size = half;
    }
    levels
}

/// 用 hash 从调色板里挑一种颜色。
fn pick(palette: &[[u8; 3]], seed: u32, x: u32, y: u32) -> [u8; 3] {
    palette[(hash(seed, x as i32, y as i32) % palette.len() as u32) as usize]
}

// ───────────────────────── 下面是 GPU 部分 ─────────────────────────

/// 深度缓冲的格式：每个像素一个 32 位浮点数，记录"这个像素上目前最近的东西有多远"。
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// 生成所有方块贴图（含 mipmap），上传成一个 2D 纹理数组。
///
/// 为什么用纹理数组，而不是把所有贴图拼成一张大图（图集）：用图集时，GPU 在贴图边缘采样，
/// 尤其是采样缩小后的 mip 级别时，会混进隔壁贴图的颜色，方块边上出现一圈杂色。
/// 纹理数组的每一层是独立的，不会串色；shader 用 `layer` 选层。
pub fn create_block_textures(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("block textures"),
        size: wgpu::Extent3d {
            width: TEXTURE_SIZE,
            height: TEXTURE_SIZE,
            depth_or_array_layers: TextureLayer::ALL.len() as u32,
        },
        // 16 → 8 → 4 → 2 → 1，一共 5 级。
        mip_level_count: TEXTURE_SIZE.ilog2() + 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        // 带 Srgb 后缀：我们上传的是 sRGB 字节，shader 采样时 GPU 自动转成线性值。
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
    });
    // 每一层的每一个 mip 级别分别上传。第 level 级的边长是 16 >> level。
    for layer in TextureLayer::ALL {
        for (level, pixels) in mip_chain(generate(layer), TEXTURE_SIZE).iter().enumerate() {
            let size = TEXTURE_SIZE >> level;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size),
                    rows_per_image: Some(size),
                },
                wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    // 显式写 D2Array：不写的话 wgpu 按层数推断，只有 1 层时会当成普通 2D 纹理。
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("block textures"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// 方块贴图的采样器。
///
/// 放大和缩小都用 Nearest（取最近的一个像素，不做插值），保留清晰的像素风；
/// 在 mip 级别之间也用 Nearest，直接挑最合适的那一级。
pub fn create_block_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("block sampler"),
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

/// 创建深度缓冲。尺寸必须和 surface 一样，所以窗口大小变了要重新创建。
pub fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn pixel(img: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * TEXTURE_SIZE + x) * 4) as usize;
        img[i..i + 4].try_into().unwrap()
    }

    /// 像素的亮度：R + G + B。
    fn brightness(p: [u8; 4]) -> u32 {
        u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
    }

    #[test]
    fn every_texture_is_16x16_rgba_and_only_leaves_have_holes() {
        for layer in TextureLayer::ALL {
            let img = generate(layer);
            assert_eq!(img.len(), 16 * 16 * 4, "{layer:?}");
            let opaque = img.chunks(4).all(|p| p[3] == 255);
            assert_eq!(opaque, layer != TextureLayer::Leaves, "{layer:?}");
        }
    }

    #[test]
    fn leaves_have_see_through_holes() {
        let img = generate(TextureLayer::Leaves);
        assert!(img.chunks(4).all(|p| p[3] == 0 || p[3] == 255));
        let holes = img.chunks(4).filter(|p| p[3] == 0).count();
        assert!(
            (26..=102).contains(&holes),
            "{holes} of 256 pixels are holes"
        );
        // 洞也保留绿色，生成 mipmap 时远处的树叶才不会发黑。
        assert!(img.chunks(4).all(|p| p[1] > p[0] && p[1] > p[2]));
    }

    /// 树叶大约 1/4 的像素是洞。缩小一级时 2×2 取平均，4 个像素里要有 3、4 个是洞，
    /// 平均出来的 alpha 才会小于 0.5（字节值小于 128）被 shader 丢掉。所以越小的 mip 洞越少，
    /// 远处的树冠看起来是实心的。
    #[test]
    fn leaves_lose_their_holes_in_smaller_mips() {
        let levels = mip_chain(generate(TextureLayer::Leaves), TEXTURE_SIZE);
        let holes = |level: &[u8]| level.chunks(4).filter(|p| p[3] < 128).count();
        // 第 1 级的洞占的比例（洞数 / 64）比第 0 级（洞数 / 256）小。
        assert!(holes(&levels[1]) * 4 < holes(&levels[0]));
        assert!(levels[2..].iter().all(|level| holes(level) == 0));
    }

    /// 木板：每 4 行一块板，每块板最下面一行是深色的缝。
    #[test]
    fn planks_have_dark_seams_between_boards() {
        let img = generate(TextureLayer::Planks);
        let row_brightness = |y: u32| -> u32 {
            (0..TEXTURE_SIZE)
                .map(|x| brightness(pixel(&img, x, y)))
                .sum()
        };
        for board in 0..4 {
            let seam = board * 4 + 3;
            for y in board * 4..seam {
                assert!(
                    row_brightness(seam) < row_brightness(y),
                    "seam {seam} vs row {y}"
                );
            }
        }
    }

    /// 草边：每一列顶上 3 或 4 个像素是草，下面全是土；两种深度都有，边才是参差的。
    #[test]
    fn the_grass_fringe_is_3_or_4_pixels_deep_and_ragged() {
        let img = generate(TextureLayer::GrassSide);
        // 草是绿的（G > R），土是棕的（R > G）。
        let is_grass = |p: [u8; 4]| p[1] > p[0];
        let mut depths = HashSet::new();
        for x in 0..TEXTURE_SIZE {
            let depth = (0..TEXTURE_SIZE)
                .take_while(|&y| is_grass(pixel(&img, x, y)))
                .count() as u32;
            assert!((3..=4).contains(&depth), "column {x}: {depth}");
            assert!(
                (depth..TEXTURE_SIZE).all(|y| !is_grass(pixel(&img, x, y))),
                "column {x}"
            );
            depths.insert(depth);
        }
        assert_eq!(depths, HashSet::from([3, 4]));
    }

    /// 树皮是竖条纹：同一列里每 4 个像素一段、颜色相同，段和段之间颜色会变。
    #[test]
    fn bark_is_made_of_vertical_stripes_four_pixels_long() {
        let img = generate(TextureLayer::WoodSide);
        let mut changes = 0;
        for x in 0..TEXTURE_SIZE {
            for y in 0..TEXTURE_SIZE {
                assert_eq!(pixel(&img, x, y), pixel(&img, x, y - y % 4), "({x}, {y})");
                if y % 4 == 0 && y > 0 && pixel(&img, x, y) != pixel(&img, x, y - 1) {
                    changes += 1;
                }
            }
        }
        assert!(changes > 0);
    }

    /// 年轮以贴图正中为圆心：正中间 4 个像素是年轮的颜色，年轮左右、上下对称。
    #[test]
    fn wood_top_rings_are_centered() {
        let img = generate(TextureLayer::WoodTop);
        let is_ring = |p: [u8; 4]| RINGS.contains(&[p[0], p[1], p[2]]);
        for (x, y) in [(7, 7), (7, 8), (8, 7), (8, 8)] {
            assert!(is_ring(pixel(&img, x, y)), "({x}, {y})");
        }
        for y in 0..TEXTURE_SIZE {
            for x in 0..TEXTURE_SIZE {
                let p = pixel(&img, x, y);
                if is_ring(p) {
                    assert_eq!(p, pixel(&img, 15 - x, y), "({x}, {y})");
                    assert_eq!(p, pixel(&img, x, 15 - y), "({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn sand_is_yellow() {
        let img = generate(TextureLayer::Sand);
        assert!(img.chunks(4).all(|p| p[0] > p[2] + 30 && p[1] > p[2] + 20));
    }

    #[test]
    fn wood_top_is_lighter_in_the_middle_than_at_the_edge() {
        let img = generate(TextureLayer::WoodTop);
        assert!(brightness(pixel(&img, 7, 7)) > brightness(pixel(&img, 0, 0)));
    }

    #[test]
    fn textures_are_deterministic() {
        for layer in TextureLayer::ALL {
            assert_eq!(generate(layer), generate(layer), "{layer:?}");
        }
    }

    #[test]
    fn textures_have_visible_noise() {
        for layer in TextureLayer::ALL {
            let img = generate(layer);
            let colors: HashSet<&[u8]> = img.chunks(4).collect();
            assert!(colors.len() >= 3, "{layer:?}");
        }
    }

    #[test]
    fn grass_side_is_green_on_top_and_brown_at_the_bottom() {
        let img = generate(TextureLayer::GrassSide);
        for x in 0..TEXTURE_SIZE {
            let top = pixel(&img, x, 0);
            let bottom = pixel(&img, x, TEXTURE_SIZE - 1);
            assert!(top[1] > top[0], "column {x}: top should be green");
            assert!(bottom[0] > bottom[1], "column {x}: bottom should be brown");
        }
    }

    /// 硬石（M12a）比石头暗，偏蓝：一眼和普通石头分得开。
    #[test]
    fn hardstone_is_dark_and_bluish() {
        let total = |layer| {
            generate(layer).chunks(4).fold([0u32; 3], |sum, p| {
                [0, 1, 2].map(|i| sum[i] + u32::from(p[i]))
            })
        };
        let hard = total(TextureLayer::Hardstone);
        let stone = total(TextureLayer::Stone);
        assert!(hard.iter().sum::<u32>() < stone.iter().sum::<u32>());
        assert!(
            hard[2] > hard[0],
            "blue {} should beat red {}",
            hard[2],
            hard[0]
        );
    }

    #[test]
    fn stone_is_gray() {
        let img = generate(TextureLayer::Stone);
        assert!(img.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]));
    }

    #[test]
    fn mip_chain_halves_down_to_1x1() {
        let levels = mip_chain(generate(TextureLayer::Dirt), TEXTURE_SIZE);
        let lens: Vec<usize> = levels.iter().map(Vec::len).collect();
        assert_eq!(lens, [1024, 256, 64, 16, 4]);
    }

    #[test]
    fn each_mip_pixel_is_the_rounded_average_of_four() {
        let base = vec![
            10, 20, 30, 255, 20, 30, 40, 255, //
            30, 40, 50, 255, 42, 50, 61, 255,
        ];
        let levels = mip_chain(base.clone(), 2);
        assert_eq!(levels, vec![base, vec![26, 35, 45, 255]]);
    }
}
