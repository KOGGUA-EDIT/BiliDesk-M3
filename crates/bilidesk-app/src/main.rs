#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod platform;
mod state;
mod theme;
mod ui;
mod video;
mod wayland_chrome;

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Id, LayerId, Order, Painter, Rect, pos2, vec2};
use parking_lot::Mutex;

use crate::state::AppState;
use crate::theme::{
    Md3Tokens, SpringSpec, build_cjk_fonts, build_monet_logo_texture, draw_m3_polygon_loader,
    handle_frameless_resize, spring, spring_reset,
};
use crate::video::VideoTextureRenderer;

struct BiliDeskApp {
    state: AppState,
    video_renderer: Arc<Mutex<VideoTextureRenderer>>,
    async_fonts: Arc<Mutex<Option<egui::FontDefinitions>>>,
    fonts_ready: bool,
    last_dwm_sync: Instant,
    last_dwm_dark: bool,
    splash_frames: u32,
    splash_elapsed: f32,
    splash_done: bool,
    wayland_chrome: Option<wayland_chrome::WaylandDynamicChrome>,
    last_screen_size: egui::Vec2,
    last_ppp: f32,
    last_minimized: bool,
    last_maximized: bool,
    resize_settle_frames: u8,
}

impl BiliDeskApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut state = AppState::new(cc.egui_ctx.clone());

        // Initialize real-time GPU super-resolution WGSL pipeline on wgpu render state
        if let Some(wgpu_state) = &cc.wgpu_render_state {
            let target_fmt = wgpu_state.target_format;
            state.wgpu_target_format = Some(target_fmt);
            let sr_res = crate::video::super_res::SuperResResources::new(
                &wgpu_state.device,
                target_fmt,
            );
            wgpu_state
                .renderer
                .write()
                .callback_resources
                .insert(sr_res);
        }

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
        let font_scale = state.settings.ui_font_size_percent;
        let repaint_ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let defs = crate::theme::build_cjk_fonts_scaled(&font_fam, font_scale);
            *fonts_slot.lock() = Some(defs);
            repaint_ctx.request_repaint();
        });

        let system_dark = cc.egui_ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&state.settings, system_dark);
        tokens.apply(&cc.egui_ctx);
        let wayland_chrome = wayland_chrome::WaylandDynamicChrome::try_new(cc);
        if wayland_chrome.is_some() {
            platform::linux_mark_dynamic_chrome_active();
        } else {
            // Immediately enforce pure WS_POPUP before frame 1 so Windows NEVER shows a rectangular border shadow on launch!
            platform::sync_windows_dwm_chrome(tokens.is_dark);
        }
        state.monet_logo_tex = build_monet_logo_texture(&cc.egui_ctx, tokens.primary);
        state.monet_logo_color = tokens.primary;

        Self {
            state,
            video_renderer: Arc::new(Mutex::new(VideoTextureRenderer::default())),
            async_fonts,
            fonts_ready: false,
            last_dwm_sync: Instant::now(),
            last_dwm_dark: tokens.is_dark,
            splash_frames: 0,
            splash_elapsed: 0.0,
            splash_done: false,
            wayland_chrome,
            last_screen_size: egui::Vec2::ZERO,
            last_ppp: 1.0,
            last_minimized: false,
            last_maximized: false,
            resize_settle_frames: 0,
        }
    }
}

/// Soft layered Material Design 3 drop shadow around a rounded transparent Vulkan window/card.
fn paint_m3_window_shadow(painter: &Painter, rect: Rect, radius: u8, is_dark: bool, alpha: f32) {
    let base_a = if is_dark { 38.0 } else { 22.0 } * alpha.clamp(0.0, 1.0);
    for (i, expand) in [12.0_f32, 8.0, 4.5, 2.0].iter().enumerate() {
        let a = (base_a * (0.28 + i as f32 * 0.22)).round().clamp(0.0, 255.0) as u8;
        if a > 0 {
            let r = rect.expand(*expand).translate(vec2(0.0, *expand * 0.25));
            painter.rect_filled(
                r,
                CornerRadius::same(radius.saturating_add((*expand * 0.5) as u8)),
                Color32::from_rgba_unmultiplied(0, 0, 0, a),
            );
        }
    }
}

impl eframe::App for BiliDeskApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Pure transparent Vulkan swapchain: allows 216x216 squircle splash card & rounded shell
        // to composite natively over Windows desktop with ZERO black/gray frame!
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.fonts_ready {
            if let Some(defs) = self.async_fonts.lock().take() {
                ctx.set_fonts(defs);
                self.fonts_ready = true;
            }
        }

        self.state.drain_events(ctx);

        let is_minimized = if cfg!(target_os = "windows") {
            ctx.input(|i| i.viewport().minimized.unwrap_or(false))
        } else {
            false
        };
        if is_minimized {
            if !self.last_minimized {
                self.video_renderer.lock().set_minimized(true);
            }
            self.last_minimized = true;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |_ui| {});
            return;
        }
        if self.last_minimized {
            self.last_minimized = false;
            self.video_renderer.lock().set_minimized(false);
            self.resize_settle_frames = 12;
            ctx.request_repaint();
        }

        // Fix Windows Chinese Pinyin IME commit-drop & Enter-apostrophe bugs globally across all TextEdits
        crate::theme::sanitize_ime_events(ctx);

        // Apply user-configured mouse wheel scroll strength globally across all ScrollAreas
        let wheel_scale = (self.state.settings.wheel_speed_percent as f32 / 100.0).clamp(0.5, 5.0);
        if (wheel_scale - 1.0).abs() > 0.01 {
            ctx.input_mut(|i| {
                i.smooth_scroll_delta *= wheel_scale;
                i.raw_scroll_delta *= wheel_scale;
            });
        }

        let system_dark = ctx.style().visuals.dark_mode;
        let tokens = Md3Tokens::from_settings(&self.state.settings, system_dark);
        tokens.apply(ctx);

        if self.last_dwm_dark != tokens.is_dark
            || self.last_dwm_sync.elapsed() >= Duration::from_millis(2500)
        {
            self.last_dwm_sync = Instant::now();
            self.last_dwm_dark = tokens.is_dark;
            if self.wayland_chrome.is_none() {
                platform::sync_windows_dwm_chrome(tokens.is_dark);
            }
        }

        if self.state.monet_logo_tex.is_none() || self.state.monet_logo_color != tokens.primary {
            self.state.monet_logo_tex = build_monet_logo_texture(ctx, tokens.primary);
            self.state.monet_logo_color = tokens.primary;
        }

        let screen_rect = ctx.screen_rect();
        let is_maximized = platform::is_main_window_maximized()
            || ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let cur_ppp = ctx.pixels_per_point();
        if screen_rect.size() != self.last_screen_size
            || (cur_ppp - self.last_ppp).abs() > 0.001
            || is_maximized != self.last_maximized
        {
            self.last_screen_size = screen_rect.size();
            self.last_ppp = cur_ppp;
            self.last_maximized = is_maximized;
            self.resize_settle_frames = 12;
        }
        if self.resize_settle_frames > 0 {
            self.resize_settle_frames -= 1;
            ctx.request_repaint();
        }
        let win_rect = screen_rect;
        let win_radius: u8 = if is_maximized { 0 } else { 14 };
        let dt = ctx.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.033);

        // --- Exact Vismos Vulkan Container-Transform Launch (~1.05s total) ---
        // Frames 1~3: Completely invisible transparent window while Vulkan swapchain & fonts settle.
        // Phase 1 (0.00s -> 0.45s): 216x216 M3 squircle pops in over desktop with Monet logo + AA polygon.
        // Phase 2 (0.45s -> ~0.78s): 216x216 card expands elastically to full `win_rect` (radius 44 -> 16).
        // Phase 3 (~0.75s -> ~1.05s): Live UI mounts strictly once expanded, veil fades out, logo docks top-left!
        let mut splash_expand_t = 1.0_f32;
        let mut splash_veil_alpha = 0.0_f32;
        let mut splash_enter_alpha = 1.0_f32;
        let mut splash_pop_t = 1.0_f32;
        if !self.splash_done {
            self.splash_frames = self.splash_frames.saturating_add(1);
            if self.splash_frames <= 3 {
                if self.splash_frames == 1 && (screen_rect.width() < 840.0 || screen_rect.height() < 600.0) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1280.0, 800.0)));
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos2(160.0, 90.0)));
                }
                spring_reset(ctx, Id::new("m3-splash-pop"), 0.0, 2.4);
                spring_reset(ctx, Id::new("m3-splash-enter"), 0.0, 0.0);
                spring_reset(ctx, Id::new("m3-splash-expand"), 0.0, 0.0);
                spring_reset(ctx, Id::new("m3-splash-fade"), 1.0, 0.0);
                splash_enter_alpha = 0.0;
                splash_pop_t = 0.0;
                splash_expand_t = 0.0;
                splash_veil_alpha = 1.0;
            } else {
                self.splash_elapsed += dt;
                let start_expand = self.splash_elapsed >= 0.45 && self.fonts_ready;
                splash_pop_t = spring(
                    ctx,
                    Id::new("m3-splash-pop"),
                    1.0,
                    SpringSpec::EXPRESSIVE_FAST_SPATIAL,
                );
                splash_enter_alpha = spring(
                    ctx,
                    Id::new("m3-splash-enter"),
                    1.0,
                    SpringSpec {
                        damping: 1.0,
                        stiffness: 520.0,
                    },
                )
                .clamp(0.0, 1.0);
                splash_expand_t = spring(
                    ctx,
                    Id::new("m3-splash-expand"),
                    if start_expand { 1.0 } else { 0.0 },
                    SpringSpec {
                        damping: 0.94,
                        stiffness: 360.0,
                    },
                );
                let start_fade = start_expand && splash_expand_t >= 0.96;
                splash_veil_alpha = spring(
                    ctx,
                    Id::new("m3-splash-fade"),
                    if start_fade { 0.0 } else { 1.0 },
                    SpringSpec {
                        damping: 1.0,
                        stiffness: 340.0,
                    },
                );
                if start_fade && splash_expand_t >= 0.995 && splash_veil_alpha <= 0.008 {
                    self.splash_done = true;
                    if let Some(ref wc) = self.wayland_chrome {
                        wc.clear();
                    } else {
                        platform::linux_restore_window_chrome(0, true);
                    }
                }
            }
            ctx.request_repaint();
        }

        let (active_rect, active_radius, expand_frac) = if self.splash_done {
            (win_rect, win_radius, 1.0_f32)
        } else {
            let pop = 0.84 + 0.16 * splash_pop_t.clamp(0.0, 1.15);
            let card_side = 216.0 * pop;
            let ex = splash_expand_t.clamp(0.0, 1.0);
            let cur_w = card_side + (win_rect.width() - card_side) * ex;
            let cur_h = card_side + (win_rect.height() - card_side) * ex;
            let r = (44.0 + (f32::from(win_radius) - 44.0) * ex)
                .clamp(0.0, 52.0)
                .round() as u8;
            (
                Rect::from_center_size(win_rect.center(), vec2(cur_w, cur_h)),
                r,
                ex,
            )
        };

        let reveal_ui = self.splash_done || expand_frac >= 0.95;

        if self.splash_done {
            handle_frameless_resize(ctx, win_rect, is_maximized);
        }

        // 单窗口模式下播放器占满主窗口，跳过主界面渲染以避免重复 CentralPanel / 侧栏冲突
        let inline_player_active =
            self.state.settings.single_window_mode && self.state.player.window_open;

        if !reveal_ui {
            // Keep outside of the 216x216 expanding splash card 100% transparent over desktop!
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |_ui| {});
        } else if inline_player_active {
            // 播放器会在下方 render_player_inline 中自行绘制 CentralPanel
        } else {
            let hide_rail_logo = !self.splash_done;
            ui::render_main_window(&mut self.state, ctx, &tokens, is_maximized, hide_rail_logo);
        }

        if !self.splash_done {
            if let Some(ref wc) = self.wayland_chrome {
                if self.splash_frames <= 3 {
                    wc.set_chrome(Rect::ZERO, 0.0, 0.0, 0.0);
                } else {
                    let a = splash_enter_alpha.clamp(0.0, 1.0);
                    wc.set_chrome(active_rect, f32::from(active_radius), a, a);
                }
            }
        }

        // Vismos Launch Splash Overlay on the EXACT `active_rect` & `active_radius`
        let effective_veil = (splash_enter_alpha * splash_veil_alpha).clamp(0.0, 1.0);
        if !self.splash_done && effective_veil > 0.004 {
            let layer = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("m3-launch-splash")));
            let veil_a = (effective_veil * 255.0).round() as u8;

            if self.wayland_chrome.is_none() {
                let shadow_fade = ((0.96 - expand_frac) / 0.22).clamp(0.0, 1.0);
                if shadow_fade > 0.01 {
                    paint_m3_window_shadow(
                        &layer,
                        active_rect,
                        active_radius,
                        tokens.is_dark,
                        effective_veil * shadow_fade,
                    );
                }
            }

            let bg_col = Color32::from_rgba_unmultiplied(
                tokens.surface_container.r(),
                tokens.surface_container.g(),
                tokens.surface_container.b(),
                veil_a,
            );
            layer.rect_filled(active_rect, CornerRadius::same(active_radius), bg_col);

            // Continuous hero-element flight: centered in squircle (80x80) -> top-left rail slot (44x44)
            let fly_t = expand_frac.clamp(0.0, 1.0);
            let start_center = pos2(active_rect.center().x, active_rect.center().y - 16.0);
            let measured_logo = ctx.data(|d| d.get_temp::<Rect>(Id::new("bili-rail-logo-rect")));
            let (end_center, end_size) = match measured_logo {
                Some(r) => (r.center(), r.width()),
                None => (pos2(screen_rect.left() + 34.0, screen_rect.top() + 36.0), 44.0),
            };
            let cur_center = pos2(
                start_center.x + (end_center.x - start_center.x) * fly_t,
                start_center.y + (end_center.y - start_center.y) * fly_t,
            );
            let cur_size = 80.0 + (end_size - 80.0) * fly_t;

            if let Some(ref tex) = self.state.monet_logo_tex {
                let logo_a = (splash_enter_alpha * 255.0).round() as u8;
                let logo_r = Rect::from_center_size(cur_center, vec2(cur_size, cur_size));
                layer.image(
                    tex.id(),
                    logo_r,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_rgba_unmultiplied(255, 255, 255, logo_a),
                );
            }

            let loader_alpha = (1.0 - fly_t * 2.4).clamp(0.0, 1.0) * effective_veil;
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
                    pos2(start_center.x, start_center.y + 62.0),
                    14.0,
                    self.splash_elapsed,
                    poly_col,
                );
            }
        }

        // Independent player viewport (or in-main-window player when single-window mode is on)
        if self.state.settings.single_window_mode {
            ui::player::render_player_inline(&mut self.state, ctx, &tokens, &self.video_renderer);
        } else {
            ui::player::render_player_viewport(&mut self.state, ctx, &tokens, &self.video_renderer);
        }
    }

    fn on_exit(&mut self) {
        platform::hide_all_process_windows();
        self.state.save_settings();
        self.state.progress_store.save(&self.state.paths);
        if let Some(mpv) = &self.state.mpv {
            let _ = mpv.stop();
            mpv.destroy_opengl();
        }
    }
}

fn main() -> eframe::Result<()> {
    // Headless CI / packaging verification mode (`BiliDesk-M3 --smoke-test`):
    // verifies libmpv loads cleanly, initializes software render context, and accepts controls.
    if std::env::args().any(|a| a == "--smoke-test") {
        match bili_mpv::MpvPlayer::new("no") {
            Ok(mpv) => {
                if let Err(e) = mpv.init_software(|| {}) {
                    eprintln!("BiliDesk-M3 smoke-test FAILED (init_software): {e}");
                    std::process::exit(1);
                }
                if let Err(e) = mpv.set_volume(80.0).and_then(|_| mpv.set_mute(true)) {
                    eprintln!("BiliDesk-M3 smoke-test FAILED (control): {e}");
                    std::process::exit(1);
                }
                mpv.destroy_opengl();
                println!("BiliDesk-M3 smoke-test OK");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("BiliDesk-M3 smoke-test FAILED (libmpv load): {e}");
                std::process::exit(1);
            }
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // Prefer Vulkan on Windows for transparent frameless windows, with seamless DX12 fallback
    // on older GPUs / RDP / VMs where Vulkan ICD may be absent.
    // On Linux/Wayland, Mailbox avoids blocking in Fifo when a compositor throttles frame callbacks
    // on unfocused/minimized surfaces, while avoiding unthrottled Immediate spin.
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    #[cfg(windows)]
    if let egui_wgpu::WgpuSetup::CreateNew(ref mut setup) = wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends =
            egui_wgpu::wgpu::Backends::VULKAN | egui_wgpu::wgpu::Backends::DX12;
    }
    #[cfg(target_os = "linux")]
    {
        let backend_env = std::env::var("WGPU_BACKEND").unwrap_or_default().to_ascii_lowercase();
        let sw_gl = backend_env == "gl"
            || backend_env == "gles"
            || std::env::var("LIBGL_ALWAYS_SOFTWARE").ok().as_deref() == Some("1")
            || !std::path::Path::new("/dev/dri").exists();
        wgpu_options.present_mode = if sw_gl {
            egui_wgpu::wgpu::PresentMode::AutoVsync
        } else {
            egui_wgpu::wgpu::PresentMode::Mailbox
        };
    }

    let app_icon = image::load_from_memory(include_bytes!("../assets/logo.png"))
        .ok()
        .map(|img| {
            let rgba = img.resize_exact(128, 128, image::imageops::FilterType::Lanczos3).to_rgba8();
            egui::IconData {
                width: rgba.width(),
                height: rgba.height(),
                rgba: rgba.into_raw(),
            }
        });

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("BiliDesk-M3")
        // Wayland app_id / X11 WM_CLASS: without this the toplevel reports an empty class, so
        // compositor window rules (noborder / no_blur) and the .desktop StartupWMClass never match.
        .with_app_id("bilidesk-app")
        .with_decorations(false)
        .with_transparent(true)
        .with_position([160.0, 90.0])
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([840.0, 620.0]);
    if let Some(icon) = app_icon {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        persist_window: false,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "BiliDesk-M3",
        options,
        Box::new(|cc| Ok(Box::new(BiliDeskApp::new(cc)))),
    )
}
