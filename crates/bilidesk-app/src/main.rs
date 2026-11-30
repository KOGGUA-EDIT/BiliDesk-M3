#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod state;
mod theme;
mod ui;
mod video;

use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, Id, LayerId, Order, Rect, pos2, vec2};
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

        // --- Seamless Hero-Logo Launch Animation (ZERO black background!) ---
        // Phase 1 (0.00s -> 0.34s): Monet cat logo + 7-shape polygon loader centered on clean M3 surface.
        // Phase 2 (0.34s -> ~0.78s): The EXACT same logo flies & shrinks continuously into the top-left
        //                            rail slot while the veil smoothly fades out to reveal the live UI!
        let mut fly_t = 1.0_f32;
        let mut veil_alpha = 0.0_f32;
        if !self.splash_done {
            self.splash_frames = self.splash_frames.saturating_add(1);
            if self.splash_frames <= 1 {
                spring_reset(ctx, Id::new("m3-splash-fly"), 0.0, 0.0);
                spring_reset(ctx, Id::new("m3-splash-veil"), 1.0, 0.0);
                fly_t = 0.0;
                veil_alpha = 1.0;
            } else {
                self.splash_elapsed += dt.min(0.033);
                let start_fly = self.splash_elapsed >= 0.32;
                fly_t = spring(
                    ctx,
                    Id::new("m3-splash-fly"),
                    if start_fly { 1.0 } else { 0.0 },
                    SpringSpec::SPLASH_EXPAND,
                );
                let start_fade = start_fly && fly_t >= 0.35;
                veil_alpha = spring(
                    ctx,
                    Id::new("m3-splash-veil"),
                    if start_fade { 0.0 } else { 1.0 },
                    SpringSpec {
                        damping: 1.0,
                        stiffness: 320.0,
                    },
                );
                if start_fade && fly_t >= 0.992 && veil_alpha <= 0.01 {
                    self.splash_done = true;
                }
            }
            ctx.request_repaint();
        }

        // 8-way frameless window edge resize
        if self.splash_done {
            handle_frameless_resize(ctx, screen_rect, is_maximized);
        }

        // Render live UI immediately (suppressing rail logo until the flying hero logo docks!)
        let hide_rail_logo = !self.splash_done;
        ui::render_main_window(&mut self.state, ctx, &tokens, is_maximized, hide_rail_logo);

        // Seamless Hero Logo + Surface Veil overlay during launch
        if !self.splash_done {
            let layer = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("m3-splash-veil")));

            if veil_alpha > 0.005 {
                let bg = Color32::from_rgba_unmultiplied(
                    tokens.surface.r(),
                    tokens.surface.g(),
                    tokens.surface.b(),
                    (veil_alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
                );
                layer.rect_filled(screen_rect, 0.0, bg);
            }

            // Continuous hero-element interpolation: center (84x84) -> top-left rail slot (44x44)
            let t = fly_t.clamp(0.0, 1.0);
            let start_center = pos2(screen_rect.center().x, screen_rect.center().y - 18.0);
            // Exact top-left logo center inside the 76px rail (margin x=10, y=14, centered in 56px -> x=38, y=36)
            let end_center = pos2(screen_rect.left() + 38.0, screen_rect.top() + 36.0);
            let cur_center = pos2(
                start_center.x + (end_center.x - start_center.x) * t,
                start_center.y + (end_center.y - start_center.y) * t,
            );
            let cur_size = 84.0 + (44.0 - 84.0) * t;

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
            let loader_alpha = (1.0 - t * 2.2).clamp(0.0, 1.0);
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
