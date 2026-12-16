mod roboto_mono_thin;
mod roboto_thin;

use wgpu::util::DeviceExt;

const TAB_WIDTH_IN_SPACES: usize = 4;

type Glyph = (f32, usize, usize);

fn glyph_advance(glyph: Glyph) -> f32 {
    glyph.0
}

fn glyph_start(glyph: Glyph) -> usize {
    glyph.1
}

fn glyph_end(glyph: Glyph) -> usize {
    glyph.2
}

fn create_vertex_data(text: &str, glyphs: &[Glyph], font_vertices: &[f32]) -> Vec<f32> {
    let mut text_vertices = Vec::new();
    let mut x = 0.0f32;
    let mut line = 0usize;
    let mut width = 0.0f32;

    let space_advance = glyph_advance(glyphs[' ' as usize - 32]);

    for ch in text.chars() {
        const NEWLINE: usize = '\n' as usize;
        const TAB: usize = '\t' as usize;
        const CR: usize = '\r' as usize;
        const SPACE: usize = ' ' as usize;
        const END: usize = 127;
        const FALLBACK_CHAR: usize = '?' as usize;

        let ch = ch as usize;

        match ch {
            NEWLINE => {
                width = width.max(x);
                x = 0.0;
                line += 1;
                continue;
            }
            TAB => {
                x += space_advance * TAB_WIDTH_IN_SPACES as f32;
                continue;
            }
            CR => continue,
            _ => {}
        }

        let has_glyph = (SPACE..END).contains(&ch);

        let key = if has_glyph { ch } else { FALLBACK_CHAR } - SPACE;

        let glyph = glyphs[key];

        let y = line as f32;
        let start = glyph_start(glyph);
        let end = glyph_end(glyph);
        for segment in font_vertices[start..end].chunks_exact(4) {
            let segment = [
                segment[0] + x,
                -segment[1] - y,
                segment[2] + x,
                -segment[3] - y,
            ];
            text_vertices.extend_from_slice(&segment);
        }

        x += glyph_advance(glyph);
    }

    text_vertices
}

fn create_buffer(device: &wgpu::Device, vertices: &[f32]) -> (u32, wgpu::Buffer) {
    let vcount = vertices.len() as u32 / 2;
    let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    (vcount, vbuf)
}

pub fn create_system_text_buffer(device: &wgpu::Device, text: &str) -> (u32, wgpu::Buffer) {
    let vertices = create_vertex_data(text, &roboto_thin::GLYPHS, &roboto_thin::VERTICES);

    create_buffer(device, &vertices)
}

pub fn create_monospace_system_text_buffer(
    device: &wgpu::Device,
    text: &str,
) -> (u32, wgpu::Buffer) {
    let vertices = create_vertex_data(text, &roboto_mono_thin::GLYPHS, &roboto_mono_thin::VERTICES);

    create_buffer(device, &vertices)
}
