//! Real-time GPU Video Super-Resolution pipeline running natively on `egui-wgpu` (Vulkan/DX12/Metal).
//!
//! Uses open-source WGSL kernels (AMD FidelityFX CAS, AMD FidelityFX FSR 1.0 EASU+RCAS,
//! and Anime4K gradient line-thinning + directional edge reconstruction) with ZERO CPU
//! post-processing cost and seamless multi-viewport support.

use std::borrow::Cow;
use std::sync::Arc;

use bili_core::SuperResolutionMode;
use egui_wgpu::wgpu;

use super::VideoFrameRgba;

#[repr(C)]
#[derive(Clone, Copy)]
struct SuperResUniforms {
    src_size: [f32; 2],
    dst_size: [f32; 2],
    mode: u32,
    sharpness: f32,
    alpha: f32,
    _pad: f32,
}

impl SuperResUniforms {
    fn as_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[0..4].copy_from_slice(&self.src_size[0].to_le_bytes());
        out[4..8].copy_from_slice(&self.src_size[1].to_le_bytes());
        out[8..12].copy_from_slice(&self.dst_size[0].to_le_bytes());
        out[12..16].copy_from_slice(&self.dst_size[1].to_le_bytes());
        out[16..20].copy_from_slice(&self.mode.to_le_bytes());
        out[20..24].copy_from_slice(&self.sharpness.to_le_bytes());
        out[24..28].copy_from_slice(&self.alpha.to_le_bytes());
        out[28..32].copy_from_slice(&self._pad.to_le_bytes());
        out
    }
}

struct GpuTexSlot {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

/// Persistent GPU resources stored inside `egui_wgpu::Renderer::callback_resources`.
pub struct SuperResResources {
    tex_format: wgpu::TextureFormat,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    pass1_pipeline: wgpu::RenderPipeline,
    pass2_pipeline: wgpu::RenderPipeline,
    src_slot: Option<GpuTexSlot>,
    inter_slot: Option<GpuTexSlot>,
    last_uploaded_seq: u64,
    active_uses_inter: bool,
}

impl SuperResResources {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let tex_format = if target_format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bilidesk_super_res_wgsl"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("super_res.wgsl"))),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bilidesk_sr_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bilidesk_sr_pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bilidesk_sr_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bilidesk_sr_uniforms"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let pass1_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bilidesk_sr_pass1"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_pass1"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: tex_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let pass2_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bilidesk_sr_pass2"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_pass2"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            tex_format,
            bind_group_layout,
            sampler,
            uniform_buffer,
            pass1_pipeline,
            pass2_pipeline,
            src_slot: None,
            inter_slot: None,
            last_uploaded_seq: 0,
            active_uses_inter: false,
        }
    }

    fn create_tex_slot(
        &self,
        device: &wgpu::Device,
        label: &str,
        width: u32,
        height: u32,
        usage: wgpu::TextureUsages,
    ) -> GpuTexSlot {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.tex_format,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
            ],
        });
        GpuTexSlot {
            texture,
            view,
            bind_group,
            width,
            height,
        }
    }

    fn ensure_src_uploaded(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &VideoFrameRgba,
    ) {
        let w = frame.width.max(2);
        let h = frame.height.max(2);
        let need_alloc = self
            .src_slot
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h);
        if need_alloc {
            self.src_slot = Some(self.create_tex_slot(
                device,
                "bilidesk_sr_src_tex",
                w,
                h,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            ));
            self.last_uploaded_seq = 0;
        }
        if self.last_uploaded_seq != frame.seq {
            if let Some(slot) = &self.src_slot {
                if frame.data.len() >= (w as usize) * (h as usize) * 4 {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &slot.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &frame.data[..(w as usize) * (h as usize) * 4],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(4 * w),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                    );
                    self.last_uploaded_seq = frame.seq;
                }
            }
        }
    }

    fn ensure_inter(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.clamp(64, 3840);
        let h = height.clamp(64, 2160);
        let need_alloc = self
            .inter_slot
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h);
        if need_alloc {
            self.inter_slot = Some(self.create_tex_slot(
                device,
                "bilidesk_sr_inter_tex",
                w,
                h,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            ));
        }
    }
}

/// Per-frame `egui_wgpu::Callback` payload for real-time GPU video super-resolution.
pub struct SuperResCallback {
    pub frame: Arc<VideoFrameRgba>,
    pub mode: SuperResolutionMode,
    pub sharpness: f32,
    pub alpha: f32,
    pub dst_px: [u32; 2],
    pub target_format: wgpu::TextureFormat,
}

impl egui_wgpu::CallbackTrait for SuperResCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let res = callback_resources
            .entry::<SuperResResources>()
            .or_insert_with(|| SuperResResources::new(device, self.target_format));

        res.ensure_src_uploaded(device, queue, &self.frame);

        let mode_u32: u32 = match self.mode {
            SuperResolutionMode::Cas => 1,
            SuperResolutionMode::Fsr1 => 2,
            SuperResolutionMode::Anime4K => 3,
            SuperResolutionMode::Off => 1,
        };
        let dst_w = self.dst_px[0].clamp(64, 3840);
        let dst_h = self.dst_px[1].clamp(64, 2160);

        let uniforms = SuperResUniforms {
            src_size: [self.frame.width.max(1) as f32, self.frame.height.max(1) as f32],
            dst_size: [dst_w as f32, dst_h as f32],
            mode: mode_u32,
            sharpness: self.sharpness.clamp(0.0, 1.0),
            alpha: self.alpha.clamp(0.0, 1.0),
            _pad: 0.0,
        };
        queue.write_buffer(&res.uniform_buffer, 0, &uniforms.as_bytes());

        // 2-Pass modes (FSR 1.0 EASU->RCAS and Anime4K ThinLines->Restore) render Pass 1 into inter_tex
        let two_pass = matches!(self.mode, SuperResolutionMode::Fsr1 | SuperResolutionMode::Anime4K);
        res.active_uses_inter = two_pass;

        if two_pass {
            res.ensure_inter(device, dst_w, dst_h);
            if let (Some(src), Some(inter)) = (&res.src_slot, &res.inter_slot) {
                let mut rpass = egui_encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bilidesk_sr_pass1_rpass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &inter.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                rpass.set_pipeline(&res.pass1_pipeline);
                rpass.set_bind_group(0, &src.bind_group, &[]);
                rpass.draw(0..3, 0..1);
            }
        }

        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<SuperResResources>() else {
            return;
        };
        let bg = if res.active_uses_inter {
            res.inter_slot.as_ref().map(|s| &s.bind_group)
        } else {
            res.src_slot.as_ref().map(|s| &s.bind_group)
        };
        let Some(bind_group) = bg else {
            return;
        };
        render_pass.set_pipeline(&res.pass2_pipeline);
        render_pass.set_bind_group(0, bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_super_res_wgsl_compiles_on_gpu() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let instance = wgpu::Instance::default();
            let Some(adapter) = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
            else {
                // Headless CI runner without GPU adapter: skip hardware compile
                return;
            };
            let Ok((device, _queue)) = adapter
                .request_device(&wgpu::DeviceDescriptor::default(), None)
                .await
            else {
                return;
            };
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let _res = SuperResResources::new(&device, wgpu::TextureFormat::Bgra8Unorm);
            let err = device.pop_error_scope().await;
            assert!(err.is_none(), "WGSL super-resolution shader validation failed: {:?}", err);
        });
    }
}
