//! Engine-agnostic single-layer tilemap renderer for wgpu.
//!
//! This module owns no window, surface, device or render loop. You hand it a
//! `wgpu::Device`/`Queue` to create resources, and a `wgpu::RenderPass` to
//! record into. Compose multiple [`TileLayer`]s (parallax, foreground, etc.) by
//! drawing them one after another.
//!
//! # How it works
//!
//! A [`TileLayer`] is an `R32Sint` texture with one texel per tile (negative =
//! empty), plus an atlas and a tile definition table. It only changes when you
//! edit tiles or swap the atlas. How it is seen (viewport size, camera, zoom,
//! animation clock, opacity) lives in a separate [`TileView`], updated from a
//! plain [`ViewParams`] value. Drawing takes both:
//! `pipeline.draw(pass, &layer, &view)`.
//!
//! One fullscreen triangle is drawn; each fragment finds its tile, resolves
//! animation via the tile definition table, and reads the atlas with an exact
//! integer `textureLoad`. Cost scales with pixels covered, not with map size.
//! Editing a tile is a single texel write. Because nothing is filtered, there
//! is no atlas bleeding.
//!
//! Positions outside the map are resolved by [`AddressModes`], set separately
//! for the horizontal and vertical axes and always in whole tiles: repeat,
//! mirror (tiles drawn normally), mirror with the tiles mirrored too, clamp to
//! the edge tile, or clamp to a border that is a repeating tile or a flat
//! color. By default nothing is drawn outside the map.
//!
//! A view is independent of any particular layer, so you can share one view
//! between layers that move together, give each layer its own view for
//! parallax, or draw one layer through several views (split screen, minimap).
//!
//! To show a layer in 3D, render it to a texture first (create the
//! [`TilemapPipeline`] with that texture's format, and set
//! [`ViewParams::viewport_size`] to the texture's size) and use that texture
//! however you like.
//!
//! # Example
//!
//! ```ignore
//! use self::{
//!     tile, TileDef, TileLayer, TileLayerDesc, TileView, TilemapPipeline, ViewParams,
//! };
//!
//! fn setup(
//!     device: &wgpu::Device,
//!     queue: &wgpu::Queue,
//!     surface_format: wgpu::TextureFormat,
//!     atlas_view: &wgpu::TextureView, // e.g. a 256x256 Rgba8UnormSrgb atlas of 16x16 tiles
//!     viewport_size: [f32; 2],
//! ) -> (TilemapPipeline, TileLayer, TileView) {
//!     let pipeline = TilemapPipeline::new(device, surface_format);
//!     let layer = TileLayer::new(
//!         device,
//!         queue,
//!         &pipeline,
//!         &TileLayerDesc {
//!             label: Some("ground"),
//!             map_size: [64, 64],
//!             tile_size: [16, 16],
//!             atlas_view,
//!             atlas_size: [256, 256],
//!             tile_def_count: 256,
//!         },
//!     );
//!
//!     // Fill the map (row-major, negative = empty, so tile 0 is a real tile).
//!     let tiles = vec![1i32; 64 * 64];
//!     layer.write_all(queue, &tiles);
//!
//!     // Tile id 5 animates through atlas tiles 20..24, 150 ms per frame.
//!     layer.set_tile_defs(queue, 5, &[TileDef::animated(20, 4, 150)]);
//!
//!     // A flipped tile, and a cleared one.
//!     layer.set_tile(queue, 3, 4, tile::make(2, tile::FLIP_X));
//!     layer.set_tile(queue, 5, 5, tile::EMPTY);
//!
//!     let view = TileView::new(device, &pipeline, &ViewParams::new(viewport_size));
//!     (pipeline, layer, view)
//! }
//!
//! fn frame(
//!     queue: &wgpu::Queue,
//!     pass: &mut wgpu::RenderPass<'_>,
//!     pipeline: &TilemapPipeline,
//!     layer: &TileLayer,
//!     view: &TileView,
//!     viewport_size: [f32; 2],
//!     time_ms: u32,
//! ) {
//!     // Only the view changes per frame; the layer is untouched.
//!     let params = ViewParams::new(viewport_size)
//!         .with_camera([100.0, 50.0])
//!         .with_zoom(2.0)
//!         .with_time_ms(time_ms);
//!     view.update(queue, &params); // before the pass is submitted
//!     pipeline.draw(pass, layer, view);
//! }
//! ```

//! # Address modes
//!
//! ```ignore
//! use self::{AddressMode, AddressModes, Border};
//!
//! fn address(queue: &wgpu::Queue, layer: &mut TileLayer) {
//!     // Wrap sideways, mirror (with mirrored tiles) vertically.
//!     layer.set_address_modes(
//!         queue,
//!         AddressModes::new(AddressMode::Repeat, AddressMode::MirrorTiles),
//!     );
//!
//!     // The outermost tiles repeat forever.
//!     layer.set_address_modes(queue, AddressModes::both(AddressMode::ClampToEdge));
//!
//!     // Tile 7 fills everything outside the map...
//!     layer.set_address_modes(
//!         queue,
//!         AddressModes::both(AddressMode::ClampToBorder).with_border(Border::Tile(7)),
//!     );
//!
//!     // ...or a flat color does.
//!     layer.set_address_modes(
//!         queue,
//!         AddressModes::both(AddressMode::ClampToBorder)
//!             .with_border(Border::Color([0.1, 0.1, 0.2, 1.0])),
//!     );
//! }
//! ```

mod address;
mod renderer;
pub mod tile;

pub use address::{AddressMode, AddressModes, Border};
pub use renderer::{
    TileLayer, TileLayerDesc, TileView, TilemapPipeline, TilemapPipelineDesc, ViewParams,
};
pub use tile::TileDef;
