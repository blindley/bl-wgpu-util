use bl_wgpu_util::image::Image;

const WIDTH: usize = 512;
const HEIGHT: usize = 512;
const TILE_SIZE: usize = 32;
const COLS: usize = WIDTH / TILE_SIZE; // 16
const ROWS: usize = HEIGHT / TILE_SIZE; // 16

type Rgba = [u8; 4];

/// Deterministic 64-bit PRNG (SplitMix64) so no external crates are needed.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }
}

/// 5x7 bitmap glyphs for hex digits '0'..='9' and 'A'..='F' (top row first, 5 bits per row).
fn hex_glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        _ => [0; 7],
    }
}

fn set_pixel(buf: &mut [Rgba], x: usize, y: usize, rgba: Rgba) {
    if x < WIDTH && y < HEIGHT {
        buf[y * WIDTH + x] = rgba;
    }
}

/// Picks crisp black or white text based on approximate perceptual luminance.
fn contrasting_ink(r: u8, g: u8, b: u8) -> Rgba {
    let luma = 0.299 * (r as f32) + 0.587 * (g as f32) + 0.114 * (b as f32);
    if luma > 140.0 {
        [0, 0, 0, 255]
    } else {
        [255, 255, 255, 255]
    }
}

/// Draws a 2-character hex label centered inside a 32x32 tile using 2x scaling.
fn draw_hex_in_tile(buf: &mut [Rgba], tile_x: usize, tile_y: usize, value: u8, ink: Rgba) {
    let label = format!("{value:02X}");
    let chars: [char; 2] = [
        label.chars().next().unwrap_or('0'),
        label.chars().nth(1).unwrap_or('0'),
    ];

    let scale: usize = 2;
    let glyph_w: usize = 5 * scale; // 10 px
    let glyph_h: usize = 7 * scale; // 14 px
    let gap: usize = 2; // 2 px between digits
    let total_w: usize = glyph_w * 2 + gap; // 22 px

    let origin_x = tile_x * TILE_SIZE + (TILE_SIZE - total_w) / 2;
    let origin_y = tile_y * TILE_SIZE + (TILE_SIZE - glyph_h) / 2;

    for (digit_idx, ch) in chars.iter().enumerate() {
        let glyph = hex_glyph_5x7(*ch);
        let gx0 = origin_x + digit_idx * (glyph_w + gap);

        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                let is_set = (bits & (1 << (4 - col))) != 0;
                if is_set {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            set_pixel(
                                buf,
                                gx0 + col * scale + sx,
                                origin_y + row * scale + sy,
                                ink,
                            );
                        }
                    }
                }
            }
        }
    }
}

pub fn generate_hex_tile_image(seed: u64) -> Image {
    let mut pixels = vec![[0u8; 4]; WIDTH * HEIGHT];
    let mut rng = SplitMix64::new(seed);

    for ty in 0..ROWS {
        for tx in 0..COLS {
            let tile_index = (ty * COLS + tx) as u8; // 0x00 ..= 0xFF
            let r = rng.next_u8();
            let g = rng.next_u8();
            let b = rng.next_u8();
            let fill: Rgba = [r, g, b, 255];

            let px0 = tx * TILE_SIZE;
            let py0 = ty * TILE_SIZE;

            for y in py0..(py0 + TILE_SIZE) {
                for x in px0..(px0 + TILE_SIZE) {
                    set_pixel(&mut pixels, x, y, fill);
                }
            }

            let ink = contrasting_ink(r, g, b);
            draw_hex_in_tile(&mut pixels, tx, ty, tile_index, ink);
        }
    }

    Image {
        width: 512,
        height: 512,
        pixels,
    }
}
