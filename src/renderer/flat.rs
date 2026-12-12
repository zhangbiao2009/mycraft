//! 屏幕上的平面图形（心、条、字的小方块、准星）共用的几样东西：HUD 的顶点、
//! 矩形拆成两个三角形、物理像素换算成 NDC。纯几何，hud.rs、text.rs、overlay.rs 都用它。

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

/// 描边：接近黑色。上方的字的影子也用它（M12d，见 text.rs）。
pub const OUTLINE: [f32; 4] = [0.01, 0.01, 0.01, 1.0];

/// 从 `lo`（左下）到 `hi`（右上）的矩形，2 个三角形，6 个角。
pub(super) fn quad(lo: [f32; 2], hi: [f32; 2]) -> [[f32; 2]; 6] {
    [
        [lo[0], lo[1]],
        [hi[0], lo[1]],
        [hi[0], hi[1]],
        [lo[0], lo[1]],
        [hi[0], hi[1]],
        [lo[0], hi[1]],
    ]
}

/// 从 `lo`（左下）到 `hi`（右上）的矩形，2 个三角形。
pub(super) fn rect(lo: [f32; 2], hi: [f32; 2], color: [f32; 4]) -> [HudVertex; 6] {
    quad(lo, hi).map(|position| HudVertex { position, color })
}

/// 从 `lo`（左下）到 `hi`（右上）的矩形，单位是物理像素（从窗口左下角数起）。
/// 四条边先取整到最近的物理像素（为什么见 `hud::heart_row_vertices`），再换成 NDC：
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
