#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod platform;
mod state;
mod theme;
mod ui;
mod video;

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Id, LayerId, Order, Rect, pos2, vec2};
use parking_lot::Mutex;

use crate::state::AppState;
use crate::theme::{
    Md3Tokens, SpringSpec, build_cjk_fonts, build_monet_logo_texture, draw_m3_polygon_loader,
    handle_frameless_resize, spring, spring_reset,
};
use crate::video::GlVideoRenderer;

struct BiliDeskApp {
    state: AppState,
    gl_renderer: Arc<Mutex<GlVideoRenderer>>,
    async_fonts: Arc<Mutex<Option<egui::FontDefinitions>>>,
    fonts_ready: bool,
    start_instant: Instant,
    last_dwm_sync: Instant,
    cached_surface_rgba: [f32; 4],
    splash_frames: u32,
    splash_elapsed: f32,
    splash_done: bool,
}

impl BiliDeskApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut state = AppState::new(cc.egui_ctx.clone());

        // Bind built-in fallback font to `font_medium()` in <0.1ms so frame 1 NEVER panics
        // while 30MB Windows CJK fonts load on a background thread!
        {
            let mut fast_fonts = egui::FontDefinitions::default();
            let fallback = fast_fonts
                .families
                .get(&egui::FontFamily::Proportional)
                .cloned()
                .unwrap_or_default();
            fast_fonts.families.insert(crate::theme::font_medium(), fallback);
            cc.egui_ctx.set_fonts(fast_fonts);
        }

        // Load 30MB Windows CJK fonts on a background thread so frame 1 of splash appears in <10ms!
        let async_fonts: Arc<Mutex<Option<egui::FontDefinitions>>> = Arc::new(Mutex::new(None));
        let fonts_slot = async_fonts.clone();
        let font_fam = state.settings.ui_font_family.clone();
        let repaint_ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let defs = build_cjk_fonts(&font_fam);
            *fonts_slot.lock() = Some(defs);
            repaint_ctx.request_repaint();
        });

        // Pre-apply MD3 theme & pre-build Monet logo BEFORE frame 1 to eliminate black flash!
        let system_dark = cc.egui_ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&state.settings, system_dark);
        tokens.apply(&cc.egui_ctx);
        state.monet_logo_tex = build_monet_logo_texture(&cc.egui_ctx, tokens.primary);
        state.monet_logo_color = tokens.primary;
        platform::sync_windows_dwm_chrome(tokens.is_dark);

        let cached_surface_rgba = tokens.surface.to_normalized_gamma_f32();
        spring_reset(&cc.egui_ctx, Id::new("m3-splash-pop"), 0.72, 0.0);
        spring_reset(&cc.egui_ctx, Id::new("m3-splash-fly"), 0.0, 0.0);
        spring_reset(&cc.egui_ctx, Id::new("m3-splash-veil"), 1.0, 0.0);

        Self {
            state,
            gl_renderer: Arc::new(Mutex::new(GlVideoRenderer::default())),
            async_fonts,
            fonts_ready: false,
            start_instant: Instant::now(),
            last_dwm_sync: Instant::now(),
            cached_surface_rgba,
            splash_frames: 0,
            splash_elapsed: 0.0,
            splash_done: false,
        }
    }
}

impl eframe::App for BiliDeskApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.cached_surface_rgba
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Apply background-loaded CJK fonts seamlessly as soon as ready
        if !self.fonts_ready {
            if let Some(defs) = self.async_fonts.lock().take() {
                ctx.set_fonts(defs);
                self.fonts_ready = true;
            }
        }

        self.state.drain_events(ctx);

        let system_dark = ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&self.state.settings, system_dark);
        tokens.apply(ctx);
        self.cached_surface_rgba = tokens.surface.to_normalized_gamma_f32();

        // Keep Windows 11 DWM rounded corners & borderless fullscreen chrome in sync
        if self.last_dwm_sync.elapsed() >= Duration::from_millis(160) {
            self.last_dwm_sync = Instant::now();
            platform::sync_windows_dwm_chrome(tokens.is_dark);
        }

        // Rebuild Monet-recolored top-left original logo whenever primary color changes
        if self.state.monet_logo_tex.is_none() || self.state.monet_logo_color != tokens.primary {
            self.state.monet_logo_tex = build_monet_logo_texture(ctx, tokens.primary);
            self.state.monet_logo_color = tokens.primary;
        }

        let screen_rect = ctx.screen_rect();
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let raw_dt = ctx.input(|i| i.stable_dt);
        let dt = if self.splash_frames < 4 {
            raw_dt.clamp(1.0 / 240.0, 1.0 / 60.0)
        } else {
            raw_dt.clamp(1.0 / 240.0, 0.033)
        };

        // --- Butter-Smooth Launch Animation (ZERO console, ZERO double-flash, ZERO stutter!) ---
        let mut pop_t = 1.0_f32;
        let mut fly_t = 1.0_f32;
        let mut veil_alpha = 0.0_f32;
        let mut reveal_live_ui = self.splash_done;
        if !self.splash_done {
            self.splash_frames = self.splash_frames.saturating_add(1);
            if self.splash_frames <= 2 {
                if self.splash_frames == 1 && (screen_rect.width() < 840.0 || screen_rect.height() < 600.0) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1280.0, 800.0)));
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos2(140.0, 80.0)));
                }
                platform::sync_windows_dwm_chrome(tokens.is_dark);
                pop_t = 0.72;
                fly_t = 0.0;
                veil_alpha = 1.0;
            } else {
                self.splash_elapsed += dt;
                pop_t = spring(
                    ctx,
                    Id::new("m3-splash-pop"),
                    1.0,
                    SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
                );
                // Hold the centered splash card cleanly until fonts are ready & user clearly sees it (0.45s)
                let start_fly = self.fonts_ready && self.splash_elapsed >= 0.45;
                fly_t = spring(
                    ctx,
                    Id::new("m3-splash-fly"),
                    if start_fly { 1.0 } else { 0.0 },
                    SpringSpec::SPLASH_EXPAND,
                );
                let start_fade = start_fly && fly_t >= 0.25;
                reveal_live_ui = start_fly;
                veil_alpha = spring(
                    ctx,
                    Id::new("m3-splash-veil"),
                    if start_fade { 0.0 } else { 1.0 },
                    SpringSpec {
                        damping: 1.0,
                        stiffness: 300.0,
                    },
                );
                if start_fade && fly_t >= 0.992 && veil_alpha <= 0.01 {
                    self.splash_done = true;
                    reveal_live_ui = true;
                }
            }
            ctx.request_repaint();
        }

        // 8-way frameless window edge resize
        if self.splash_done {
            handle_frameless_resize(ctx, screen_rect, is_maximized);
        }

        // Only render heavy main window once expansion begins (keeps early splash frames 100% stutter-free!)
        if reveal_live_ui {
            let hide_rail_logo = !self.splash_done;
            ui::render_main_window(&mut self.state, ctx, &tokens, is_maximized, hide_rail_logo);
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(tokens.surface))
                .show(ctx, |_ui| {});
        }

        // Seamless Scale-Expand Card + Hero Logo overlay during launch
        if !self.splash_done {
            let layer = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("m3-splash-veil")));
            let t = fly_t.clamp(0.0, 1.0);
            let va = veil_alpha.clamp(0.0, 1.0);

            if va > 0.005 {
                // Clean surface backdrop (never black!)
                let bg = Color32::from_rgba_unmultiplied(
                    tokens.surface.r(),
                    tokens.surface.g(),
                    tokens.surface.b(),
                    (va * 255.0).round() as u8,
                );
                layer.rect_filled(screen_rect, 0.0, bg);

                // Expanding tonal card (scales from 0.56 * pop_t -> 1.0 full viewport)
                let scale_w = (0.56 * pop_t + (1.0 - 0.56 * pop_t) * t).clamp(0.35, 1.02);
                let scale_h = (0.58 * pop_t + (1.0 - 0.58 * pop_t) * t).clamp(0.35, 1.02);
                let card_rect = Rect::from_center_size(
                    screen_rect.center(),
                    vec2(screen_rect.width() * scale_w, screen_rect.height() * scale_h),
                );
                let card_r = ((1.0 - t) * 28.0).clamp(0.0, 28.0).round() as u8;
                let card_col = Color32::from_rgba_unmultiplied(
                    tokens.surface_container_low.r(),
                    tokens.surface_container_low.g(),
                    tokens.surface_container_low.b(),
                    (va * 245.0).round() as u8,
                );
                layer.rect_filled(card_rect, CornerRadius::same(card_r), card_col);
            }

            // Continuous hero-element interpolation: center (84x84 * pop_t) -> top-left rail slot (44x44)
            let start_center = pos2(screen_rect.center().x, screen_rect.center().y - 18.0);
            let end_center = pos2(screen_rect.left() + 38.0, screen_rect.top() + 36.0);
            let cur_center = pos2(
                start_center.x + (end_center.x - start_center.x) * t,
                start_center.y + (end_center.y - start_center.y) * t,
            );
            let start_sz = 84.0 * pop_t.clamp(0.7, 1.08);
            let cur_size = start_sz + (44.0 - start_sz) * t;

            if let Some(ref tex) = self.state.monet_logo_tex {
                let logo_r = Rect::from_center_size(cur_center, vec2(cur_size, cur_size));
                layer.image(
                    tex.id(),
                    logo_r,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }

            // Polygon loader fades out cleanly as the logo flies away
            let loader_alpha = (1.0 - t * 2.2).clamp(0.0, 1.0) * ((pop_t - 0.72) / 0.28).clamp(0.0, 1.0);
            if loader_alpha > 0.02 {
                let poly_col = Color32::from_rgba_unmultiplied(
                    tokens.primary.r(),
                    tokens.primary.g(),
                    tokens.primary.b(),
                    (loader_alpha * 255.0) as u8,
                );
                draw_m3_polygon_loader(
                    ctx,
                    &layer,
                    Id::new("splash-poly"),
                    pos2(start_center.x, start_center.y + 66.0),
                    14.0,
                    self.start_instant.elapsed().as_secs_f32(),
                    poly_col,
                );
            }
        }

        // Independent player viewport
        ui::player::render_player_viewport(&mut self.state, ctx, &tokens, &self.gl_renderer);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.state.save_settings();
        self.state.progress_store.save(&self.state.paths);
        if let Some(mpv) = &self.state.mpv {
            let _ = mpv.stop();
            mpv.destroy_opengl();
        }
    }
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let options = eframe::NativeOptions {
        centered: true,
        persist_window: false,
        viewport: egui::ViewportBuilder::default()
            .with_title("BiliDesk-Q")
            .with_decorations(false)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([840.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "BiliDesk-Q",
        options,
        Box::new(|cc| Ok(Box::new(BiliDeskApp::new(cc)))),
    )
}
