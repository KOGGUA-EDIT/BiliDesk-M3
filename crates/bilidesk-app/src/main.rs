#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod state;
mod theme;
mod ui;
mod video;

use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, CornerRadius, Id, LayerId, Order, Rect, pos2, vec2};
use parking_lot::Mutex;

use crate::state::AppState;
use crate::theme::{
    SpringSpec, build_monet_logo_texture, configure_fonts, draw_m3_polygon_loader,
    handle_frameless_resize, spring, spring_reset, Md3Tokens,
};
use crate::video::GlVideoRenderer;

struct BiliDeskApp {
    state: AppState,
    gl_renderer: Arc<Mutex<GlVideoRenderer>>,
    start_instant: Instant,
    splash_frames: u32,
    splash_elapsed: f32,
    splash_done: bool,
}

impl BiliDeskApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = AppState::new(cc.egui_ctx.clone());
        configure_fonts(&cc.egui_ctx, &state.settings.ui_font_family);
        Self {
            state,
            gl_renderer: Arc::new(Mutex::new(GlVideoRenderer::default())),
            start_instant: Instant::now(),
            splash_frames: 0,
            splash_elapsed: 0.0,
            splash_done: false,
        }
    }
}

impl eframe::App for BiliDeskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.drain_events(ctx);

        let system_dark = ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&self.state.settings, system_dark);
        tokens.apply(ctx);

        // Rebuild Monet-recolored top-left original logo whenever primary color changes
        if self.state.monet_logo_tex.is_none() || self.state.monet_logo_color != tokens.primary {
            self.state.monet_logo_tex = build_monet_logo_texture(ctx, tokens.primary);
            self.state.monet_logo_color = tokens.primary;
        }

        let screen_rect = ctx.screen_rect();
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let dt = ctx.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.05);

        // --- Vismos-style Unified M3 Container-Transform Launch Scale-Up Animation ---
        let mut splash_expand_t = 1.0_f32;
        let mut splash_veil_alpha = 0.0_f32;
        let mut splash_pop_t = 1.0_f32;
        if !self.splash_done {
            self.splash_frames = self.splash_frames.saturating_add(1);
            if self.splash_frames <= 2 {
                spring_reset(ctx, Id::new("m3-splash-pop"), 0.0, 2.2);
                spring_reset(ctx, Id::new("m3-splash-expand"), 0.0, 0.0);
                spring_reset(ctx, Id::new("m3-splash-fade"), 1.0, 0.0);
                splash_pop_t = 0.0;
                splash_expand_t = 0.0;
                splash_veil_alpha = 1.0;
            } else {
                self.splash_elapsed += dt.min(0.033);
                let start_expand = self.splash_elapsed >= 0.36;
                splash_pop_t = spring(
                    ctx,
                    Id::new("m3-splash-pop"),
                    1.0,
                    SpringSpec::EXPRESSIVE_FAST_SPATIAL,
                );
                splash_expand_t = spring(
                    ctx,
                    Id::new("m3-splash-expand"),
                    if start_expand { 1.0 } else { 0.0 },
                    SpringSpec::SPLASH_EXPAND,
                );
                let start_fade = start_expand && splash_expand_t >= 0.94;
                splash_veil_alpha = spring(
                    ctx,
                    Id::new("m3-splash-fade"),
                    if start_fade { 0.0 } else { 1.0 },
                    SpringSpec {
                        damping: 1.0,
                        stiffness: 340.0,
                    },
                );
                if start_fade && splash_expand_t >= 0.995 && splash_veil_alpha <= 0.01 {
                    self.splash_done = true;
                }
            }
            ctx.request_repaint();
        }

        // 8-way frameless window edge resize
        if self.splash_done {
            handle_frameless_resize(ctx, screen_rect, is_maximized);
        }

        let reveal_ui = self.splash_done || splash_expand_t >= 0.90;
        if reveal_ui {
            ui::render_main_window(&mut self.state, ctx, &tokens, is_maximized);
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(tokens.surface_container_lowest))
                .show(ctx, |_| {});
        }

        // Paint startup scale-up container & veil overlay cleanly on top during launch
        if !self.splash_done && splash_veil_alpha > 0.005 {
            let pop = 0.84 + 0.16 * splash_pop_t.clamp(0.0, 1.15);
            let card_side = 216.0 * pop;
            let ex = splash_expand_t.clamp(0.0, 1.0);
            let cur_w = (card_side + (screen_rect.width() - card_side) * ex).round();
            let cur_h = (card_side + (screen_rect.height() - card_side) * ex).round();
            let r = (44.0 * (1.0 - ex)).clamp(0.0, 48.0).round() as u8;
            let active_rect = Rect::from_center_size(screen_rect.center(), vec2(cur_w, cur_h));

            let layer = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("m3-splash-veil")));
            let alpha_u8 = (splash_veil_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            let bg = Color32::from_rgba_unmultiplied(
                tokens.surface_container_low.r(),
                tokens.surface_container_low.g(),
                tokens.surface_container_low.b(),
                alpha_u8,
            );
            layer.rect_filled(active_rect, CornerRadius::same(r), bg);

            // Center Monet logo + M3 Expressive 7-shape morphing polygon loader
            let logo_alpha = ((1.0 - ex * 1.4).clamp(0.0, 1.0) * splash_veil_alpha).clamp(0.0, 1.0);
            if logo_alpha > 0.02 {
                let c = active_rect.center();
                if let Some(ref tex) = self.state.monet_logo_tex {
                    let logo_r = Rect::from_center_size(pos2(c.x, c.y - 22.0), vec2(72.0, 72.0));
                    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (logo_alpha * 255.0) as u8);
                    layer.image(
                        tex.id(),
                        logo_r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        tint,
                    );
                }
                let poly_col = Color32::from_rgba_unmultiplied(
                    tokens.primary.r(),
                    tokens.primary.g(),
                    tokens.primary.b(),
                    (logo_alpha * 255.0) as u8,
                );
                draw_m3_polygon_loader(
                    ctx,
                    &layer,
                    Id::new("splash-poly"),
                    pos2(c.x, c.y + 42.0),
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
