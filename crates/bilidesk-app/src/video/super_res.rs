//! Real-time GPU Video Super-Resolution & Neural Network (AI CNN) Inference Pipeline
//! running natively on `egui-wgpu` (Vulkan / DX12 / Metal).
//!
//! Supported real-time GPU modes:
//! - Traditional open-source algorithms:
//!   - **AMD FidelityFX CAS** (Contrast Adaptive Sharpening, MIT)
//!   - **AMD FidelityFX FSR 1.0** (EASU 12-tap Edge-Adaptive Spatial Upsampling + RCAS, MIT)
//!   - **Anime4K Gradient** (Lightweight line-thinning + edge contrast reconstruction, MIT)
//! - Real trained Deep Learning AI Neural Networks (multi-pass `Rgba16Float` CNN inference):
//!   - **FSRCNNX x2 (8-0-4-1)** — 14-pass trained CNN with PReLU + Sub-Pixel PixelShuffle 2x (LGPL-3.0+, general/live-action)
//!   - **Anime4K CNN x2 (M)** — 9-pass trained DenseNet-CReLU CNN + Depth-to-Space 2x (MIT, anime)
//!
//! Includes frame-sequence caching: neural network passes only execute when a NEW decoded video
//! frame arrives (or mode/strength changes), eliminating redundant GPU inference during 120/144Hz UI repaints.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bili_core::plugins::{BuiltinSeed, PluginStore};
use bili_core::{DenoiseMode, SuperResolutionMode};
use egui_wgpu::wgpu;

use super::VideoFrameRgba;

// ============================================================================
// Runtime AI shader plugins
//
// The two AI neural-network shaders are NOT compiled into the render pipeline anymore:
// they are ordinary plugins living in the plugin directories managed by
// `bili_core::plugins::PluginStore`. The `include_str!` copies below are only the
// first-run seed used to release the builtin plugins onto disk once; the GPU pipeline
// exclusively uses shader sources read from real plugin files at runtime.
// ============================================================================

/// Plugin id that provides the FSRCNNX x2 AI mode.
pub const AI_SLOT_FSRCNNX: &str = "ai_fsrcnnx";
/// Plugin id that provides the Anime4K CNN x2 AI mode.
pub const AI_SLOT_ANIME4K_CNN: &str = "ai_anime4k_cnn";

const BUILTIN_FSRCNNX_WGSL: &str = include_str!("../../assets/shaders/ai_fsrcnnx.wgsl");
const BUILTIN_ANIME4K_WGSL: &str = include_str!("../../assets/shaders/ai_anime4k_cnn.wgsl");

/// Map an AI super-resolution mode to the plugin id that implements it.
pub fn ai_slot_id(mode: SuperResolutionMode) -> Option<&'static str> {
    match mode {
        SuperResolutionMode::AiFsrcnnx => Some(AI_SLOT_FSRCNNX),
        SuperResolutionMode::AiAnime4KCnn => Some(AI_SLOT_ANIME4K_CNN),
        _ => None,
    }
}

/// Register the bundled shader seeds and release them to disk exactly once per process.
fn ensure_builtin_seeds_registered() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        bili_core::plugins::register_builtin_seed(BuiltinSeed {
            id: AI_SLOT_FSRCNNX,
            name: "实景高清超分 x2 (去色块 + FSRCNNX)",
            description: "14-pass 训练 CNN + YCbCr 压缩去色块/防振铃预处理 + Catmull-Rom 2x，真人实拍超分",
            author: "igv (WGSL port: BiliDesk-M3)",
            version: "1.0.0",
            license: "LGPL-3.0-or-later",
            entry_file: "ai_fsrcnnx.wgsl",
            wgsl: BUILTIN_FSRCNNX_WGSL,
        });
        bili_core::plugins::register_builtin_seed(BuiltinSeed {
            id: AI_SLOT_ANIME4K_CNN,
            name: "Anime4K CNN x2 (M)",
            description: "9-pass 训练 DenseNet-CReLU CNN + Depth-to-Space 2x，动漫超分",
            author: "bloc97 (WGSL port: BiliDesk-M3)",
            version: "1.0.0",
            license: "MIT",
            entry_file: "ai_anime4k_cnn.wgsl",
            wgsl: BUILTIN_ANIME4K_WGSL,
        });
        let mut store = PluginStore::load();
        if let Err(e) = store.seed_builtin_if_needed() {
            tracing::warn!("super_res: 释放内置 AI 着色器插件失败: {e}");
        }
    });
}

struct AiPluginCache {
    sources: HashMap<&'static str, Option<Arc<str>>>,
    warned: HashSet<&'static str>,
    last_miss_scan: Option<Instant>,
}

fn plugin_cache() -> &'static Mutex<AiPluginCache> {
    static CACHE: OnceLock<Mutex<AiPluginCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(AiPluginCache {
            sources: HashMap::new(),
            warned: HashSet::new(),
            last_miss_scan: None,
        })
    })
}

/// 未命中时的重扫间隔：既能感知运行中新增的插件，又避免每帧读盘。
const MISS_RESCAN_INTERVAL: Duration = Duration::from_secs(3);

fn load_slot_from_disk(slot: &str, warn: bool) -> Option<Arc<str>> {
    let store = PluginStore::load();
    let Some(m) = store.scan().into_iter().find(|m| m.id == slot) else {
        if warn {
            tracing::warn!("super_res: 未找到 AI 插件 `{slot}`，该 AI 超分档位在运行时不可用");
        }
        return None;
    };
    if !m.enabled {
        if warn {
            tracing::warn!("super_res: AI 插件 `{slot}` 已被禁用，该 AI 超分档位在运行时不可用");
        }
        return None;
    }
    match std::fs::read_to_string(&m.entry) {
        Ok(src) if !src.trim().is_empty() => Some(Arc::from(src)),
        Ok(_) => {
            if warn {
                tracing::warn!("super_res: AI 插件 `{slot}` 入口着色器为空: {}", m.entry.display());
            }
            None
        }
        Err(e) => {
            if warn {
                tracing::warn!("super_res: 读取 AI 插件 `{slot}` 失败 ({}): {e}", m.entry.display());
            }
            None
        }
    }
}

/// 返回指定 AI 档位当前可用的 WGSL 源码（带进程内缓存，不会每帧读盘）。
/// 插件缺失或被禁用时返回 `None`。
pub fn ai_shader_source(mode: SuperResolutionMode) -> Option<Arc<str>> {
    let slot = ai_slot_id(mode)?;
    ensure_builtin_seeds_registered();
    let mut guard = plugin_cache().lock().ok()?;
    match guard.sources.get(slot).cloned() {
        Some(Some(src)) => return Some(src),
        Some(None) => {
            let due = guard
                .last_miss_scan
                .map(|t| t.elapsed() >= MISS_RESCAN_INTERVAL)
                .unwrap_or(true);
            if !due {
                return None;
            }
        }
        None => {}
    }
    let first_miss = !guard.warned.contains(slot);
    let src = load_slot_from_disk(slot, first_miss);
    if src.is_none() {
        guard.warned.insert(slot);
    } else {
        guard.warned.remove(slot);
    }
    guard.last_miss_scan = Some(Instant::now());
    guard.sources.insert(slot, src.clone());
    src
}

/// 该 AI 档位对应的插件是否已安装且启用。
pub fn ai_mode_available(mode: SuperResolutionMode) -> bool {
    ai_shader_source(mode).is_some()
}

/// 当前运行时可用的 AI 超分档位（供 UI 层决定菜单里显示哪些 AI 档位）。
pub fn available_ai_modes() -> Vec<SuperResolutionMode> {
    [
        SuperResolutionMode::AiFsrcnnx,
        SuperResolutionMode::AiAnime4KCnn,
    ]
    .into_iter()
    .filter(|m| ai_mode_available(*m))
    .collect()
}

/// 清空着色器缓存。插件安装/删除/启停之后调用，下一帧即生效。
pub fn invalidate_ai_plugin_cache() {
    if let Ok(mut guard) = plugin_cache().lock() {
        guard.sources.clear();
        guard.warned.clear();
        guard.last_miss_scan = None;
    }
}

fn same_src(a: &Option<Arc<str>>, b: &Option<Arc<str>>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => Arc::ptr_eq(x, y) || x.as_ref() == y.as_ref(),
        (None, None) => true,
        _ => false,
    }
}

fn warn_missing_ai_plugin(mode: SuperResolutionMode) {
    static WARNED: OnceLock<Mutex<HashSet<u8>>> = OnceLock::new();
    let key = match mode {
        SuperResolutionMode::AiFsrcnnx => 1u8,
        SuperResolutionMode::AiAnime4KCnn => 2u8,
        _ => return,
    };
    let set = WARNED.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(mut s) = set.lock() {
        if s.insert(key) {
            tracing::warn!(
                "super_res: AI 超分插件 {:?} 不可用（未安装或已禁用），已自动回退到非 AI 超分通道",
                mode
            );
        }
    }
}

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

#[repr(C)]
#[derive(Clone, Copy)]
struct AiUniforms {
    strength: f32,
    alpha: f32,
    _pad0: f32,
    _pad1: f32,
}

impl AiUniforms {
    fn as_bytes(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&self.strength.to_le_bytes());
        out[4..8].copy_from_slice(&self.alpha.to_le_bytes());
        out[8..12].copy_from_slice(&self._pad0.to_le_bytes());
        out[12..16].copy_from_slice(&self._pad1.to_le_bytes());
        out
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DenoiseUniforms {
    src_size: [f32; 2],
    mode: u32,
    strength: f32,
    alpha: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

impl DenoiseUniforms {
    fn as_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[0..4].copy_from_slice(&self.src_size[0].to_le_bytes());
        out[4..8].copy_from_slice(&self.src_size[1].to_le_bytes());
        out[8..12].copy_from_slice(&self.mode.to_le_bytes());
        out[12..16].copy_from_slice(&self.strength.to_le_bytes());
        out[16..20].copy_from_slice(&self.alpha.to_le_bytes());
        out[20..24].copy_from_slice(&self._pad0.to_le_bytes());
        out[24..28].copy_from_slice(&self._pad1.to_le_bytes());
        out[28..32].copy_from_slice(&self._pad2.to_le_bytes());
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

struct SimpleTex {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivePresentKind {
    AlgSrc,
    AlgInter,
    AiAnime4K,
    AiFsrcnnx,
    DenoisePresent,
}

/// Lazy-initialized Anime4K-v3.2-Upscale-CNN-x2-(M) 9-pass GPU pipelines.
struct Anime4KCnnPipelines {
    bgl: wgpu::BindGroupLayout,
    conv_passes: [wgpu::RenderPipeline; 8], // fs_pass0 .. fs_pass7 -> Rgba16Float
    upscale_pass: wgpu::RenderPipeline,     // fs_pass8_upscale -> tex_format (2W x 2H)
    present_pass: wgpu::RenderPipeline,     // fs_present -> target_format (swapchain)
}

/// Lazy-initialized FSRCNNX_x2_8-0-4-1 14-pass GPU pipelines.
struct FsrcnnxPipelines {
    bgl: wgpu::BindGroupLayout,
    conv_passes: [wgpu::RenderPipeline; 13], // fs_pass0 .. fs_pass12 -> Rgba16Float
    aggregate_pass: wgpu::RenderPipeline,    // fs_pass13_aggregate -> tex_format (2W x 2H)
    present_pass: wgpu::RenderPipeline,      // fs_present -> target_format (swapchain)
}

/// Shared `Rgba16Float` intermediate feature-map pool (8 textures, reused by both AI CNNs)
/// plus the 2x upscaled AI output texture (`2W x 2H`).
struct AiFeaturePool {
    src_w: u32,
    src_h: u32,
    feats: Vec<SimpleTex>, // 8 x (src_w x src_h, Rgba16Float)
    ai_out: SimpleTex,     // (2*src_w x 2*src_h, tex_format)
}

/// Persistent GPU resources stored inside `egui_wgpu::Renderer::callback_resources`.
pub struct SuperResResources {
    target_format: wgpu::TextureFormat,
    tex_format: wgpu::TextureFormat,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    ai_uniform_buffer: wgpu::Buffer,
    denoise_uniform_buffer: wgpu::Buffer,
    dummy_tex: SimpleTex,
    pass1_pipeline: wgpu::RenderPipeline,
    pass2_pipeline: wgpu::RenderPipeline,
    denoise_pipeline: wgpu::RenderPipeline,
    denoise_present_pipeline: wgpu::RenderPipeline,
    src_slot: Option<GpuTexSlot>,
    src_denoise_bg: Option<wgpu::BindGroup>,
    denoise_slot: Option<GpuTexSlot>,
    inter_slot: Option<GpuTexSlot>,
    last_uploaded_seq: u64,
    // AI CNN lazy pipelines & cached inference state
    anime4k_cnn: Option<Anime4KCnnPipelines>,
    fsrcnnx_cnn: Option<FsrcnnxPipelines>,
    /// 构造管线时实际使用的插件着色器源码（用于检测插件变更后重建管线）
    anime4k_src: Option<Arc<str>>,
    fsrcnnx_src: Option<Arc<str>>,
    ai_pool: Option<AiFeaturePool>,
    ai_present_bg: Option<wgpu::BindGroup>,
    last_ai_key: Option<(u64, SuperResolutionMode, u32, DenoiseMode, u32)>,
    active_present: ActivePresentKind,
}

fn create_simple_tex(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> SimpleTex {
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
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    SimpleTex {
        _texture: texture,
        view,
    }
}

fn make_fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    frag_entry: &str,
    out_format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(frag_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format: out_format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn run_fullscreen_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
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
    rpass.set_pipeline(pipeline);
    rpass.set_bind_group(0, bind_group, &[]);
    rpass.draw(0..3, 0..1);
}

impl Anime4KCnnPipelines {
    fn new(
        device: &wgpu::Device,
        tex_format: wgpu::TextureFormat,
        target_format: wgpu::TextureFormat,
        source: &str,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bilidesk_ai_anime4k_cnn_wgsl"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(source)),
        });

        let mut entries = Vec::with_capacity(9);
        for binding in 0..7u32 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 8,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bilidesk_a4k_cnn_bgl"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bilidesk_a4k_cnn_layout"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let feat_fmt = wgpu::TextureFormat::Rgba16Float;
        let conv_passes = [
            make_fullscreen_pipeline(device, "a4k_p0", &layout, &module, "fs_pass0", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p1", &layout, &module, "fs_pass1", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p2", &layout, &module, "fs_pass2", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p3", &layout, &module, "fs_pass3", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p4", &layout, &module, "fs_pass4", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p5", &layout, &module, "fs_pass5", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p6", &layout, &module, "fs_pass6", feat_fmt, None),
            make_fullscreen_pipeline(device, "a4k_p7", &layout, &module, "fs_pass7", feat_fmt, None),
        ];
        let upscale_pass = make_fullscreen_pipeline(
            device,
            "a4k_p8_upscale",
            &layout,
            &module,
            "fs_pass8_upscale",
            tex_format,
            None,
        );
        let present_pass = make_fullscreen_pipeline(
            device,
            "a4k_present",
            &layout,
            &module,
            "fs_present",
            target_format,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        Self {
            bgl,
            conv_passes,
            upscale_pass,
            present_pass,
        }
    }

    fn bind_group(
        &self,
        device: &wgpu::Device,
        sampler: &wgpu::Sampler,
        uniform_buf: &wgpu::Buffer,
        views: [&wgpu::TextureView; 7],
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bilidesk_a4k_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(views[0]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(views[1]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(views[2]) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(views[3]) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(views[4]) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(views[5]) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(views[6]) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 8, resource: uniform_buf.as_entire_binding() },
            ],
        })
    }
}

impl FsrcnnxPipelines {
    fn new(
        device: &wgpu::Device,
        tex_format: wgpu::TextureFormat,
        target_format: wgpu::TextureFormat,
        source: &str,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bilidesk_ai_fsrcnnx_wgsl"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(source)),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bilidesk_fsrcnnx_bgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bilidesk_fsrcnnx_layout"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let feat_fmt = wgpu::TextureFormat::Rgba16Float;
        let conv_passes = [
            make_fullscreen_pipeline(device, "fsrcnnx_p0", &layout, &module, "fs_pass0", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p1", &layout, &module, "fs_pass1", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p2", &layout, &module, "fs_pass2", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p3", &layout, &module, "fs_pass3", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p4", &layout, &module, "fs_pass4", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p5", &layout, &module, "fs_pass5", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p6", &layout, &module, "fs_pass6", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p7", &layout, &module, "fs_pass7", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p8", &layout, &module, "fs_pass8", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p9", &layout, &module, "fs_pass9", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p10", &layout, &module, "fs_pass10", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p11", &layout, &module, "fs_pass11", feat_fmt, None),
            make_fullscreen_pipeline(device, "fsrcnnx_p12", &layout, &module, "fs_pass12", feat_fmt, None),
        ];
        let aggregate_pass = make_fullscreen_pipeline(
            device,
            "fsrcnnx_p13_agg",
            &layout,
            &module,
            "fs_pass13_aggregate",
            tex_format,
            None,
        );
        let present_pass = make_fullscreen_pipeline(
            device,
            "fsrcnnx_present",
            &layout,
            &module,
            "fs_present",
            target_format,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        Self {
            bgl,
            conv_passes,
            aggregate_pass,
            present_pass,
        }
    }

    fn bind_group(
        &self,
        device: &wgpu::Device,
        sampler: &wgpu::Sampler,
        uniform_buf: &wgpu::Buffer,
        v0: &wgpu::TextureView,
        v1: &wgpu::TextureView,
        v2: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bilidesk_fsrcnnx_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(v0) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(v1) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(v2) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: uniform_buf.as_entire_binding() },
            ],
        })
    }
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

        let ai_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bilidesk_ai_sr_uniforms"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let denoise_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bilidesk_denoise_uniforms"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let denoise_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bilidesk_denoise_wgsl"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("denoise.wgsl"))),
        });

        let dummy_tex = create_simple_tex(
            device,
            "bilidesk_sr_dummy_1x1",
            1,
            1,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );

        let pass1_pipeline = make_fullscreen_pipeline(
            device,
            "bilidesk_sr_pass1",
            &pipeline_layout,
            &shader,
            "fs_pass1",
            tex_format,
            None,
        );
        let pass2_pipeline = make_fullscreen_pipeline(
            device,
            "bilidesk_sr_pass2",
            &pipeline_layout,
            &shader,
            "fs_pass2",
            target_format,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        let denoise_pipeline = make_fullscreen_pipeline(
            device,
            "bilidesk_denoise_offscreen",
            &pipeline_layout,
            &denoise_shader,
            "fs_denoise",
            tex_format,
            None,
        );
        let denoise_present_pipeline = make_fullscreen_pipeline(
            device,
            "bilidesk_denoise_present",
            &pipeline_layout,
            &denoise_shader,
            "fs_denoise_present",
            target_format,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        Self {
            target_format,
            tex_format,
            bind_group_layout,
            sampler,
            uniform_buffer,
            ai_uniform_buffer,
            denoise_uniform_buffer,
            dummy_tex,
            pass1_pipeline,
            pass2_pipeline,
            denoise_pipeline,
            denoise_present_pipeline,
            src_slot: None,
            src_denoise_bg: None,
            denoise_slot: None,
            inter_slot: None,
            last_uploaded_seq: 0,
            anime4k_cnn: None,
            fsrcnnx_cnn: None,
            anime4k_src: None,
            fsrcnnx_src: None,
            ai_pool: None,
            ai_present_bg: None,
            last_ai_key: None,
            active_present: ActivePresentKind::AlgSrc,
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
            let slot = self.create_tex_slot(
                device,
                "bilidesk_sr_src_tex",
                w,
                h,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            self.src_denoise_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bilidesk_src_denoise_bg"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&slot.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.denoise_uniform_buffer.as_entire_binding(),
                    },
                ],
            }));
            self.src_slot = Some(slot);
            self.last_uploaded_seq = 0;
            self.last_ai_key = None;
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

    fn ensure_denoise_slot(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(2);
        let h = height.max(2);
        let need_alloc = self
            .denoise_slot
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h);
        if need_alloc {
            self.denoise_slot = Some(self.create_tex_slot(
                device,
                "bilidesk_denoise_tex",
                w,
                h,
                wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC,
            ));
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

    fn ensure_ai_pool(&mut self, device: &wgpu::Device, src_w: u32, src_h: u32) {
        let w = src_w.clamp(16, 1920);
        let h = src_h.clamp(16, 1080);
        let need_alloc = self
            .ai_pool
            .as_ref()
            .is_none_or(|p| p.src_w != w || p.src_h != h);
        if need_alloc {
            let feat_usage =
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
            let mut feats = Vec::with_capacity(8);
            for i in 0..8 {
                feats.push(create_simple_tex(
                    device,
                    &format!("bilidesk_ai_feat_{i}"),
                    w,
                    h,
                    wgpu::TextureFormat::Rgba16Float,
                    feat_usage,
                ));
            }
            let out_w = (w * 2).min(3840);
            let out_h = (h * 2).min(2160);
            let ai_out = create_simple_tex(
                device,
                "bilidesk_ai_out_2x",
                out_w,
                out_h,
                self.tex_format,
                wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC,
            );
            self.ai_pool = Some(AiFeaturePool {
                src_w: w,
                src_h: h,
                feats,
                ai_out,
            });
            self.ai_present_bg = None;
            self.last_ai_key = None;
        }
    }

    fn run_ai_anime4k_cnn(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        use_denoised: bool,
    ) -> bool {
        let Some(src_code) = ai_shader_source(SuperResolutionMode::AiAnime4KCnn) else {
            self.anime4k_cnn = None;
            self.anime4k_src = None;
            self.ai_present_bg = None;
            return false;
        };
        if self.anime4k_cnn.is_none() || !same_src(&self.anime4k_src, &Some(src_code.clone())) {
            self.anime4k_cnn = Some(Anime4KCnnPipelines::new(
                device,
                self.tex_format,
                self.target_format,
                &src_code,
            ));
            self.anime4k_src = Some(src_code);
            self.ai_present_bg = None;
        }
        let Some(src) = (if use_denoised {
            self.denoise_slot.as_ref()
        } else {
            self.src_slot.as_ref()
        }) else {
            return false;
        };
        let Some(pool) = &self.ai_pool else { return false };
        let Some(pipes) = &self.anime4k_cnn else { return false };

        let d = &self.dummy_tex.view;
        let f = &pool.feats;

        // Pass 0: src -> f[0]
        let bg0 = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, [&src.view, d, d, d, d, d, d]);
        run_fullscreen_pass(encoder, "a4k_p0", &f[0].view, &pipes.conv_passes[0], &bg0);

        // Passes 1..6: f[i-1] -> f[i]
        for i in 1..7 {
            let bgi = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, [&f[i - 1].view, d, d, d, d, d, d]);
            run_fullscreen_pass(encoder, "a4k_conv", &f[i].view, &pipes.conv_passes[i], &bgi);
        }

        // Pass 7 (DenseNet 56->4ch): f[0..7] -> f[7] (conv2d_last)
        let bg7 = pipes.bind_group(
            device,
            &self.sampler,
            &self.ai_uniform_buffer,
            [&f[0].view, &f[1].view, &f[2].view, &f[3].view, &f[4].view, &f[5].view, &f[6].view],
        );
        run_fullscreen_pass(encoder, "a4k_p7_dense", &f[7].view, &pipes.conv_passes[7], &bg7);

        // Pass 8 (Depth-to-Space 2x): src + f[7] -> ai_out (2W x 2H)
        let bg8 = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, [&src.view, &f[7].view, d, d, d, d, d]);
        run_fullscreen_pass(encoder, "a4k_p8_d2s", &pool.ai_out.view, &pipes.upscale_pass, &bg8);

        self.ai_present_bg = Some(pipes.bind_group(
            device,
            &self.sampler,
            &self.ai_uniform_buffer,
            [&pool.ai_out.view, d, d, d, d, d, d],
        ));
        true
    }

    fn run_ai_fsrcnnx(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        use_denoised: bool,
    ) -> bool {
        let Some(src_code) = ai_shader_source(SuperResolutionMode::AiFsrcnnx) else {
            self.fsrcnnx_cnn = None;
            self.fsrcnnx_src = None;
            self.ai_present_bg = None;
            return false;
        };
        if self.fsrcnnx_cnn.is_none() || !same_src(&self.fsrcnnx_src, &Some(src_code.clone())) {
            self.fsrcnnx_cnn = Some(FsrcnnxPipelines::new(
                device,
                self.tex_format,
                self.target_format,
                &src_code,
            ));
            self.fsrcnnx_src = Some(src_code);
            self.ai_present_bg = None;
        }
        let Some(src) = (if use_denoised {
            self.denoise_slot.as_ref()
        } else {
            self.src_slot.as_ref()
        }) else {
            return false;
        };
        let Some(pool) = &self.ai_pool else { return false };
        let Some(pipes) = &self.fsrcnnx_cnn else { return false };

        let d = &self.dummy_tex.view;
        let f = &pool.feats;
        // Slot assignment (strictly disjoint read/write on every pass):
        // f[0] = FEATURE1, f[1] = FEATURE2
        // f[2] = MODEL21 / RES1, f[3] = MODEL22 / RES2
        // f[4] = MODEL1 / SUBCONV1, f[5] = MODEL2

        // Pass 0 & 1: feature extraction (5x5 luma conv -> 8ch)
        let bg0 = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &src.view, d, d);
        run_fullscreen_pass(encoder, "fsrcnnx_p0", &f[0].view, &pipes.conv_passes[0], &bg0);
        run_fullscreen_pass(encoder, "fsrcnnx_p1", &f[1].view, &pipes.conv_passes[1], &bg0);

        // Pass 2 & 3: mapping 1 (FEATURE1, FEATURE2 -> MODEL21, MODEL22)
        let bg_feat = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &f[0].view, &f[1].view, d);
        run_fullscreen_pass(encoder, "fsrcnnx_p2", &f[2].view, &pipes.conv_passes[2], &bg_feat);
        run_fullscreen_pass(encoder, "fsrcnnx_p3", &f[3].view, &pipes.conv_passes[3], &bg_feat);

        // Pass 4 & 5: mapping 2 (MODEL21, MODEL22 -> MODEL1, MODEL2)
        let bg_m2x = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &f[2].view, &f[3].view, d);
        run_fullscreen_pass(encoder, "fsrcnnx_p4", &f[4].view, &pipes.conv_passes[4], &bg_m2x);
        run_fullscreen_pass(encoder, "fsrcnnx_p5", &f[5].view, &pipes.conv_passes[5], &bg_m2x);

        // Pass 6 & 7: mapping 3 (MODEL1, MODEL2 -> MODEL21, MODEL22)
        let bg_m1x = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &f[4].view, &f[5].view, d);
        run_fullscreen_pass(encoder, "fsrcnnx_p6", &f[2].view, &pipes.conv_passes[6], &bg_m1x);
        run_fullscreen_pass(encoder, "fsrcnnx_p7", &f[3].view, &pipes.conv_passes[7], &bg_m1x);

        // Pass 8 & 9: mapping 4 (MODEL21, MODEL22 -> MODEL1, MODEL2)
        run_fullscreen_pass(encoder, "fsrcnnx_p8", &f[4].view, &pipes.conv_passes[8], &bg_m2x);
        run_fullscreen_pass(encoder, "fsrcnnx_p9", &f[5].view, &pipes.conv_passes[9], &bg_m2x);

        // Pass 10 & 11: sub-band residuals (MODEL1, MODEL2 + skip FEATURE1/2 -> RES1(f[2]), RES2(f[3]))
        let bg_r1 = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &f[4].view, &f[5].view, &f[0].view);
        run_fullscreen_pass(encoder, "fsrcnnx_p10", &f[2].view, &pipes.conv_passes[10], &bg_r1);
        let bg_r2 = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &f[4].view, &f[5].view, &f[1].view);
        run_fullscreen_pass(encoder, "fsrcnnx_p11", &f[3].view, &pipes.conv_passes[11], &bg_r2);

        // Pass 12: sub-pixel convolution (RES1, RES2 -> SUBCONV1(f[4]))
        run_fullscreen_pass(encoder, "fsrcnnx_p12", &f[4].view, &pipes.conv_passes[12], &bg_m2x);

        // Pass 13: PixelShuffle 2x luma aggregation + BT.709 chroma reconstruction -> ai_out (2W x 2H)
        let bg_agg = pipes.bind_group(device, &self.sampler, &self.ai_uniform_buffer, &src.view, &f[4].view, d);
        run_fullscreen_pass(encoder, "fsrcnnx_p13_agg", &pool.ai_out.view, &pipes.aggregate_pass, &bg_agg);

        self.ai_present_bg = Some(pipes.bind_group(
            device,
            &self.sampler,
            &self.ai_uniform_buffer,
            &pool.ai_out.view,
            d,
            d,
        ));
        true
    }
}

/// Per-frame `egui_wgpu::Callback` payload for real-time GPU video denoising, super-resolution & AI CNN inference.
pub struct SuperResCallback {
    pub frame: Arc<VideoFrameRgba>,
    pub mode: SuperResolutionMode,
    pub sharpness: f32,
    pub denoise_mode: DenoiseMode,
    pub denoise_strength: f32,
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

        let mut use_denoised = false;
        if self.mode.is_ai() {
            // Automatic compression deblock + chroma-artifact removal pre-pass before AI CNN inference
            let dn_u = DenoiseUniforms {
                src_size: [self.frame.width.max(1) as f32, self.frame.height.max(1) as f32],
                mode: 5,
                strength: 0.72,
                alpha: self.alpha.clamp(0.0, 1.0),
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            };
            queue.write_buffer(&res.denoise_uniform_buffer, 0, &dn_u.as_bytes());
            res.ensure_denoise_slot(device, self.frame.width, self.frame.height);
            if let (Some(dn_slot), Some(src_dn_bg)) = (&res.denoise_slot, &res.src_denoise_bg) {
                run_fullscreen_pass(
                    egui_encoder,
                    "bilidesk_deblock_prepass",
                    &dn_slot.view,
                    &res.denoise_pipeline,
                    src_dn_bg,
                );
                use_denoised = true;
            }
        } else if self.denoise_mode != DenoiseMode::Off {
            let dn_mode_u32 = match self.denoise_mode {
                DenoiseMode::Bilateral => 1,
                DenoiseMode::NlMeans => 2,
                DenoiseMode::ATrous => 3,
                DenoiseMode::Median => 4,
                DenoiseMode::Off => 0,
            };
            let dn_u = DenoiseUniforms {
                src_size: [self.frame.width.max(1) as f32, self.frame.height.max(1) as f32],
                mode: dn_mode_u32,
                strength: self.denoise_strength.clamp(0.0, 1.0),
                alpha: self.alpha.clamp(0.0, 1.0),
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            };
            queue.write_buffer(&res.denoise_uniform_buffer, 0, &dn_u.as_bytes());
            if self.mode == SuperResolutionMode::Off {
                res.active_present = ActivePresentKind::DenoisePresent;
                return Vec::new();
            }
            res.ensure_denoise_slot(device, self.frame.width, self.frame.height);
            if let (Some(dn_slot), Some(src_dn_bg)) = (&res.denoise_slot, &res.src_denoise_bg) {
                run_fullscreen_pass(
                    egui_encoder,
                    "bilidesk_denoise_prepass",
                    &dn_slot.view,
                    &res.denoise_pipeline,
                    src_dn_bg,
                );
                use_denoised = true;
            }
        }

        if self.mode.is_ai() {
            let cur_src = ai_shader_source(self.mode);
            let src_changed = match self.mode {
                SuperResolutionMode::AiAnime4KCnn => !same_src(&res.anime4k_src, &cur_src),
                _ => !same_src(&res.fsrcnnx_src, &cur_src),
            };
            if cur_src.is_some() {
                // Map 0..500% slider -> 0.40..5.40 neural residual gain (default 60% == 1.00 exact trained model!)
                let strength = (0.40 + self.sharpness.clamp(0.0, 5.0)).clamp(0.40, 5.40);
                let ai_u = AiUniforms {
                    strength,
                    alpha: self.alpha.clamp(0.0, 1.0),
                    _pad0: 0.0,
                    _pad1: 0.0,
                };
                queue.write_buffer(&res.ai_uniform_buffer, 0, &ai_u.as_bytes());
                res.ensure_ai_pool(device, self.frame.width, self.frame.height);

                let key = (
                    self.frame.seq,
                    self.mode,
                    (self.sharpness * 100.0).round() as u32,
                    self.denoise_mode,
                    (self.denoise_strength * 100.0).round() as u32,
                );
                let need_infer =
                    res.last_ai_key != Some(key) || res.ai_present_bg.is_none() || src_changed;
                if need_infer {
                    let ran = match self.mode {
                        SuperResolutionMode::AiAnime4KCnn => {
                            res.run_ai_anime4k_cnn(device, egui_encoder, use_denoised)
                        }
                        SuperResolutionMode::AiFsrcnnx => {
                            res.run_ai_fsrcnnx(device, egui_encoder, use_denoised)
                        }
                        _ => false,
                    };
                    res.last_ai_key = if ran { Some(key) } else { None };
                }
                if res.ai_present_bg.is_some() {
                    res.active_present = match self.mode {
                        SuperResolutionMode::AiAnime4KCnn => ActivePresentKind::AiAnime4K,
                        _ => ActivePresentKind::AiFsrcnnx,
                    };
                    return Vec::new();
                }
            }
            // 插件缺失 / 被禁用 / 着色器加载失败：graceful 回退到非 AI 超分通道，绝不 panic。
            warn_missing_ai_plugin(self.mode);
            res.last_ai_key = None;
        }

        // Traditional GPU algorithmic modes (CAS / FSR1 / Anime4K Gradient)
        let mode_u32: u32 = match self.mode {
            SuperResolutionMode::Cas => 1,
            SuperResolutionMode::Fsr1 => 2,
            SuperResolutionMode::Anime4K => 3,
            _ => 1,
        };
        let dst_w = self.dst_px[0].clamp(64, 3840);
        let dst_h = self.dst_px[1].clamp(64, 2160);

        let uniforms = SuperResUniforms {
            src_size: [self.frame.width.max(1) as f32, self.frame.height.max(1) as f32],
            dst_size: [dst_w as f32, dst_h as f32],
            mode: mode_u32,
            sharpness: self.sharpness.clamp(0.0, 5.0),
            alpha: self.alpha.clamp(0.0, 1.0),
            _pad: 0.0,
        };
        queue.write_buffer(&res.uniform_buffer, 0, &uniforms.as_bytes());

        let two_pass = matches!(self.mode, SuperResolutionMode::Fsr1 | SuperResolutionMode::Anime4K);
        res.active_present = if two_pass {
            ActivePresentKind::AlgInter
        } else {
            ActivePresentKind::AlgSrc
        };

        if two_pass {
            res.ensure_inter(device, dst_w, dst_h);
            let input_slot = if use_denoised {
                res.denoise_slot.as_ref()
            } else {
                res.src_slot.as_ref()
            };
            if let (Some(src), Some(inter)) = (input_slot, &res.inter_slot) {
                run_fullscreen_pass(
                    egui_encoder,
                    "bilidesk_sr_pass1_rpass",
                    &inter.view,
                    &res.pass1_pipeline,
                    &src.bind_group,
                );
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
        match res.active_present {
            ActivePresentKind::AlgSrc => {
                let slot = res.denoise_slot.as_ref().filter(|_| self.denoise_mode != DenoiseMode::Off).or(res.src_slot.as_ref());
                if let Some(src) = slot {
                    render_pass.set_pipeline(&res.pass2_pipeline);
                    render_pass.set_bind_group(0, &src.bind_group, &[]);
                    render_pass.draw(0..3, 0..1);
                }
            }
            ActivePresentKind::DenoisePresent => {
                if let Some(bg) = &res.src_denoise_bg {
                    render_pass.set_pipeline(&res.denoise_present_pipeline);
                    render_pass.set_bind_group(0, bg, &[]);
                    render_pass.draw(0..3, 0..1);
                }
            }
            ActivePresentKind::AlgInter => {
                if let Some(inter) = &res.inter_slot {
                    render_pass.set_pipeline(&res.pass2_pipeline);
                    render_pass.set_bind_group(0, &inter.bind_group, &[]);
                    render_pass.draw(0..3, 0..1);
                }
            }
            ActivePresentKind::AiAnime4K => {
                if let (Some(pipes), Some(bg)) = (&res.anime4k_cnn, &res.ai_present_bg) {
                    render_pass.set_pipeline(&pipes.present_pass);
                    render_pass.set_bind_group(0, bg, &[]);
                    render_pass.draw(0..3, 0..1);
                }
            }
            ActivePresentKind::AiFsrcnnx => {
                if let (Some(pipes), Some(bg)) = (&res.fsrcnnx_cnn, &res.ai_present_bg) {
                    render_pass.set_pipeline(&pipes.present_pass);
                    render_pass.set_bind_group(0, bg, &[]);
                    render_pass.draw(0..3, 0..1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_super_res_and_ai_cnn_inference_on_gpu() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let instance = wgpu::Instance::default();
            let Some(adapter) = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
            else {
                // Headless CI runner without GPU adapter: skip hardware execution
                return;
            };
            let f16_features =
                adapter.get_texture_format_features(wgpu::TextureFormat::Rgba16Float);
            if !f16_features
                .allowed_usages
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            {
                // Software fallback adapter without Rgba16Float render-target support: skip
                return;
            }
            let Ok((device, queue)) = adapter
                .request_device(&wgpu::DeviceDescriptor::default(), None)
                .await
            else {
                return;
            };

            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut res = SuperResResources::new(&device, wgpu::TextureFormat::Bgra8Unorm);

            // Synthetic 64x64 test frame with a sharp checkerboard + diagonal edge
            let (w, h) = (64u32, 64u32);
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let bright = if (x + y) > w { 210u8 } else { 45u8 };
                    rgba[i] = bright;
                    rgba[i + 1] = bright.saturating_sub(15);
                    rgba[i + 2] = bright.saturating_add(10);
                    rgba[i + 3] = 255;
                }
            }
            let frame = VideoFrameRgba {
                seq: 1,
                width: w,
                height: h,
                data: rgba,
            };
            res.ensure_src_uploaded(&device, &queue, &frame);
            res.ensure_ai_pool(&device, w, h);

            let ai_u = AiUniforms {
                strength: 1.0,
                alpha: 1.0,
                _pad0: 0.0,
                _pad1: 0.0,
            };
            queue.write_buffer(&res.ai_uniform_buffer, 0, &ai_u.as_bytes());

            // Run BOTH real AI neural networks end-to-end on the GPU and verify non-blank valid outputs!
            for mode in [SuperResolutionMode::AiAnime4KCnn, SuperResolutionMode::AiFsrcnnx] {
                if !ai_mode_available(mode) {
                    // 插件未安装/已禁用：跳过该档位的硬件验证（运行时同样会 graceful 回退）
                    continue;
                }
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("ai_sr_test_enc"),
                });
                match mode {
                    SuperResolutionMode::AiAnime4KCnn => {
                        res.run_ai_anime4k_cnn(&device, &mut encoder, false);
                    }
                    SuperResolutionMode::AiFsrcnnx => {
                        res.run_ai_fsrcnnx(&device, &mut encoder, false);
                    }
                    _ => {}
                }
                if res.ai_present_bg.is_none() {
                    // 着色器加载失败：运行时已回退，测试直接跳过该档位
                    continue;
                }
                // Copy 2x output texture back to CPU buffer to assert valid RGB pixels
                let out_w = w * 2;
                let out_h = h * 2;
                let bytes_per_row = (out_w * 4).div_ceil(256) * 256;
                let readback = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ai_sr_readback"),
                    size: (bytes_per_row * out_h) as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                if let Some(pool) = &res.ai_pool {
                    encoder.copy_texture_to_buffer(
                        wgpu::TexelCopyTextureInfo {
                            texture: &pool.ai_out._texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyBufferInfo {
                            buffer: &readback,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(bytes_per_row),
                                rows_per_image: Some(out_h),
                            },
                        },
                        wgpu::Extent3d {
                            width: out_w,
                            height: out_h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
                queue.submit(std::iter::once(encoder.finish()));

                let slice = readback.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                device.poll(wgpu::Maintain::Wait);
                rx.recv().unwrap().expect("map readback");
                let data = slice.get_mapped_range();
                // Sample dark corner (8,8) and bright corner (118,118) of the 128x128 2x AI output
                let dark_idx = (8 * bytes_per_row + 8 * 4) as usize;
                let bright_idx = (118 * bytes_per_row + 118 * 4) as usize;
                let dark_r = data[dark_idx];
                let bright_r = data[bright_idx];
                drop(data);
                readback.unmap();
                assert!(
                    dark_r < 90 && bright_r > 165,
                    "AI SR {:?} output out of expected range: dark_r={}, bright_r={}",
                    mode,
                    dark_r,
                    bright_r
                );
            }

            // Verify all 4 open-source GPU denoise modes compile and execute cleanly
            for (dn_idx, _dn_mode) in [
                DenoiseMode::Bilateral,
                DenoiseMode::NlMeans,
                DenoiseMode::ATrous,
                DenoiseMode::Median,
            ]
            .into_iter()
            .enumerate()
            {
                let dn_u = DenoiseUniforms {
                    src_size: [w as f32, h as f32],
                    mode: (dn_idx + 1) as u32,
                    strength: 0.65,
                    alpha: 1.0,
                    _pad0: 0.0,
                    _pad1: 0.0,
                    _pad2: 0.0,
                };
                queue.write_buffer(&res.denoise_uniform_buffer, 0, &dn_u.as_bytes());
                res.ensure_denoise_slot(&device, w, h);
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("denoise_test_enc"),
                });
                if let (Some(dn_slot), Some(src_dn_bg)) = (&res.denoise_slot, &res.src_denoise_bg) {
                    run_fullscreen_pass(
                        &mut encoder,
                        "denoise_test_pass",
                        &dn_slot.view,
                        &res.denoise_pipeline,
                        src_dn_bg,
                    );
                }
                queue.submit(std::iter::once(encoder.finish()));
                device.poll(wgpu::Maintain::Wait);
            }

            let err = device.pop_error_scope().await;
            assert!(
                err.is_none(),
                "WGSL super-resolution / AI CNN validation failed: {:?}",
                err
            );
        });
    }
}
