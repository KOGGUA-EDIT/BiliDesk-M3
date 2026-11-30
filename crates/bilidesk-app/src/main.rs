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

        // Load 30MB Windows CJK fonts on a background thread
        let async_fonts: Arc<Mutex<Option<egui::FontDefinitions>>> = Arc::new(Mutex::new(None));
        let fonts_slot = async_fonts.clone();
        let font_fam = state.settings.ui_font_family.clone();
        let repaint_ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let defs = build_cjk_fonts(&font_fam);
            *fonts_slot.lock() = Some(defs);
            repaint_ctx.request_repaint();
        });

        let system_dark = cc.egui_ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&state.settings, system_dark);
        tokens.apply(&cc.egui_ctx);
        state.monet_logo_tex = build_monet_logo_texture(&cc.egui_ctx, tokens.primary);
        state.monet_logo_color = tokens.primary;
        platform::sync_windows_dwm_chrome(tokens.is_dark);

        let cached_surface_rgba = tokens.surface.to_normalized_gamma_f32();
        spring_reset(&cc.egui_ctx, Id::new("m3-splash-pop"), 0.78, 0.0);
        spring_reset(&cc.egui_ctx, Id::new("m3-splash-fly"), 0.0, 0.0);
        spring_reset(&cc.egui_ctx, Id::new("m3-splash-fade"), 1.0, 0.0);

        Self {
            state,
            gl_renderer: Arc::new(Mutex::new(GlVideoRenderer::default())),
            async_fonts,
            fonts_ready: false,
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
        // Exact MD3 surface color from frame 0 -> zero black/gray/white flash on OpenGL!
        self.cached_surface_rgba
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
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

        if self.last_dwm_sync.elapsed() >= Duration::from_millis(200) {
            self.last_dwm_sync = Instant::now();
            platform::sync_windows_dwm_chrome(tokens.is_dark);
        }

        if self.state.monet_logo_tex.is_none() || self.state.monet_logo_color != tokens.primary {
            self.state.monet_logo_tex = build_monet_logo_texture(ctx, tokens.primary);
            self.state.monet_logo_color = tokens.primary;
        }

        let screen_rect = ctx.screen_rect();
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let dt = ctx.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.033);

        // --- Clean Opaque OpenGL Launch Animation (ZERO gray/black box, ZERO position jump!) ---
        let mut pop_t = 1.0_f32;
        let mut fly_t = 1.0_f32;
        let mut veil_alpha = 0.0_f32;
        let mut reveal_ui = self.splash_done;
        if !self.splash_done {
            self.splash_frames = self.splash_frames.saturating_add(1);
            if self.splash_frames <= 1 {
                // Force winit frameless window to apply exact 1280x800 size on frame 1
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1280.0, 800.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos2(160.0, 90.0)));
                platform::sync_windows_dwm_chrome(tokens.is_dark);
                pop_t = 0.78;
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
                let start_fly = self.fonts_ready && self.splash_elapsed >= 0.38;
                fly_t = spring(
                    ctx,
                    Id::new("m3-splash-fly"),
                    if start_fly { 1.0 } else { 0.0 },
                    SpringSpec::SPLASH_EXPAND,
                );
                let start_fade = start_fly && fly_t >= 0.20;
                reveal_ui = start_fly;
                veil_alpha = spring(
                    ctx,
                    Id::new("m3-splash-fade"),
                    if start_fade { 0.0 } else { 1.0 },
                    SpringSpec {
                        damping: 1.0,
                        stiffness: 320.0,
                    },
                );
                if start_fade && fly_t >= 0.992 && veil_alpha <= 0.008 {
                    self.splash_done = true;
                    reveal_ui = true;
                }
            }
            ctx.request_repaint();
        }

        if self.splash_done {
            handle_frameless_resize(ctx, screen_rect, is_maximized);
        }

        if !reveal_ui {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(tokens.surface))
                .show(ctx, |_ui| {});
        } else {
            let hide_rail_logo = !self.splash_done;
            ui::render_main_window(&mut self.state, ctx, &tokens, is_maximized, hide_rail_logo);
        }

        // Seamless Hero Logo Flight + Surface Veil Fade (zero nested boxes!)
        if !self.splash_done {
            let layer = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("m3-launch-splash")));
            let va = veil_alpha.clamp(0.0, 1.0);
            if va > 0.005 {
                let bg = Color32::from_rgba_unmultiplied(
                    tokens.surface.r(),
                    tokens.surface.g(),
                    tokens.surface.b(),
                    (va * 255.0).round() as u8,
                );
                layer.rect_filled(screen_rect, 0.0, bg);
            }

            let t = fly_t.clamp(0.0, 1.0);
            let start_center = pos2(screen_rect.center().x, screen_rect.center().y - 16.0);
            let end_center = pos2(screen_rect.left() + 38.0, screen_rect.top() + 36.0);
            let cur_center = pos2(
                start_center.x + (end_center.x - start_center.x) * t,
                start_center.y + (end_center.y - start_center.y) * t,
            );
            let start_sz = 84.0 * pop_t.clamp(0.75, 1.06);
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

            let loader_alpha = (1.0 - t * 2.4).clamp(0.0, 1.0) * va;
            if loader_alpha > 0.02 {
                let poly_col = Color32::from_rgba_unmultiplied(
                    tokens.primary.r(),
                    tokens.primary.g(),
                    tokens.primary.b(),
                    (loader_alpha * 255.0).round() as u8,
                );
                draw_m3_polygon_loader(
                    ctx,
                    &layer,
                    Id::new("splash-poly"),
                    pos2(start_center.x, start_center.y + 66.0),
                    14.0,
                    self.splash_elapsed,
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
        persist_window: false,
        viewport: egui::ViewportBuilder::default()
            .with_title("BiliDesk-Q")
            .with_decorations(false)
            .with_position([160.0, 90.0])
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
