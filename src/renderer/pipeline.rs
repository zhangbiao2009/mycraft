//! 渲染管线：把 shader 和画图时的各种固定设置（顶点格式、深度测试、背面剔除……）打包成一个对象。
//!
//! GPU 切换管线的开销比较大，所以这些设置在启动时一次性定好，画的时候只需要 `set_pipeline`。
//!
//! 管线创建以后就不能改了：剔除方式、画实心三角形还是只画边（线框），都固定在管线里。
//! 所以调试开关（F1 线框、F2 背面剔除）不是去"修改"管线，而是事先把每种组合都建好，
//! 画的时候按开关挑一个用。

use crate::renderer::texture::DEPTH_FORMAT;
use crate::world::mesher::Vertex;

/// 方块 shader 的 bind group 布局。
///
/// bind group 是一组交给 shader 的资源。布局说明每个位置（binding）上放什么：
/// 0 号是相机矩阵（uniform buffer），1 号是方块纹理数组，2 号是采样器。
pub fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("voxel bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// 画方块用的管线的所有变体：{填充, 线框} × {不剔除, 剔除背面}。
pub struct VoxelPipelines {
    /// 填充模式。下标 0 不剔除，下标 1 剔除背面。
    fill: [wgpu::RenderPipeline; 2],
    /// 线框模式，下标含义同上。适配器不支持线框时为 None。
    line: Option<[wgpu::RenderPipeline; 2]>,
}

impl VoxelPipelines {
    /// 建好所有变体。设备没有开启 `POLYGON_MODE_LINE` 时不建线框的两个。
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        bind_group_layout: &wgpu::BindGroupLayout,
    ) -> VoxelPipelines {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/voxel.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("voxel pipeline layout"),
            bind_group_layouts: &[Some(bind_group_layout)],
            immediate_size: 0,
        });
        // 一种画法（填充或线框）的两个变体：不剔除、剔除背面。
        let variants = |polygon_mode| {
            [None, Some(wgpu::Face::Back)].map(|cull_mode| {
                create_pipeline(
                    device,
                    surface_format,
                    &layout,
                    &shader,
                    polygon_mode,
                    cull_mode,
                )
            })
        };
        let wireframe_supported = device
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE);
        VoxelPipelines {
            fill: variants(wgpu::PolygonMode::Fill),
            line: wireframe_supported.then(|| variants(wgpu::PolygonMode::Line)),
        }
    }

    /// 有没有线框变体。
    pub fn supports_wireframe(&self) -> bool {
        self.line.is_some()
    }

    /// 按调试开关挑一个管线。没有线框变体时忽略 `wireframe`。
    pub fn get(&self, wireframe: bool, cull_back_faces: bool) -> &wgpu::RenderPipeline {
        let variants = match &self.line {
            Some(line) if wireframe => line,
            _ => &self.fill,
        };
        &variants[usize::from(cull_back_faces)]
    }
}

/// 创建一个画方块用的渲染管线。
///
/// - `polygon_mode`：`Fill` 画实心三角形；`Line` 只画三角形的三条边（线框），
///   需要设备开启 `POLYGON_MODE_LINE` feature；
/// - `cull_mode`：`Some(Back)` 剔除背面，`None` 正反面都画。
fn create_pipeline(
    device: &wgpu::Device,
    surface_format: wgpu::TextureFormat,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    polygon_mode: wgpu::PolygonMode,
    cull_mode: Option<wgpu::Face>,
) -> wgpu::RenderPipeline {
    // 顶点缓冲里每个顶点的内存布局，必须和 `Vertex` 的字段顺序、类型一致。
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Float32x3, // position
        1 => Float32x2, // uv
        2 => Uint32,    // layer
        3 => Float32,   // shade
    ];

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("voxel pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            // wgpu 31 里每个顶点缓冲槽位是 Option（允许空着某个槽位），所以要包一层 Some。
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &ATTRIBUTES,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            // 背面剔除：从屏幕上看是逆时针的三角形算正面，顺时针的算背面，背面直接不画。
            // 方块的面从外面看都是逆时针（见 world/mesher.rs），所以背对相机的面会被剔除，
            // 一个方块最多只画 3 个面。
            front_face: wgpu::FrontFace::Ccw,
            cull_mode,
            polygon_mode,
            ..Default::default()
        },
        // 深度测试：每画一个像素，先和深度缓冲里记录的距离比较，
        // 比已经画过的东西更近（Less）才画，并更新记录。这样近处的面总会挡住远处的面，
        // 不管它们是按什么顺序画的。
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
