// 怪物（M9c 起还有剑）的着色器。
//
// 顶点已经是世界坐标（见 mobs/model/mod.rs），颜色也算好了（包括按面的朝向变暗），
// 只需要用相机矩阵变到裁剪坐标，颜色原样交出去。没有贴图。

// 和方块共用 bind group 0：0 号是 projection × view 矩阵（见 voxel.wgsl）。
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) color: vec3<f32>) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = view_proj * vec4<f32>(position, 1.0);
    out.color = color;
    return out;
}

// 颜色是线性值；surface 是 sRGB 格式，写进去时 GPU 自动换算。
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
