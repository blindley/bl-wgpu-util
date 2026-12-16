use bl_wgpu_util::renderers::basic_renderer::BasicRendererDescriptor;
use chad::winit::event::WindowEvent;
use chad::{ChadApp, Config, Ctx, wgpu};
use glam::{vec2, vec3, vec4};

use bl_wgpu_util::renderers;
use renderers::basic_renderer::BasicRenderer;
use renderers::basic_renderer::{BasicVertex, Vertex2dRgb};
use renderers::clear_color_renderer::ClearColorRenderer;

fn make_triangle_vertices(offset: glam::Vec2, scale: glam::Vec2) -> Vec<u8> {
    let mut vertices = [
        Vertex2dRgb::new(vec2(0.0, 1.0), vec3(1.0, 0.0, 0.0)),
        Vertex2dRgb::new(vec2(-1.0, -1.0), vec3(0.0, 1.0, 0.0)),
        Vertex2dRgb::new(vec2(1.0, -1.0), vec3(0.0, 0.0, 1.0)),
    ];

    for v in vertices.iter_mut() {
        v.position = v.position * scale + offset;
    }

    bytemuck::cast_slice(&vertices).to_vec()
}

fn make_triangle_renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: &wgpu::TextureFormat,
) -> BasicRenderer {
    let desc = BasicRendererDescriptor {
        vertex_format: Vertex2dRgb::format(),
        ..Default::default()
    };

    let renderer = BasicRenderer::new(
        Some("Triangle Renderer".to_owned()),
        device,
        queue,
        format,
        &desc,
    );
    renderer
}

fn make_hardcoded_triangle_renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: &wgpu::TextureFormat,
) -> BasicRenderer {
    let desc = BasicRendererDescriptor {
        vertex_format: Vertex2dRgb::format(),
        hardcoded_vertices: {
            let vertices = make_triangle_vertices(vec2(0.0, 0.5), vec2(0.4, 0.4));
            Some(vertices)
        },
        ..Default::default()
    };

    let renderer = BasicRenderer::new(
        Some("Hardcoded Triangle Renderer".to_owned()),
        device,
        queue,
        format,
        &desc,
    );
    renderer
}

struct Game {
    background_renderer: ClearColorRenderer,
    hardcoded_triangle_renderer: BasicRenderer,
    buffered_triangle_renderer: BasicRenderer,
    triangle_buffer: wgpu::Buffer,
}

impl Game {
    pub fn new(ctx: &mut Ctx) -> Game {
        let mut background_renderer =
            ClearColorRenderer::new(&ctx.device, &ctx.queue, &ctx.surface_format).unwrap();
        background_renderer.set_color(vec4(0.0005, 0.0005, 0.01, 1.0));

        let hardcoded_triangle_renderer =
            make_hardcoded_triangle_renderer(&ctx.device, &ctx.queue, &ctx.surface_format);

        Game {
            background_renderer,
            hardcoded_triangle_renderer,
            buffered_triangle_renderer: make_triangle_renderer(
                &ctx.device,
                &ctx.queue,
                &ctx.surface_format,
            ),
            triangle_buffer: {
                use wgpu::util::DeviceExt;
                let vertices = make_triangle_vertices(vec2(0.0, -0.5), vec2(0.4, 0.4));
                ctx.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Triangle Vertex Buffer"),
                        contents: &vertices,
                        usage: wgpu::BufferUsages::VERTEX,
                    })
            },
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
        self.hardcoded_triangle_renderer
            .render_bufferless(&mut encoder, view, None, None, 0..3);
        self.buffered_triangle_renderer.render_buffer_range(
            &mut encoder,
            view,
            None,
            None,
            &self.triangle_buffer,
            0..3,
        );

        let command_buffer = encoder.finish();
        ctx.queue.submit(std::iter::once(command_buffer));
    }
}

fn main() {
    chad::run::<Game>(Config::default()).unwrap();
}
