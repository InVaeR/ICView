use std::{collections::HashMap, sync::Arc};

use eframe::egui;
use egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};
use wgpu::util::DeviceExt;

use crate::model::DecodedImage;

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct ImageUniforms {
    pub first_size: [f32; 2],
    pub second_size: [f32; 2],
    pub viewport_size: [f32; 2],
    pub pan: [f32; 2],
    pub scale: f32,
    pub second_scale: f32,
    pub filter: u32,
    pub mode: u32,
    pub divider: f32,
    pub opacity: f32,
    pub padding: [f32; 2],
}

pub struct ImageCallback {
    first: Arc<DecodedImage>,
    second: Arc<DecodedImage>,
    uniforms: ImageUniforms,
}

impl ImageCallback {
    pub fn new(
        first: Arc<DecodedImage>,
        second: Option<Arc<DecodedImage>>,
        uniforms: ImageUniforms,
    ) -> Self {
        let second = second.unwrap_or_else(|| Arc::clone(&first));
        Self {
            first,
            second,
            uniforms,
        }
    }
}

struct GpuImage {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

struct GpuDraw {
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct ImageResources {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    nearest_sampler: wgpu::Sampler,
    linear_sampler: wgpu::Sampler,
    images: HashMap<u64, GpuImage>,
    draws: HashMap<(u64, u64), GpuDraw>,
}

impl ImageResources {
    pub fn new(render_state: &RenderState) {
        let device = &render_state.device;
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ICView image bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ICView nearest sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ICView linear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ICView image shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("image.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ICView image pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ICView image pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: render_state.target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let resources = Self {
            pipeline,
            bind_group_layout,
            nearest_sampler,
            linear_sampler,
            images: HashMap::new(),
            draws: HashMap::new(),
        };
        render_state
            .renderer
            .write()
            .callback_resources
            .insert(resources);
    }

    pub fn clear(render_state: &RenderState) {
        if let Some(resources) = render_state
            .renderer
            .write()
            .callback_resources
            .get_mut::<Self>()
        {
            resources.images.clear();
            resources.draws.clear();
        }
    }

    fn ensure_image(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, image: &DecodedImage) {
        if self.images.contains_key(&image.id) {
            return;
        }
        let size = wgpu::Extent3d {
            width: image.width.max(1),
            height: image.height.max(1),
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ICView decoded image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &image.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * image.width.max(1)),
                rows_per_image: Some(image.height.max(1)),
            },
            size,
        );
        let view = texture.create_view(&Default::default());
        self.images.insert(
            image.id,
            GpuImage {
                _texture: texture,
                view,
            },
        );
    }

    fn prepare_draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        first: &DecodedImage,
        second: &DecodedImage,
        uniforms: &ImageUniforms,
    ) {
        self.ensure_image(device, queue, first);
        self.ensure_image(device, queue, second);
        let key = (first.id, second.id);
        if !self.draws.contains_key(&key) {
            let first_image = &self.images[&first.id];
            let second_image = &self.images[&second.id];
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ICView image uniforms"),
                contents: bytemuck::bytes_of(uniforms),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ICView image bind group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&first_image.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&second_image.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.nearest_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                ],
            });
            self.draws.insert(
                key,
                GpuDraw {
                    uniforms: buffer,
                    bind_group,
                },
            );
        }
        queue.write_buffer(
            &self.draws[&key].uniforms,
            0,
            bytemuck::bytes_of(uniforms),
        );
    }
}

impl CallbackTrait for ImageCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(resources) = callback_resources.get_mut::<ImageResources>() {
            resources.prepare_draw(device, queue, &self.first, &self.second, &self.uniforms);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(resources) = callback_resources.get::<ImageResources>() else {
            return;
        };
        let Some(draw) = resources.draws.get(&(self.first.id, self.second.id)) else {
            return;
        };
        render_pass.set_pipeline(&resources.pipeline);
        render_pass.set_bind_group(0, &draw.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}
