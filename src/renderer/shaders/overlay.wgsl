// 准星和选中框的着色器。两者都只有位置，没有贴图。
//
// 和方块共用同一个 bind group：0 号是相机矩阵，1、2 号（贴图、采样器）这里用不到。
// 共用的好处是画完方块以后不用重新设置 bind group，直接换管线接着画。

@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;

// 准星：顶点已经是 NDC 坐标（见 overlay.rs 的 crosshair_vertices），原样输出。
// z = 0 是最近处，不过准星的管线不做深度测试，z 是多少都一样。
@vertex
fn vs_crosshair(@location(0) position: vec2<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(position, 0.0, 1.0);
}

// 输出白色。管线的混合设置会把它变成"后面那个像素的反色"（见 overlay.rs）。
@fragment
fn fs_crosshair() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}

// 选中框：顶点是世界坐标，和方块一样乘相机矩阵。
@vertex
fn vs_selection(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return view_proj * vec4<f32>(position, 1.0);
}

@fragment
fn fs_selection() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
