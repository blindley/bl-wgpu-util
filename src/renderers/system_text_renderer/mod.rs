mod fonts;

use crate::Viewport;
use crate::wgpu;

use super::basic_renderer::{BasicRenderer, BasicRendererDescriptor};
use super::basic_renderer::{BasicUniform, BasicVertex, UniformTransformRgba, Vertex2d};

macro_rules! renderer_name {
    () => {
        "System Text Renderer"
    };
}
macro_rules! make_label {
    ($object:expr) => {
        concat!(renderer_name!(), " : ", $object)
    };
}

pub struct SystemTextBuffer {
    buffer: wgpu::Buffer,
    range: std::ops::Range<u32>,
}

pub struct SystemTextRenderer {
    basic_renderer: BasicRenderer,
    position: glam::Vec2,
    scale: glam::Vec2,
    color: glam::Vec4,
}

impl SystemTextRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: &wgpu::TextureFormat,
    ) -> anyhow::Result<Self> {
        let desc = BasicRendererDescriptor {
            vertex_format: Vertex2d::format(),
            topology: Some(wgpu::PrimitiveTopology::LineList),
            uniform_buffer: Some(UniformTransformRgba::descriptor()),
            ..Default::default()
        };

        let basic_renderer = BasicRenderer::new(
            Some(make_label!("BasicRenderer - System Text").to_string()),
            device,
            queue,
            format,
            &desc,
        );

        let position = glam::vec2(0.0, 0.0);
        let scale = glam::vec2(1.0, 1.0);
        let color = glam::vec4(1.0, 1.0, 1.0, 1.0);

        let mut this = Self {
            basic_renderer,
            position,
            scale,
            color,
        };

        this.update_uniforms();

        Ok(this)
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        viewport: Option<Viewport>,
        text_buffer: &SystemTextBuffer,
    ) {
        self.basic_renderer.render_buffer_range(
            encoder,
            view,
            None,
            viewport,
            &text_buffer.buffer,
            text_buffer.range.clone(),
        );
    }

    pub fn set_position_scale_color(
        &mut self,
        position: glam::Vec2,
        scale: glam::Vec2,
        color: glam::Vec4,
    ) {
        self.position = position;
        self.scale = scale;
        self.color = color;

        self.update_uniforms();
    }

    pub fn set_position(&mut self, position: glam::Vec2) {
        self.position = position;
        self.update_uniforms();
    }

    pub fn set_scale(&mut self, scale: glam::Vec2) {
        self.scale = scale;
        self.update_uniforms();
    }

    pub fn set_color(&mut self, color: glam::Vec4) {
        self.color = color;
        self.update_uniforms();
    }

    pub fn align_to_viewport(
        &mut self,
        viewport_size: glam::Vec2,
        pixel_position: glam::Vec2,
        pixel_scale: glam::Vec2,
    ) {
        self.position =
            (2.0 * pixel_position / viewport_size) * glam::vec2(1.0, -1.0) + glam::vec2(-1.0, 1.0);
        self.scale = 2.0 * pixel_scale / viewport_size;
        self.update_uniforms();
    }

    fn update_uniforms(&mut self) {
        let transform_matrix = {
            let scale = self.scale.extend(1.0);
            let translation = self.position.extend(0.0);
            let rotation = glam::Quat::IDENTITY;
            glam::Mat4::from_scale_rotation_translation(scale, rotation, translation)
        };

        let uniforms = UniformTransformRgba {
            transform_matrix,
            color: self.color,
        };

        self.basic_renderer.update_uniforms(&uniforms);
    }

    pub fn create_text_buffer(&self, device: &wgpu::Device, text: &str) -> SystemTextBuffer {
        let (vcount, buffer) = fonts::create_system_text_buffer(device, text);
        let range = 0..vcount;
        SystemTextBuffer { buffer, range }
    }

    pub fn create_monospace_text_buffer(
        &self,
        device: &wgpu::Device,
        text: &str,
    ) -> SystemTextBuffer {
        let (vcount, buffer) = fonts::create_monospace_system_text_buffer(device, text);
        let range = 0..vcount;
        SystemTextBuffer { buffer, range }
    }
}
