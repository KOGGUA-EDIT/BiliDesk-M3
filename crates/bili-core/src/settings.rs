use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::{write_atomic, AppPaths};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecommendSource {
    Web,
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CdnSelectMode {
    ServerDefault,
    Manual,
}

/// Real-time GPU video super-resolution mode (WGSL shader & CNN inference pipeline on `egui-wgpu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuperResolutionMode {
    /// Disabled (native bilinear presentation)
    Off,
    /// AMD FidelityFX CAS (Contrast Adaptive Sharpening, MIT)
    Cas,
    /// AMD FidelityFX FSR 1.0 (EASU edge-adaptive upscaling + RCAS sharpening, MIT)
    Fsr1,
    /// Lightweight Anime4K gradient line-thinning & directional edge reconstruction (MIT)
    Anime4K,
    /// Real AI Neural Network: FSRCNNX x2 (8-0-4-1) 14-pass trained CNN (LGPL-3.0+, general/live-action)
    AiFsrcnnx,
    /// Real AI Neural Network: Anime4K-v3.2-Upscale-CNN-x2-M 9-pass trained DenseNet CNN (MIT, anime)
    AiAnime4KCnn,
}

impl SuperResolutionMode {
    pub fn is_ai(self) -> bool {
        matches!(self, Self::AiFsrcnnx | Self::AiAnime4KCnn)
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Off => "超分",
            Self::Cas => "CAS",
            Self::Fsr1 => "FSR",
            Self::Anime4K => "A4K",
            Self::AiFsrcnnx => "AI·通用",
            Self::AiAnime4KCnn => "AI·动漫",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Off => "关闭 (原生)",
            Self::Cas => "CAS 锐化增强 (传统算法)",
            Self::Fsr1 => "FSR 1.0 空间超分 (传统算法)",
            Self::Anime4K => "Anime4K 梯度细化 (轻量算法)",
            Self::AiFsrcnnx => "FSRCNNX x2 (AI 通用神经网络)",
            Self::AiAnime4KCnn => "Anime4K CNN x2 (AI 动漫神经网络)",
        }
    }
}

/// Real-time GPU video denoising mode (open-source WGSL shaders on `egui-wgpu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DenoiseMode {
    /// Disabled (original video frames)
    Off,
    /// Edge-preserving Bilateral Filter (Gaussian spatial × luma range)
    Bilateral,
    /// Non-Local Means (patch-based texture-preserving denoiser)
    NlMeans,
    /// Edge-Avoiding À-Trous Wavelet (Dammertz et al. / SVGF style)
    ATrous,
    /// Fast 3x3 luminance-ordered Median Filter (impulse / mosquito noise)
    Median,
}

impl DenoiseMode {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Off => "降噪",
            Self::Bilateral => "双边",
            Self::NlMeans => "NLM",
            Self::ATrous => "小波",
            Self::Median => "中值",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Off => "关闭 (原画)",
            Self::Bilateral => "双边滤波 Bilateral (边缘保持)",
            Self::NlMeans => "非局部均值 NLMeans (纹理保真)",
            Self::ATrous => "À-Trous 小波降噪 (动漫/去块)",
            Self::Median => "3×3 中值滤波 (去噪点/蚊式噪声)",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CdnPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub host: &'static str,
}

pub const CDN_PRESETS: &[CdnPreset] = &[
    CdnPreset { id: "ali", label: "阿里云 CDN (ali)", host: "upos-sz-mirrorali.bilivideo.com" },
    CdnPreset { id: "aliov", label: "阿里云海外 (aliov)", host: "upos-sz-mirroraliov.bilivideo.com" },
    CdnPreset { id: "cos", label: "腾讯云 CDN (cos)", host: "upos-sz-mirrorcos.bilivideo.com" },
    CdnPreset { id: "cosb", label: "腾讯云备用 (cosb)", host: "upos-sz-mirrorcosb.bilivideo.com" },
    CdnPreset { id: "hw", label: "华为云 CDN (hw)", host: "upos-sz-mirrorhw.bilivideo.com" },
    CdnPreset { id: "hwb", label: "华为云备用 (hwb)", host: "upos-sz-mirrorhwb.bilivideo.com" },
    CdnPreset { id: "08c", label: "华为云 08c", host: "upos-sz-mirror08c.bilivideo.com" },
    CdnPreset { id: "tf_hw", label: "华为云 TF", host: "upos-tf-all-hw.bilivideo.com" },
    CdnPreset { id: "tf_tx", label: "腾讯云 TF", host: "upos-tf-all-tx.bilivideo.com" },
];

pub const SPONSOR_CATEGORIES: &[(&str, &str)] = &[
    ("sponsor", "赞助广告"),
    ("selfpromo", "自我推广"),
    ("intro", "开场动画"),
    ("outro", "结尾动画"),
    ("preview", "预告 / 回顾"),
    ("poi_highlight", "高能时刻"),
];

pub const QUALITY_OPTIONS: &[(i32, &str)] = &[
    (0, "自动 (最高可用)"),
    (120, "4K 超清"),
    (116, "1080P 60帧"),
    (112, "1080P+ 高码率"),
    (80, "1080P 高清"),
    (64, "720P 高清"),
    (32, "480P 清晰"),
    (16, "360P 流畅"),
];

pub const AUDIO_TIER_OPTIONS: &[(i32, &str)] = &[
    (0, "自动 (最高音质)"),
    (30251, "Hi-Res 无损"),
    (30250, "杜比全景声"),
    (30280, "192K 高音质"),
    (30232, "132K 标准"),
    (30216, "64K 省流"),
];

fn default_denoise_mode() -> DenoiseMode {
    DenoiseMode::Off
}

fn default_denoise_strength() -> u32 {
    50
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // General
    pub recommend_source: RecommendSource,
    pub theme_mode: ThemeMode,
    pub accent_color: String, // "" = #FB7299
    pub ui_font_family: String,
    pub ui_font_size_percent: u32,
    pub ui_scale_percent: u32,
    pub wheel_speed_percent: u32,
    pub card_columns: u32, // 0 = auto, 2..=8
    pub open_links_in_external_browser: bool,
    pub remember_main_window_placement: bool,
    pub close_to_tray: bool,
    pub sponsor_block_enabled: bool,
    pub sponsor_block_categories: Vec<String>,

    // Playback
    pub preferred_quality_qn: i32,
    pub no_login_1080p: bool,
    pub prefer_hevc: bool,
    pub preferred_audio_tier: i32,
    pub prefer_high_quality_audio: bool,
    pub auto_resume: bool,
    pub show_related_videos: bool,
    pub auto_play_next: bool,
    pub remember_player_window_size: bool,
    /// 在主窗口内播放视频，不弹出独立播放器窗口（默认 false，保持现有独立双窗口行为）
    #[serde(default)]
    pub single_window_mode: bool,
    pub subtitle_enabled: bool,
    pub subtitle_lan: String,
    pub subtitle_font_percent: u32,
    pub cdn_mode: CdnSelectMode,
    pub cdn_manual_id: String,
    pub block_pcdn: bool,
    pub hardware_decoding_enabled: bool,
    pub super_resolution_mode: SuperResolutionMode,
    pub super_resolution_sharpness: u32, // 0..=200
    #[serde(default = "default_denoise_mode")]
    pub denoise_mode: DenoiseMode,
    #[serde(default = "default_denoise_strength")]
    pub denoise_strength: u32, // 0..=100

    // Danmaku
    pub danmaku_enabled: bool,
    pub danmaku_smart_filter: bool,
    pub danmaku_colorful: bool,
    pub danmaku_filter_scroll: bool,
    pub danmaku_filter_fixed: bool,
    pub danmaku_filter_colorful: bool,
    pub danmaku_filter_advanced: bool,
    pub danmaku_area_percent: u32,
    pub danmaku_opacity_percent: u32,
    pub danmaku_font_scale_percent: u32,
    pub danmaku_speed_level: u32, // 0..=4
    pub danmaku_pill_background: bool,

    // Shortcuts overrides (action_id -> gesture string, "" = cleared)
    pub shortcuts: HashMap<String, String>,

    // Data & About
    pub download_dir: String,
    #[serde(default)]
    pub image_download_dir: String,
    pub auto_check_update: bool,

    // Persisted UX state
    pub follow_card_wall: bool,
    pub player_volume: f64,
    pub player_side_panel_width: f32,
    pub fast_forward_rate: f64,
    /// Horizontal pixels per frame when dragging directly on video picture to scrub (MuxVideo style).
    pub scrub_ppf: f64,
    /// Persisted last-read dynamic timestamp per UP mid so update dots don't reset on every restart.
    pub dynamic_read_ts: HashMap<i64, i64>,
    pub filter_title_keyword: String,
    pub filter_up_keyword: String,
    pub filter_blocked_ups: Vec<String>,
    pub filter_blocked_titles: Vec<String>,
    pub search_history: Vec<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            recommend_source: RecommendSource::Web,
            theme_mode: ThemeMode::System,
            accent_color: "#FB7299".to_string(),
            ui_font_family: String::new(),
            ui_font_size_percent: 100,
            ui_scale_percent: 100,
            wheel_speed_percent: 150,
            card_columns: 0,
            open_links_in_external_browser: true,
            remember_main_window_placement: true,
            close_to_tray: true,
            sponsor_block_enabled: false,
            sponsor_block_categories: vec!["sponsor".to_string()],

            preferred_quality_qn: 80,
            no_login_1080p: true,
            prefer_hevc: true,
            preferred_audio_tier: 0,
            prefer_high_quality_audio: true,
            auto_resume: true,
            show_related_videos: true,
            auto_play_next: true,
            remember_player_window_size: true,
            single_window_mode: false,
            subtitle_enabled: false,
            subtitle_lan: String::new(),
            subtitle_font_percent: 100,
            cdn_mode: CdnSelectMode::ServerDefault,
            cdn_manual_id: "ali".to_string(),
            block_pcdn: true,
            hardware_decoding_enabled: true,
            super_resolution_mode: SuperResolutionMode::Off,
            super_resolution_sharpness: 60,
            denoise_mode: DenoiseMode::Off,
            denoise_strength: 50,

            danmaku_enabled: true,
            danmaku_smart_filter: true,
            danmaku_colorful: true,
            danmaku_filter_scroll: true,
            danmaku_filter_fixed: true,
            danmaku_filter_colorful: true,
            danmaku_filter_advanced: true,
            danmaku_area_percent: 25,
            danmaku_opacity_percent: 80,
            danmaku_font_scale_percent: 100,
            danmaku_speed_level: 2,
            danmaku_pill_background: true,

            shortcuts: HashMap::new(),

            download_dir: String::new(),
            image_download_dir: String::new(),
            auto_check_update: true,

            follow_card_wall: false,
            player_volume: 80.0,
            player_side_panel_width: 380.0,
            fast_forward_rate: 2.0,
            scrub_ppf: 4.0,
            dynamic_read_ts: HashMap::new(),
            filter_title_keyword: String::new(),
            filter_up_keyword: String::new(),
            filter_blocked_ups: Vec::new(),
            filter_blocked_titles: Vec::new(),
            search_history: Vec::new(),
        }
    }
}

impl AppSettings {
    pub fn load(paths: &AppPaths) -> Self {
        let p = paths.settings_file();
        if let Ok(bytes) = fs::read(&p) {
            if let Ok(mut s) = serde_json::from_slice::<Self>(&bytes) {
                s.sanitize();
                return s;
            }
        }
        Self::default()
    }

    pub fn save(&self, paths: &AppPaths) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        write_atomic(&paths.settings_file(), &bytes)
    }

    pub fn sanitize(&mut self) {
        self.ui_scale_percent = self.ui_scale_percent.clamp(80, 150);
        self.wheel_speed_percent = self.wheel_speed_percent.clamp(50, 500);
        if self.card_columns != 0 {
            self.card_columns = self.card_columns.clamp(2, 8);
        }
        self.subtitle_font_percent = self.subtitle_font_percent.clamp(80, 160);
        self.danmaku_area_percent = self.danmaku_area_percent.clamp(25, 100);
        self.danmaku_opacity_percent = self.danmaku_opacity_percent.clamp(20, 100);
        self.danmaku_font_scale_percent = self.danmaku_font_scale_percent.clamp(50, 300);
        self.danmaku_speed_level = self.danmaku_speed_level.min(4);
        self.player_volume = self.player_volume.clamp(0.0, 100.0);
        self.player_side_panel_width = self.player_side_panel_width.clamp(260.0, 760.0);
        self.super_resolution_sharpness = self.super_resolution_sharpness.min(200);
        self.denoise_strength = self.denoise_strength.min(100);
        self.filter_blocked_ups.truncate(500);
        self.filter_blocked_titles.truncate(500);
        self.search_history.truncate(30);
    }

    pub fn effective_download_dir(&self, paths: &AppPaths) -> PathBuf {
        if self.download_dir.trim().is_empty() {
            paths.default_download_dir.clone()
        } else {
            Path::new(&self.download_dir).to_path_buf()
        }
    }

    pub fn effective_image_download_dir(&self, paths: &AppPaths) -> PathBuf {
        if self.image_download_dir.trim().is_empty() {
            paths.default_image_download_dir.clone()
        } else {
            Path::new(&self.image_download_dir).to_path_buf()
        }
    }

    pub fn effective_cdn_host(&self) -> Option<&'static str> {
        if self.cdn_mode == CdnSelectMode::Manual {
            CDN_PRESETS
                .iter()
                .find(|c| c.id == self.cdn_manual_id)
                .or_else(|| CDN_PRESETS.first())
                .map(|c| c.host)
        } else {
            None
        }
    }

    pub fn effective_request_qn(&self) -> i32 {
        if self.preferred_quality_qn == 0 {
            120
        } else {
            self.preferred_quality_qn
        }
    }

    pub fn push_search_history(&mut self, kw: &str) {
        let trimmed = kw.trim();
        if trimmed.is_empty() {
            return;
        }
        self.search_history.retain(|k| k != trimmed);
        self.search_history.insert(0, trimmed.to_string());
        self.search_history.truncate(20);
    }
}
