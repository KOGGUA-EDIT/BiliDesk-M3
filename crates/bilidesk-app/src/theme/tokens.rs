#![allow(dead_code)]

use std::sync::Arc;

use bili_core::{AppSettings, ThemeMode};
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Stroke, TextStyle, Visuals};

// M3 10-step Shape Scale (dp)
pub const SHAPE_NONE: f32 = 0.0;
pub const SHAPE_XS: f32 = 4.0;
pub const SHAPE_SM: f32 = 8.0;
pub const SHAPE_MD: f32 = 12.0;
pub const SHAPE_LG: f32 = 16.0;
pub const SHAPE_XL: f32 = 28.0;

// M3 4dp baseline spacing scale
pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_6: f32 = 24.0;

// M3 official integer type scale (no invented intermediate sizes)
pub const TYPE_HEADLINE_SMALL: f32 = 24.0;
pub const TYPE_TITLE_LARGE: f32 = 22.0;
pub const TYPE_TITLE_MEDIUM: f32 = 16.0;
pub const TYPE_TITLE_SMALL: f32 = 14.0;
pub const TYPE_BODY_LARGE: f32 = 16.0;
pub const TYPE_BODY_MEDIUM: f32 = 14.0;
pub const TYPE_BODY_SMALL: f32 = 12.0;
pub const TYPE_LABEL_LARGE: f32 = 14.0;
pub const TYPE_LABEL_MEDIUM: f32 = 12.0;
pub const TYPE_LABEL_SMALL: f32 = 11.0;

// M3 State Layer alpha levels
pub const STATE_HOVER: f32 = 0.08;
pub const STATE_FOCUS: f32 = 0.10;
pub const STATE_PRESS: f32 = 0.10;

pub fn font_medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

/// Complete Material Design 3 Monet Color Scheme generated dynamically from a seed color.
#[derive(Debug, Clone, Copy)]
pub struct Md3Tokens {
    pub is_dark: bool,
    pub font_scale: f32,
    pub seed: Color32,
    pub surface: Color32,
    pub surface_container_lowest: Color32,
    pub surface_container_low: Color32,
    pub surface_container: Color32,
    pub surface_container_high: Color32,
    pub surface_container_highest: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub outline_variant: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary: Color32,
    pub on_secondary: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub tertiary: Color32,
    pub on_tertiary: Color32,
    pub tertiary_container: Color32,
    pub on_tertiary_container: Color32,
    pub error: Color32,
    pub on_error: Color32,
    pub error_container: Color32,
    pub on_error_container: Color32,
}

impl Md3Tokens {
    /// Generate a full Monet tonal-spot M3 color scheme from `settings.accent_color`.
    pub fn from_settings(settings: &AppSettings, system_dark: bool) -> Self {
        let is_dark = match settings.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => system_dark,
        };
        let seed = parse_hex_color(&settings.accent_color)
            .unwrap_or(Color32::from_rgb(0xFB, 0x72, 0x99));
        let font_scale = (settings.ui_font_size_percent as f32 / 100.0).clamp(0.80, 1.40);
        let (h, s, _) = rgb_to_hsl(seed);
        let sat = s.clamp(0.32, 0.88);
        let h_tert = (h + 50.0) % 360.0;

        if is_dark {
            Self {
                is_dark: true,
                font_scale,
                seed,
                // Subtle Monet neutral tint from seed hue (zero harsh borders needed!)
                surface: hsl_to_rgb(h, 0.08, 0.08),
                surface_container_lowest: hsl_to_rgb(h, 0.08, 0.06),
                surface_container_low: hsl_to_rgb(h, 0.09, 0.11),
                surface_container: hsl_to_rgb(h, 0.09, 0.135),
                surface_container_high: hsl_to_rgb(h, 0.10, 0.175),
                surface_container_highest: hsl_to_rgb(h, 0.11, 0.22),
                on_surface: hsl_to_rgb(h, 0.12, 0.90),
                on_surface_variant: hsl_to_rgb(h, 0.09, 0.72),
                outline: hsl_to_rgb(h, 0.07, 0.56),
                outline_variant: hsl_to_rgb(h, 0.08, 0.28),
                primary: hsl_to_rgb(h, (sat * 0.95).clamp(0.45, 0.92), 0.78),
                on_primary: hsl_to_rgb(h, 0.55, 0.16),
                primary_container: hsl_to_rgb(h, (sat * 0.65).clamp(0.28, 0.65), 0.30),
                on_primary_container: hsl_to_rgb(h, 0.75, 0.92),
                secondary: hsl_to_rgb(h, 0.24, 0.80),
                on_secondary: hsl_to_rgb(h, 0.26, 0.20),
                secondary_container: hsl_to_rgb(h, 0.24, 0.27),
                on_secondary_container: hsl_to_rgb(h, 0.35, 0.92),
                tertiary: hsl_to_rgb(h_tert, 0.48, 0.78),
                on_tertiary: hsl_to_rgb(h_tert, 0.45, 0.18),
                tertiary_container: hsl_to_rgb(h_tert, 0.36, 0.29),
                on_tertiary_container: hsl_to_rgb(h_tert, 0.65, 0.92),
                error: Color32::from_rgb(0xFF, 0xB4, 0xAB),
                on_error: Color32::from_rgb(0x69, 0x00, 0x05),
                error_container: Color32::from_rgb(0x93, 0x00, 0x0A),
                on_error_container: Color32::from_rgb(0xFF, 0xDA, 0xD6),
            }
        } else {
            Self {
                is_dark: false,
                font_scale,
                seed,
                surface: hsl_to_rgb(h, 0.22, 0.97),
                surface_container_lowest: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                surface_container_low: hsl_to_rgb(h, 0.22, 0.945),
                surface_container: hsl_to_rgb(h, 0.22, 0.92),
                surface_container_high: hsl_to_rgb(h, 0.22, 0.89),
                surface_container_highest: hsl_to_rgb(h, 0.22, 0.86),
                on_surface: hsl_to_rgb(h, 0.14, 0.11),
                on_surface_variant: hsl_to_rgb(h, 0.10, 0.32),
                outline: hsl_to_rgb(h, 0.08, 0.46),
                outline_variant: hsl_to_rgb(h, 0.12, 0.78),
                primary: hsl_to_rgb(h, (sat * 0.92).clamp(0.42, 0.82), 0.46),
                on_primary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                primary_container: hsl_to_rgb(h, 0.70, 0.89),
                on_primary_container: hsl_to_rgb(h, 0.65, 0.16),
                secondary: hsl_to_rgb(h, 0.22, 0.42),
                on_secondary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                secondary_container: hsl_to_rgb(h, 0.36, 0.88),
                on_secondary_container: hsl_to_rgb(h, 0.35, 0.16),
                tertiary: hsl_to_rgb(h_tert, 0.42, 0.42),
                on_tertiary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                tertiary_container: hsl_to_rgb(h_tert, 0.55, 0.89),
                on_tertiary_container: hsl_to_rgb(h_tert, 0.50, 0.16),
                error: Color32::from_rgb(0xB3, 0x26, 0x1E),
                on_error: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                error_container: Color32::from_rgb(0xFF, 0xDA, 0xD6),
                on_error_container: Color32::from_rgb(0x41, 0x00, 0x02),
            }
        }
    }

    pub fn state_layer(base: Color32, on_color: Color32, alpha: f32) -> Color32 {
        let a = alpha.clamp(0.0, 1.0);
        let inv = 1.0 - a;
        Color32::from_rgba_unmultiplied(
            (f32::from(base.r()) * inv + f32::from(on_color.r()) * a).round() as u8,
            (f32::from(base.g()) * inv + f32::from(on_color.g()) * a).round() as u8,
            (f32::from(base.b()) * inv + f32::from(on_color.b()) * a).round() as u8,
            base.a(),
        )
    }

    /// Scale a base font size (pt) by the user's configured font scale so both glyphs and
    /// `epaint`'s `ab_glyph` `row_height` scale proportionally with zero vertical crowding!
    #[inline]
    pub fn fs(&self, base_px: f32) -> f32 {
        (base_px * self.font_scale).clamp(8.0, 40.0)
    }

    /// Comfortable CJK-friendly line height (`1.42x` scaled font size) for multi-line paragraphs.
    #[inline]
    pub fn line_h(&self, base_px: f32) -> f32 {
        (self.fs(base_px) * 1.42).round()
    }

    /// Apply strict Zero-Border M3 tonal hierarchy to `egui::Context`.
    pub fn apply(&self, ctx: &egui::Context) {
        // Fast path: skip rebuilding Visuals + Style BTreeMap every frame when theme & font scale are unchanged!
        let sig = (self.is_dark, self.primary, self.font_scale.to_bits());
        let unchanged = ctx.data_mut(|d| {
            let key = egui::Id::new("md3_tokens_applied_sig");
            if d.get_temp::<(bool, Color32, u32)>(key) == Some(sig) {
                true
            } else {
                d.insert_temp(key, sig);
                false
            }
        });
        if unchanged {
            return;
        }

        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.panel_fill = self.surface;
        visuals.window_fill = self.surface_container_high;
        visuals.faint_bg_color = self.surface_container;
        visuals.extreme_bg_color = self.surface_container_low;
        visuals.override_text_color = Some(self.on_surface);

        // Zero-border global default!
        visuals.selection.bg_fill = self.primary_container;
        visuals.selection.stroke = Stroke::NONE;
        visuals.hyperlink_color = self.primary;
        visuals.window_stroke = Stroke::NONE;
        visuals.window_corner_radius = CornerRadius::same(SHAPE_XL as u8);
        visuals.window_shadow = egui::Shadow::NONE;
        visuals.popup_shadow = egui::Shadow::NONE;

        visuals.widgets.noninteractive.bg_fill = self.surface_container;
        visuals.widgets.noninteractive.weak_bg_fill = self.surface_container_low;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.on_surface);
        visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(SHAPE_MD as u8);

        visuals.widgets.inactive.bg_fill = self.surface_container;
        visuals.widgets.inactive.weak_bg_fill = self.surface_container;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.on_surface);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.corner_radius = CornerRadius::same(SHAPE_MD as u8);

        visuals.widgets.hovered.bg_fill =
            Self::state_layer(self.surface_container, self.on_surface, STATE_HOVER);
        visuals.widgets.hovered.weak_bg_fill =
            Self::state_layer(self.surface_container, self.on_surface, STATE_HOVER);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.on_surface);
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.corner_radius = CornerRadius::same(SHAPE_MD as u8);

        visuals.widgets.active.bg_fill =
            Self::state_layer(self.secondary_container, self.on_secondary_container, STATE_PRESS);
        visuals.widgets.active.weak_bg_fill = self.secondary_container;
        visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, self.on_secondary_container);
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.widgets.active.corner_radius = CornerRadius::same(SHAPE_MD as u8);

        ctx.style_mut(|style| {
            style.visuals = visuals;
            let row_sp = (SPACE_2 * self.font_scale.max(1.0)).round();
            style.spacing.item_spacing = egui::vec2(SPACE_2, row_sp);
            style.spacing.button_padding = egui::vec2(SPACE_4, SPACE_2);
            style.spacing.window_margin = egui::Margin::same(SPACE_4 as i8);
            style.animation_time = 0.16;
            #[cfg(debug_assertions)]
            {
                style.debug.show_unaligned = false;
            }
            style.text_styles = [
                (TextStyle::Heading, FontId::new(self.fs(TYPE_TITLE_LARGE), FontFamily::Proportional)),
                (TextStyle::Body, FontId::new(self.fs(TYPE_BODY_MEDIUM), FontFamily::Proportional)),
                (TextStyle::Button, FontId::new(self.fs(TYPE_LABEL_LARGE), font_medium())),
                (TextStyle::Small, FontId::new(self.fs(TYPE_BODY_SMALL), FontFamily::Proportional)),
                (TextStyle::Monospace, FontId::new(self.fs(13.0), FontFamily::Monospace)),
            ]
            .into();
        });
    }
}

pub fn parse_hex_color(hex: &str) -> Option<Color32> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

pub fn color_from_u32(rgb: u32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
        alpha,
    )
}

pub fn rgb_to_hsl(c: Color32) -> (f32, f32, f32) {
    let r = c.r() as f32 / 255.0;
    let g = c.g() as f32 / 255.0;
    let b = c.b() as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-5 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-5 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-5 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h *= 60.0;
    (h.rem_euclid(360.0), s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    if s < 1e-5 {
        let v = (l * 255.0).round() as u8;
        return Color32::from_rgb(v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue2rgb = |mut t: f32| {
        if t < 0.0 { t += 1.0; }
        if t > 1.0 { t -= 1.0; }
        if t < 1.0 / 6.0 { return p + (q - p) * 6.0 * t; }
        if t < 0.5 { return q; }
        if t < 2.0 / 3.0 { return p + (q - p) * (2.0 / 3.0 - t) * 6.0; }
        p
    };
    Color32::from_rgb(
        (hue2rgb(h + 1.0 / 3.0) * 255.0).round() as u8,
        (hue2rgb(h) * 255.0).round() as u8,
        (hue2rgb(h - 1.0 / 3.0) * 255.0).round() as u8,
    )
}

static CACHED_BASE_FONTS: std::sync::OnceLock<parking_lot::Mutex<Option<FontDefinitions>>> =
    std::sync::OnceLock::new();

fn scale_font_defs(base: &FontDefinitions, _font_size_percent: u32) -> FontDefinitions {
    // Keep FontTweak::scale = 1.0! `epaint` computes `row_height` BEFORE applying `tweak.scale`,
    // so mutating `tweak.scale` enlarges glyphs without enlarging line height (causing vertical collisions).
    // Instead, `Md3Tokens::fs()` scales `FontId::size` directly so both glyph size and line spacing scale in lockstep!
    base.clone()
}

/// Build CJK dual-weight font definitions (safe to run on a background thread during startup!).
pub fn build_cjk_fonts_scaled(custom_font_path: &str, font_size_percent: u32) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut reg_candidates: Vec<String> = Vec::new();
    if !custom_font_path.trim().is_empty() {
        reg_candidates.push(custom_font_path.trim().to_string());
    }
    if let Some(home) = std::env::var_os("HOME") {
        let h = std::path::PathBuf::from(home);
        reg_candidates.push(
            h.join(".local/share/fonts/chillround/ChillRoundFRegular.ttf")
                .to_string_lossy()
                .to_string(),
        );
    }
    reg_candidates.extend([
        "/usr/share/fonts/chillround/ChillRoundFRegular.ttf".to_string(),
        "/usr/local/share/fonts/chillround/ChillRoundFRegular.ttf".to_string(),
        r"C:\Windows\Fonts\msyh.ttc".to_string(),
        r"C:\Windows\Fonts\msyh.ttf".to_string(),
        r"C:\Windows\Fonts\simhei.ttf".to_string(),
        "/System/Library/Fonts/PingFang.ttc".to_string(),
        "/System/Library/Fonts/Hiragino Sans GB.ttc".to_string(),
        "/System/Library/Fonts/STHeiti Medium.ttc".to_string(),
        "/System/Library/Fonts/STHeiti Light.ttc".to_string(),
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".to_string(),
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc".to_string(),
        "/usr/share/fonts/noto-cjk/NotoSansCJKsc-Regular.otf".to_string(),
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc".to_string(),
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc".to_string(),
        "/usr/share/fonts/adobe-source-han-sans/SourceHanSansCN-Regular.otf".to_string(),
        "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc".to_string(),
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc".to_string(),
    ]);
    let mut reg_loaded = false;
    for path in reg_candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut fd = FontData::from_owned(bytes);
            fd.tweak = FontTweak {
                scale: 1.0,
                y_offset_factor: 0.02,
                ..Default::default()
            };
            fonts.font_data.insert("m3-regular".to_owned(), Arc::new(fd));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "m3-regular".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("m3-regular".to_owned());
            reg_loaded = true;
            break;
        }
    }

    // Load Windows emoji / symbol fallback fonts so Unicode symbols (e.g. ☠, ★, ⚡)
    // never render as tofu rectangles (□). Keep FontTweak::scale = 1.0!
    let mut prop_insert_idx = if reg_loaded { 1 } else { 0 };
    for (key, path) in [
        ("m3-emoji", r"C:\Windows\Fonts\seguiemj.ttf"),
        ("m3-symbol", r"C:\Windows\Fonts\seguisym.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fd = FontData::from_owned(bytes);
            fd.tweak = FontTweak {
                scale: 1.0,
                y_offset_factor: 0.02,
                ..Default::default()
            };
            fonts.font_data.insert(key.to_owned(), Arc::new(fd));
            let prop = fonts.families.entry(FontFamily::Proportional).or_default();
            let pos = prop_insert_idx.min(prop.len());
            prop.insert(pos, key.to_owned());
            prop_insert_idx += 1;
        }
    }

    let mut med_candidates: Vec<String> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let h = std::path::PathBuf::from(home);
        med_candidates.push(
            h.join(".local/share/fonts/chillround/ChillRoundFBold.ttf")
                .to_string_lossy()
                .to_string(),
        );
    }
    med_candidates.extend([
        "/usr/share/fonts/chillround/ChillRoundFBold.ttf".to_string(),
        "/usr/local/share/fonts/chillround/ChillRoundFBold.ttf".to_string(),
        r"C:\Windows\Fonts\msyhbd.ttc".to_string(),
        r"C:\Windows\Fonts\msyhbd.ttf".to_string(),
        "/System/Library/Fonts/PingFang.ttc".to_string(),
        "/System/Library/Fonts/Hiragino Sans GB.ttc".to_string(),
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc".to_string(),
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc".to_string(),
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Bold.ttc".to_string(),
    ]);
    let mut med_loaded = false;
    for path in med_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fd = FontData::from_owned(bytes);
            fd.tweak = FontTweak {
                scale: 1.0,
                y_offset_factor: 0.02,
                ..Default::default()
            };
            fonts.font_data.insert("m3-medium".to_owned(), Arc::new(fd));
            let mut med_list = vec!["m3-medium".to_owned()];
            if reg_loaded {
                med_list.push("m3-regular".to_owned());
            }
            if let Some(prop) = fonts.families.get(&FontFamily::Proportional) {
                for f in prop {
                    if !med_list.contains(f) {
                        med_list.push(f.clone());
                    }
                }
            }
            fonts.families.insert(font_medium(), med_list);
            med_loaded = true;
            break;
        }
    }
    if !med_loaded {
        let fallback = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts.families.insert(font_medium(), fallback);
    }
    let cache = CACHED_BASE_FONTS.get_or_init(|| parking_lot::Mutex::new(None));
    *cache.lock() = Some(fonts.clone());
    scale_font_defs(&fonts, font_size_percent)
}

pub fn build_cjk_fonts(custom_font_path: &str) -> FontDefinitions {
    build_cjk_fonts_scaled(custom_font_path, 100)
}

pub fn apply_font_scale(ctx: &egui::Context, font_size_percent: u32) {
    if let Some(cache) = CACHED_BASE_FONTS.get() {
        if let Some(base) = cache.lock().as_ref() {
            ctx.set_fonts(scale_font_defs(base, font_size_percent));
        }
    }
}

pub fn configure_fonts(ctx: &egui::Context, custom_family: &str) {
    ctx.set_fonts(build_cjk_fonts(custom_family));
}

/// Build the monochrome tonal BiliDesk-M3 logo dynamically Monet-recolored to `primary`!
pub fn build_monet_logo_texture(ctx: &egui::Context, primary: Color32) -> Option<egui::TextureHandle> {
    const LOGO_BYTES: &[u8] = include_bytes!("../../assets/logo.png");
    let img = image::load_from_memory(LOGO_BYTES).ok()?;
    let resized = img.resize_exact(128, 128, image::imageops::FilterType::Lanczos3).to_rgba8();
    let (target_h, target_s, _) = rgb_to_hsl(primary);

    let mut out = Vec::with_capacity((128 * 128 * 4) as usize);

    for row in resized.rows() {
        for px in row {
            let [r, g, b, a] = px.0;
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            // Pure monochrome tonal remapping: preserve luminance hierarchy, adopt Monet hue!
            let (_ph, ps, pl) = rgb_to_hsl(Color32::from_rgb(r, g, b));
            let tonal_s = if pl < 0.16 {
                (target_s * 0.35).clamp(0.12, 0.32)
            } else if pl > 0.85 {
                (target_s * 0.72).clamp(0.25, 0.80)
            } else {
                (ps * 0.45 + target_s * 0.55).clamp(0.22, 0.88)
            };
            let final_col = hsl_to_rgb(target_h, tonal_s, pl);
            out.extend_from_slice(&[final_col.r(), final_col.g(), final_col.b(), a]);
        }
    }

    let color_img = egui::ColorImage::from_rgba_unmultiplied([128, 128], &out);
    Some(ctx.load_texture(
        format!("monet_logo_{:02x}{:02x}{:02x}", primary.r(), primary.g(), primary.b()),
        color_img,
        egui::TextureOptions::LINEAR,
    ))
}
