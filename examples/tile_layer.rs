use chad::winit::event::WindowEvent;
use chad::{ChadApp, Config, Ctx, wgpu};
// use glam::Vec4;

use bl_wgpu_util::image::Image;
use bl_wgpu_util::renderers;
use renderers::image_renderer::ImageRenderer;
use renderers::tile_layer_renderer::{self, TileLayer, TileView, TilemapPipeline};

const VIEW_SIZE: [u32; 2] = [320, 240];

#[derive(Debug, Clone, Copy, Default)]
struct Controls {
    shift: bool,
    up: bool,
    down: bool,
    left: bool,
    right: bool,
}

struct Game {
    _offscreen_texture: wgpu::Texture,
    offscreen_texture_view: wgpu::TextureView,
    image_renderer: ImageRenderer,
    tile_layer: TileLayer,
    tilemap_pipeline: TilemapPipeline,
    tile_view: TileView,
    time: f32,
    controls: Controls,
    camera: [f32; 2],
}

impl Game {
    pub fn new(ctx: &mut Ctx) -> Game {
        let _offscreen_texture = {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT;
            let image = Image::new(VIEW_SIZE[0], VIEW_SIZE[1]);
            let texture = image
                .create_texture(&ctx.device, &ctx.queue, usage)
                .unwrap();
            texture
        };

        let offscreen_texture_view = _offscreen_texture.create_view(&Default::default());

        let image_renderer = {
            let image_renderer = ImageRenderer::new(
                &ctx.device,
                &ctx.queue,
                &ctx.surface_format,
                &_offscreen_texture,
            )
            .unwrap();
            image_renderer
        };

        let tilemap_pipeline = TilemapPipeline::new(&ctx.device, _offscreen_texture.format());

        let tile_layer = {
            use tile_layer_renderer::{TileDef, TileLayerDesc};

            let map_size = [70, 50];
            let atlas_image = load_hex_grid();

            let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
            let atlas_texture = atlas_image
                .create_texture(&ctx.device, &ctx.queue, usage)
                .unwrap();

            let atlas_view = &atlas_texture.create_view(&Default::default());

            let desc = TileLayerDesc {
                label: Some("ground"),
                map_size,
                tile_size: [32, 32],
                atlas_view,
                atlas_size: [160, 128],
                tile_def_count: 20,
            };

            let layer = TileLayer::new(&ctx.device, &ctx.queue, &tilemap_pipeline, &desc);

            let mut tiles = Vec::new();
            for i in 0..(map_size[0] * map_size[1]) {
                tiles.push((i % 20) as i32);
            }

            layer.write_all(&ctx.queue, &tiles);
            layer.set_tile_defs(&ctx.queue, 10, &[TileDef::animated(10, 5, 400)]);

            layer
        };

        let tile_view = {
            use tile_layer_renderer::ViewParams;
            let view_size = [VIEW_SIZE[0] as f32, VIEW_SIZE[1] as f32];
            TileView::new(&ctx.device, &tilemap_pipeline, &ViewParams::new(view_size))
        };

        Game {
            _offscreen_texture,
            offscreen_texture_view,
            image_renderer,
            tilemap_pipeline,
            tile_layer,
            tile_view,
            time: 0.0,
            controls: Default::default(),
            camera: [0.0, 0.0],
        }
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
                } else if let PhysicalKey::Code(code) = physical_key {
                    use ElementState::{Pressed, Released};
                    use KeyCode::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, ShiftLeft};

                    match (state, code) {
                        (Pressed, ShiftLeft) => self.controls.shift = true,
                        (Released, ShiftLeft) => self.controls.shift = false,
                        (Pressed, ArrowRight) => self.controls.right = true,
                        (Released, ArrowRight) => self.controls.right = false,
                        (Pressed, ArrowLeft) => self.controls.left = true,
                        (Released, ArrowLeft) => self.controls.left = false,
                        (Pressed, ArrowUp) => self.controls.up = true,
                        (Released, ArrowUp) => self.controls.up = false,
                        (Pressed, ArrowDown) => self.controls.down = true,
                        (Released, ArrowDown) => self.controls.down = false,
                        _ => (),
                    }
                }
            }

            _ => (),
        }
    }

    fn update(&mut self, ctx: &mut Ctx) {
        self.time += ctx.dt;

        const SPEED: f32 = 160.0;
        let move_vec = {
            let mut move_vec = [0.0, 0.0];
            if self.controls.up && !self.controls.down {
                move_vec[1] = -1.0;
            } else if self.controls.down && !self.controls.up {
                move_vec[1] = 1.0;
            }

            if self.controls.left && !self.controls.right {
                move_vec[0] = -1.0;
            } else if self.controls.right && !self.controls.left {
                move_vec[0] = 1.0;
            }

            if move_vec[0] != 0.0 && move_vec[1] != 0.0 {
                const SQRT_HALF: f32 = 0.70710678;
                move_vec[0] *= SQRT_HALF;
                move_vec[1] *= SQRT_HALF;
            }

            let multiplier = if self.controls.shift { 4.0 } else { 1.0 };

            move_vec[0] *= SPEED * ctx.dt * multiplier;
            move_vec[1] *= SPEED * ctx.dt * multiplier;
            move_vec
        };

        self.camera[0] += move_vec[0];
        self.camera[1] += move_vec[1];
    }

    fn frame(&mut self, ctx: &mut Ctx, view: &wgpu::TextureView) {
        let mut encoder = ctx.device.create_command_encoder(&Default::default());

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.offscreen_texture_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            let params = {
                use tile_layer_renderer::ViewParams;
                let viewport_size = [VIEW_SIZE[0] as f32, VIEW_SIZE[1] as f32];
                ViewParams::new(viewport_size)
                    .with_camera(self.camera)
                    .with_zoom(1.0)
                    .with_time_ms((self.time * 1000.0) as u32)
            };

            self.tile_view.update(&ctx.queue, &params);
            self.tilemap_pipeline
                .draw(&mut pass, &self.tile_layer, &self.tile_view);
        }

        self.image_renderer.render(&mut encoder, view, None);

        let command_buffer = encoder.finish();
        ctx.queue.submit(std::iter::once(command_buffer));
    }
}

fn load_hex_grid() -> Image {
    let bytes = include_bytes!("data/hex-grid-super-small.png");
    Image::load_from_bytes(bytes).unwrap()
}

fn main() {
    chad::run::<Game>(Config::default()).unwrap();
}
