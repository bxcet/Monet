#![windows_subsystem = "windows"]
#[path = "../../common/scene.rs"]
mod s;

use std::{sync::Arc, time::Instant};
use skrifa::{
    instance::{LocationRef, Size},
    FontRef, MetadataProvider,
};
use vello::{
    kurbo::{Affine, RoundedRect},
    peniko::{Blob, Color, Fill, FontData},
    util::{RenderContext, RenderSurface},
    wgpu, AaConfig, AaSupport, Glyph, RenderParams, Renderer, RendererOptions, Scene,
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId, WindowLevel},
};

fn rgb(c: [u8; 3]) -> Color {
    Color::from_rgb8(c[0], c[1], c[2])
}

fn rect(scene: &mut Scene, (x, y, w, h, r): s::R, color: Color) {
    let rr = RoundedRect::new(x as f64, y as f64, (x + w) as f64, (y + h) as f64, r as f64);
    scene.fill(Fill::NonZero, Affine::IDENTITY, color, None, &rr);
}

// No shaping (cmap + advances only): enough for these Latin labels.
fn text(scene: &mut Scene, font: &FontData, text: &str, x: f32) {
    let f = FontRef::from_index(font.data.data(), font.index).unwrap();
    let size = Size::new(s::FONT_SIZE);
    let metrics = f.glyph_metrics(size, LocationRef::default());
    let charmap = f.charmap();
    let mut pen = x;
    let glyphs: Vec<Glyph> = text
        .chars()
        .map(|c| {
            let id = charmap.map(c).unwrap_or_default();
            let g = Glyph { id: id.to_u32(), x: pen, y: s::H / 2.0 + 5.0 };
            pen += metrics.advance_width(id).unwrap_or_default();
            g
        })
        .collect();
    scene
        .draw_glyphs(font)
        .font_size(s::FONT_SIZE)
        .hint(true)
        .brush(rgb(s::ON))
        .draw(Fill::NonZero, glyphs.into_iter());
}

struct Gfx {
    window: Arc<Window>,
    surface: RenderSurface<'static>,
    renderer: Renderer,
}

struct App {
    ctx: RenderContext,
    gfx: Option<Gfx>,
    scene: Scene,
    font: FontData,
    start: Instant,
    hover: Option<usize>,
}

impl App {
    fn draw(&mut self) {
        let Some(g) = &mut self.gfx else { return };
        let t = self.start.elapsed();
        self.scene.reset();
        for i in 0..s::BUTTONS {
            rect(&mut self.scene, s::button(i), rgb(s::SURFACE));
            if self.hover == Some(i) {
                rect(&mut self.scene, s::button(i), Color::new([1.0, 1.0, 1.0, s::HOVER_ALPHA]));
            }
        }
        rect(&mut self.scene, s::PILL, rgb(s::PRIMARY));
        rect(&mut self.scene, s::widget(t), rgb(s::SURFACE));
        for (label, x) in s::LABELS {
            text(&mut self.scene, &self.font, label, x);
        }

        let dev = &self.ctx.devices[g.surface.dev_id];
        let (width, height) = (g.surface.config.width, g.surface.config.height);
        g.renderer
            .render_to_texture(
                &dev.device,
                &dev.queue,
                &self.scene,
                &g.surface.target_view,
                &RenderParams { base_color: rgb(s::BG), width, height, antialiasing_method: AaConfig::Area },
            )
            .unwrap();
        let frame = match g.surface.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.ctx.configure_surface(&g.surface);
                g.window.request_redraw();
                return;
            }
        };
        let mut enc = dev.device.create_command_encoder(&Default::default());
        g.surface.blitter.copy(
            &dev.device,
            &mut enc,
            &g.surface.target_view,
            &frame.texture.create_view(&Default::default()),
        );
        dev.queue.submit([enc.finish()]);
        g.window.pre_present_notify();
        dev.queue.present(frame);
        if t < s::ANIM {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("bench-vello")
            .with_decorations(false)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_position(PhysicalPosition::new(0, 0))
            .with_inner_size(PhysicalSize::new(s::W as u32, s::H as u32));
        let window = Arc::new(el.create_window(attrs).unwrap());
        let size = window.inner_size();
        let surf = self.ctx.instance.create_surface(window.clone()).unwrap();
        let surface = pollster::block_on(self.ctx.create_render_surface(
            surf,
            size.width,
            size.height,
            wgpu::PresentMode::AutoVsync,
        ))
        .unwrap();
        let renderer = Renderer::new(
            &self.ctx.devices[surface.dev_id].device,
            RendererOptions { antialiasing_support: AaSupport::area_only(), ..Default::default() },
        )
        .unwrap();
        self.start = Instant::now();
        window.request_redraw();
        self.gfx = Some(Gfx { window, surface, renderer });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let mut hover = self.hover;
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => hover = s::hit_button(position.x as f32, position.y as f32),
            WindowEvent::CursorLeft { .. } => hover = None,
            _ => {}
        }
        if hover != self.hover {
            self.hover = hover;
            if let Some(g) = &self.gfx {
                g.window.request_redraw();
            }
        }
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: winit::event::StartCause) {
        if matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            el.exit();
        }
    }
}

fn main() {
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + s::lifetime()));
    let font = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").expect("Segoe UI");
    let mut app = App {
        ctx: RenderContext::new(),
        gfx: None,
        scene: Scene::new(),
        font: FontData::new(Blob::from(font), 0),
        start: Instant::now(),
        hover: None,
    };
    el.run_app(&mut app).unwrap();
}
