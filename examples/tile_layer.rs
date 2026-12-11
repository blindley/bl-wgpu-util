use chad::winit::event::WindowEvent;
use chad::{ChadApp, Config, Ctx, wgpu};
use glam::Vec4;

use bl_wgpu_util::image::Image;
use bl_wgpu_util::renderers;
use renderers::clear_color_renderer::ClearColorRenderer;
use renderers::image_renderer::ImageRenderer;

struct Game {
    background_renderer: ClearColorRenderer,
    image_renderer: ImageRenderer,
}

impl Game {
    pub fn new(ctx: &mut Ctx) -> Game {
        let mut background_renderer =
            ClearColorRenderer::new(&ctx.device, &ctx.queue, &ctx.surface_format).unwrap();
        background_renderer.set_color(Vec4::new(0.0015, 0.0015, 0.03, 1.0));

        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;

        let image_renderer = {
            let image = create_dummy_tileset();
            let texture = image
                .create_texture(&ctx.device, &ctx.queue, usage)
                .unwrap();
            let image_renderer =
                ImageRenderer::new(&ctx.device, &ctx.queue, &ctx.surface_format, &texture).unwrap();
            image_renderer
        };

        Game {
            background_renderer,
            image_renderer,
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
        self.image_renderer.render(&mut encoder, view, None);

        let command_buffer = encoder.finish();
        ctx.queue.submit(std::iter::once(command_buffer));
    }
}

fn create_dummy_tileset() -> Image {
    let tile_size = [32, 32];
    let tile_count = [3, 3];
    let image_size = [tile_size[0] * tile_count[0], tile_size[1] * tile_count[1]];

    let mut image = Image::new(image_size[0], image_size[1]);

    for i in 0..image.pixels.len() {
        let r = (i % 256) as u8;
        let g = ((i * i + i) % 256) as u8;
        let b = ((i * i * i + 2 * i) % 256) as u8;
        image.pixels[i] = [r, g, b, 255];
    }

    image
}

fn main() {
    chad::run::<Game>(Config::default()).unwrap();
}
