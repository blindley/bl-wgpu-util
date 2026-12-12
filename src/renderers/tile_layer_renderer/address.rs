//! Address modes: what is drawn for coordinates outside the map.
//!
//! These work like texture address modes, set separately for the horizontal
//! and vertical axes, except that everything happens in whole tiles.

/// How tile coordinates outside the map are resolved along one axis.
///
/// All modes leave coordinates inside the map alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum AddressMode {
    /// The map repeats.
    Repeat = 0,
    /// The map is mirrored at its edges, but every tile is drawn normally.
    /// The edge row or column appears twice in a row, like a texture's
    /// mirror-repeat mode.
    MirrorMap = 1,
    /// Like [`MirrorMap`](Self::MirrorMap), but the tiles' pixels are mirrored
    /// as well, so the result is a true mirror image of the map.
    MirrorTiles = 2,
    /// The tile on the nearest edge repeats forever (whole tiles, not pixels).
    ClampToEdge = 3,
    /// Outside the map shows [`AddressModes::border`].
    ClampToBorder = 4,
}

/// What [`AddressMode::ClampToBorder`] shows outside the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Border {
    /// A tile that repeats forever on the tile grid. The value is a map cell
    /// value (tile id plus flip flags, see [`crate::tile`]), so it is animated
    /// through the tile definition table like any other tile. A negative value
    /// draws nothing.
    ///
    /// [`crate::tile`]: super::tile
    Tile(i32),
    /// A single flat color (straight alpha), in the same color space the layer
    /// shader outputs: linear if the render target is an sRGB format. It is
    /// multiplied by the view's opacity.
    Color([f32; 4]),
}

impl Border {
    /// Draws nothing.
    pub const TRANSPARENT: Border = Border::Color([0.0, 0.0, 0.0, 0.0]);
}

/// Address modes for a layer: one per axis, plus the border they share.
///
/// As with texture sampling, a position that is outside the map along an axis
/// set to [`AddressMode::ClampToBorder`] shows the border, whatever the other
/// axis is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AddressModes {
    /// Mode for tile columns outside the map (left and right of it).
    pub horizontal: AddressMode,
    /// Mode for tile rows outside the map (above and below it).
    pub vertical: AddressMode,
    /// Used wherever an axis is [`AddressMode::ClampToBorder`].
    pub border: Border,
}

impl AddressModes {
    /// Separate horizontal and vertical modes, with a transparent border.
    pub const fn new(horizontal: AddressMode, vertical: AddressMode) -> Self {
        Self {
            horizontal,
            vertical,
            border: Border::TRANSPARENT,
        }
    }

    /// The same mode on both axes, with a transparent border.
    pub const fn both(mode: AddressMode) -> Self {
        Self::new(mode, mode)
    }

    /// Sets the border.
    pub const fn with_border(mut self, border: Border) -> Self {
        self.border = border;
        self
    }
}

impl Default for AddressModes {
    /// Nothing is drawn outside the map.
    fn default() -> Self {
        Self::both(AddressMode::ClampToBorder)
    }
}
