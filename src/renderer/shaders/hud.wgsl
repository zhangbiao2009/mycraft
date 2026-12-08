// 屏幕上的心和闪屏的着色器。
//
// 顶点已经是 NDC 坐标（见 hud.rs 的 heart_row_vertices、tint_vertices），颜色也算好了，
// 原样交出去就行，不需要相机矩阵，也不用贴图，所以没有任何 bind group。

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

// z = 0 是最近处；不过管线不做深度测试，z 是多少都一样。
@vertex
fn vs_main(@location(0) position: vec2<f32>, @location(1) color: vec4<f32>) -> VertexOutput {
    var out: VertexOutput;
    out.position = vec4<f32>(position, 0.0, 1.0);
    out.color = color;
    return out;
}

// 颜色的 alpha 交给管线的混合设置：闪屏半透明，心的 alpha 是 1，正好盖住后面。
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
