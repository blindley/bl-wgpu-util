use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use super::tile::{self, TileDef};

const SHADER_SOURCE: &str = include_str!("tilemap.wgsl");

/// The GPU pipeline shared by every [`TileLayer`] that renders into the same
/// kind of target.
///
/// Create one per (color format, sample count, depth format) combination.
pub struct TilemapPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
}

/// Describes the render target a [`TilemapPipeline`] draws into.
#[derive(Clone, Debug)]
pub struct TilemapPipelineDesc {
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

impl TilemapPipelineDesc {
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

impl TilemapPipeline {
    /// Creates the pipeline for a plain color target.
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        Self::with_desc(device, &TilemapPipelineDesc::new(target_format))
    }

    /// Creates the pipeline with full control over the target description.
    pub fn with_desc(device: &wgpu::Device, desc: &TilemapPipelineDesc) -> Self {
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tilemap bind group layout"),
            entries: &[
                // 0: layer parameters
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<Params>() as u64),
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

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tilemap pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tilemap shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tilemap pipeline"),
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
            bind_group_layout,
        }
    }

    /// Records the draw call for `layer` into `pass`.
    ///
    /// The layer covers the pass's current viewport (the whole target unless
    /// you called `set_viewport`). Use `set_scissor_rect` to clip it further.
    /// This sets the pipeline and bind group 0 and leaves everything else in
    /// the pass alone.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, layer: &TileLayer) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &layer.bind_group, &[]);
        pass.draw(0..3, 0..1);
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

/// Per-frame view state for a layer.
#[derive(Clone, Copy, Debug)]
pub struct LayerView {
    /// Size in pixels of the viewport the layer is drawn into. Must match the
    /// actual viewport (or render target size if you did not set one).
    pub viewport_size: [f32; 2],
    /// World position, in pixels, shown at the top-left of the viewport.
    pub camera: [f32; 2],
    /// Screen pixels per world pixel. Integer values keep pixel art crisp.
    pub zoom: f32,
    /// Animation clock in milliseconds.
    pub time_ms: u32,
    /// Layer opacity, 0.0 to 1.0.
    pub opacity: f32,
}

impl LayerView {
    pub fn new(viewport_size: [f32; 2]) -> Self {
        Self {
            viewport_size,
            camera: [0.0, 0.0],
            zoom: 1.0,
            time_ms: 0,
            opacity: 1.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    viewport_size: [f32; 2],
    camera: [f32; 2],
    map_size: [u32; 2],
    tile_size: [u32; 2],
    atlas_columns: u32,
    time_ms: u32,
    zoom: f32,
    opacity: f32,
}

/// One tile layer: a map of tile values, an atlas, and a tile definition
/// table. Draw it with [`TilemapPipeline::draw`].
pub struct TileLayer {
    map_texture: wgpu::Texture,
    map_view: wgpu::TextureView,
    atlas_view: wgpu::TextureView,
    params_buffer: wgpu::Buffer,
    tile_defs_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    map_size: [u32; 2],
    tile_size: [u32; 2],
    atlas_columns: u32,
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
        pipeline: &TilemapPipeline,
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

        let params = Params {
            viewport_size: [1.0, 1.0],
            camera: [0.0, 0.0],
            map_size: desc.map_size,
            tile_size: desc.tile_size,
            atlas_columns,
            time_ms: 0,
            zoom: 1.0,
            opacity: 1.0,
        };
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: desc.label,
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let atlas_view = desc.atlas_view.clone();
        let bind_group = create_bind_group(
            device,
            &pipeline.bind_group_layout,
            &params_buffer,
            &map_view,
            &atlas_view,
            &tile_defs_buffer,
        );

        let layer = Self {
            map_texture,
            map_view,
            atlas_view,
            params_buffer,
            tile_defs_buffer,
            bind_group,
            map_size: desc.map_size,
            tile_size: desc.tile_size,
            atlas_columns,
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
        pipeline: &TilemapPipeline,
        atlas_view: &wgpu::TextureView,
        atlas_size: [u32; 2],
    ) {
        let columns = atlas_size[0] / self.tile_size[0];
        assert!(columns > 0, "atlas is narrower than one tile");
        self.atlas_columns = columns;
        self.atlas_view = atlas_view.clone();
        self.bind_group = create_bind_group(
            device,
            &pipeline.bind_group_layout,
            &self.params_buffer,
            &self.map_view,
            &self.atlas_view,
            &self.tile_defs_buffer,
        );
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

    /// Updates camera, zoom, animation clock and opacity. Call this before
    /// recording the draw, at least once and again whenever anything changes.
    pub fn set_view(&self, queue: &wgpu::Queue, view: &LayerView) {
        let params = Params {
            viewport_size: view.viewport_size,
            camera: view.camera,
            map_size: self.map_size,
            tile_size: self.tile_size,
            atlas_columns: self.atlas_columns,
            time_ms: view.time_ms,
            zoom: view.zoom,
            opacity: view.opacity,
        };
        queue.write_buffer(&self.params_buffer, 0, bytemuck::bytes_of(&params));
    }
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    params: &wgpu::Buffer,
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
                resource: params.as_entire_binding(),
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

