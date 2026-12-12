//! 渲染器：持有 wgpu 的核心对象，负责画每一帧。
//!
//! wgpu 的对象链，从上到下依次创建：
//!
//! ```text
//! Instance ── wgpu 的入口，决定用哪些图形后端（Vulkan / Metal / DX12）
//!   │
//!   ├─ Surface ── 窗口上"可以往里画"的那块区域
//!   │
//!   └─ Adapter ── 一块具体的显卡，并且它要能往这个 Surface 上画
//!        │
//!        └─ Device + Queue ── 和这块显卡建立的"连接"：
//!             Device 用来创建资源（缓冲、纹理、渲染管线……），
//!             Queue 用来把录制好的命令提交给显卡执行
//! ```

mod entity;
mod flat;
mod hud;
mod overlay;
mod pipeline;
mod text;
mod texture;

pub use text::Place;

use std::collections::HashMap;
use std::sync::Arc;

use glam::{IVec2, IVec3, Vec3};
use wgpu::util::DeviceExt;
use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use crate::camera::Camera;
use crate::collision::Aabb;
use crate::debug::{DebugSettings, DrawCounts};
use crate::frustum::{Frustum, FrustumFreeze};
use crate::health::Health;
use crate::lines::Line;
use crate::model::EntityVertex;
use crate::watchdog::{Heartbeat, Stage};
use crate::world::chunk_distance;
use crate::world::mesher::Vertex;

/// 天空的颜色：sRGB 天蓝色 (135, 206, 235) 换算到**线性空间**之后的值。
///
/// 我们选的 surface 是 sRGB 格式，GPU 写入时会自动把线性值转换成 sRGB 编码。
/// 所以这里必须给线性值：如果直接写 135/255 ≈ 0.53，转换之后会变得更亮，画面发白。
/// 换算公式（分量 > 0.04045 时）：linear = ((srgb + 0.055) / 1.055) ^ 2.4
const SKY_COLOR: wgpu::Color = wgpu::Color {
    r: 0.242,
    g: 0.617,
    b: 0.831,
    a: 1.0,
};

/// 选地图的画面（M12c）的底色：深蓝灰，sRGB (24, 28, 36) 的线性值。白字、金字在上面看得清。
const MENU_COLOR: wgpu::Color = wgpu::Color {
    r: 0.009,
    g: 0.012,
    b: 0.018,
    a: 1.0,
};

/// 找不到可用 GPU 时附在报错信息后面的排查提示。
const GPU_DRIVER_HINT: &str =
    "On Linux, check that a Vulkan driver is installed and working (run `vulkaninfo --summary`).";

pub struct Renderer {
    window: Arc<Window>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// surface 的配置，其中的 width / height 就是当前窗口的实际像素尺寸。
    config: wgpu::SurfaceConfiguration,
    /// 为 true 时，下一帧开始画之前要先重新 configure surface。
    surface_needs_configure: bool,
    /// 深度缓冲，尺寸始终和 surface 一样。
    depth_view: wgpu::TextureView,
    /// 画方块的管线，每种调试开关组合一个。
    pipelines: pipeline::VoxelPipelines,
    /// 交给 shader 的资源：相机矩阵、方块纹理数组、采样器。
    bind_group: wgpu::BindGroup,
    /// 存放相机矩阵的 uniform buffer，每帧更新一次。
    camera_buffer: wgpu::Buffer,
    /// 每个区块一份网格，按区块坐标存放。
    ///
    /// 为什么每个区块单独一份缓冲，而不是把整个世界拼成一个大网格：M4 挖掉一个方块时，
    /// 只需要重建那一个区块的网格；M6 卸载远处的区块时，直接扔掉它的缓冲就行。
    /// 代价是每个区块一次 draw call：每次 draw call，CPU 都要准备并提交一批命令。
    /// 289 个区块就是 289 次，对现在的显卡来说完全不是问题；到几千、几万次时才会成为瓶颈。
    /// M6c 起只有视锥里的区块才画（见 frustum.rs）。
    meshes: HashMap<IVec2, Mesh>,
    /// 只画以这个区块为中心、这个半径（按正方形算）以内的区块；还没设时都画。
    /// 主机给每个加入的人都加载着区块（M11c），可只画自己周围的：不然远处会浮着一块地。
    draw_area: Option<(IVec2, i32)>,
    /// F3 冻结视锥时记住的视锥。
    frozen_frustum: FrustumFreeze,
    /// 上一次 `render` 实际画了多少，显示在标题栏。
    drawn: DrawCounts,
    /// 怪物，画在方块之后（要和方块比深度）。
    entities: entity::Entities,
    /// 准星和选中框，画在方块上面。
    overlay: overlay::Overlay,
    /// 屏幕下方的心和闪屏，最后画，盖在所有东西上面。
    hud: hud::Hud,
}

/// 已经上传到 GPU 的一份网格。
struct Mesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    /// 包住所有顶点的盒子，视锥剔除用。
    bounds: Aabb,
}

impl Mesh {
    /// 三角形数：每 3 个索引是一个三角形。
    fn triangles(&self) -> u32 {
        self.index_count / 3
    }
}

impl Renderer {
    pub fn new(window: Arc<Window>, display: OwnedDisplayHandle) -> Renderer {
        let mut instance_desc =
            wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display));
        // 只用"主要"后端：Vulkan（Linux / Windows）、Metal（macOS）、DX12（Windows）。
        // 不包括 OpenGL：没有 Vulkan 驱动时宁可明确报错，也不要悄悄换成 OpenGL。
        instance_desc.backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(instance_desc);

        // 没有任何可用的图形驱动时，这一步就会失败（还走不到下面选显卡那一步）。
        let surface = instance
            .create_surface(window.clone())
            .unwrap_or_else(|err| {
                panic!("Failed to create a GPU surface for the window: {err}. {GPU_DRIVER_HINT}")
            });

        // wgpu 的初始化是异步的（为了兼容浏览器里的 WebGPU）。
        // 桌面程序直接用 pollster::block_on 原地等它完成。
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .unwrap_or_else(|err| panic!("No compatible GPU adapter found: {err}. {GPU_DRIVER_HINT}"));

        let info = adapter.get_info();
        log::info!(
            "GPU adapter: {} | backend: {:?} | driver: {} {}",
            info.name,
            info.backend,
            info.driver,
            info.driver_info
        );
        // 显卡驱动坏了时，系统可能只剩一个用 CPU 模拟的"软件渲染器"（如 llvmpipe），
        // 能画但非常慢。明确提示一下，免得以后卡顿时找不到原因。
        if info.device_type == wgpu::DeviceType::Cpu {
            log::warn!(
                "Using a software (CPU) renderer; performance will be very low. {GPU_DRIVER_HINT}"
            );
        }

        // 线框模式（F1）要用到可选的 feature POLYGON_MODE_LINE，不是每个后端都支持。
        // 请求适配器不支持的 feature 会让 request_device 直接失败，所以只请求适配器有的：
        // features 是一组二进制位，`&` 取交集，不支持时结果就是空集合。
        let required_features = adapter.features() & wgpu::Features::POLYGON_MODE_LINE;
        log::info!(
            "Wireframe (POLYGON_MODE_LINE) supported: {}",
            !required_features.is_empty()
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("mycraft device"),
            required_features,
            ..Default::default()
        }))
        .expect("Failed to create GPU device");

        // surface 配置：画布的像素格式、尺寸、交换方式。
        // 先取 wgpu 推荐的默认配置，再改我们关心的字段。
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width, size.height)
            .expect("The GPU adapter cannot present to this window");
        let formats = surface.get_capabilities(&adapter).formats;
        match formats
            .iter()
            .copied()
            .find(|format| format.has_srgb_suffix())
        {
            Some(format) => config.format = format,
            None => log::warn!(
                "No sRGB surface format available, using {:?}; colors will look too dark",
                config.format
            ),
        }
        // present_mode（VSync）不在这里定：每帧 render 都按 F4 开关设置，第一次 configure 之前就会设好。

        // 先按当前尺寸建一个深度缓冲（宽高至少为 1，0 尺寸的纹理不合法）；
        // 第一帧 configure surface 时会按实际尺寸重建。
        let depth_view =
            texture::create_depth_view(&device, config.width.max(1), config.height.max(1));
        let bind_group_layout = pipeline::create_bind_group_layout(&device);
        let pipelines = pipeline::VoxelPipelines::new(&device, config.format, &bind_group_layout);
        let entities = entity::Entities::new(&device, config.format, &bind_group_layout);
        let overlay = overlay::Overlay::new(&device, config.format, &bind_group_layout);
        let hud = hud::Hud::new(&device, config.format);

        // uniform buffer：CPU 每帧把相机矩阵写进来，shader 从这里读。一个 4×4 的 f32 矩阵是 64 字节。
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera uniform"),
            size: size_of::<glam::Mat4>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let block_textures = texture::create_block_textures(&device, &queue);
        let block_sampler = texture::create_block_sampler(&device);
        // bind group 把具体的资源按布局里的编号放好，画的时候一次性交给 shader。
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("voxel bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&block_textures),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&block_sampler),
                },
            ],
        });

        Renderer {
            window,
            instance,
            surface,
            device,
            queue,
            config,
            surface_needs_configure: true,
            depth_view,
            pipelines,
            bind_group,
            camera_buffer,
            meshes: HashMap::new(),
            draw_area: None,
            frozen_frustum: FrustumFreeze::default(),
            drawn: DrawCounts::default(),
            entities,
            overlay,
            hud,
        }
    }

    /// 换上这一帧世界里所有会动的东西（怪物、箭、玩家……）的顶点（世界坐标，见 model/）。
    pub fn set_entities(&mut self, vertices: &[EntityVertex]) {
        self.entities
            .set_entities(&self.device, &self.queue, vertices);
    }

    /// 换上这一帧右手里的武器的顶点（已经换到世界坐标，见 `model::hand_vertices`）。
    pub fn set_hand(&mut self, vertices: &[EntityVertex]) {
        self.entities.set_hand(&self.device, &self.queue, vertices);
    }

    /// 设置选中框画在哪个方块上；`None` 表示什么也没瞄准，不画选中框。
    pub fn set_selection(&mut self, block: Option<IVec3>) {
        self.overlay.set_selection(&self.queue, block);
    }

    /// 只画 `center` 周围 `radius` 个区块以内（按正方形算，见 `chunk_distance`）的区块。
    pub fn set_draw_area(&mut self, center: IVec2, radius: i32) {
        self.draw_area = Some((center, radius));
    }

    /// 画不画屏幕中间的准星（第三人称不画）。
    pub fn set_crosshair(&mut self, visible: bool) {
        self.overlay.set_crosshair(visible);
    }

    /// 按玩家现在的生命值更新屏幕上的心、闪屏（受伤闪红、死了以后一直是红的）和死亡画面。
    pub fn set_health(&mut self, health: &Health) {
        self.hud.set_health(&self.queue, health);
    }

    /// 爆炸时屏幕闪白的不透明度（见 `combat::Flash`）；0 时不画。
    pub fn set_flash(&mut self, opacity: f32) {
        self.hud.set_flash(&self.queue, opacity);
    }

    /// 蓄力条：拉弓程度 d（0..1），没在拉弓时是 `None`（不画）。
    pub fn set_charge(&mut self, draw: Option<f32>) {
        self.hud.set_charge(&self.queue, draw);
    }

    /// 换上要写的几行字，放在 `place`：选地图的画面在正中（M12c），玩的时候目标在上方（M12d）。
    /// 排法见 text.rs；空的就不写。
    pub fn set_text(&mut self, lines: Vec<Line>, place: Place) {
        self.hud.set_text(&self.device, &self.queue, lines, place);
    }

    /// 把区块 `chunk_pos` 的网格上传到 GPU，替换掉这个区块之前的网格。
    ///
    /// 网格是空的（整个区块没有一个看得见的面，比如全是空气）时，只删掉旧网格：
    /// 没有东西可画，也就不用建缓冲、不用多一次 draw call。
    ///
    /// 同时算出包住网格的盒子，视锥剔除用。顶点已经是世界坐标，所以盒子直接从顶点算，
    /// y 方向就是网格实际的最低点到最高点，比整根 0–128 的柱子剔得更准。
    /// 挖、放方块后重建网格也走这里，盒子跟着更新。
    pub fn set_chunk_mesh(&mut self, chunk_pos: IVec2, vertices: &[Vertex], indices: &[u32]) {
        if indices.is_empty() {
            self.remove_chunk_mesh(chunk_pos);
            return;
        }
        let bounds = Aabb::enclosing(vertices.iter().map(|v| Vec3::from(v.position)))
            .expect("a mesh with triangles has vertices");
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let mesh = Mesh {
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            bounds,
        };
        self.meshes.insert(chunk_pos, mesh);
    }

    /// 删掉区块 `chunk_pos` 的网格（区块卸载了）。
    ///
    /// 不用手动释放显存：`Mesh` 里的 `wgpu::Buffer` 被 drop 时，wgpu 会释放它占的 GPU 内存
    /// （如果 GPU 还在用这一帧的缓冲，就等它用完再释放）。
    pub fn remove_chunk_mesh(&mut self, chunk_pos: IVec2) {
        self.meshes.remove(&chunk_pos);
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    /// 当前显卡和后端能不能画线框（F1）。
    pub fn supports_wireframe(&self) -> bool {
        self.pipelines.supports_wireframe()
    }

    /// 所有区块的网格加起来有多少个三角形，不管画没画。
    pub fn triangle_count(&self) -> u32 {
        self.meshes.values().map(Mesh::triangles).sum()
    }

    /// 上一次 `render` 实际画了几个区块、多少个三角形（视锥外的不算）。
    pub fn drawn(&self) -> DrawCounts {
        self.drawn
    }

    /// 窗口大小变了：只记下新尺寸，真正的 configure 推迟到下一帧开始时再做。
    ///
    /// 原因：每次 configure 都要等 GPU 空闲、重建交换链，很贵；而拖动窗口边缘时，
    /// 一帧之内可能收到好几次 Resized。推迟之后，每帧最多 configure 一次。
    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface_needs_configure = true;
    }

    /// 准备画一帧：需要时先重新配置 surface（窗口改了大小、`vsync` 变了），再取一张交换链纹理来画。
    /// 画游戏和画选地图的画面都从这里开始。
    ///
    /// 取不到时返回 `Err`：里面是 `render` 该返回什么（false 表示窗口现在看不见，先别请求下一帧）。
    fn acquire(
        &mut self,
        vsync: bool,
        heartbeat: &Heartbeat,
    ) -> Result<wgpu::SurfaceTexture, bool> {
        // 尺寸为 0（比如 Windows 上最小化时）：用 0 去 configure 会 panic，而且也没有东西可画。
        // 等窗口恢复后会收到 Resized，到时候再画。
        if self.config.width == 0 || self.config.height == 0 {
            return Err(false);
        }
        // VSync 开关（F4）：
        // - Fifo：画好的画面排队，等显示器下一次刷新才换上去。不会撕裂，但帧率被锁在刷新率上；
        // - AutoNoVsync：不等刷新，画好就换（Immediate），或者只保留最新的一帧（Mailbox）。
        //   帧率能跑多高就多高，这时的帧时间才是一帧真正花的时间。
        //   Immediate 可能会撕裂：显示器刷到一半时换了画面，上下两半来自不同的帧。
        // 换 present mode 要重新 configure surface，和窗口改大小一样，标记一下，下面统一处理。
        let present_mode = if vsync {
            wgpu::PresentMode::Fifo
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        if self.config.present_mode != present_mode {
            self.config.present_mode = present_mode;
            self.surface_needs_configure = true;
        }
        // 必须在取纹理之前 configure：手里还拿着交换链纹理时调用 configure 会 panic。
        if self.surface_needs_configure {
            heartbeat.enter(Stage::Configure);
            self.surface.configure(&self.device, &self.config);
            // 深度缓冲必须和画布一样大，尺寸不一致时 wgpu 会直接报错。所以和 surface 一起重建。
            self.depth_view =
                texture::create_depth_view(&self.device, self.config.width, self.config.height);
            // 准星和心按像素定大小，窗口尺寸或缩放比例（拖到另一块屏幕上）变了都要重新算。
            // 缩放比例变化时 winit 也会发 Resized，所以会走到这里。
            let scale = self.window.scale_factor() as f32;
            let (width, height) = (self.config.width, self.config.height);
            self.overlay.resize(&self.queue, width, height, scale);
            self.hud
                .resize(&self.device, &self.queue, width, height, scale);
            self.surface_needs_configure = false;
        }

        // 从 surface 取一张交换链纹理来画。交换链是几张轮流使用的画布：
        // 显示器显示其中一张的同时，我们往另一张里画，画完再交换。
        heartbeat.enter(Stage::Acquire);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            // 画面能显示，但配置已经不是最佳：这一帧照常画，下一帧开始前重新配置。
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                self.surface_needs_configure = true;
                frame
            }
            // 取纹理超时：这一帧不画了，下一帧再试。
            wgpu::CurrentSurfaceTexture::Timeout => return Err(true),
            // 窗口被完全挡住或最小化（macOS 的 Metal 会这样返回）：先停下，等窗口重新可见。
            // 如果这里也马上请求下一帧，就会不停地空转，占满一个 CPU 核。
            wgpu::CurrentSurfaceTexture::Occluded => return Err(false),
            // surface 的属性变了（比如尺寸），配置已经过期：下一帧重新配置后再画。
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface_needs_configure = true;
                return Err(true);
            }
            // surface 丢失了：重新创建 surface，下一帧配置后再画。
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = self
                    .instance
                    .create_surface(self.window.clone())
                    .expect("Failed to recreate the GPU surface");
                self.surface_needs_configure = true;
                return Err(true);
            }
            // 只有装了自定义的错误处理时才会走到这里；默认情况下，wgpu 遇到 validation
            // 错误会直接 panic。
            wgpu::CurrentSurfaceTexture::Validation => {
                log::error!("Validation error while acquiring the surface texture");
                return Err(true);
            }
        };
        Ok(frame)
    }

    /// 画一帧。`settings` 是调试开关：用哪个管线变体、开不开 VSync。
    ///
    /// 返回 false 表示窗口现在看不见（尺寸为 0，或者被完全挡住），这一帧没画，
    /// 调用方先别急着请求下一帧；等窗口重新可见时会收到事件，到时候再继续。
    ///
    /// 每进入一步（配置、取纹理、绘制、交画面）都记进 `heartbeat`：卡住时看门狗能报出卡在哪一步。
    pub fn render(
        &mut self,
        camera: &Camera,
        settings: &DebugSettings,
        heartbeat: &Heartbeat,
    ) -> bool {
        let frame = match self.acquire(settings.vsync, heartbeat) {
            Ok(frame) => frame,
            Err(keep_going) => return keep_going,
        };
        heartbeat.enter(Stage::Draw);
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // 把这一帧的相机矩阵写进 uniform buffer。write_buffer 会在下面 submit 的命令执行之前生效。
        let aspect = self.config.width as f32 / self.config.height as f32;
        let view_proj = camera.view_proj(aspect);
        self.queue.write_buffer(
            &self.camera_buffer,
            0,
            bytemuck::cast_slice(&view_proj.to_cols_array()),
        );
        // 剔除用的视锥从同一个矩阵取：窗口改了宽高比，剔除也跟着变。
        // F3 冻结时，用的是冻结那一刻的视锥，画面照常跟着相机。
        let frustum = self
            .frozen_frustum
            .frustum(settings.freeze_frustum, Frustum::from_view_proj(view_proj));

        // GPU 命令不是立刻执行的：先用 encoder 把命令"录制"下来，最后一次性提交给 Queue。
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame encoder"),
            });
        {
            // 第一个 pass：方块、怪物、准星和选中框。
            // 颜色 load = Clear：开始时先用 SKY_COLOR 把整张纹理填满，这就是"清屏"。
            let mut pass = begin_pass(
                &mut encoder,
                "main pass",
                &view,
                &self.depth_view,
                wgpu::LoadOp::Clear(SKY_COLOR),
            );
            // 管线和 bind group（相机、贴图）所有区块都一样，只设一次；
            // 然后视锥里的每个区块换上自己的顶点、索引缓冲，各画一次。
            pass.set_pipeline(
                self.pipelines
                    .get(settings.wireframe, settings.cull_back_faces),
            );
            pass.set_bind_group(0, &self.bind_group, &[]);
            let mut drawn = DrawCounts::default();
            for (&pos, mesh) in &self.meshes {
                let outside = self
                    .draw_area
                    .is_some_and(|(center, radius)| chunk_distance(pos, center) > radius);
                if outside || !frustum.intersects(&mesh.bounds) {
                    continue;
                }
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..1);
                drawn.chunks += 1;
                drawn.triangles += mesh.triangles();
            }
            self.drawn = drawn;
            // 怪物、箭、玩家：和方块一样做深度测试、写深度，被方块挡住的部分不画。
            // 它用的 bind group 0（相机矩阵）上面已经设好了。
            self.entities.draw_entities(&mut pass);
            // 准星和选中框：选中框要和已经画好的方块比深度，准星要盖在方块和怪物上面。
            // 它们有自己的管线，不受 F1 线框、F2 背面剔除的影响。
            self.overlay.draw(&mut pass);
        }
        {
            // 第二个 pass：第一人称右手里的剑或弓（和手），和盖在最上面的闪屏、心。第三人称时手是空的，只画闪屏和心。
            // 颜色 load = Load：接着第一个 pass 画好的画面往上画，不清屏。
            // 深度照样重新清成 1.0（见 `begin_pass`）。剑和弓离眼睛 0.5–1.3 格，比玩家身体的半宽（0.3）远得多，
            // 贴着墙站时，武器的一大半其实在墙"里面"；要是还用方块留下的深度，这一半就被墙挡住了。
            // 清掉以后武器只和自己比深度，永远画在世界的前面。
            let mut pass = begin_pass(
                &mut encoder,
                "hand pass",
                &view,
                &self.depth_view,
                wgpu::LoadOp::Load,
            );
            // bind group 不会从上一个 pass 带过来，要重新设（武器用里面的相机矩阵）。
            pass.set_bind_group(0, &self.bind_group, &[]);
            self.entities.draw_hand(&mut pass);
            // 心和闪屏盖在最上面：受伤闪红也盖住武器。闪屏也会盖住准星，不过只是半透明的红，准星还看得见。
            self.hud.draw(&mut pass);
        }
        self.queue.submit([encoder.finish()]);

        heartbeat.enter(Stage::Present);
        // 告诉 winit 马上要提交画面了。Wayland 上这会向合成器要一个"帧回调"，回调来之前
        // winit 不发下一个 RedrawRequested；合成器每次屏幕刷新才发一次回调，帧率就被锁在刷新率上。
        // 所以只在开 VSync 时调用：关掉 VSync（F4）就是为了看不受刷新率限制的真实帧时间。
        if settings.vsync {
            self.window.pre_present_notify();
        }
        self.queue.present(frame);
        true
    }
}

impl Renderer {
    /// 画选地图的画面（M12c）：底色上只有字（`set_text`），没有世界、心和准星。VSync 开着：
    /// 菜单不用跑得比显示器快。返回值和 `render` 一样。
    pub fn render_menu(&mut self, heartbeat: &Heartbeat) -> bool {
        let frame = match self.acquire(true, heartbeat) {
            Ok(frame) => frame,
            Err(keep_going) => return keep_going,
        };
        heartbeat.enter(Stage::Draw);
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("menu encoder"),
            });
        {
            let mut pass = begin_pass(
                &mut encoder,
                "menu pass",
                &view,
                &self.depth_view,
                wgpu::LoadOp::Clear(MENU_COLOR),
            );
            self.hud.draw_text(&mut pass);
        }
        self.queue.submit([encoder.finish()]);
        heartbeat.enter(Stage::Present);
        // 见 `render` 里同一个地方。
        self.window.pre_present_notify();
        self.queue.present(frame);
        true
    }
}

/// 开一个往 `view` 上画的 render pass（一段往同一组目标纹理上画东西的命令）。
///
/// - 颜色：开始时按 `color_load` 处理（`Clear` 填满一种颜色 / `Load` 接着已有的画面画），
///   store = Store，画完以后把结果保存下来，用来显示；
/// - 深度：开始时清成 1.0（最远），这样第一个画上去的东西一定能通过深度测试；
///   画完就不再需要深度了，所以 store = Discard，省掉写回内存。
fn begin_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    color_load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: color_load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
