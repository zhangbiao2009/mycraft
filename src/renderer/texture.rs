//! 方块贴图：启动时用代码生成，不读图片文件。
//!
//! 每张贴图 16×16 像素。做法很简单：每个像素用 hash 从一个小调色板里随机挑一种颜色，
//! 就得到了像素风的"噪点"质感。同样的输入永远得到同样的贴图。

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

// 每种图案用不同的种子，免得草、土、石头的噪点长得一模一样。
const GRASS_SEED: u32 = 1;
const DIRT_SEED: u32 = 2;
const FRINGE_SEED: u32 = 3;
const STONE_SEED: u32 = 4;

/// 生成一张贴图：RGBA8、sRGB 编码，按行从上往下排列（第 0 行是贴图的顶边，对应 v = 0）。
fn generate(layer: TextureLayer) -> Vec<u8> {
    let mut img = Vec::with_capacity((TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize);
    for y in 0..TEXTURE_SIZE {
        for x in 0..TEXTURE_SIZE {
            let grass = pick(&GRASS, GRASS_SEED, x, y);
            let dirt = pick(&DIRT, DIRT_SEED, x, y);
            let [r, g, b] = match layer {
                TextureLayer::GrassTop => grass,
                TextureLayer::Dirt => dirt,
                // 草边：底子是土，顶上 3–4 个像素是草，每列的深度用 hash 错开，形成参差的边。
                TextureLayer::GrassSide => {
                    let fringe = 3 + hash(FRINGE_SEED, x, 0) % 2;
                    if y < fringe { grass } else { dirt }
                }
                TextureLayer::Stone => pick(&STONE, STONE_SEED, x, y),
            };
            img.extend_from_slice(&[r, g, b, 255]);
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
    palette[(hash(seed, x, y) % palette.len() as u32) as usize]
}

/// 把 (种子, x, y) 打散成一个看起来随机的整数。输入相同，输出永远相同。
///
/// 先把三个数各乘一个大奇数再异或，然后反复"右移异或、乘大奇数"，
/// 让输入的每一位都影响到输出的每一位。
fn hash(seed: u32, x: u32, y: u32) -> u32 {
    let mut h =
        seed.wrapping_mul(0x9E37_79B9) ^ x.wrapping_mul(0x85EB_CA6B) ^ y.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h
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

    #[test]
    fn every_texture_is_16x16_rgba_and_opaque() {
        for layer in TextureLayer::ALL {
            let img = generate(layer);
            assert_eq!(img.len(), 16 * 16 * 4, "{layer:?}");
            assert!(img.chunks(4).all(|p| p[3] == 255), "{layer:?}");
        }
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
