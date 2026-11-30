#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod state;
mod theme;
mod ui;
mod video;

use std::sync::Arc;

use parking_lot::Mutex;

use crate::state::AppState;
use crate::theme::{configure_fonts, Md3Tokens};
use crate::video::GlVideoRenderer;

struct BiliDeskApp {
    state: AppState,
    gl_renderer: Arc<Mutex<GlVideoRenderer>>,
}

impl BiliDeskApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = AppState::new(cc.egui_ctx.clone());
        configure_fonts(&cc.egui_ctx, &state.settings.ui_font_family);
        Self {
            state,
            gl_renderer: Arc::new(Mutex::new(GlVideoRenderer::default())),
        }
    }
}

impl eframe::App for BiliDeskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.drain_events(ctx);

        let system_dark = ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&self.state.settings, system_dark);
        tokens.apply(ctx);

        ui::render_main_window(&mut self.state, ctx, &tokens);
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
