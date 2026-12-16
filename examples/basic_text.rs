use chad::winit::event::WindowEvent;
use chad::{ChadApp, Config, Ctx, wgpu};

use bl_wgpu_util::renderers;
use renderers::system_text_renderer::{SystemTextBuffer, SystemTextRenderer};

struct Game {
    text_renderer: SystemTextRenderer,
    text_buffer: SystemTextBuffer,
    monospace_text_buffer: SystemTextBuffer,
    selection: usize,
}

impl Game {
    pub fn new(ctx: &mut Ctx) -> Game {
        let text_renderer =
            SystemTextRenderer::new(&ctx.device, &ctx.queue, &ctx.surface_format).unwrap();

        let text = include_str!("basic_text.rs");

        let text_buffer = text_renderer.create_text_buffer(&ctx.device, text);
        let monospace_text_buffer = text_renderer.create_monospace_text_buffer(&ctx.device, text);

        let mut this = Game {
            text_renderer,
            text_buffer,
            monospace_text_buffer,
            selection: 0,
        };

        let viewport_size = ctx.size();
        let viewport_size = glam::vec2(viewport_size.0 as f32, viewport_size.1 as f32);
        this.on_resize(viewport_size);

        this
    }

    fn on_resize(&mut self, viewport_size: glam::Vec2) {
        self.text_renderer.align_to_viewport(
            viewport_size,
            glam::vec2(0.0, 0.0),
            glam::vec2(24.0, 24.0),
        );
    }
}

impl ChadApp for Game {
    fn init(ctx: &mut Ctx) -> Result<Self, String> {
        Ok(Game::new(ctx))
    }

    fn event(&mut self, ctx: &mut Ctx, event: &WindowEvent) {
        use chad::winit;
        use winit::event::{ElementState, KeyEvent};
        use winit::keyboard::{KeyCode, PhysicalKey};

        match event {
            WindowEvent::CloseRequested => {
                ctx.exit();
            }

            WindowEvent::Resized(size) => {
                let viewport_size = glam::vec2(size.width as f32, size.height as f32);
                self.on_resize(viewport_size);
            }

            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key,
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                if let PhysicalKey::Code(KeyCode::Escape) = physical_key {
                    if *state == ElementState::Pressed && !repeat {
                        ctx.exit();
                    }
                }

                if let PhysicalKey::Code(KeyCode::ArrowRight) = physical_key {
                    if *state == ElementState::Pressed {
                        self.selection = (self.selection + 1) % 2;
                    }
                }
            }

            _ => (),
        }
    }

    fn update(&mut self, _ctx: &mut Ctx) {
        // simulation tick; ctx.dt per the configured timestep
    }

    fn frame(&mut self, ctx: &mut Ctx, view: &wgpu::TextureView) {
        let mut encoder = ctx.device.create_command_encoder(&Default::default());

        match self.selection {
            0 => self
                .text_renderer
                .render(&mut encoder, view, None, &self.text_buffer),
            1 => self
                .text_renderer
                .render(&mut encoder, view, None, &self.monospace_text_buffer),
            _ => (),
        }

        let command_buffer = encoder.finish();
        ctx.queue.submit(std::iter::once(command_buffer));
    }
}

fn main() {
    chad::run::<Game>(Config::default()).unwrap();
}
