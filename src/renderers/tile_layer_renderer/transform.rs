//! Mode 7 style transforms: one for all pixels, or one per pixel row, per pixel
//! column, or per pixel.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use super::renderer::TileLayerRenderer;

/// A 2x2 matrix with a pivot, like the SNES Mode 7 registers A, B, C, D and
/// CX, CY, plus an extra offset.
///
/// It maps a pixel's screen position to the layer position it reads:
///
/// ```text
/// p      = screen_pixel / zoom
/// world  = matrix * (p - center) + center + offset + camera
/// ```
///
/// The view's `camera` is added last, in layer space, so it moves around the
/// map the same way whatever the transform is doing. `center` is in the same
/// space as `p` (viewport pixels divided by zoom), so pivot around the middle
/// of the screen with `[width / 2, height / 2]` at zoom 1.
///
/// Note that this is an inverse mapping: it says where each screen pixel reads
/// from the layer, so to show the image rotated by an angle you give it the
/// matrix for the opposite rotation.
///
/// This matches the SNES Mode 7 registers, with one difference: the SNES
/// scroll registers HOFS/VOFS sit inside the matrix, while the camera here is
/// added after it. To reproduce a SNES scroll, put `matrix * scroll` in
/// `offset` instead of using the camera.
///
/// The matrix is row-major: `[[a, b], [c, d]]` gives
/// `x' = a*x + b*y`, `y' = c*x + d*y`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Transform {
    /// Row-major 2x2 matrix `[[a, b], [c, d]]`.
    pub matrix: [[f32; 2]; 2],
    /// Pivot the matrix acts around, in layer pixels.
    pub center: [f32; 2],
    /// Added to the result, in layer pixels.
    pub offset: [f32; 2],
}

impl Transform {
    /// Leaves positions unchanged.
    pub const IDENTITY: Transform = Transform {
        matrix: [[1.0, 0.0], [0.0, 1.0]],
        center: [0.0, 0.0],
        offset: [0.0, 0.0],
    };

    /// A matrix acting around `center`, with no extra offset.
    pub const fn new(matrix: [[f32; 2]; 2], center: [f32; 2]) -> Self {
        Self {
            matrix,
            center,
            offset: [0.0, 0.0],
        }
    }

    /// A rotation by `radians` around `center`. Because transforms map screen
    /// positions to layer positions, a positive angle rotates the picture the
    /// opposite way.
    pub fn rotation(radians: f32, center: [f32; 2]) -> Self {
        let (s, c) = radians.sin_cos();
        Self::new([[c, -s], [s, c]], center)
    }

    /// A scale around `center`. Factors above 1 sample farther apart, which
    /// shrinks the picture.
    pub const fn scaling(scale: [f32; 2], center: [f32; 2]) -> Self {
        Self::new([[scale[0], 0.0], [0.0, scale[1]]], center)
    }

    /// Sets the extra offset.
    pub const fn with_offset(mut self, offset: [f32; 2]) -> Self {
        self.offset = offset;
        self
    }
}

/// Where a [`TransformTable`] gets its transforms from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformMode {
    /// One [`Transform`] per pixel row of the viewport.
    PerRow,
    /// One [`Transform`] per pixel column of the viewport.
    PerColumn,
    /// One final layer position (`[f32; 2]`) per pixel of the viewport.
    PerPixel,
}

// Values must match the TABLE_* constants in the shader.
const MODE_ROW: u32 = 1;
const MODE_COLUMN: u32 = 2;
const MODE_PIXEL: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct TableUniform {
    mode: u32,
    width: u32,
    height: u32,
    _pad: u32,
}

impl TableUniform {
    /// No table: the view's single transform applies to every pixel.
    pub(super) const GLOBAL: TableUniform = TableUniform {
        mode: 0,
        width: 0,
        height: 0,
        _pad: 0,
    };
}

pub(super) fn create_table_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    storage: &wgpu::Buffer,
) -> wgpu::BindGroup {
    // The same buffer is bound as both array types; the shader only reads the
    // one that matches the mode, and read-only aliasing is allowed.
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("tilemap transform table bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: storage.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: storage.as_entire_binding(),
            },
        ],
    })
}

/// A table of transforms (or final positions) in a GPU storage buffer, indexed
/// by the pixel being drawn.
///
/// Draw with it using [`TilemapPipeline::draw_with_transforms`]. Its size must
/// cover the viewport you draw into: one entry per row, per column, or per
/// pixel (indices past the end clamp to the last entry).
///
/// Data stays on the GPU between frames, so upload only when something
/// changes. The buffer is created with `STORAGE | COPY_DST`; get it with
/// [`buffer`](Self::buffer) to fill it from a compute shader instead of the
/// CPU. Its contents are tightly packed [`Transform`] values (32 bytes each)
/// for the row and column modes, and `vec2<f32>` layer positions in row-major
/// pixel order for the per-pixel mode.
///
/// In the row and column modes the view's zoom applies before the table's
/// transform, which replaces the view's own `transform`, and the view's camera
/// is added afterwards. In the per-pixel mode the table holds the layer
/// position each pixel reads when the camera is at the origin, and the camera
/// is added to it. The view's zoom and `transform` are ignored there, so bake
/// any zoom into the table.
pub struct TransformTable {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    mode: TransformMode,
    width: u32,
    height: u32,
}

impl TransformTable {
    /// A table with one transform per pixel row, all [`Transform::IDENTITY`].
    ///
    /// # Panics
    /// Panics if `rows` is zero or the table exceeds the device's storage
    /// buffer binding size limit.
    pub fn per_row(device: &wgpu::Device, pipeline: &TileLayerRenderer, rows: u32) -> Self {
        assert!(rows > 0, "table must have at least one row");
        let entries = vec![Transform::IDENTITY; rows as usize];
        Self::create(
            device,
            pipeline,
            TransformMode::PerRow,
            0,
            rows,
            bytemuck::cast_slice(&entries),
        )
    }

    /// A table with one transform per pixel column, all [`Transform::IDENTITY`].
    ///
    /// # Panics
    /// Panics if `columns` is zero or the table exceeds the device's storage
    /// buffer binding size limit.
    pub fn per_column(device: &wgpu::Device, pipeline: &TileLayerRenderer, columns: u32) -> Self {
        assert!(columns > 0, "table must have at least one column");
        let entries = vec![Transform::IDENTITY; columns as usize];
        Self::create(
            device,
            pipeline,
            TransformMode::PerColumn,
            columns,
            0,
            bytemuck::cast_slice(&entries),
        )
    }

    /// A table with one final layer position per pixel of a `size` viewport.
    /// It starts as the identity mapping: pixel `(x, y)` reads layer position
    /// `(x + 0.5, y + 0.5)`, the pixel's center.
    ///
    /// # Panics
    /// Panics on a zero size or if the table exceeds the device's storage
    /// buffer binding size limit.
    pub fn per_pixel(device: &wgpu::Device, pipeline: &TileLayerRenderer, size: [u32; 2]) -> Self {
        let [w, h] = size;
        assert!(w > 0 && h > 0, "table size must be non-zero");
        let mut positions = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h {
            for x in 0..w {
                positions.push([x as f32 + 0.5, y as f32 + 0.5]);
            }
        }
        Self::create(
            device,
            pipeline,
            TransformMode::PerPixel,
            w,
            h,
            bytemuck::cast_slice(&positions),
        )
    }

    fn create(
        device: &wgpu::Device,
        pipeline: &TileLayerRenderer,
        mode: TransformMode,
        width: u32,
        height: u32,
        contents: &[u8],
    ) -> Self {
        let max = device.limits().max_storage_buffer_binding_size as u64;
        assert!(
            contents.len() as u64 <= max,
            "transform table needs {} bytes, over the device's storage buffer binding limit ({max})",
            contents.len()
        );

        // Both array views of the buffer must have room for one element.
        let mut padded;
        let contents = if contents.len() < std::mem::size_of::<Transform>() {
            padded = contents.to_vec();
            padded.resize(std::mem::size_of::<Transform>(), 0);
            &padded[..]
        } else {
            contents
        };

        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tilemap transform table"),
            contents,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let uniform = TableUniform {
            mode: match mode {
                TransformMode::PerRow => MODE_ROW,
                TransformMode::PerColumn => MODE_COLUMN,
                TransformMode::PerPixel => MODE_PIXEL,
            },
            width,
            height,
            _pad: 0,
        };
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tilemap transform table params"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group =
            create_table_bind_group(device, &pipeline.table_layout, &uniform_buffer, &buffer);

        Self {
            buffer,
            bind_group,
            mode,
            width,
            height,
        }
    }

    pub(super) fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }

    /// Which kind of table this is.
    pub fn mode(&self) -> TransformMode {
        self.mode
    }

    /// Number of entries: rows, columns, or pixels.
    pub fn len(&self) -> usize {
        match self.mode {
            TransformMode::PerRow => self.height as usize,
            TransformMode::PerColumn => self.width as usize,
            TransformMode::PerPixel => self.width as usize * self.height as usize,
        }
    }

    /// The storage buffer, for filling from a compute shader. See the type
    /// documentation for the layout.
    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    /// Uploads transforms starting at row (or column) `first`.
    ///
    /// # Panics
    /// Panics on a per-pixel table or if the range runs past the end.
    pub fn write_transforms(&self, queue: &wgpu::Queue, first: u32, transforms: &[Transform]) {
        assert!(
            self.mode != TransformMode::PerPixel,
            "a per-pixel table holds positions, use write_positions"
        );
        assert!(
            first as usize + transforms.len() <= self.len(),
            "transforms exceed the table"
        );
        if transforms.is_empty() {
            return;
        }
        let offset = first as u64 * std::mem::size_of::<Transform>() as u64;
        queue.write_buffer(&self.buffer, offset, bytemuck::cast_slice(transforms));
    }

    /// Uploads layer positions starting at pixel index `first`, where the
    /// index is `y * width + x`. Positions are in layer pixels, sampled at the
    /// pixel's center.
    ///
    /// # Panics
    /// Panics on a row or column table or if the range runs past the end.
    pub fn write_positions(&self, queue: &wgpu::Queue, first: u32, positions: &[[f32; 2]]) {
        assert!(
            self.mode == TransformMode::PerPixel,
            "only a per-pixel table holds positions, use write_transforms"
        );
        assert!(
            first as usize + positions.len() <= self.len(),
            "positions exceed the table"
        );
        if positions.is_empty() {
            return;
        }
        let offset = first as u64 * std::mem::size_of::<[f32; 2]>() as u64;
        queue.write_buffer(&self.buffer, offset, bytemuck::cast_slice(positions));
    }
}
