//! 怪物（和箭、第三人称里的玩家）、第一人称右手里的武器和手的管线和顶点缓冲。
//!
//! 怪物很少（十来个，每个最多 288 个顶点），每帧在 CPU 上把所有怪物拼成一个顶点数组
//! （见 mobs/model/mod.rs），整个写进一个顶点缓冲，一次 draw call 画完。
//! 不用实例化，也不做视锥剔除：省下的那点 GPU 时间抵不上多写的代码。
//!
//! 第一人称右手里的剑或弓（连着握着它的手）也是这样的长方体（顶点已经换到世界坐标），用同一条管线，只是放在另一个顶点缓冲里：
//! 它要在另一个 render pass 里画（先清空深度，见 renderer/mod.rs）。

use crate::mobs::model::EntityVertex;
use crate::renderer::pipeline::{PipelineDesc, create_pipeline, vertex_buffer};

/// 一开始的顶点缓冲能放多少个顶点。十来只怪（每只最多 288 个）放得下，平时不用再换；
/// 放不下时 `Batch::set` 会换一个更大的。
const INITIAL_VERTICES: usize = 4096;

/// 一份每帧重写的顶点：一个顶点缓冲，和这一帧里面有几个顶点。
struct Batch {
    label: &'static str,
    /// 放不下这一帧的顶点时换一个更大的（见 `set`）。
    buffer: wgpu::Buffer,
    count: u32,
}

impl Batch {
    fn new(device: &wgpu::Device, label: &'static str) -> Batch {
        Batch {
            label,
            buffer: vertex_buffer(device, label, INITIAL_VERTICES * size_of::<EntityVertex>()),
            count: 0,
        }
    }

    /// 换上这一帧的顶点。缓冲放不下时换一个够大的（大小取 2 的幂，再多一点也不用马上又换），
    /// 旧的缓冲扔掉；这样渲染这边不用知道一帧最多有多少个怪物、每个怪物多少个顶点。
    fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, vertices: &[EntityVertex]) {
        let bytes: &[u8] = bytemuck::cast_slice(vertices);
        if bytes.len() as wgpu::BufferAddress > self.buffer.size() {
            let size = bytes.len().next_power_of_two();
            self.buffer = vertex_buffer(device, self.label, size);
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytes);
        }
        self.count = vertices.len() as u32;
    }

    /// 用 `pipeline` 画出来。没有顶点时什么也不画（管线也不用设）。
    fn draw(&self, pass: &mut wgpu::RenderPass, pipeline: &wgpu::RenderPipeline) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..self.count, 0..1);
    }
}

pub struct Entities {
    pipeline: wgpu::RenderPipeline,
    mobs: Batch,
    /// 第一人称右手里的武器（剑或弓）和握着它的手；第三人称时是空的。
    hand: Batch,
}

impl Entities {
    /// `bind_group_layout` 用方块的那个：shader 只用其中 0 号的相机矩阵，
    /// 画完方块以后 bind group 0 还在，不用重新设置。
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Entities {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/entity.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("entity pipeline layout"),
            bind_group_layouts: &[Some(bind_group_layout)],
            immediate_size: 0,
        });
        // 怪物是实心的长方体，设置和方块一样：深度测试 Less、写深度、剔除背面、不混合。
        // 它不跟 F1 线框、F2 背面剔除的开关走：那两个开关是用来看区块网格的。
        let pipeline = create_pipeline(
            device,
            surface_format,
            &layout,
            &shader,
            PipelineDesc {
                label: "entity pipeline",
                vs_entry: "vs_main",
                fs_entry: "fs_main",
                vertex: wgpu::VertexBufferLayout {
                    array_stride: size_of::<EntityVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                },
                topology: wgpu::PrimitiveTopology::TriangleList,
                depth_compare: wgpu::CompareFunction::Less,
                depth_write: true,
                cull_mode: Some(wgpu::Face::Back),
                polygon_mode: wgpu::PolygonMode::Fill,
                blend: None,
            },
        );
        Entities {
            pipeline,
            mobs: Batch::new(device, "mob vertices"),
            hand: Batch::new(device, "hand vertices"),
        }
    }

    /// 换上这一帧所有怪物的顶点。
    pub fn set_mobs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[EntityVertex],
    ) {
        self.mobs.set(device, queue, vertices);
    }

    /// 换上这一帧右手里的武器的顶点。
    pub fn set_hand(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &[EntityVertex],
    ) {
        self.hand.set(device, queue, vertices);
    }

    /// 在方块画完以后调用（要和方块比深度）。没有怪物时什么也不画。
    pub fn draw_mobs(&self, pass: &mut wgpu::RenderPass) {
        self.mobs.draw(pass, &self.pipeline);
    }

    /// 在清空了深度的第二个 pass 里调用：武器只和自己比深度，不会被墙挡住。
    pub fn draw_hand(&self, pass: &mut wgpu::RenderPass) {
        self.hand.draw(pass, &self.pipeline);
    }
}
