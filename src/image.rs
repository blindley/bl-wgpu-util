use crate::wgpu;

pub type Pixel = [u8; 4];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Pixel>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0; 4]; (width * height) as usize],
        }
    }

    fn _from_dynamic_image(img: image::DynamicImage) -> anyhow::Result<Self> {
        let img = img.to_rgba8();
        let (width, height) = img.dimensions();
        let raw = img.into_raw();
        let pixels = bytemuck::try_cast_vec::<u8, Pixel>(raw).unwrap();
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn load<P: AsRef<std::path::Path>>(path: P) -> anyhow::Result<Self> {
        let img = image::open(path)?;
        Self::_from_dynamic_image(img)
    }

    pub fn save<P: AsRef<std::path::Path>>(&self, path: P) -> anyhow::Result<()> {
        let raw = bytemuck::try_cast_vec::<Pixel, u8>(self.pixels.clone()).unwrap();
        let img = image::RgbaImage::from_raw(self.width, self.height, raw)
            .ok_or(anyhow::anyhow!("Failed to create image from raw data"))?;
        img.save(path)?;
        Ok(())
    }

    pub fn load_from_bytes<P: AsRef<[u8]>>(bytes: P) -> anyhow::Result<Self> {
        let img = image::load_from_memory(bytes.as_ref())?;
        Self::_from_dynamic_image(img)
    }

    pub fn extract_sub_image(&self, x: u32, y: u32, width: u32, height: u32) -> Self {
        assert!(x + width <= self.width);
        assert!(y + height <= self.height);
        let (x, y, width, height) = (x as usize, y as usize, width as usize, height as usize);
        let mut pixels = Vec::with_capacity(width * height);
        for y in y..y + height {
            let offset = y * self.width as usize + x;
            let range = offset..offset + width;
            pixels.extend_from_slice(&self.pixels[range]);
        }
        Self {
            width: width as u32,
            height: height as u32,
            pixels,
        }
    }

    pub fn blit_sub_image(
        &self,
        src_x: u32,
        src_y: u32,
        src_w: u32,
        src_h: u32,
        target: &mut Image,
        dst_x: u32,
        dst_y: u32,
    ) {
        assert!(src_x + src_w <= self.width);
        assert!(src_y + src_h <= self.height);
        assert!(dst_x + src_w <= target.width);
        assert!(dst_y + src_h <= target.height);
        for y in 0..src_h {
            let src_index = ((src_y + y) * self.width + src_x) as usize;
            let dst_index = ((dst_y + y) * target.width + dst_x) as usize;
            target.pixels[dst_index..dst_index + src_w as usize]
                .copy_from_slice(&self.pixels[src_index..src_index + src_w as usize]);
        }
    }

    pub fn blit(&self, target: &mut Image, dst_x: u32, dst_y: u32) {
        self.blit_sub_image(0, 0, self.width, self.height, target, dst_x, dst_y);
    }

    pub fn blit_to_self(&mut self, src_x: u32, src_y: u32, w: u32, h: u32, dst_x: u32, dst_y: u32) {
        assert!(src_x + w <= self.width);
        assert!(src_y + h <= self.height);
        assert!(dst_x + w <= self.width);
        assert!(dst_y + h <= self.height);

        if w == 0 || h == 0 {
            return;
        }

        let src_offset;
        let dst_offset;
        let stride;
        let overlapping;

        if src_y < dst_y {
            src_offset = ((src_y + h - 1) * self.width + src_x) as usize;
            dst_offset = ((dst_y + h - 1) * self.width + dst_x) as usize;
            stride = -(self.width as isize);
            overlapping = false;
        } else if src_y > dst_y {
            src_offset = (src_y * self.width + src_x) as usize;
            dst_offset = (dst_y * self.width + dst_x) as usize;
            stride = self.width as isize;
            overlapping = false;
        } else {
            src_offset = (src_y * self.width + src_x) as usize;
            dst_offset = (dst_y * self.width + dst_x) as usize;
            stride = self.width as isize;
            overlapping = true;
        }

        unsafe {
            let src_ptr = self.pixels.as_ptr().add(src_offset);
            let dst_ptr = self.pixels.as_mut_ptr().add(dst_offset);
            if overlapping {
                ptr_copy_repeat(src_ptr, stride, dst_ptr, stride, w as usize, h as usize);
            } else {
                ptr_copy_nonoverlapping_repeat(
                    src_ptr, stride, dst_ptr, stride, w as usize, h as usize,
                );
            }
        }
    }

    pub fn create_texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        usage: wgpu::TextureUsages,
    ) -> anyhow::Result<wgpu::Texture> {
        create_texture_from_pixels(device, queue, self.width, self.height, &self.pixels, usage)
    }
}

pub fn create_texture_from_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    pixels: &[Pixel],
    usage: wgpu::TextureUsages,
) -> anyhow::Result<wgpu::Texture> {
    assert_eq!(pixels.len(), (width * height) as usize);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Texture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(pixels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    Ok(texture)
}

pub fn load_texture<P: AsRef<std::path::Path>>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    path: P,
    usage: wgpu::TextureUsages,
) -> anyhow::Result<wgpu::Texture> {
    let img = Image::load(path)?;
    img.create_texture(device, queue, usage)
}

pub fn load_texture_from_bytes<P: AsRef<[u8]>>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bytes: P,
    usage: wgpu::TextureUsages,
) -> anyhow::Result<wgpu::Texture> {
    let img = Image::load_from_bytes(bytes)?;
    img.create_texture(device, queue, usage)
}

unsafe fn ptr_copy_nonoverlapping_repeat<T: Copy>(
    src_ptr: *const T,
    src_stride: isize,
    dst_ptr: *mut T,
    dst_stride: isize,
    copy_len: usize,
    repeat_count: usize,
) {
    for i in 0..repeat_count as isize {
        unsafe {
            let src_ptr = src_ptr.offset(i * src_stride);
            let dst_ptr = dst_ptr.offset(i * dst_stride);
            core::ptr::copy_nonoverlapping(src_ptr, dst_ptr, copy_len);
        }
    }
}

unsafe fn ptr_copy_repeat<T: Copy>(
    src_ptr: *const T,
    src_stride: isize,
    dst_ptr: *mut T,
    dst_stride: isize,
    copy_len: usize,
    repeat_count: usize,
) {
    for i in 0..repeat_count as isize {
        unsafe {
            let src_ptr = src_ptr.offset(i * src_stride);
            let dst_ptr = dst_ptr.offset(i * dst_stride);
            core::ptr::copy(src_ptr, dst_ptr, copy_len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_blit_to_self() {
        let colors = {
            let mut colors = Vec::new();
            for i in 0..16 {
                let c = i as u8 * 4;
                colors.push([c, c + 1, c + 2, c + 3]);
            }
            colors
        };

        let base_image = {
            let mut image = Image::new(4, 4);
            for i in 0..16 {
                image.pixels[i] = colors[i];
            }
            image
        };

        let tl = base_image.extract_sub_image(0, 0, 3, 3);
        let tr = base_image.extract_sub_image(1, 0, 3, 3);
        let bl = base_image.extract_sub_image(0, 1, 3, 3);
        let br = base_image.extract_sub_image(1, 1, 3, 3);

        assert_ne!(tl, tr);
        assert_ne!(tl, bl);
        assert_ne!(tl, br);
        assert_ne!(tr, bl);
        assert_ne!(tr, br);
        assert_ne!(bl, br);

        let mut image = base_image.clone();
        image.blit_to_self(0, 0, 3, 3, 1, 1);
        let sub_image = image.extract_sub_image(1, 1, 3, 3);
        assert_eq!(sub_image, tl);

        let mut image = base_image.clone();
        image.blit_to_self(1, 0, 3, 3, 0, 1);
        let sub_image = image.extract_sub_image(0, 1, 3, 3);
        assert_eq!(sub_image, tr);
    }
}
