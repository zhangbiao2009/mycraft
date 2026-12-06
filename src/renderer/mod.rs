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

use std::sync::Arc;

use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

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

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("mycraft device"),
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
        // VSync：Fifo 表示等显示器刷新时才换上新画面，帧率被锁在刷新率，画面不会撕裂。
        config.present_mode = wgpu::PresentMode::Fifo;

        Renderer {
            window,
            instance,
            surface,
            device,
            queue,
            config,
            surface_needs_configure: true,
        }
    }

    pub fn window(&self) -> &Window {
        &self.window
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

    /// 画一帧。
    ///
    /// 返回 false 表示窗口现在看不见（尺寸为 0，或者被完全挡住），这一帧没画，
    /// 调用方先别急着请求下一帧；等窗口重新可见时会收到事件，到时候再继续。
    pub fn render(&mut self) -> bool {
        // 尺寸为 0（比如 Windows 上最小化时）：用 0 去 configure 会 panic，而且也没有东西可画。
        // 等窗口恢复后会收到 Resized，到时候再画。
        if self.config.width == 0 || self.config.height == 0 {
            return false;
        }
        // 必须在取纹理之前 configure：手里还拿着交换链纹理时调用 configure 会 panic。
        if self.surface_needs_configure {
            self.surface.configure(&self.device, &self.config);
            self.surface_needs_configure = false;
        }

        // 从 surface 取一张交换链纹理来画。交换链是几张轮流使用的画布：
        // 显示器显示其中一张的同时，我们往另一张里画，画完再交换。
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            // 画面能显示，但配置已经不是最佳：这一帧照常画，下一帧开始前重新配置。
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                self.surface_needs_configure = true;
                frame
            }
            // 取纹理超时：这一帧不画了，下一帧再试。
            wgpu::CurrentSurfaceTexture::Timeout => return true,
            // 窗口被完全挡住或最小化（macOS 的 Metal 会这样返回）：先停下，等窗口重新可见。
            // 如果这里也马上请求下一帧，就会不停地空转，占满一个 CPU 核。
            wgpu::CurrentSurfaceTexture::Occluded => return false,
            // surface 的属性变了（比如尺寸），配置已经过期：下一帧重新配置后再画。
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface_needs_configure = true;
                return true;
            }
            // surface 丢失了：重新创建 surface，下一帧配置后再画。
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = self
                    .instance
                    .create_surface(self.window.clone())
                    .expect("Failed to recreate the GPU surface");
                self.surface_needs_configure = true;
                return true;
            }
            // 只有装了自定义的错误处理时才会走到这里；默认情况下，wgpu 遇到 validation
            // 错误会直接 panic。
            wgpu::CurrentSurfaceTexture::Validation => {
                log::error!("Validation error while acquiring the surface texture");
                return true;
            }
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // GPU 命令不是立刻执行的：先用 encoder 把命令"录制"下来，最后一次性提交给 Queue。
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame encoder"),
            });
        {
            // render pass：一段往同一组目标纹理上画东西的命令。
            // load = Clear：开始时先用 SKY_COLOR 把整张纹理填满，这就是"清屏"；
            // store = Store：画完以后把结果保存下来，用来显示。
            // M0 还没有东西要画，所以 pass 开始后马上结束，只留下清屏的效果。
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(SKY_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        self.queue.submit([encoder.finish()]);

        // 告诉 winit 马上要提交画面了（Wayland 上用来安排下一帧的时机）。
        self.window.pre_present_notify();
        self.queue.present(frame);
        true
    }
}
