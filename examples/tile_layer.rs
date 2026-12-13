mod common;
use common::FrameRateTracker;

use chad::winit::event::WindowEvent;
use chad::{ChadApp, Config, Ctx, wgpu};
// use glam::Vec4;

use bl_wgpu_util::image::Image;
use bl_wgpu_util::renderers;
use renderers::image_renderer::ImageRenderer;
use renderers::tile_layer_renderer::{
    self, TileLayer, TileView, TilemapPipeline, Transform, TransformTable,
};

const VIEW_SIZE: [u32; 2] = [256, 224];

#[derive(Debug, Clone, Copy, Default)]
struct Controls {
    shift: bool,
    ctrl: bool,
    up: bool,
    down: bool,
    left: bool,
    right: bool,
}

fn perspective_rows(
    viewport: [u32; 2], // pixels
    horizon: f32,       // screen row of the horizon (sets the pitch)
    focal: f32,         // focal length in pixels (bigger = narrower view)
    height: f32,        // camera height in layer pixels
    position: [f32; 2], // camera position in layer pixels
    heading: f32,       // radians; 0 looks up the map, positive turns clockwise
) -> Vec<Transform> {
    let [w, h] = viewport;
    let w = w as f32;
    let (sin, cos) = heading.sin_cos();
    let forward = [sin, -cos];
    let right = [cos, sin];

    (0..h)
        .map(|y| {
            let below = (y as f32 + 0.5 - horizon).max(0.5);
            let s = height / below; // layer pixels per screen pixel, sideways
            let depth = s * focal; // layer pixels ahead of the camera
            Transform::new([[s * right[0], 0.0], [s * right[1], 0.0]], [w / 2.0, 0.0]).with_offset(
                [
                    position[0] + depth * forward[0] - w / 2.0,
                    position[1] + depth * forward[1],
                ],
            )
        })
        .collect()
}

fn slight_perspective_rows(
    viewport: [u32; 2],
    ratio: f32, // tile width at the bottom row / tile width at the top row, e.g. 1.5
    bottom_scale: f32, // layer pixels per screen pixel at the bottom row (1.0 = native size)
    anchor_row: f32, // screen row where the camera position appears
    heading: f32, // radians; 0 looks up the map, positive turns clockwise
) -> Vec<Transform> {
    let [w, h] = viewport;
    let (w, h) = (w as f32, h as f32);
    let horizon = (0.5 * ratio + 0.5 - h) / (ratio - 1.0); // negative: above the screen
    let bottom = h - 0.5 - horizon;
    let height = bottom_scale * bottom;
    let focal = bottom; // keeps tiles square at the bottom row
    let anchor_depth = focal * height / (anchor_row + 0.5 - horizon);

    let (sin, cos) = heading.sin_cos();
    let forward = [sin, -cos];
    let right = [cos, sin];
    (0..viewport[1])
        .map(|y| {
            let below = (y as f32 + 0.5 - horizon).max(0.5);
            let s = height / below;
            let depth = s * focal;
            let d = depth - anchor_depth;
            Transform::new([[s * right[0], 0.0], [s * right[1], 0.0]], [w / 2.0, 0.0])
                .with_offset([d * forward[0] - w / 2.0, d * forward[1]])
        })
        .collect()
}

struct Game {
    framerate_tracker: FrameRateTracker,
    _offscreen_texture: wgpu::Texture,
    offscreen_texture_view: wgpu::TextureView,
    image_renderer: ImageRenderer,
    tile_layer: TileLayer,
    tilemap_pipeline: TilemapPipeline,
    tile_view: TileView,
    time: f32,
    controls: Controls,
    camera: [f32; 2],
    transform_table: TransformTable,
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

            let mut layer = TileLayer::new(&ctx.device, &ctx.queue, &tilemap_pipeline, &desc);

            let mut tiles = Vec::new();
            for i in 0..(map_size[0] * map_size[1]) {
                tiles.push((i % 20) as i32);
            }

            layer.write_all(&ctx.queue, &tiles);
            layer.set_tile_defs(&ctx.queue, 10, &[TileDef::animated(10, 5, 400)]);

            // let address_modes = {
            //     use tile_layer_renderer::{AddressMode, AddressModes, Border};
            //     AddressModes {
            //         horizontal: AddressMode::MirrorMap,
            //         vertical: AddressMode::Repeat,
            //         border: Border::TRANSPARENT,
            //     }
            // };

            // layer.set_address_modes(&ctx.queue, address_modes);
            use tile_layer_renderer::{AddressMode, AddressModes};
            layer.set_address_modes(&ctx.queue, AddressModes::both(AddressMode::Repeat));

            layer
        };

        let tile_view = {
            use tile_layer_renderer::ViewParams;
            let view_size = [VIEW_SIZE[0] as f32, VIEW_SIZE[1] as f32];
            TileView::new(&ctx.device, &tilemap_pipeline, &ViewParams::new(view_size))
        };

        let transform_table = TransformTable::per_row(&ctx.device, &tilemap_pipeline, VIEW_SIZE[1]);
        transform_table.write_transforms(
            &ctx.queue,
            0,
            &slight_perspective_rows(VIEW_SIZE, 1.5, 1.0, 136.0, 0.0),
        );

        Game {
            framerate_tracker: FrameRateTracker::new(120),
            _offscreen_texture,
            offscreen_texture_view,
            image_renderer,
            tilemap_pipeline,
            tile_layer,
            tile_view,
            time: 0.0,
            controls: Default::default(),
            camera: [0.0, 0.0],
            transform_table,
        }
    }

    pub fn report_fps(&self) {
        let fps = self.framerate_tracker.fps().unwrap_or(0.0);
        let avg_ms = self
            .framerate_tracker
            .average_frame_time()
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        let low_1 = self.framerate_tracker.one_percent_low_fps().unwrap_or(0.0);

        println!(
            "Frame {:3} | FPS: {:5.1} | Avg: {:5.2} ms | 1% Low: {:5.1} FPS",
            self.framerate_tracker.total_frames(),
            fps,
            avg_ms,
            low_1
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
                    use KeyCode::{
                        ArrowDown, ArrowLeft, ArrowRight, ArrowUp, ControlLeft, ShiftLeft,
                    };

                    match (state, code) {
                        (Pressed, ShiftLeft) => self.controls.shift = true,
                        (Released, ShiftLeft) => self.controls.shift = false,
                        (Pressed, ControlLeft) => self.controls.ctrl = true,
                        (Released, ControlLeft) => self.controls.ctrl = false,
                        (Pressed, ArrowRight) => self.controls.right = true,
                        (Released, ArrowRight) => self.controls.right = false,
                        (Pressed, ArrowLeft) => self.controls.left = true,
                        (Released, ArrowLeft) => self.controls.left = false,
                        (Pressed, ArrowUp) => self.controls.up = true,
                        (Released, ArrowUp) => self.controls.up = false,
                        (Pressed, ArrowDown) => self.controls.down = true,
                        (Released, ArrowDown) => self.controls.down = false,
                        (Pressed, KeyCode::KeyF) => self.report_fps(),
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
            let multiplier = if self.controls.ctrl { 64.0 } else { multiplier };

            move_vec[0] *= SPEED * ctx.dt * multiplier;
            move_vec[1] *= SPEED * ctx.dt * multiplier;
            move_vec
        };

        self.camera[0] += move_vec[0];
        self.camera[1] += move_vec[1];

        let player = [
            self.camera[0] + VIEW_SIZE[0] as f32 / 2.0,
            self.camera[1] + VIEW_SIZE[1] as f32 / 2.0,
        ];

        self.transform_table.write_transforms(
            &ctx.queue,
            0,
            &slight_perspective_rows(VIEW_SIZE, 1.5, 1.0, 136.0, 0.0),
        );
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
            // self.tilemap_pipeline
            //     .draw(&mut pass, &self.tile_layer, &self.tile_view);
            self.tilemap_pipeline.draw_with_transforms(
                &mut pass,
                &self.tile_layer,
                &self.tile_view,
                &self.transform_table,
            );
        }

        self.image_renderer.render(&mut encoder, view, None);

        let command_buffer = encoder.finish();
        ctx.queue.submit(std::iter::once(command_buffer));

        self.framerate_tracker.tick();
    }
}

fn load_hex_grid() -> Image {
    let bytes = include_bytes!("data/hex-grid-super-small.png");
    Image::load_from_bytes(bytes).unwrap()
}

fn main() {
    let config = Config {
        vsync: false,
        ..Default::default()
    };
    chad::run::<Game>(config).unwrap();
}
