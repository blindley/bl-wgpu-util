//! Tile value encoding and tile definitions.
//!
//! A map cell is one `i32`:
//!
//! ```text
//! negative     empty cell, nothing is drawn (use EMPTY, i.e. -1)
//! bits  0..16  tile id (0 is a normal tile)
//! bit   16     flip horizontally
//! bit   17     flip vertically
//! bit   18     flip diagonally (swap x/y; meaningful for square tiles)
//! ```
//!
//! The flip bits use the same order as Tiled's flip flags, shifted down, so
//! importing Tiled data is a simple bit shuffle.

use bytemuck::{Pod, Zeroable};

/// Mask for the tile id bits.
pub const ID_MASK: i32 = 0xFFFF;
/// Flip the tile horizontally.
pub const FLIP_X: i32 = 1 << 16;
/// Flip the tile vertically.
pub const FLIP_Y: i32 = 1 << 17;
/// Flip the tile diagonally (swap x and y). Only meaningful for square tiles.
pub const FLIP_DIAGONAL: i32 = 1 << 18;
/// The empty tile. Any negative value is empty; this is the canonical one.
pub const EMPTY: i32 = -1;

/// Builds a map cell value from a tile id and flip flags.
///
/// `flags` may only contain [`FLIP_X`], [`FLIP_Y`] and [`FLIP_DIAGONAL`];
/// any other bits are ignored.
pub const fn make(id: u16, flags: i32) -> i32 {
    id as i32 | (flags & (FLIP_X | FLIP_Y | FLIP_DIAGONAL))
}

/// Returns true if the cell value is empty (negative).
pub const fn is_empty(value: i32) -> bool {
    value < 0
}

/// Maps a tile id to atlas frames. One entry per tile id, uploaded as a table.
///
/// Frames of an animated tile are consecutive atlas indices starting at
/// `first_frame`. Atlas indices count left to right, top to bottom.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct TileDef {
    pub first_frame: u32,
    pub frame_count: u32,
    pub frame_ms: u32,
    _pad: u32,
}

impl TileDef {
    /// A static tile showing atlas tile `atlas_index`.
    pub const fn fixed(atlas_index: u32) -> Self {
        Self {
            first_frame: atlas_index,
            frame_count: 1,
            frame_ms: 1,
            _pad: 0,
        }
    }

    /// An animated tile that cycles through `frame_count` consecutive atlas
    /// tiles starting at `first_frame`, spending `frame_ms` on each.
    pub const fn animated(first_frame: u32, frame_count: u32, frame_ms: u32) -> Self {
        Self {
            first_frame,
            frame_count: if frame_count == 0 { 1 } else { frame_count },
            frame_ms: if frame_ms == 0 { 1 } else { frame_ms },
            _pad: 0,
        }
    }
}
