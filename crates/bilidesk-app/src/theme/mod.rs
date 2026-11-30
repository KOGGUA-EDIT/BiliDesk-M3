use bili_core::{AppSettings, ThemeMode};
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Style, Visuals};

/// Material Design 3 Token palette — central place for future UI/motion redesign.
#[derive(Debug, Clone, Copy)]
pub struct Md3Tokens {
    pub is_dark: bool,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub surface: Color32,
    pub surface_container_low: Color32,
    pub surface_container: Color32,
    pub surface_container_high: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub outline_variant: Color32,
    pub error: Color32,
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
    pub radius_pill: f32,
}

impl Md3Tokens {
    pub fn from_settings(settings: &AppSettings, system_dark: bool) -> Self {
        let is_dark = match settings.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => system_dark,
        };
        let primary = parse_hex_color(&settings.accent_color).unwrap_or(Color32::from_rgb(0xFB, 0x72, 0x99));

        if is_dark {
            Self {
                is_dark: true,
                primary,
                on_primary: Color32::WHITE,
                primary_container: blend(primary, Color32::from_rgb(0x1C, 0x1B, 0x1F), 0.72),
                on_primary_container: Color32::from_rgb(0xFF, 0xD9, 0xE2),
                surface: Color32::from_rgb(0x14, 0x12, 0x18),
                surface_container_low: Color32::from_rgb(0x1D, 0x1B, 0x20),
                surface_container: Color32::from_rgb(0x21, 0x1F, 0x26),
                surface_container_high: Color32::from_rgb(0x2B, 0x29, 0x30),
                on_surface: Color32::from_rgb(0xE6, 0xE0, 0xE9),
                on_surface_variant: Color32::from_rgb(0xCA, 0xC4, 0xD0),
                outline: Color32::from_rgb(0x93, 0x8F, 0x99),
                outline_variant: Color32::from_rgb(0x49, 0x45, 0x4F),
                error: Color32::from_rgb(0xF2, 0xB8, 0xB5),
                radius_sm: 8.0,
                radius_md: 12.0,
                radius_lg: 16.0,
                radius_pill: 999.0,
            }
        } else {
            Self {
                is_dark: false,
                primary,
                on_primary: Color32::WHITE,
                primary_container: blend(primary, Color32::WHITE, 0.82),
                on_primary_container: Color32::from_rgb(0x3E, 0x00, 0x1D),
                surface: Color32::from_rgb(0xFE, 0xF7, 0xFF),
                surface_container_low: Color32::from_rgb(0xF7, 0xF2, 0xFA),
                surface_container: Color32::from_rgb(0xF3, 0xED, 0xF7),
                surface_container_high: Color32::from_rgb(0xEC, 0xE6, 0xF0),
                on_surface: Color32::from_rgb(0x1D, 0x1B, 0x20),
                on_surface_variant: Color32::from_rgb(0x49, 0x45, 0x4F),
                outline: Color32::from_rgb(0x79, 0x74, 0x7E),
                outline_variant: Color32::from_rgb(0xCA, 0xC4, 0xD0),
                error: Color32::from_rgb(0xB3, 0x26, 0x1E),
                radius_sm: 8.0,
                radius_md: 12.0,
                radius_lg: 16.0,
                radius_pill: 999.0,
            }
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.surface;
        visuals.window_fill = self.surface_container_low;
        visuals.faint_bg_color = self.surface_container;
        visuals.extreme_bg_color = self.surface_container_high;
        visuals.selection.bg_fill = self.primary_container;
        visuals.selection.stroke = Stroke::new(1.0, self.primary);
        visuals.hyperlink_color = self.primary;

        let r = CornerRadius::same(self.radius_md as u8);
        visuals.window_corner_radius = CornerRadius::same(self.radius_lg as u8);
        visuals.widgets.noninteractive.corner_radius = r;
        visuals.widgets.inactive.corner_radius = r;
        visuals.widgets.hovered.corner_radius = r;
        visuals.widgets.active.corner_radius = r;

        visuals.widgets.inactive.bg_fill = self.surface_container;
        visuals.widgets.inactive.weak_bg_fill = self.surface_container;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.outline_variant);

        visuals.widgets.hovered.bg_fill = self.surface_container_high;
        visuals.widgets.hovered.weak_bg_fill = self.surface_container_high;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.primary);

        visuals.widgets.active.bg_fill = self.primary_container;
        visuals.widgets.active.weak_bg_fill = self.primary_container;
        visuals.widgets.active.bg_stroke = Stroke::new(1.5, self.primary);

        let mut style = Style::default();
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.animation_time = 0.16;
        ctx.set_style(style);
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

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let inv = 1.0 - t;
    Color32::from_rgb(
        (a.r() as f32 * inv + b.r() as f32 * t) as u8,
        (a.g() as f32 * inv + b.g() as f32 * t) as u8,
        (a.b() as f32 * inv + b.b() as f32 * t) as u8,
    )
}

/// Load Windows CJK fonts (or user-imported font file) so all Chinese text & danmaku render crisply.
pub fn configure_fonts(ctx: &egui::Context, custom_font_path: &str) {
    let mut fonts = FontDefinitions::default();
    let mut candidates: Vec<String> = Vec::new();
    if !custom_font_path.trim().is_empty() {
        candidates.push(custom_font_path.trim().to_string());
    }
    candidates.extend([
        r"C:\Windows\Fonts\msyh.ttc".to_string(),
        r"C:\Windows\Fonts\msyh.ttf".to_string(),
        r"C:\Windows\Fonts\simhei.ttf".to_string(),
        r"C:\Windows\Fonts\segoeui.ttf".to_string(),
    ]);

    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            fonts
                .font_data
                .insert("cjk_primary".to_owned(), std::sync::Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk_primary".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk_primary".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}
