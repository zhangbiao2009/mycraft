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
        // 顶点缓冲里每个顶点的内存布局，必须和 `Vertex` 的字段顺序、类型一致。
        const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
            0 => Float32x3, // position
            1 => Float32x2, // uv
            2 => Uint32,    // layer
            3 => Float32,   // shade
        ];
        // 一种画法（填充或线框）的两个变体：不剔除、剔除背面。
        //
        // - 背面剔除：从屏幕上看是逆时针的三角形算正面，顺时针的算背面，背面直接不画。
        //   方块的面从外面看都是逆时针（见 world/mesher.rs），所以背对相机的面会被剔除，
        //   一个方块最多只画 3 个面；
        // - 深度测试：每画一个像素，先和深度缓冲里记录的距离比较，
        //   比已经画过的东西更近（Less）才画，并更新记录（写深度）。这样近处的面总会挡住远处的面，
        //   不管它们是按什么顺序画的；
        // - 线框（`PolygonMode::Line`）只画三角形的三条边，需要设备开启 `POLYGON_MODE_LINE`。
        let variants = |polygon_mode| {
            [None, Some(wgpu::Face::Back)].map(|cull_mode| {
                create_pipeline(
                    device,
                    surface_format,
                    &layout,
                    &shader,
                    PipelineDesc {
                        label: "voxel pipeline",
                        vs_entry: "vs_main",
                        fs_entry: "fs_main",
                        vertex: wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &ATTRIBUTES,
                        },
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        depth_compare: wgpu::CompareFunction::Less,
                        depth_write: true,
                        cull_mode,
                        polygon_mode,
                        blend: None,
                    },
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

/// 一条渲染管线里各处（方块、准星、选中框、心和闪屏、怪物）不一样的设置。
/// 其他设置（深度缓冲的格式、不做多重采样、写全部颜色通道、逆时针的三角形算正面）都一样，
/// 见 `create_pipeline`。每一项为什么这么选，写在各自建管线的地方。
pub(super) struct PipelineDesc<'a> {
    pub(super) label: &'static str,
    pub(super) vs_entry: &'static str,
    pub(super) fs_entry: &'static str,
    /// 顶点缓冲的布局：每个顶点多大、有哪些属性。
    pub(super) vertex: wgpu::VertexBufferLayout<'a>,
    pub(super) topology: wgpu::PrimitiveTopology,
    pub(super) depth_compare: wgpu::CompareFunction,
    /// 画上去以后更不更新深度缓冲：实心的东西要更新，才挡得住后面画的东西。
    pub(super) depth_write: bool,
    /// 剔除哪一面；`None` 正反面都画。
    pub(super) cull_mode: Option<wgpu::Face>,
    /// `Fill` 画实心三角形，`Line` 只画三角形的边（线框）。
    pub(super) polygon_mode: wgpu::PolygonMode,
    pub(super) blend: Option<wgpu::BlendState>,
}

/// 一个 `size` 字节、之后用 `write_buffer` 填写的顶点缓冲。
pub(super) fn vertex_buffer(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// 一份会重写的顶点：一个顶点缓冲，和现在里面有几个顶点。
/// 怪物、手里的武器（entity.rs）和 HUD 的心、死亡画面、蓄力条（hud.rs）都用它。
pub(super) struct Batch {
    label: &'static str,
    /// 放不下新的顶点时 `set` 会换一个更大的。
    buffer: wgpu::Buffer,
    count: u32,
}

impl Batch {
    /// 缓冲一开始放得下 `capacity` 个 `V` 类型的顶点；一开始什么也不画。
    pub(super) fn new<V>(device: &wgpu::Device, label: &'static str, capacity: usize) -> Batch {
        Batch {
            label,
            buffer: vertex_buffer(device, label, capacity * size_of::<V>()),
            count: 0,
        }
    }

    /// 换上新的顶点。缓冲放不下时换一个够大的（大小取 2 的幂，再多一点也不用马上又换），
    /// 旧的缓冲扔掉；这样调用的一方不用事先知道最多有多少个顶点（比如一帧里有几个怪物）。
    pub(super) fn set<V: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[V],
    ) {
        let bytes = size_of_val(vertices);
        if bytes as wgpu::BufferAddress > self.buffer.size() {
            self.buffer = vertex_buffer(device, self.label, bytes.next_power_of_two());
        }
        self.write(queue, vertices);
    }

    /// 换上新的顶点，个数不能超过缓冲放得下的（HUD 用：最多几个顶点编译时就知道，测试里也查过）。
    /// 没有顶点时什么也不写，之后也不画。
    pub(super) fn write<V: bytemuck::Pod>(&mut self, queue: &wgpu::Queue, vertices: &[V]) {
        if !vertices.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(vertices));
        }
        self.count = vertices.len() as u32;
    }

    /// 画出来，管线要事先设好。没有顶点时什么也不画。
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass) {
        if self.count > 0 {
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..self.count, 0..1);
        }
    }
}

pub(super) fn create_pipeline(
    device: &wgpu::Device,
    surface_format: wgpu::TextureFormat,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    desc: PipelineDesc,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(desc.label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(desc.vs_entry),
            compilation_options: Default::default(),
            // wgpu 31 里每个顶点缓冲槽位是 Option（允许空着某个槽位），所以要包一层 Some。
            buffers: &[Some(desc.vertex)],
        },
        primitive: wgpu::PrimitiveState {
            topology: desc.topology,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: desc.cull_mode,
            polygon_mode: desc.polygon_mode,
            ..Default::default()
        },
        // render pass 带着深度缓冲，管线就必须声明同样的深度格式，哪怕根本不做深度测试。
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(desc.depth_write),
            depth_compare: Some(desc.depth_compare),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(desc.fs_entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: desc.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
