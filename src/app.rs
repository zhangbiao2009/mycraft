//! 窗口和事件分发。
//!
//! winit 0.30 通过 `ApplicationHandler` trait 把事件交给我们：事件循环每拿到一个事件，
//! 就调用这里对应的方法。窗口和渲染器在 `resumed` 里创建，因为有些平台（如 Android）
//! 只有在应用进入"可见"状态之后，才允许创建窗口和图形 surface。

use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use crate::renderer::Renderer;

const WINDOW_TITLE: &str = "mycraft";
/// 窗口大小，单位是逻辑像素。在 Retina 或开了缩放的屏幕上，实际像素（物理像素）会更多。
const WINDOW_SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 720.0);

/// 渲染器里持有窗口，所以 App 只需要保存渲染器。
#[derive(Default)]
pub struct App {
    renderer: Option<Renderer>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // 有些平台会多次调用 resumed，窗口只创建一次。
        if self.renderer.is_some() {
            return;
        }

        let attributes = Window::default_attributes()
            .with_title(WINDOW_TITLE)
            .with_inner_size(WINDOW_SIZE);
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .expect("Failed to create window"),
        );
        let renderer = Renderer::new(window, event_loop.owned_display_handle());

        // 请求第一帧，启动下面 RedrawRequested 里的连续渲染。
        renderer.window().request_redraw();
        self.renderer = Some(renderer);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                renderer.resize(size);
                renderer.window().request_redraw();
            }
            // 窗口重新可见了（之前被挡住或最小化）：重新开始连续渲染。
            WindowEvent::Occluded(false) => renderer.window().request_redraw(),
            WindowEvent::RedrawRequested => {
                // 画完一帧马上请求下一帧，这就是"连续渲染"，帧率由 VSync 限制在屏幕刷新率。
                // 窗口看不见时 render 返回 false，这时先停下，等上面两个事件把它重新唤醒，
                // 免得在没有画面可交的情况下空转、占满 CPU。
                // 以后的游戏循环（更新世界、物理）也放在这里。
                if renderer.render() {
                    renderer.window().request_redraw();
                }
            }
            _ => {}
        }
    }
}
