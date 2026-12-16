// Single-layer tilemap renderer.
//
// One fullscreen triangle is drawn. For every pixel the fragment shader works
// out which tile it is in, reads the tile value from an integer "map" texture
// (negative = empty), resolves animation through a tile-definition table, and
// fetches the final texel from the atlas with an exact integer `textureLoad`.
// There is no filtering anywhere, so there is no atlas bleeding and no seams.
//
// Which layer position each pixel reads is normally pixel / zoom + camera. A
// Mode 7 style transform (2x2 matrix around a pivot) is applied to pixel / zoom
// first, and the camera is added to the result: the transform is one for all
// pixels (in the view), or taken from a table per pixel row or per pixel column
// (group 2). A per-pixel table instead holds each pixel's position directly,
// and the camera is added to that.
//
// Positions outside the map are resolved per axis by an address mode (repeat,
// mirror, mirror with mirrored tiles, clamp to the edge tile, or a border that
// is either a repeating tile or a flat color), always in whole tiles.
//
// Bind group 0 holds the layer (map, atlas, tile definitions) and changes only
// when the layer's contents change. Bind group 1 holds the view (viewport,
// camera, zoom, animation clock, opacity), which can change every frame.

struct LayerParams {
    border_color: vec4<f32>, // used when border_kind == 1
    map_size: vec2<u32>,     // map size in tiles
    tile_size: vec2<u32>,    // tile size in atlas / world pixels
    atlas_columns: u32,      // tiles per atlas row
    mode_horizontal: u32,    // MODE_* for columns outside the map
    mode_vertical: u32,      // MODE_* for rows outside the map
    border_kind: u32,        // 0 = border is a tile, 1 = border is a color
    border_tile: i32,        // map cell value used when border_kind == 0
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

// world = matrix * (p - center) + center + offset, matrix = (a, b, c, d)
// row-major. 32 bytes, so it can be stored in an array.
struct TransformEntry {
    matrix: vec4<f32>,
    center: vec2<f32>,
    offset: vec2<f32>,
}

struct ViewParams {
    viewport_size: vec2<f32>, // size of the viewport in framebuffer pixels
    camera: vec2<f32>,        // layer position added after the transform
    zoom: f32,                // screen pixels per world pixel
    time_ms: u32,             // animation clock in milliseconds
    opacity: f32,             // layer opacity, 0..1
    _pad: u32,
    transform: TransformEntry, // used when no table is bound (TABLE_GLOBAL)
}

struct TableParams {
    mode: u32,   // TABLE_*
    width: u32,  // columns (per column) or pixels per row (per pixel)
    height: u32, // rows (per row) or pixel rows (per pixel)
    _pad: u32,
}

struct TileDef {
    first_frame: u32, // atlas index of the first frame
    frame_count: u32, // 1 for static tiles
    frame_ms: u32,    // milliseconds per frame
    _pad: u32,
}

const MODE_REPEAT: u32 = 0u;
const MODE_MIRROR_MAP: u32 = 1u;
const MODE_MIRROR_TILES: u32 = 2u;
const MODE_CLAMP_TO_EDGE: u32 = 3u;
const MODE_CLAMP_TO_BORDER: u32 = 4u;

const TABLE_GLOBAL: u32 = 0u;
const TABLE_PER_ROW: u32 = 1u;
const TABLE_PER_COLUMN: u32 = 2u;
const TABLE_PER_PIXEL: u32 = 3u;

const ID_MASK: u32 = 0xFFFFu;
const FLIP_X: u32 = 0x10000u;
const FLIP_Y: u32 = 0x20000u;
const FLIP_DIAGONAL: u32 = 0x40000u;

@group(0) @binding(0) var<uniform> layer_params: LayerParams;
@group(0) @binding(1) var map_tex: texture_2d<i32>;
@group(0) @binding(2) var atlas_tex: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> tile_defs: array<TileDef>;

@group(1) @binding(0) var<uniform> view_params: ViewParams;

// Group 2: the transform table. Bindings 1 and 2 are the same buffer read as
// two array types; only the one matching `table_params.mode` is used.
@group(2) @binding(0) var<uniform> table_params: TableParams;
@group(2) @binding(1) var<storage, read> transforms: array<TransformEntry>;
@group(2) @binding(2) var<storage, read> positions: array<vec2<f32>>;

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>, // (0,0) top-left, (1,1) bottom-right of the viewport
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VsOut {
    // Fullscreen triangle: uv = (0,0), (2,0), (0,2).
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: VsOut;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn apply_transform(t: TransformEntry, p: vec2<f32>) -> vec2<f32> {
    let d = p - t.center;
    let m = vec2<f32>(t.matrix.x * d.x + t.matrix.y * d.y, t.matrix.z * d.x + t.matrix.w * d.y);
    return m + t.center + t.offset;
}

// The layer position this pixel reads, before address modes.
fn layer_position(screen: vec2<f32>) -> vec2<f32> {
    let mode = table_params.mode;
    if (mode == TABLE_PER_PIXEL) {
        let last = vec2<i32>(i32(table_params.width) - 1, i32(table_params.height) - 1);
        let px = clamp(vec2<i32>(floor(screen)), vec2<i32>(0), last);
        return positions[u32(px.y) * table_params.width + u32(px.x)] + view_params.camera;
    }

    let p = screen / view_params.zoom;
    if (mode == TABLE_PER_ROW) {
        let row = clamp(i32(floor(screen.y)), 0, i32(table_params.height) - 1);
        return apply_transform(transforms[row], p) + view_params.camera;
    }
    if (mode == TABLE_PER_COLUMN) {
        let col = clamp(i32(floor(screen.x)), 0, i32(table_params.width) - 1);
        return apply_transform(transforms[col], p) + view_params.camera;
    }
    return apply_transform(view_params.transform, p) + view_params.camera;
}

struct Axis {
    index: i32,    // tile coordinate inside the map (unless `border`)
    mirrored: bool, // tile pixels must be mirrored along this axis
    border: bool,  // this position shows the border instead of a map tile
}

// Resolves tile coordinate `t` along one axis of a map `size` tiles long.
fn resolve_axis(t: i32, size: i32, mode: u32) -> Axis {
    var a: Axis;
    a.index = t;
    a.mirrored = false;
    a.border = false;

    if (mode == MODE_REPEAT) {
        a.index = ((t % size) + size) % size;
    } else if (mode == MODE_MIRROR_MAP || mode == MODE_MIRROR_TILES) {
        let period = size * 2;
        var m = ((t % period) + period) % period;
        if (m >= size) {
            m = period - 1 - m;
            a.mirrored = (mode == MODE_MIRROR_TILES);
        }
        a.index = m;
    } else if (mode == MODE_CLAMP_TO_EDGE) {
        a.index = clamp(t, 0, size - 1);
    } else {
        // MODE_CLAMP_TO_BORDER
        a.border = (t < 0) || (t >= size);
    }
    return a;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let world = layer_position(in.uv * view_params.viewport_size);
    let tile_size_f = vec2<f32>(layer_params.tile_size);
    let tile_f = floor(world / tile_size_f);

    let map_size = vec2<i32>(layer_params.map_size);
    let tile_xy = vec2<i32>(tile_f);
    let ax = resolve_axis(tile_xy.x, map_size.x, layer_params.mode_horizontal);
    let ay = resolve_axis(tile_xy.y, map_size.y, layer_params.mode_vertical);

    // Pixel inside the tile cell. This uses the unwrapped tile coordinate, so
    // tiles are continuous on the grid even where the map is wrapped.
    let tw = i32(layer_params.tile_size.x);
    let th = i32(layer_params.tile_size.y);
    var local = vec2<i32>(floor(world - tile_f * tile_size_f));
    local = clamp(local, vec2<i32>(0), vec2<i32>(tw - 1, th - 1));

    var raw: i32;
    if (ax.border || ay.border) {
        if (layer_params.border_kind == 1u) {
            let c = layer_params.border_color;
            return vec4<f32>(c.rgb, c.a * view_params.opacity);
        }
        raw = layer_params.border_tile;
    } else {
        raw = textureLoad(map_tex, vec2<i32>(ax.index, ay.index), 0).r;
        // Mirrored map cells mirror the picture too: this is the outermost
        // transform on the image, so it is undone first.
        if (ax.mirrored) { local.x = tw - 1 - local.x; }
        if (ay.mirrored) { local.y = th - 1 - local.y; }
    }
    if (raw < 0) {
        discard; // any negative value is an empty cell
    }
    let bits = u32(raw);
    let id = bits & ID_MASK;

    // Tiled applies diagonal, then horizontal, then vertical flips to the
    // image. To find the source pixel for an output pixel we undo them in the
    // reverse order: vertical, horizontal, diagonal.
    if ((bits & FLIP_Y) != 0u) { local.y = th - 1 - local.y; }
    if ((bits & FLIP_X) != 0u) { local.x = tw - 1 - local.x; }
    if ((bits & FLIP_DIAGONAL) != 0u) { local = vec2<i32>(local.y, local.x); }
    local = clamp(local, vec2<i32>(0), vec2<i32>(tw - 1, th - 1));

    // Animation: frames are consecutive atlas indices.
    let def = tile_defs[id];
    var frame = 0u;
    if (def.frame_count > 1u && def.frame_ms > 0u) {
        frame = (view_params.time_ms / def.frame_ms) % def.frame_count;
    }
    let atlas_index = def.first_frame + frame;
    let col = atlas_index % layer_params.atlas_columns;
    let row = atlas_index / layer_params.atlas_columns;
    let origin = vec2<i32>(i32(col * layer_params.tile_size.x), i32(row * layer_params.tile_size.y));

    let color = textureLoad(atlas_tex, origin + local, 0);
    return vec4<f32>(color.rgb, color.a * view_params.opacity);
}
