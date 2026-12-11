use chad::winit::event::WindowEvent;
use chad::{ChadApp, Config, Ctx, wgpu};
use glam::Vec4;

use bl_wgpu_util::renderers;
use renderers::basic_renderer::BasicRenderer;
use renderers::clear_color_renderer::ClearColorRenderer;

struct Game {
    background_renderer: ClearColorRenderer,
    renderer: BasicRenderer,
}

impl Game {
    pub fn new(ctx: &mut Ctx) -> Game {
        use renderers::basic_renderer::{BasicRendererDescriptor, DynamicVertexDescriptorBuilder};
        use wgpu::VertexFormat;

        let mut background_renderer =
            ClearColorRenderer::new(&ctx.device, &ctx.queue, &ctx.surface_format).unwrap();
        background_renderer.set_color(Vec4::new(0.0015, 0.0015, 0.03, 1.0));

        let renderer = {
            let vertex_desc = DynamicVertexDescriptorBuilder::new()
                .with_attribute("position", VertexFormat::Float32x2, None)
                .with_attribute("color", VertexFormat::Float32x3, None)
                .build();
            let desc = BasicRendererDescriptor {
                vertex_format: vertex_desc,
                hardcoded_vertices: {
                    #[rustfmt::skip]
                    let vertices = [
                        0.0f32, 0.8, 1.0, 0.0, 0.0,
                        -0.8, -0.8, 0.0, 1.0, 0.0,
                        0.8, -0.8, 0.0, 0.0, 1.0,
                    ];

                    let vertices = bytemuck::cast_slice(&vertices).to_vec();
                    Some(vertices)
                },
                ..Default::default()
            };
            let renderer =
                BasicRenderer::new(None, &ctx.device, &ctx.queue, &ctx.surface_format, &desc);
            renderer
        };

        Game {
            background_renderer,
            renderer,
        }
    }
}

impl ChadApp for Game {
    fn init(ctx: &mut Ctx) -> Result<Self, String> {
        Ok(Game::new(ctx))
    }

    fn event(&mut self, ctx: &mut Ctx, event: &WindowEvent) {
        if let WindowEvent::CloseRequested = event {
            ctx.exit();
        }
    }

    fn update(&mut self, _ctx: &mut Ctx) {
        // simulation tick; ctx.dt per the configured timestep
    }

    fn frame(&mut self, ctx: &mut Ctx, view: &wgpu::TextureView) {
        let mut encoder = ctx.device.create_command_encoder(&Default::default());

        self.background_renderer.render(&mut encoder, view, None);
        self.renderer
            .render_bufferless(&mut encoder, view, None, None, 0..3);

        let command_buffer = encoder.finish();
        ctx.queue.submit(std::iter::once(command_buffer));
    }
}

fn main() {
    chad::run::<Game>(Config::default()).unwrap();
}
