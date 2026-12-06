// 方块着色器。
//
// 顶点着色器：对每个顶点运行一次，用相机矩阵把世界坐标变成裁剪坐标。
// 光栅化：GPU 找出每个三角形盖住了哪些像素，并把顶点的输出（uv、亮度）插值到这些像素上。
// 片元着色器：对每个像素运行一次，采样贴图，乘上亮度，得到最终颜色。

// projection 矩阵 × view 矩阵，每帧由 CPU 写入（见 camera.rs）。
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;
@group(0) @binding(1) var block_textures: texture_2d_array<f32>;
@group(0) @binding(2) var block_sampler: sampler;

// location 编号和 renderer/pipeline.rs 里的顶点布局、world/mesher.rs 里的 Vertex 字段一一对应。
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) layer: u32,
    @location(3) shade: f32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // 整数不能在三角形内部插值（两个层号之间的"1.5 层"没有意义），
    // 必须标 flat：整个三角形都用同一个值。
    @location(1) @interpolate(flat) layer: u32,
    @location(2) shade: f32,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.layer = in.layer;
    out.shade = in.shade;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // 贴图是 sRGB 格式，采样得到的已经是线性值，乘亮度也就在线性空间里进行。
    let color = textureSample(block_textures, block_sampler, in.uv, in.layer);
    // alpha 裁剪：树叶贴图上 alpha 为 0 的像素（镂空）直接丢掉，这个像素什么也不画。
    //
    // 它和"半透明混合"（玻璃、水那种按 alpha 和后面的颜色混在一起）不一样：
    // 一个像素要么画、要么不画，没有中间状态。好处是不用把透明的面按远近排序：
    // 被丢掉的像素不写深度，后面的东西照常通过深度测试画上来；没丢掉的像素就是普通的不透明像素。
    // 混合就不行：必须先画远的、再画近的，否则后面的东西会被前面写下的深度挡掉。
    //
    // 远处树叶的镂空会消失：mipmap 把 2×2 个像素平均成 1 个，树叶只有大约 1/4 的像素是洞，
    // 4 个里要有 3、4 个是洞，平均出来的 alpha 才小于 0.5。所以第 1 级 mip 只剩很少的洞，
    // 第 2 级起一个洞都没有，远处的树冠看起来是实心的（spec 说的"透明部分会变稀"）。
    //
    // 先采样再 discard：textureSample 要用相邻像素之间 uv 的变化来选 mip 级别，
    // 必须在所有像素都会走到的地方调用，不能放在 if 后面。
    if color.a < 0.5 {
        discard;
    }
    return vec4<f32>(color.rgb * in.shade, color.a);
}
