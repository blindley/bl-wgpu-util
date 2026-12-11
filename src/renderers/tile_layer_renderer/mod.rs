//! Engine-agnostic single-layer tilemap renderer for wgpu.
//!
//! This module owns no window, surface, device or render loop. You hand it a
//! `wgpu::Device`/`Queue` to create resources, and a `wgpu::RenderPass` to
//! record into. Compose multiple [`TileLayer`]s (parallax, foreground, etc.) by
//! drawing them one after another.
//!
//! # How it works
//!
//! A layer is an `R32Sint` texture with one texel per tile (negative = empty).
//! One fullscreen triangle is drawn; each fragment finds its tile, resolves
//! animation via a tile definition table, and reads the atlas with an exact
//! integer `textureLoad`. Cost scales with pixels covered, not with map size.
//! Editing a tile is a single texel write. Because nothing is filtered, there
//! is no atlas bleeding.
//!
//! To show a layer in 3D, render it to a texture first (create the
//! [`TilemapPipeline`] with that texture's format, and set
//! [`LayerView::viewport_size`] to the texture's size) and use that texture
//! however you like.

mod renderer;
pub mod tile;

pub use renderer::{LayerView, TileLayer, TileLayerDesc, TilemapPipeline, TilemapPipelineDesc};
pub use tile::TileDef;
