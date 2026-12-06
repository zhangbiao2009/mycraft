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
    return vec4<f32>(color.rgb * in.shade, color.a);
}
