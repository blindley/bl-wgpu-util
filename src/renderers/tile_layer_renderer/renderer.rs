use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::Viewport;

use super::address::{AddressModes, Border};
use super::tile::{self, TileDef};
use super::transform::{TableUniform, Transform, TransformTable, create_table_bind_group};

const SHADER_SOURCE: &str = include_str!("tile_layer.wgsl");

/// The GPU pipeline shared by every [`TileLayer`] and [`TileView`] that render
/// into the same kind of target.
///
/// Create one per (color format, sample count, depth format) combination.
pub struct TileLayerRenderer {
    pipeline: wgpu::RenderPipeline,
    layer_layout: wgpu::BindGroupLayout,
    view_layout: wgpu::BindGroupLayout,
    pub(super) table_layout: wgpu::BindGroupLayout,
    default_table: wgpu::BindGroup,
}

/// Describes the render target a [`TileLayerRenderer`] draws into.
#[derive(Clone, Debug)]
pub struct TileLayerRendererDescription {
    /// Color format of the render target.
    pub target_format: wgpu::TextureFormat,
    /// MSAA sample count of the render pass (1 for none).
    pub sample_count: u32,
    /// Depth/stencil state, if the render pass has a depth attachment.
    /// The layer is drawn at depth 0.0.
    pub depth_stencil: Option<wgpu::DepthStencilState>,
    /// Blend state. Defaults to straight-alpha blending.
    pub blend: Option<wgpu::BlendState>,
}

impl TileLayerRendererDescription {
    /// Plain color target, no MSAA, no depth, alpha blending.
    pub fn new(target_format: wgpu::TextureFormat) -> Self {
        Self {
            target_format,
            sample_count: 1,
            depth_stencil: None,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
        }
    }
}

impl TileLayerRenderer {
    /// Creates the pipeline for a plain color target.
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        Self::with_desc(device, &TileLayerRendererDescription::new(target_format))
    }

    /// Creates the pipeline with full control over the target description.
    pub fn with_desc(device: &wgpu::Device, desc: &TileLayerRendererDescription) -> Self {
        // Group 0: the layer (data that rarely changes).
        let layer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tile layer bind group layout"),
            entries: &[
                // 0: layer parameters (map size, tile size, atlas columns)
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            std::mem::size_of::<LayerUniform>() as u64
                        ),
                    },
                    count: None,
                },
                // 1: map texture (R32Sint, one texel per tile)
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Sint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // 2: atlas texture (read with textureLoad, never filtered)
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // 3: tile definition table
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<TileDef>() as u64),
                    },
                    count: None,
                },
            ],
        });

        // Group 1: the view (data that can change every frame).
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tile layer view bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(std::mem::size_of::<ViewUniform>() as u64),
                },
                count: None,
            }],
        });

        // Group 2: the transform table (see `TransformTable`).
        let table_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tile layer transform table bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            std::mem::size_of::<TableUniform>() as u64
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<Transform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<[f32; 2]>() as u64),
                    },
                    count: None,
                },
            ],
        });

        // Bound when drawing without a table: global mode, dummy storage.
        let default_storage = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tile layer default transform storage"),
            contents: bytemuck::bytes_of(&Transform::IDENTITY),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let default_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tile layer default transform params"),
            contents: bytemuck::bytes_of(&TableUniform::GLOBAL),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let default_table =
            create_table_bind_group(device, &table_layout, &default_uniform, &default_storage);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tile layer pipeline layout"),
            bind_group_layouts: &[Some(&layer_layout), Some(&view_layout), Some(&table_layout)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tile layer shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tile layer pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: desc.depth_stencil.clone(),
            multisample: wgpu::MultisampleState {
                count: desc.sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: desc.target_format,
                    blend: desc.blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            layer_layout,
            view_layout,
            table_layout,
            default_table,
        }
    }

    /// Records the draw call for `layer` seen through `view` into `pass`.
    ///
    /// The layer covers the pass's current viewport (the whole target unless
    /// you called `set_viewport`). Use `set_scissor_rect` to clip it further.
    /// Every pixel is transformed by the view's single
    /// [`transform`](ViewParams::transform). This sets the pipeline and bind
    /// groups 0 to 2 and leaves everything else in the pass alone.
    pub fn render_with_pass(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        viewport: Option<Viewport>,
        tile_layer: &TileLayer,
        tile_view: &TileView,
        transform_table: Option<&TransformTable>,
    ) {
        let table = match transform_table {
            Some(table) => table.bind_group(),
            None => &self.default_table,
        };
        // self.draw_impl(pass, viewport, layer, view, table);
        pass.set_pipeline(&self.pipeline);
        if let Some(viewport) = viewport {
            if !viewport.area_is_positive() {
                return;
            }

            viewport.apply(pass);
        }

        pass.set_bind_group(0, &tile_layer.bind_group, &[]);
        pass.set_bind_group(1, &tile_view.bind_group, &[]);
        pass.set_bind_group(2, table, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        viewport: Option<Viewport>,
        tile_layer: &TileLayer,
        tile_view: &TileView,
        transform_table: Option<&TransformTable>,
    ) {
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        self.render_with_pass(
            &mut render_pass,
            viewport,
            tile_layer,
            tile_view,
            transform_table,
        );
    }
}

/// Everything needed to create a [`TileLayer`].
pub struct TileLayerDesc<'a> {
    pub label: Option<&'a str>,
    /// Map size in tiles.
    pub map_size: [u32; 2],
    /// Tile size in pixels (in the atlas, and in world space at zoom 1).
    pub tile_size: [u32; 2],
    /// The tile atlas. Any filterable or non-filterable float color format
    /// works (e.g. `Rgba8UnormSrgb`); tiles are packed left to right, top to
    /// bottom with no margin or spacing.
    pub atlas_view: &'a wgpu::TextureView,
    /// Atlas size in pixels.
    pub atlas_size: [u32; 2],
    /// Number of entries in the tile definition table, i.e. valid tile ids are
    /// `0..tile_def_count`. At most 65536. The table starts as the identity
    /// mapping (tile id N shows atlas tile N).
    pub tile_def_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniform {
    border_color: [f32; 4],
    map_size: [u32; 2],
    tile_size: [u32; 2],
    atlas_columns: u32,
    mode_horizontal: u32,
    mode_vertical: u32,
    border_kind: u32,
    border_tile: i32,
    _pad: [u32; 3],
}

impl LayerUniform {
    fn new(
        map_size: [u32; 2],
        tile_size: [u32; 2],
        atlas_columns: u32,
        address_modes: &AddressModes,
    ) -> Self {
        let (border_kind, border_color, border_tile) = match address_modes.border {
            Border::Tile(value) => (0, [0.0; 4], value),
            Border::Color(color) => (1, color, 0),
        };
        Self {
            border_color,
            map_size,
            tile_size,
            atlas_columns,
            mode_horizontal: address_modes.horizontal as u32,
            mode_vertical: address_modes.vertical as u32,
            border_kind,
            border_tile,
            _pad: [0; 3],
        }
    }
}

/// One tile layer: a map of tile values, an atlas, and a tile definition
/// table.
///
/// A layer only changes when you edit tiles, tile definitions, or swap the
/// atlas. How it is seen (camera, zoom, animation clock, opacity) lives in a
/// separate [`TileView`], so drawing never modifies the layer. Draw it with
/// [`TileLayerRenderer::draw`].
pub struct TileLayer {
    map_texture: wgpu::Texture,
    map_view: wgpu::TextureView,
    atlas_view: wgpu::TextureView,
    uniform_buffer: wgpu::Buffer,
    tile_defs_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    map_size: [u32; 2],
    tile_size: [u32; 2],
    atlas_columns: u32,
    address_modes: AddressModes,
    tile_def_count: u32,
}

impl TileLayer {
    /// Creates a layer and clears every cell to [`super::tile::EMPTY`]
    /// (negative values are empty; tile 0 is a real tile).
    ///
    /// # Panics
    /// Panics on zero sizes, a map larger than the device's 2D texture limit,
    /// an atlas narrower than one tile, or `tile_def_count` outside `1..=65536`.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &TileLayerRenderer,
        desc: &TileLayerDesc<'_>,
    ) -> Self {
        let [mw, mh] = desc.map_size;
        let [tw, th] = desc.tile_size;
        let max_dim = device.limits().max_texture_dimension_2d;
        assert!(mw > 0 && mh > 0, "map size must be non-zero");
        assert!(tw > 0 && th > 0, "tile size must be non-zero");
        assert!(
            mw <= max_dim && mh <= max_dim,
            "map size {mw}x{mh} exceeds the device's max 2D texture dimension ({max_dim})"
        );
        assert!(
            (1..=65536).contains(&desc.tile_def_count),
            "tile_def_count must be in 1..=65536"
        );
        let atlas_columns = desc.atlas_size[0] / tw;
        assert!(atlas_columns > 0, "atlas is narrower than one tile");

        let map_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: desc.label,
            size: wgpu::Extent3d {
                width: mw,
                height: mh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Sint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let map_view = map_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let identity: Vec<TileDef> = (0..desc.tile_def_count).map(TileDef::fixed).collect();
        let tile_defs_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: desc.label,
            contents: bytemuck::cast_slice(&identity),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let address_modes = AddressModes::default();
        let uniform =
            LayerUniform::new(desc.map_size, desc.tile_size, atlas_columns, &address_modes);
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: desc.label,
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let atlas_view = desc.atlas_view.clone();
        let bind_group = create_layer_bind_group(
            device,
            &pipeline.layer_layout,
            &uniform_buffer,
            &map_view,
            &atlas_view,
            &tile_defs_buffer,
        );

        let layer = Self {
            map_texture,
            map_view,
            atlas_view,
            uniform_buffer,
            tile_defs_buffer,
            bind_group,
            map_size: desc.map_size,
            tile_size: desc.tile_size,
            atlas_columns,
            address_modes,
            tile_def_count: desc.tile_def_count,
        };
        // Textures start zeroed, which would be tile 0, so clear to empty.
        layer.write_all(queue, &vec![tile::EMPTY; mw as usize * mh as usize]);
        layer
    }

    /// Map size in tiles.
    pub fn map_size(&self) -> [u32; 2] {
        self.map_size
    }

    /// Tile size in pixels.
    pub fn tile_size(&self) -> [u32; 2] {
        self.tile_size
    }

    /// Replaces the atlas, e.g. after a hot reload or when swapping tilesets.
    /// The tile size stays the same; the column count is recomputed.
    pub fn set_atlas(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &TileLayerRenderer,
        atlas_view: &wgpu::TextureView,
        atlas_size: [u32; 2],
    ) {
        let atlas_columns = atlas_size[0] / self.tile_size[0];
        assert!(atlas_columns > 0, "atlas is narrower than one tile");
        self.atlas_columns = atlas_columns;
        self.write_uniform(queue);
        self.atlas_view = atlas_view.clone();
        self.bind_group = create_layer_bind_group(
            device,
            &pipeline.layer_layout,
            &self.uniform_buffer,
            &self.map_view,
            &self.atlas_view,
            &self.tile_defs_buffer,
        );
    }

    /// The current address modes.
    pub fn address_modes(&self) -> AddressModes {
        self.address_modes
    }

    /// Sets what is drawn for positions outside the map. New layers use
    /// [`AddressModes::default`], which draws nothing outside the map.
    ///
    /// A [`Border::Tile`] value is looked up in the tile definition table like
    /// any map cell, so its id must be below `tile_def_count`.
    pub fn set_address_modes(&mut self, queue: &wgpu::Queue, address_modes: AddressModes) {
        self.address_modes = address_modes;
        self.write_uniform(queue);
    }

    fn write_uniform(&self, queue: &wgpu::Queue) {
        let uniform = LayerUniform::new(
            self.map_size,
            self.tile_size,
            self.atlas_columns,
            &self.address_modes,
        );
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    /// Uploads the whole map. `tiles` is row-major, `map_w * map_h` values.
    pub fn write_all(&self, queue: &wgpu::Queue, tiles: &[i32]) {
        self.write_region(queue, [0, 0], self.map_size, tiles);
    }

    /// Uploads a rectangle of tiles. `tiles` is row-major, `size[0] * size[1]`
    /// values, placed with its top-left corner at `origin`.
    ///
    /// # Panics
    /// Panics if the rectangle leaves the map or `tiles` has the wrong length.
    pub fn write_region(
        &self,
        queue: &wgpu::Queue,
        origin: [u32; 2],
        size: [u32; 2],
        tiles: &[i32],
    ) {
        assert!(
            origin[0] + size[0] <= self.map_size[0] && origin[1] + size[1] <= self.map_size[1],
            "tile region exceeds the map"
        );
        assert_eq!(
            tiles.len(),
            size[0] as usize * size[1] as usize,
            "tile slice length does not match the region size"
        );
        if size[0] == 0 || size[1] == 0 {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.map_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: origin[0],
                    y: origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(tiles),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: Some(size[1]),
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
    }

    /// Sets a single cell. Build `tile` with [`super::tile::make`], pass a plain
    /// id, or pass [`super::tile::EMPTY`] (any negative value) to clear it.
    pub fn set_tile(&self, queue: &wgpu::Queue, x: u32, y: u32, tile: i32) {
        self.write_region(queue, [x, y], [1, 1], &[tile]);
    }

    /// Overwrites tile definitions starting at tile id `first_id`.
    /// Use this for animations and to remap tile ids to atlas tiles.
    ///
    /// # Panics
    /// Panics if the range runs past `tile_def_count`.
    pub fn set_tile_defs(&self, queue: &wgpu::Queue, first_id: u32, defs: &[TileDef]) {
        assert!(
            first_id as usize + defs.len() <= self.tile_def_count as usize,
            "tile definitions exceed tile_def_count"
        );
        if defs.is_empty() {
            return;
        }
        let offset = first_id as u64 * std::mem::size_of::<TileDef>() as u64;
        queue.write_buffer(&self.tile_defs_buffer, offset, bytemuck::cast_slice(defs));
    }
}

/// How a layer is seen: viewport size, camera, zoom, animation clock, opacity.
///
/// This is plain data. Upload it to a [`TileView`] with [`TileView::update`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewParams {
    /// Size in pixels of the viewport the layer is drawn into. Must match the
    /// actual viewport (or render target size if you did not set one).
    pub viewport_size: [f32; 2],
    /// Layer position, in pixels, added to every pixel's position after any
    /// transform. With no transform this is the layer position shown at the
    /// top-left of the viewport.
    pub camera: [f32; 2],
    /// Screen pixels per world pixel. Integer values keep pixel art crisp.
    pub zoom: f32,
    /// Animation clock in milliseconds.
    pub time_ms: u32,
    /// Layer opacity, 0.0 to 1.0.
    pub opacity: f32,
    /// The single transform applied to every pixel's (zoomed) screen position
    /// by [`TileLayerRenderer::draw`], before the camera is added. Ignored when
    /// drawing with a [`TransformTable`].
    pub transform: Transform,
}

impl ViewParams {
    /// Camera at the map's top-left, zoom 1, time 0, fully opaque.
    pub fn new(viewport_size: [f32; 2]) -> Self {
        Self {
            viewport_size,
            camera: [0.0, 0.0],
            zoom: 1.0,
            time_ms: 0,
            opacity: 1.0,
            transform: Transform::IDENTITY,
        }
    }

    /// Sets the camera position.
    pub fn with_camera(mut self, camera: [f32; 2]) -> Self {
        self.camera = camera;
        self
    }

    /// Sets the zoom.
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    /// Sets the animation clock.
    pub fn with_time_ms(mut self, time_ms: u32) -> Self {
        self.time_ms = time_ms;
        self
    }

    /// Sets the opacity.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Sets the single transform applied to every pixel.
    pub fn with_transform(mut self, transform: Transform) -> Self {
        self.transform = transform;
        self
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    viewport_size: [f32; 2],
    camera: [f32; 2],
    zoom: f32,
    time_ms: u32,
    opacity: f32,
    _pad: u32,
    transform: Transform,
}

impl From<&ViewParams> for ViewUniform {
    fn from(p: &ViewParams) -> Self {
        Self {
            viewport_size: p.viewport_size,
            camera: p.camera,
            zoom: p.zoom,
            time_ms: p.time_ms,
            opacity: p.opacity,
            _pad: 0,
            transform: p.transform,
        }
    }
}

/// The GPU side of a [`ViewParams`]: a tiny uniform buffer plus its bind group.
///
/// A view is independent of any particular layer. Pass the same view with
/// several layers that should share a camera, give each layer its own view for
/// parallax, or draw one layer through several views (split screen, minimap).
/// Updating a view never touches a [`TileLayer`].
pub struct TileView {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl TileView {
    /// Creates a view with the given initial parameters.
    pub fn new(device: &wgpu::Device, pipeline: &TileLayerRenderer, params: &ViewParams) -> Self {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tile layer view"),
            contents: bytemuck::bytes_of(&ViewUniform::from(params)),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tile layer view bind group"),
            layout: &pipeline.view_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { buffer, bind_group }
    }

    /// Uploads new parameters. Call this before the pass that draws with this
    /// view is submitted, whenever the camera, zoom, clock, etc. change.
    pub fn update(&self, queue: &wgpu::Queue, params: &ViewParams) {
        queue.write_buffer(
            &self.buffer,
            0,
            bytemuck::bytes_of(&ViewUniform::from(params)),
        );
    }
}

fn create_layer_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    map: &wgpu::TextureView,
    atlas: &wgpu::TextureView,
    tile_defs: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("tile layer bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(map),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(atlas),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: tile_defs.as_entire_binding(),
            },
        ],
    })
}
