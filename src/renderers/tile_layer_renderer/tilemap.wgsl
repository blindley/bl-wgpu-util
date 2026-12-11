// Single-layer tilemap renderer.
//
// One fullscreen triangle is drawn. For every pixel the fragment shader works
// out which tile it is in, reads the tile value from an integer "map" texture
// (negative = empty), resolves animation through a tile-definition table, and
// fetches the final texel from the atlas with an exact integer `textureLoad`.
// There is no filtering anywhere, so there is no atlas bleeding and no seams.

struct Params {
    viewport_size: vec2<f32>, // size of the viewport in framebuffer pixels
    camera: vec2<f32>,        // world pixel at the viewport's top-left corner
    map_size: vec2<u32>,      // map size in tiles
    tile_size: vec2<u32>,     // tile size in atlas / world pixels
    atlas_columns: u32,       // tiles per atlas row
    time_ms: u32,             // animation clock in milliseconds
    zoom: f32,                // screen pixels per world pixel
    opacity: f32,             // layer opacity, 0..1
}

struct TileDef {
    first_frame: u32, // atlas index of the first frame
    frame_count: u32, // 1 for static tiles
    frame_ms: u32,    // milliseconds per frame
    _pad: u32,
}

const ID_MASK: u32 = 0xFFFFu;
const FLIP_X: u32 = 0x10000u;
const FLIP_Y: u32 = 0x20000u;
const FLIP_DIAGONAL: u32 = 0x40000u;

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var map_tex: texture_2d<i32>;
@group(0) @binding(2) var atlas_tex: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> tile_defs: array<TileDef>;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let world = params.camera + (in.uv * params.viewport_size) / params.zoom;
    let tile_size_f = vec2<f32>(params.tile_size);
    let tile_f = floor(world / tile_size_f);

    if (any(tile_f < vec2<f32>(0.0)) || any(tile_f >= vec2<f32>(params.map_size))) {
        discard;
    }

    let raw = textureLoad(map_tex, vec2<i32>(tile_f), 0).r;
    if (raw < 0) {
        discard; // any negative value is an empty cell
    }
    let bits = u32(raw);
    let id = bits & ID_MASK;

    // Pixel inside the tile.
    let tw = i32(params.tile_size.x);
    let th = i32(params.tile_size.y);
    var local = vec2<i32>(floor(world - tile_f * tile_size_f));
    local = clamp(local, vec2<i32>(0), vec2<i32>(tw - 1, th - 1));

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
        frame = (params.time_ms / def.frame_ms) % def.frame_count;
    }
    let atlas_index = def.first_frame + frame;
    let col = atlas_index % params.atlas_columns;
    let row = atlas_index / params.atlas_columns;
    let origin = vec2<i32>(i32(col * params.tile_size.x), i32(row * params.tile_size.y));

    let color = textureLoad(atlas_tex, origin + local, 0);
    return vec4<f32>(color.rgb, color.a * params.opacity);
}
