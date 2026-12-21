use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::quality_label;
use bili_core::{
    format_count, format_duration, is_near_end, step_fast_forward_rate, PlayerTarget,
    SuperResolutionMode, QUALITY_OPTIONS,
};
use egui::{
    Align2, Area, Color32, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use parking_lot::Mutex;

use crate::state::{AppCmd, AppState, PlayerKind};
use crate::theme::{
    BiliActionIcon, M3BtnVariant, M3Icon, Md3Tokens, SpringSpec, WindowChromeAction,
    color_from_u32, draw_bili_action_icon, draw_hollow_play_triangle, draw_m3_icon,
    draw_m3_polygon_loader, draw_mini_danmaku_icon, draw_window_controls, font_medium,
    handle_frameless_resize, lerp_color, m3_button, m3_expressive_toggle_group, m3_icon_button,
    m3_icon_text_button, m3_slider_f32, m3_slider_u32, m3_speed_button, m3_stops_slider,
    m3_switch_row, m3_underline_tabs,
    paint_m3_ripple_rounded, render_extracted_highlights, spring, spring_reset, trigger_m3_ripple,
    STATE_HOVER,
};
use crate::ui::paint_circle_avatar;
use crate::video::VideoTextureRenderer;

pub fn render_player_viewport(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    video_renderer: &Arc<Mutex<VideoTextureRenderer>>,
) {
    if !state.player.window_open {
        return;
    }

    let title = match state.player.kind {
        PlayerKind::Video => state
            .player
            .detail
            .as_ref()
            .map(|d| format!("{} - BiliDesk-M3", d.title))
            .unwrap_or_else(|| "BiliDesk-M3 播放器".to_string()),
        PlayerKind::Live => state
            .player
            .live_room
            .as_ref()
            .map(|r| format!("[直播] {} - {}", r.uname, r.title))
            .unwrap_or_else(|| "BiliDesk-M3 直播间".to_string()),
        PlayerKind::Local => state
            .player
            .local_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| format!("{} - 本地播放", n.to_string_lossy()))
            .unwrap_or_else(|| "本地播放".to_string()),
        PlayerKind::None => "BiliDesk-M3 播放器".to_string(),
    };

    let mut builder = ViewportBuilder::default()
        .with_title(title)
        .with_app_id("bilidesk-app")
        .with_visible(true)
        .with_decorations(false)
        .with_transparent(true)
        .with_min_inner_size([320.0, 200.0]);
    static PLAYER_ICON: std::sync::OnceLock<Option<egui::IconData>> = std::sync::OnceLock::new();
    let icon_opt = PLAYER_ICON.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../assets/logo.png"))
            .ok()
            .map(|img| {
                let rgba = img
                    .resize_exact(128, 128, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
                egui::IconData {
                    width: rgba.width(),
                    height: rgba.height(),
                    rgba: rgba.into_raw(),
                }
            })
    });
    if let Some(icon) = icon_opt.clone() {
        builder = builder.with_icon(icon);
    }

    if state.player.mini_window {
        builder = builder
            .with_inner_size([420.0, 236.0])
            .with_always_on_top();
    } else {
        builder = builder.with_inner_size([1240.0, 720.0]);
    }

    let vp_id = ViewportId::from_hash_of("bilidesk_player_viewport");
    let vr_ref = video_renderer.clone();

    ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, _class| {
        tokens.apply(vp_ctx);

        // Fix Windows Chinese Pinyin IME commit-drop & Enter-apostrophe bugs inside player viewport too
        crate::theme::sanitize_ime_events(vp_ctx);

        // Apply user-configured mouse wheel scroll strength inside the player viewport too
        let wheel_scale = (state.settings.wheel_speed_percent as f32 / 100.0).clamp(0.5, 5.0);
        if (wheel_scale - 1.0).abs() > 0.01 {
            vp_ctx.input_mut(|i| {
                i.smooth_scroll_delta *= wheel_scale;
                i.raw_scroll_delta *= wheel_scale;
            });
        }

        // Sync DWM dark chrome & disable Win32 default stretch/fade transitions on first frames
        if state.player.viewport_warmup_frames < 2 {
            state.player.viewport_warmup_frames = state.player.viewport_warmup_frames.saturating_add(1);
            crate::platform::sync_windows_dwm_chrome(tokens.is_dark);
            if state.player.viewport_warmup_frames == 1 {
                // Player window opens shadow-less under Hyprland's launch rule; restore its
                // compositor shadow + border once the toplevel is mapped.
                crate::platform::linux_restore_window_chrome(350, true);
            }
            if state.player.viewport_warmup_frames == 2 {
                crate::platform::focus_player_window();
            }
            // Keep first 2 frames transparent while Vulkan swapchain settles (eliminates black flash!)
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(vp_ctx, |_ui| {});
            vp_ctx.request_repaint();
            return;
        }

        // Handle OS window close button -> trigger synchronized fade-out instead of instant vanish!
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            begin_close_player_window(state);
        }

        // Compute synchronized open / close animation alpha (content + shadow move in lockstep!)
        let mut window_alpha = 1.0_f32;
        if state.player.closing {
            let elapsed = state
                .player
                .close_started
                .map(|t| t.elapsed().as_secs_f32())
                .unwrap_or(0.2);
            let dur = 0.18_f32;
            if elapsed >= dur {
                crate::platform::hide_window_before_close(false);
                finalize_close_player_window(state);
                return;
            }
            let p = (elapsed / dur).clamp(0.0, 1.0);
            // Smooth ease-out fade for both content & shadow simultaneously
            window_alpha = (1.0 - p).powf(1.5);
            vp_ctx.request_repaint();
        } else if let Some(opened_at) = state.player.open_started {
            let elapsed = opened_at.elapsed().as_secs_f32();
            let dur = 0.20_f32;
            if elapsed < dur {
                let p = (elapsed / dur).clamp(0.0, 1.0);
                window_alpha = 1.0 - (1.0 - p).powi(3);
                vp_ctx.request_repaint();
            } else {
                state.player.open_started = None;
            }
        }

        player_window_body(vp_ctx, state, tokens, &vr_ref, window_alpha, false);
    });
}

/// 播放器窗口主体（独立副窗口与「单窗口模式」主窗口内嵌渲染共用）。
/// `inline == true` 时不绘制窗口阴影/圆角、不做无边框缩放、全屏改走主窗口 ViewportCommand，
/// 并把标题栏换成主窗口内的简化顶栏（无窗口控制键、无拖拽）。
fn player_window_body(
    ctx: &egui::Context,
    state: &mut AppState,
    tokens: &Md3Tokens,
    vr_ref: &Arc<Mutex<VideoTextureRenderer>>,
    window_alpha: f32,
    inline: bool,
) {
    let vp_ctx = ctx;
    let vp_maximized = !inline
        && (crate::platform::is_player_window_maximized()
            || ctx.input(|i| i.viewport().maximized.unwrap_or(false)));
    let screen_rect = ctx.screen_rect();
    if !inline {
        handle_frameless_resize(ctx, screen_rect, vp_maximized || state.player.fullscreen);
    }

    // Paint synchronized rounded surface + multi-layer MD3 drop shadow on transparent Vulkan canvas
    // (Windows DWM delayed drop shadow is disabled via DWMNCRP_DISABLED, so shadow & content move in 100% lockstep!)
    let is_win_maximized = if inline {
        crate::platform::is_main_window_maximized() || vp_maximized
    } else {
        vp_maximized
    };
    let win_r: u8 = if is_win_maximized || state.player.fullscreen { 0 } else { 14 };
    let bg_painter = ctx.layer_painter(LayerId::background());
    if win_r > 0 && !inline {
            let base_a = if tokens.is_dark { 42.0 } else { 24.0 } * window_alpha.clamp(0.0, 1.0);
            for (i, expand) in [8.0_f32, 5.0, 2.5].iter().enumerate() {
                let a = (base_a * (0.30 + i as f32 * 0.25)).round().clamp(0.0, 255.0) as u8;
                if a > 0 {
                    bg_painter.rect_filled(
                        screen_rect.shrink(1.0).expand(*expand * 0.12),
                        CornerRadius::same(win_r),
                        Color32::from_rgba_unmultiplied(0, 0, 0, a),
                    );
                }
            }
        }
        let surf_col = Color32::from_rgba_unmultiplied(
            tokens.surface.r(),
            tokens.surface.g(),
            tokens.surface.b(),
            (window_alpha * 255.0).round() as u8,
        );
        bg_painter.rect_filled(screen_rect, CornerRadius::same(win_r), surf_col);

        // Track pointer movement for fullscreen auto-hide control bar & cursor (0.5s)
        let pointer_delta_moved = vp_ctx.input(|i| i.pointer.delta().length_sq() > 1.0);
        if let Some(p) = vp_ctx.pointer_latest_pos() {
            let moved = pointer_delta_moved
                || state
                    .player
                    .last_pointer_pos
                    .map(|prev| prev.distance_sq(p) > 1.5)
                    .unwrap_or(true);
            if moved {
                state.player.last_pointer_move = Instant::now();
                state.player.last_pointer_pos = Some(p);
            }
        } else if pointer_delta_moved {
            state.player.last_pointer_move = Instant::now();
        }
        if vp_ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_down()) {
            state.player.last_pointer_move = Instant::now();
        }
        if (!state.player.fullscreen || state.player.closing) && state.player.cursor_hidden {
            vp_ctx.send_viewport_cmd(ViewportCommand::CursorVisible(true));
            state.player.cursor_hidden = false;
        }

        // Sync true borderless fullscreen ONLY on edge transition (never spam Wayland set_fullscreen every frame!)
        {
            let fs_key = Id::new(if inline { "player-inline-sent-fs" } else { "player-vp-sent-fs" });
            let want_fs = state.player.fullscreen;
            let last_sent = ctx.data(|d| d.get_temp::<bool>(fs_key));
            if last_sent != Some(want_fs) {
                ctx.data_mut(|d| d.insert_temp(fs_key, want_fs));
                if inline {
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(want_fs));
                } else {
                    #[cfg(target_os = "windows")]
                    crate::platform::set_player_window_fullscreen(want_fs, tokens.is_dark);
                    #[cfg(not(target_os = "windows"))]
                    vp_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(want_fs));
                }
            }
        }

        // Keyboard shortcuts inside player viewport
        if !state.player.closing {
            handle_player_shortcuts(state, vp_ctx);
        }

        // Tick playback progress, SponsorBlock skip, and AutoPlay countdown
        tick_player_policies(state, vp_ctx);

        // Animated / User-Resizable right Info Panel width (FillWindow smooth slide + interactive drag splitter!)
        let want_side_panel =
            !state.player.fullscreen && !state.player.fill_window && !state.player.mini_window;
        let max_side_w = (screen_rect.width() * 0.62).clamp(320.0, 760.0);
        let desired_side_w = state.settings.player_side_panel_width.clamp(260.0, max_side_w);
        let side_w = if state.player.side_panel_dragging && want_side_panel {
            spring_reset(vp_ctx, Id::new("player-side-panel-w"), desired_side_w, 0.0);
            desired_side_w
        } else {
            spring(
                vp_ctx,
                Id::new("player-side-panel-w"),
                if want_side_panel { desired_side_w } else { 0.0 },
                SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
            )
        };

        // Custom Frameless M3 Player Title Bar (Monet cat logo + Home button + history + window controls)
        if inline {
            if !state.player.fullscreen {
                let bar_fill = Color32::from_rgba_unmultiplied(
                    tokens.surface_container_low.r(),
                    tokens.surface_container_low.g(),
                    tokens.surface_container_low.b(),
                    (window_alpha * 255.0).round() as u8,
                );
                let inline_top_h = (48.0 * tokens.font_scale.max(1.0)).round();
                egui::TopBottomPanel::top("player_inline_top_bar")
                    .show_separator_line(false)
                    .exact_height(inline_top_h)
                    .frame(
                        egui::Frame::NONE
                            .fill(bar_fill)
                            .corner_radius(CornerRadius { nw: win_r, ne: win_r, sw: 0, se: 0 })
                            .inner_margin(egui::Margin::symmetric(12, 5)),
                    )
                    .show(ctx, |ui| {
                        ui.set_opacity(window_alpha);
                        let bar_rect = ui.max_rect();
                        // 主窗口无边框标题栏：整条可拖拽，双击最大化
                        let drag_rect = Rect::from_min_max(
                            bar_rect.min,
                            Pos2::new((bar_rect.right() - 260.0).max(bar_rect.left()), bar_rect.bottom()),
                        );
                        let drag_resp = ui.interact(
                            drag_rect,
                            egui::Id::new("player-inline-title-drag"),
                            Sense::click_and_drag(),
                        );
                        let main_maximized = crate::platform::is_main_window_maximized()
                            || ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        if drag_resp.double_clicked() {
                            #[cfg(target_os = "windows")]
                            crate::platform::toggle_main_window_maximize(tokens.is_dark);
                            #[cfg(not(target_os = "windows"))]
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!main_maximized));
                        } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }

                        ui.horizontal_centered(|ui| {
                            // 返回按钮：关闭播放并回到主窗口原页面（房子图标，保留搜索/动态等当前页面）
                            if m3_icon_button(ui, tokens, M3Icon::Home, false, 30.0, "回到主窗口").clicked()
                            {
                                begin_close_player_window(state);
                            }
                            ui.add_space(6.0);

                            // Prev / Next history vector icon buttons (Alt+Left / Alt+Right)
                            ui.add_enabled_ui(state.player.history_stack.can_back(), |ui| {
                                if m3_icon_button(ui, tokens, M3Icon::Prev, false, 30.0, "上一部 (Alt+←)").clicked()
                                {
                                    if let Some(t) = state.player.history_stack.back() {
                                        navigate_player_target(state, t);
                                    }
                                }
                            });
                            ui.add_enabled_ui(state.player.history_stack.can_forward(), |ui| {
                                if m3_icon_button(ui, tokens, M3Icon::Next, false, 30.0, "下一部 (Alt+→)").clicked()
                                {
                                    if let Some(t) = state.player.history_stack.forward() {
                                        navigate_player_target(state, t);
                                    }
                                }
                            });

                            ui.add_space(6.0);
                            let cur_title = match state.player.kind {
                                PlayerKind::Video => state
                                    .player
                                    .detail
                                    .as_ref()
                                    .map(|d| d.title.as_str())
                                    .unwrap_or("加载中..."),
                                PlayerKind::Live => state
                                    .player
                                    .live_room
                                    .as_ref()
                                    .map(|r| r.title.as_str())
                                    .unwrap_or("直播间"),
                                _ => "本地视频",
                            };
                            let short: String = cur_title.chars().take(42).collect();
                            ui.label(
                                RichText::new(short)
                                    .font(FontId::new(14.0, font_medium()))
                                    .color(tokens.on_surface),
                            );

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                // 主窗口窗口控制键（单窗口模式下播放器占据主窗口）
                                match draw_window_controls(ui, tokens, main_maximized, "main-inline") {
                                    WindowChromeAction::Minimize => {
                                        if !crate::platform::linux_minimize_window("bilidesk-app") {
                                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                                        }
                                    }
                                    WindowChromeAction::ToggleMaximize => {
                                        #[cfg(target_os = "windows")]
                                        crate::platform::toggle_main_window_maximize(tokens.is_dark);
                                        #[cfg(not(target_os = "windows"))]
                                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!main_maximized));
                                    }
                                    WindowChromeAction::Close => {
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                    WindowChromeAction::None => {}
                                }
                                ui.add_space(6.0);
                                if m3_icon_button(
                                    ui,
                                    tokens,
                                    M3Icon::FillWindow,
                                    state.player.fill_window,
                                    32.0,
                                    "铺满窗口 (右键画面)",
                                )
                                .clicked()
                                {
                                    state.player.fill_window = !state.player.fill_window;
                                }
                                if state.player.kind == PlayerKind::Video
                                    && m3_icon_button(
                                        ui,
                                        tokens,
                                        M3Icon::Headphones,
                                        state.player.listen_mode,
                                        32.0,
                                        "听视频模式",
                                    )
                                    .clicked()
                                {
                                    state.player.listen_mode = !state.player.listen_mode;
                                    if let Some(mpv) = &state.mpv {
                                        let _ = mpv.set_audio_only(state.player.listen_mode);
                                    }
                                }
                            });
                        });
                    });
            }
        } else if !state.player.fullscreen && !state.player.mini_window {
            let bar_fill = Color32::from_rgba_unmultiplied(
                tokens.surface_container_low.r(),
                tokens.surface_container_low.g(),
                tokens.surface_container_low.b(),
                (window_alpha * 255.0).round() as u8,
            );
            let player_top_h = (48.0 * tokens.font_scale.max(1.0)).round();
            egui::TopBottomPanel::top("player_top_bar")
                .show_separator_line(false)
                .exact_height(player_top_h)
                .frame(
                    egui::Frame::NONE
                        .fill(bar_fill)
                        .corner_radius(CornerRadius { nw: win_r, ne: win_r, sw: 0, se: 0 })
                        .inner_margin(egui::Margin::symmetric(12, 5)),
                )
                .show(vp_ctx, |ui| {
                    ui.set_opacity(window_alpha);
                    let bar_rect = ui.max_rect();
                    let drag_rect = Rect::from_min_max(
                        bar_rect.min,
                        Pos2::new(bar_rect.right() - 120.0, bar_rect.bottom()),
                    );
                    let drag_resp = ui.interact(
                        drag_rect,
                        egui::Id::new("player-title-drag"),
                        Sense::click_and_drag(),
                    );
                    if drag_resp.double_clicked() {
                        crate::platform::toggle_player_window_maximize(tokens.is_dark);
                    } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                        vp_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }

                    ui.horizontal_centered(|ui| {
                        // Top-left Monet original BiliDesk cat logo
                        let (logo_r, _) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::hover());
                        if let Some(ref tex) = state.monet_logo_tex {
                            ui.painter().image(
                                tex.id(),
                                logo_r,
                                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                                Color32::from_rgba_unmultiplied(255, 255, 255, (window_alpha * 255.0) as u8),
                            );
                        }
                        ui.add_space(4.0);

                        // Top-left "Back to Main Window" house icon button (preserves current main page such as Search)
                        if m3_icon_button(ui, tokens, M3Icon::Home, false, 30.0, "回到主窗口").clicked() {
                            crate::platform::focus_main_window();
                        }

                        // Prev / Next history vector icon buttons (Alt+Left / Alt+Right)
                        ui.add_enabled_ui(state.player.history_stack.can_back(), |ui| {
                            if m3_icon_button(ui, tokens, M3Icon::Prev, false, 30.0, "上一部 (Alt+←)").clicked() {
                                if let Some(t) = state.player.history_stack.back() {
                                    navigate_player_target(state, t);
                                }
                            }
                        });
                        ui.add_enabled_ui(state.player.history_stack.can_forward(), |ui| {
                            if m3_icon_button(ui, tokens, M3Icon::Next, false, 30.0, "下一部 (Alt+→)").clicked() {
                                if let Some(t) = state.player.history_stack.forward() {
                                    navigate_player_target(state, t);
                                }
                            }
                        });

                        ui.add_space(6.0);
                        let cur_title = match state.player.kind {
                            PlayerKind::Video => state
                                .player
                                .detail
                                .as_ref()
                                .map(|d| d.title.as_str())
                                .unwrap_or("加载中..."),
                            PlayerKind::Live => state
                                .player
                                .live_room
                                .as_ref()
                                .map(|r| r.title.as_str())
                                .unwrap_or("直播间"),
                            _ => "本地视频",
                        };
                        let short: String = cur_title.chars().take(42).collect();
                        ui.label(
                            RichText::new(short)
                                .font(FontId::new(14.0, font_medium()))
                                .color(tokens.on_surface),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Strictly Minimize / Maximize / Close left-to-right, isolated id_salt="player"
                            match draw_window_controls(ui, tokens, vp_maximized, "player") {
                                WindowChromeAction::Minimize => {
                                    if !crate::platform::linux_minimize_active_player() {
                                        vp_ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                                    }
                                }
                                WindowChromeAction::ToggleMaximize => {
                                    #[cfg(target_os = "windows")]
                                    crate::platform::toggle_player_window_maximize(tokens.is_dark);
                                    #[cfg(not(target_os = "windows"))]
                                    vp_ctx.send_viewport_cmd(ViewportCommand::Maximized(!vp_maximized));
                                }
                                WindowChromeAction::Close => {
                                    begin_close_player_window(state);
                                }
                                WindowChromeAction::None => {}
                            }
                            ui.add_space(6.0);
                            if m3_icon_button(
                                ui,
                                tokens,
                                M3Icon::MiniWindow,
                                state.player.mini_window,
                                32.0,
                                "小窗置顶",
                            )
                            .clicked()
                            {
                                state.player.mini_window = !state.player.mini_window;
                                state.player.fullscreen = false;
                            }
                            if m3_icon_button(
                                ui,
                                tokens,
                                M3Icon::FillWindow,
                                state.player.fill_window,
                                32.0,
                                "铺满窗口 (右键画面)",
                            )
                            .clicked()
                            {
                                state.player.fill_window = !state.player.fill_window;
                            }
                            if state.player.kind == PlayerKind::Video
                                && m3_icon_button(
                                    ui,
                                    tokens,
                                    M3Icon::Headphones,
                                    state.player.listen_mode,
                                    32.0,
                                    "听视频模式",
                                )
                                .clicked()
                            {
                                state.player.listen_mode = !state.player.listen_mode;
                                if let Some(mpv) = &state.mpv {
                                    let _ = mpv.set_audio_only(state.player.listen_mode);
                                }
                            }
                        });
                    });
                });
        }

        // Right Info Panel with smooth spring width animation for FillWindow + user drag resizing!
        let mut side_panel_left_x: Option<f32> = None;
        if side_w > 6.0 && !state.player.fullscreen && !state.player.mini_window {
            let clamped_w = side_w.clamp(6.0, max_side_w);
            let panel_alpha = ((clamped_w - 40.0) / 220.0).clamp(0.0, 1.0) * window_alpha;
            let side_resp = egui::SidePanel::right("player_info_panel")
                .show_separator_line(false)
                .resizable(false)
                .exact_width(clamped_w)
                .frame(
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(
                            tokens.surface.r(),
                            tokens.surface.g(),
                            tokens.surface.b(),
                            (window_alpha * 255.0).round() as u8,
                        ))
                        .corner_radius(CornerRadius { nw: 0, ne: 0, sw: 0, se: win_r })
                        .inner_margin(egui::Margin::symmetric(12, 8)),
                )
                .show(vp_ctx, |ui| {
                    ui.set_opacity(panel_alpha);
                    if clamped_w > 180.0 {
                        if state.player.kind == PlayerKind::Live {
                            render_live_side_panel(state, ui, tokens);
                        } else {
                            render_vod_side_panel(state, ui, tokens, window_alpha);
                        }
                    }
                });
            side_panel_left_x = Some(side_resp.response.rect.left());
        }

        // Central Video Surface + Overlays + Control Bar
        let bottom_right_r = if side_w > 6.0 && !state.player.fullscreen && !state.player.mini_window {
            0
        } else {
            win_r
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(
                        14,
                        14,
                        18,
                        (window_alpha * 255.0).round() as u8,
                    ))
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: win_r,
                        se: bottom_right_r,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_opacity(window_alpha);
                render_video_stage(state, ui, tokens, vr_ref, window_alpha, win_r, bottom_right_r);
            });

        // Interactive draggable vertical splitter between Video Stage and Info/Comments Panel!
        if let Some(split_x) = side_panel_left_x {
            if want_side_panel && !state.player.closing {
                let top_y = screen_rect.top() + 48.0;
                let split_h = (screen_rect.bottom() - top_y).max(80.0);
                let hit_w = 10.0_f32;
                let split_rect = Rect::from_min_size(pos2(split_x - hit_w * 0.5, top_y), vec2(hit_w, split_h));
                Area::new(Id::new("player_side_panel_splitter"))
                    .order(Order::Foreground)
                    .fixed_pos(split_rect.min)
                    .show(vp_ctx, |ui| {
                        let (r, resp) = ui.allocate_exact_size(split_rect.size(), Sense::click_and_drag());
                        if resp.hovered() || resp.dragged() {
                            vp_ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }
                        if resp.double_clicked() {
                            state.settings.player_side_panel_width = 380.0;
                            state.save_settings();
                        }
                        if resp.drag_started() {
                            state.player.side_panel_dragging = true;
                        }
                        if resp.dragged() {
                            state.player.side_panel_dragging = true;
                            if let Some(ptr) = vp_ctx.pointer_latest_pos() {
                                let new_w = (screen_rect.right() - ptr.x).clamp(260.0, max_side_w);
                                state.settings.player_side_panel_width = new_w;
                                spring_reset(vp_ctx, Id::new("player-side-panel-w"), new_w, 0.0);
                            }
                        } else if state.player.side_panel_dragging {
                            state.player.side_panel_dragging = false;
                            state.save_settings();
                        }

                        let active = resp.dragged() || state.player.side_panel_dragging;
                        let hov = spring(
                            vp_ctx,
                            Id::new("player-split-hov"),
                            if active {
                                1.0
                            } else if resp.hovered() {
                                0.65
                            } else {
                                0.0
                            },
                            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                        );
                        if hov > 0.02 {
                            let cx = r.center().x;
                            let line_col = if active {
                                tokens.primary
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    tokens.primary.r(),
                                    tokens.primary.g(),
                                    tokens.primary.b(),
                                    (hov * 140.0) as u8,
                                )
                            };
                            ui.painter().line_segment(
                                [pos2(cx, r.top() + 8.0), pos2(cx, r.bottom() - 8.0)],
                                Stroke::new(if active { 2.0 } else { 1.2 }, line_col),
                            );
                            let pill = Rect::from_center_size(pos2(cx, r.center().y), vec2(4.0, 46.0));
                            ui.painter().rect_filled(pill, CornerRadius::same(2), line_col);
                        }
                    });
            }
        } else {
            state.player.side_panel_dragging = false;
        }

        // Modals (Coin / Fav / Download — anchored near their trigger buttons!)
        // and native in-app Lightbox Image Viewer when triggered from Player comments
        if !state.player.closing {
            render_player_modals(state, vp_ctx, tokens);
            crate::ui::render_image_viewer_overlay(state, vp_ctx, tokens, true);
            if !inline {
                crate::ui::render_toast_overlay(state, vp_ctx, tokens);
            }
        }

        // Drive high-rate repaint ONLY when danmaku is actively scrolling; otherwise let
        // background mpv frame arrivals & user interaction drive repaints (prevents UI frame drops!)
        if let Some(mpv) = &state.mpv {
            if !mpv.state().paused
                && !state.player.closing
                && state.settings.danmaku_enabled
                && !state.player.listen_mode
            {
                vp_ctx.request_repaint();
            }
        }
}

/// 「单窗口模式」：不创建独立副窗口，直接把播放器渲染进主窗口（覆盖主窗口内容区）。
pub fn render_player_inline(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    video_renderer: &Arc<Mutex<VideoTextureRenderer>>,
) {
    if !state.player.window_open {
        // 离开单窗口模式后确保主窗口已退出全屏
        let fs_key = Id::new("player-inline-sent-fs");
        if ctx.data(|d| d.get_temp::<bool>(fs_key)) == Some(true)
            || ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
        {
            ctx.data_mut(|d| d.insert_temp(fs_key, false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        return;
    }

    // 单窗口模式下小窗置顶没有意义，强制关闭
    if state.player.mini_window {
        state.player.mini_window = false;
    }

    tokens.apply(ctx);
    crate::theme::sanitize_ime_events(ctx);

    // 单窗口模式不做淡入淡出: 主界面此时已不再绘制, 半透明的播放器内容会直接透出
    // 底下的窗口 -> 打开/返回时闪一帧透明。硬切即可。
    let window_alpha = 1.0_f32;
    if state.player.closing {
        finalize_close_player_window(state);
        let fs_key = Id::new("player-inline-sent-fs");
        if ctx.data(|d| d.get_temp::<bool>(fs_key)) == Some(true)
            || ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
        {
            ctx.data_mut(|d| d.insert_temp(fs_key, false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        return;
    }
    state.player.open_started = None;

    // 快捷键与播放策略 tick 已在 player_window_body 内统一处理，此处不重复调用
    player_window_body(ctx, state, tokens, video_renderer, window_alpha, true);
}

fn render_video_stage(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    video_renderer: &Arc<Mutex<VideoTextureRenderer>>,
    window_alpha: f32,
    bottom_left_r: u8,
    bottom_right_r: u8,
) {
    let total_rect = ui.available_rect_before_wrap();
    let btn_h = (36.0 * tokens.font_scale.max(1.0)).round();
    let ctrl_h = if state.player.mini_window {
        (42.0 * tokens.font_scale.max(1.0)).round()
    } else {
        (42.0 + btn_h).max(76.0)
    };
    // In fullscreen, video covers 100% of total_rect and the control bar floats over the bottom!
    let video_rect = if state.player.fullscreen {
        total_rect
    } else {
        Rect::from_min_max(
            total_rect.min,
            Pos2::new(total_rect.max.x, (total_rect.max.y - ctrl_h).max(total_rect.min.y + 80.0)),
        )
    };

    let video_resp = ui.allocate_rect(video_rect, Sense::click_and_drag());

    // MiniWindow top drag bar
    if state.player.mini_window {
        let drag_rect = Rect::from_min_size(video_rect.min, Vec2::new(video_rect.width(), 26.0));
        let drag_resp = ui.interact(drag_rect, ui.id().with("mini_drag"), Sense::drag());
        if drag_resp.dragged() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    // Video area mouse interactions (including MuxVideo / RV-Player style direct frame scrubbing!):
    // - Double click -> Fullscreen
    // - Left drag (>5px) -> Frame-by-frame picture scrubbing (Shift = fine 10 px/frame)
    // - Single click (<5px) -> Play/Pause (or Replay on EOF)
    // - Right click -> FillWindow toggle
    // - Scroll wheel -> Volume ±5 (or FF speed tier if long-press active)
    if state.player.kind != PlayerKind::Live && !state.player.mini_window {
        let mpv_state = state.mpv.as_ref().map(|m| m.state()).unwrap_or_default();
        let ptr_pos = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
        let primary_down = ui.input(|i| i.pointer.primary_down());

        if video_resp.is_pointer_button_down_on() && !state.player.pic_scrub_pressed {
            if let Some(p) = ptr_pos {
                state.player.pic_scrub_pressed = true;
                state.player.pic_scrub_active = false;
                state.player.pic_scrub_start_x = p.x;
                state.player.pic_scrub_frame0 = mpv_state.position;
                state.player.pic_scrub_last_target = mpv_state.position;
                state.player.pic_scrub_seek_at = Instant::now() - Duration::from_secs(1);
            }
        }

        if state.player.pic_scrub_pressed {
            if primary_down {
                if let Some(p) = ptr_pos {
                    let tx = p.x - state.player.pic_scrub_start_x;
                    if !state.player.pic_scrub_active && tx.abs() > 5.0 {
                        state.player.pic_scrub_active = true;
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.set_pause(true);
                        }
                    }
                    if state.player.pic_scrub_active {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        let fps = if mpv_state.fps.is_finite() && mpv_state.fps >= 5.0 {
                            mpv_state.fps
                        } else {
                            30.0
                        };
                        let dur = mpv_state.duration.max(0.0);
                        let fine = ui.input(|i| i.modifiers.shift);
                        let ppf = if fine {
                            10.0
                        } else {
                            state.settings.scrub_ppf.clamp(1.0, 50.0)
                        };
                        let frames_delta = (tx as f64) / ppf.max(0.1);
                        let mut target = state.player.pic_scrub_frame0 + frames_delta / fps;
                        if dur > 0.0 {
                            target = target.clamp(0.0, dur);
                        } else {
                            target = target.max(0.0);
                        }
                        state.player.scrub_preview_sec = Some(target);
                        let moved_enough = (target - state.player.pic_scrub_last_target).abs() >= 0.25 / fps;
                        let is_4k = mpv_state.video_height >= 1800;
                        let min_gap = if is_4k {
                            Duration::from_millis(90)
                        } else {
                            Duration::from_millis(16)
                        };
                        if moved_enough && state.player.pic_scrub_seek_at.elapsed() >= min_gap {
                            if let Some(mpv) = &state.mpv {
                                if is_4k {
                                    let _ = mpv.seek_absolute_fast(target);
                                } else {
                                    let _ = mpv.seek_absolute_exact(target);
                                }
                            }
                            state.player.danmaku_engine.seek(target);
                            state.player.pic_scrub_last_target = target;
                            state.player.pic_scrub_seek_at = Instant::now();
                        }
                        let cur_frame = (target * fps).round() as i64;
                        let total_frames = (dur * fps).round() as i64;
                        state.player.osd_notice = Some((
                            format!(
                                "帧 {} / {}  ·  {} / {}",
                                cur_frame,
                                total_frames,
                                format_duration(target as i64),
                                format_duration(dur as i64)
                            ),
                            Instant::now() + Duration::from_millis(900),
                        ));
                        ui.ctx().request_repaint();
                    }
                }
            } else {
                // Pointer released: commit exact landing frame if we scrubbed
                if state.player.pic_scrub_active {
                    let final_target = state
                        .player
                        .scrub_preview_sec
                        .unwrap_or(state.player.pic_scrub_last_target);
                    if let Some(mpv) = &state.mpv {
                        let _ = mpv.seek_absolute_exact(final_target);
                    }
                    state.player.danmaku_engine.seek(final_target);
                    state.player.scrub_preview_sec = None;
                }
                state.player.pic_scrub_pressed = false;
                state.player.pic_scrub_active = false;
            }
        }
    }

    if video_resp.double_clicked() {
        state.player.fullscreen = !state.player.fullscreen;
        state.player.mini_window = false;
    } else if video_resp.clicked()
        && !state.player.pic_scrub_active
        && state.player.kind != PlayerKind::Live
    {
        if let Some(mpv) = &state.mpv {
            toggle_play_or_replay(mpv);
        }
    }
    if video_resp.secondary_clicked() {
        state.player.fill_window = !state.player.fill_window;
    }
    if video_resp.hovered() {
        let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 1.0 {
            let dir = if scroll_y > 0.0 { 1 } else { -1 };
            if state.player.ff_active {
                let next_rate = step_fast_forward_rate(state.settings.fast_forward_rate, dir);
                state.settings.fast_forward_rate = next_rate;
                state.save_settings();
                if let Some(mpv) = &state.mpv {
                    let _ = mpv.set_speed(next_rate);
                }
                state.player.osd_notice = Some((
                    format!("⏩ 倍速 {:.1}x", next_rate),
                    Instant::now() + Duration::from_secs(2),
                ));
            } else if let Some(mpv) = &state.mpv {
                let next_vol = (state.settings.player_volume + dir as f64 * 5.0).clamp(0.0, 100.0);
                state.settings.player_volume = next_vol;
                let _ = mpv.set_volume(next_vol);
                state.player.osd_notice = Some((
                    format!("🔊 音量 {:.0}%", next_vol),
                    Instant::now() + Duration::from_secs(1),
                ));
            }
        }
    }

    // Immediately discard cached frame on rapid video switch so old video never flickers!
    if state.player.clear_video_frame_requested {
        state.player.clear_video_frame_requested = false;
        video_renderer.lock().clear();
    }

    // Render libmpv RGBA video frame asynchronously onto Vulkan/egui texture (unless Listen-only mode)
    let is_switching = state.player.loading_bvid.is_some();
    if state.player.listen_mode {
        ui.painter().rect_filled(video_rect, 0.0, tokens.surface_container_lowest);
        let st = state.mpv.as_ref().map(|m| m.state()).unwrap_or_default();
        ui.painter().text(
            video_rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("听视频模式 · {}", format_duration(st.position as i64)),
            FontId::proportional(20.0),
            tokens.primary,
        );
    } else if is_switching {
        // Pure solid placeholder + centered AA morphing polygon loader (zero stale previous video frame!)
        ui.painter().rect_filled(video_rect, 0.0, tokens.surface_container_lowest);
        draw_m3_polygon_loader(
            ui.ctx(),
            ui.painter(),
            Id::new("player-switch-poly"),
            video_rect.center() - vec2(0.0, 14.0),
            20.0,
            ui.ctx().input(|i| i.time as f32),
            tokens.primary,
        );
        let msg = if state.player.loading_title.is_empty() {
            "正在加载视频...".to_string()
        } else {
            format!("正在加载 · {}", state.player.loading_title)
        };
        ui.painter().text(
            video_rect.center() + vec2(0.0, 24.0),
            egui::Align2::CENTER_CENTER,
            msg,
            FontId::new(13.0, font_medium()),
            tokens.on_surface_variant,
        );
        ui.ctx().request_repaint();
    } else if let Some(mpv) = state.mpv.clone() {
        let target_w = video_rect.width().round().max(64.0) as usize;
        let target_h = video_rect.height().round().max(64.0) as usize;
        let (tex_info, sr_frame) = {
            let mut vr = video_renderer.lock();
            let info = vr.update_and_get(
                ui.ctx(),
                &mpv,
                target_w,
                target_h,
                state.player.fullscreen,
                state.settings.super_resolution_mode.is_ai(),
            );
            let frame = if state.settings.super_resolution_mode != SuperResolutionMode::Off {
                vr.latest_rgba_frame()
            } else {
                None
            };
            (info, frame)
        };
        ui.painter().rect_filled(
            video_rect,
            0.0,
            Color32::from_rgba_unmultiplied(12, 12, 16, (window_alpha * 255.0).round() as u8),
        );
        if let Some((tid, [tw, th])) = tex_info {
            // Strict aspect-ratio-preserving letterbox fit: if squeezed, shrink uniformly instead of stretching!
            let draw_rect = if tw > 0 && th > 0 && video_rect.width() > 1.0 && video_rect.height() > 1.0 {
                let tex_aspect = tw as f32 / th as f32;
                let box_aspect = video_rect.width() / video_rect.height();
                let (dw, dh) = if box_aspect > tex_aspect {
                    (video_rect.height() * tex_aspect, video_rect.height())
                } else {
                    (video_rect.width(), video_rect.width() / tex_aspect)
                };
                Rect::from_center_size(video_rect.center(), vec2(dw, dh))
            } else {
                video_rect
            };
            let sr_mode = state.settings.super_resolution_mode;
            if sr_mode != SuperResolutionMode::Off {
                if let (Some(frame), Some(target_format)) = (sr_frame, state.wgpu_target_format) {
                    let ppp = ui.ctx().pixels_per_point().max(1.0);
                    let dst_w = (draw_rect.width() * ppp).round().clamp(64.0, 3840.0) as u32;
                    let dst_h = (draw_rect.height() * ppp).round().clamp(64.0, 2160.0) as u32;
                    ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                        draw_rect,
                        crate::video::super_res::SuperResCallback {
                            frame,
                            mode: sr_mode,
                            sharpness: (state.settings.super_resolution_sharpness as f32 / 100.0)
                                .clamp(0.0, 5.0),
                            denoise_mode: bili_core::DenoiseMode::Off,
                            denoise_strength: 0.0,
                            alpha: window_alpha.clamp(0.0, 1.0),
                            dst_px: [dst_w, dst_h],
                            target_format,
                        },
                    ));
                } else {
                    ui.painter().image(
                        tid,
                        draw_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::from_rgba_unmultiplied(
                            255,
                            255,
                            255,
                            (window_alpha * 255.0).round() as u8,
                        ),
                    );
                }
            } else {
                ui.painter().image(
                    tid,
                    draw_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        (window_alpha * 255.0).round() as u8,
                    ),
                );
            }
        } else if let Some(err_msg) = state
            .player
            .last_load_error
            .clone()
            .or_else(|| mpv.state().last_error.clone())
        {
            ui.painter().text(
                video_rect.center() - vec2(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                format!("视频流加载失败: {}", err_msg),
                FontId::new(tokens.fs(14.0), font_medium()),
                tokens.error,
            );
            ui.painter().text(
                video_rect.center() + vec2(0.0, 12.0),
                egui::Align2::CENTER_CENTER,
                "可在设置中切换 CDN 或点击下方重试",
                FontId::proportional(tokens.fs(12.0)),
                tokens.on_surface_variant,
            );
            let retry_r = Rect::from_center_size(video_rect.center() + vec2(0.0, 44.0), vec2(96.0, 32.0));
            let retry_resp = ui.interact(retry_r, Id::new("player-stage-retry"), Sense::click());
            ui.painter().rect_filled(
                retry_r,
                CornerRadius::same(16),
                if retry_resp.hovered() {
                    tokens.primary
                } else {
                    tokens.primary_container
                },
            );
            ui.painter().text(
                retry_r.center(),
                egui::Align2::CENTER_CENTER,
                "重试播放",
                FontId::new(tokens.fs(13.0), font_medium()),
                if retry_resp.hovered() {
                    tokens.on_primary
                } else {
                    tokens.on_primary_container
                },
            );
            if retry_resp.clicked() {
                if let Some(d) = state.player.detail.clone() {
                    state.open_video(d.bvid, state.player.current_cid);
                }
            }
        } else {
            draw_m3_polygon_loader(
                ui.ctx(),
                ui.painter(),
                Id::new("player-wait-frame-poly"),
                video_rect.center(),
                18.0,
                ui.ctx().input(|i| i.time as f32),
                tokens.primary,
            );
            ui.ctx().request_repaint();
        }
    } else {
        ui.painter().rect_filled(video_rect, 0.0, Color32::BLACK);
        ui.painter().text(
            video_rect.center(),
            egui::Align2::CENTER_CENTER,
            state
                .mpv_init_error
                .as_deref()
                .unwrap_or("libmpv 未初始化"),
            FontId::proportional(16.0),
            Color32::LIGHT_RED,
        );
    }

    let mpv_state = state.mpv.as_ref().map(|m| m.state()).unwrap_or_default();

    // Top-level Danmaku Overlay (rendered via egui Painter directly over video!)
    if state.settings.danmaku_enabled && !state.player.listen_mode {
        let dt = ui.input(|i| i.stable_dt) as f64;
        let is_live = state.player.kind == PlayerKind::Live;
        let items = state.player.danmaku_engine.step(
            mpv_state.position,
            dt,
            is_live,
            mpv_state.paused,
            video_rect.width(),
            video_rect.height(),
            &state.settings,
        );
        let painter = ui.painter().with_clip_rect(video_rect);
        for dm in items {
            let alpha = (dm.opacity * 255.0) as u8;
            let text_col = color_from_u32(dm.color, alpha);
            let pos = Pos2::new(video_rect.min.x + dm.x, video_rect.min.y + dm.y);
            let galley = painter.layout_no_wrap(dm.text, FontId::proportional(dm.font_size), text_col);
            if dm.pill_bg {
                let bg_rect = Rect::from_min_size(
                    pos - Vec2::new(8.0, 2.0),
                    galley.size() + Vec2::new(16.0, 4.0),
                );
                painter.rect_filled(
                    bg_rect,
                    CornerRadius::same(12),
                    Color32::from_rgba_unmultiplied(0, 0, 0, (alpha as f32 * 0.45) as u8),
                );
            }
            painter.galley(pos, galley, text_col);
        }
    }

    // NOTE: Subtitle overlay is drawn later (after the control-bar alpha spring is known),
    // so that in fullscreen it can lift above the floating control bar instead of hiding behind it.

    // SponsorBlock Undo Toast
    if let Some((seg, until)) = state.player.undo_sponsor_toast.clone() {
        if Instant::now() < until {
            egui::Area::new(egui::Id::new("sponsor_undo_toast"))
                .fixed_pos(video_rect.min + Vec2::new(16.0, 16.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_black_alpha(200))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("已跳过赞助片段 ({})", seg.category)).color(Color32::WHITE));
                                if ui.small_button("撤回").clicked() {
                                    if let Some(mpv) = &state.mpv {
                                        let _ = mpv.seek_absolute(seg.start_sec);
                                    }
                                    state.player.undo_sponsor_toast = None;
                                }
                            });
                        });
                });
        } else {
            state.player.undo_sponsor_toast = None;
        }
    }

    // OSD Notice (Volume / Fast-Forward Speed)
    if let Some((ref txt, until)) = state.player.osd_notice {
        if Instant::now() < until {
            let painter = ui.painter();
            let pos = Pos2::new(video_rect.center().x, video_rect.min.y + 42.0);
            let galley = painter.layout_no_wrap(txt.clone(), FontId::proportional(16.0), Color32::WHITE);
            let bg = Rect::from_center_size(pos, galley.size() + Vec2::new(24.0, 12.0));
            painter.rect_filled(bg, 14.0, Color32::from_black_alpha(190));
            painter.galley(bg.min + Vec2::new(12.0, 6.0), galley, Color32::WHITE);
        } else {
            state.player.osd_notice = None;
        }
    }

    // Auto-play next 5s countdown overlay
    if let Some((next_vid, trigger_at)) = state.player.autoplay_countdown.clone() {
        let now = Instant::now();
        if now >= trigger_at {
            state.player.autoplay_countdown = None;
            state.open_video(next_vid.bvid, next_vid.cid);
        } else {
            let rem = (trigger_at - now).as_secs() + 1;
            egui::Area::new(egui::Id::new("autoplay_countdown"))
                .fixed_pos(Pos2::new(video_rect.max.x - 280.0, video_rect.max.y - 80.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_black_alpha(215))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{} 秒后连播: {}", rem, next_vid.title))
                                    .color(Color32::WHITE),
                            );
                            ui.horizontal(|ui| {
                                if ui.small_button("立即播放").clicked() {
                                    state.player.autoplay_countdown = None;
                                    state.open_video(next_vid.bvid.clone(), next_vid.cid);
                                }
                                if ui.small_button("取消").clicked() {
                                    state.player.autoplay_countdown = None;
                                    state.player.autoplay_cancelled_for_cid =
                                        Some(state.player.current_cid);
                                }
                            });
                        });
                });
        }
    }

    // Bottom Control Bar & Fullscreen Cursor Auto-Hide (0.5s idle):
    // - Windowed: docked cleanly beneath video_rect
    // - Fullscreen: floats over bottom of video_rect; both control bar & mouse cursor auto-hide after 0.5s idle!
    const FS_IDLE_HIDE_SECS: f32 = 0.5;
    let ctrl_rect = Rect::from_min_max(
        Pos2::new(total_rect.min.x, (total_rect.max.y - ctrl_h).max(total_rect.min.y)),
        total_rect.max,
    );
    let any_popup_open = state.player.show_danmaku_popup
        || state.player.show_quality_popup
        || state.player.show_sr_popup
        || state.player.show_denoise_popup
        || state.player.show_speed_popup
        || state.player.show_subtitle_popup
        || state.player.show_chapter_popup;
    let pointer_on_ctrl = ui
        .ctx()
        .pointer_latest_pos()
        .is_some_and(|p| ctrl_rect.expand(10.0).contains(p));
    let pointer_down = ui.ctx().input(|i| i.pointer.any_down());
    let idle_sec = state.player.last_pointer_move.elapsed().as_secs_f32();
    let fs_idle_hidden = state.player.fullscreen
        && !state.player.closing
        && !any_popup_open
        && !pointer_on_ctrl
        && state.player.scrub_preview_sec.is_none()
        && !pointer_down
        && idle_sec >= FS_IDLE_HIDE_SECS;

    if fs_idle_hidden {
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
        if !state.player.cursor_hidden {
            ui.ctx().send_viewport_cmd(ViewportCommand::CursorVisible(false));
            state.player.cursor_hidden = true;
        }
    } else if state.player.cursor_hidden {
        ui.ctx().send_viewport_cmd(ViewportCommand::CursorVisible(true));
        state.player.cursor_hidden = false;
    }

    let want_ctrl_alpha = if !state.player.fullscreen || !fs_idle_hidden {
        1.0
    } else {
        0.0
    };
    let ctrl_alpha = spring(
        ui.ctx(),
        Id::new("player-fs-ctrl-alpha"),
        want_ctrl_alpha,
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    )
    .clamp(0.0, 1.0);
    if state.player.fullscreen && idle_sec < (FS_IDLE_HIDE_SECS + 0.15) && !any_popup_open {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }

    let eff_ctrl_alpha = (ctrl_alpha * window_alpha).clamp(0.0, 1.0);

    // Bottom-center Subtitle Overlay
    // In fullscreen the control bar floats over the bottom of the video, so the subtitle
    // baseline lifts by the control bar height (scaled by the same alpha spring) to stay visible.
    if state.settings.subtitle_enabled && !state.player.subtitle_cues.is_empty() {
        let t = mpv_state.position + state.player.subtitle_delay_sec;
        if let Some(cue) = state
            .player
            .subtitle_cues
            .iter()
            .find(|c| t >= c.from_sec && t <= c.to_sec)
        {
            let font_sz = (20.0 * (state.settings.subtitle_font_percent as f32 / 100.0)).clamp(14.0, 42.0);
            let painter = ui.painter().with_clip_rect(video_rect);
            let galley = painter.layout(
                cue.content.clone(),
                FontId::proportional(font_sz),
                Color32::WHITE,
                video_rect.width() * 0.85,
            );
            let lift = if state.player.fullscreen {
                ctrl_alpha.clamp(0.0, 1.0) * (ctrl_h + 14.0)
            } else {
                0.0
            };
            let base_y = video_rect.max.y - galley.size().y - 18.0 - lift;
            let pos = Pos2::new(
                video_rect.center().x - galley.size().x * 0.5,
                base_y.max(video_rect.min.y + 8.0),
            );
            let bg = Rect::from_min_size(pos - Vec2::new(10.0, 4.0), galley.size() + Vec2::new(20.0, 8.0));
            painter.rect_filled(bg, 8.0, Color32::from_black_alpha(175));
            painter.galley(pos, galley, Color32::WHITE);
        }
    }

    if eff_ctrl_alpha > 0.01 {
        if state.player.fullscreen {
            // 全屏底面：去掉纯色矩形底，改为从最底边向上平滑渐隐的黑色渐变
            let grad_top = (ctrl_rect.min.y - 36.0).max(video_rect.min.y);
            let grad_bot = ctrl_rect.max.y;
            let stops: [(f32, f32); 4] = [
                (0.0, 0.0),
                (0.35, 55.0),
                (0.70, 145.0),
                (1.0, 220.0),
            ];
            let mut mesh = egui::Mesh::default();
            for (i, (t, base_a)) in stops.iter().enumerate() {
                let y = grad_top + (grad_bot - grad_top) * t;
                let a = (eff_ctrl_alpha * base_a).round().clamp(0.0, 255.0) as u8;
                let c = Color32::from_rgba_unmultiplied(0, 0, 0, a);
                mesh.colored_vertex(Pos2::new(ctrl_rect.min.x, y), c);
                mesh.colored_vertex(Pos2::new(ctrl_rect.max.x, y), c);
                if i > 0 {
                    let prev = ((i - 1) * 2) as u32;
                    let curr = (i * 2) as u32;
                    mesh.add_triangle(prev, prev + 1, curr + 1);
                    mesh.add_triangle(prev, curr + 1, curr);
                }
            }
            ui.painter().add(egui::Shape::mesh(mesh));
        } else {
            let bg_a = (eff_ctrl_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            ui.painter().rect_filled(
                ctrl_rect,
                CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: bottom_left_r,
                    se: bottom_right_r,
                },
                Color32::from_rgba_unmultiplied(18, 18, 24, bg_a),
            );
        }
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ctrl_rect), |ui| {
            ui.set_opacity(eff_ctrl_alpha);
            if eff_ctrl_alpha < 0.2 {
                ui.disable();
            }
            ui.vertical(|ui| {
                // Progress Bar (VOD & Local only — MuxVideo-style throttled fast scrub + exact release landing!)
                if state.player.kind != PlayerKind::Live {
                    let dur = mpv_state.duration.max(0.01) as f32;
                    let display_pos = state
                        .player
                        .scrub_preview_sec
                        .unwrap_or(mpv_state.position);
                    let mut pos = (display_pos as f32).clamp(0.0, dur);
                    let slider_resp = m3_slider_f32(ui, tokens, None, &mut pos, 0.0..=dur, "");
                    let dragging = slider_resp.dragged() || slider_resp.is_pointer_button_down_on();
                    let now_t = ui.input(|i| i.time);
                    let is_4k = mpv_state.video_height >= 1800;
                    let min_gap = if is_4k { 0.09 } else { 0.03 };

                    if dragging {
                        let target = pos as f64;
                        state.player.scrub_preview_sec = Some(target);
                        state.player.slider_last_target = target;
                        if slider_resp.changed()
                            && (now_t - state.player.slider_last_seek_t >= min_gap
                                || state.player.slider_last_seek_t < 0.0)
                        {
                            if let Some(mpv) = &state.mpv {
                                let _ = mpv.seek_absolute_fast(target);
                            }
                            state.player.danmaku_engine.seek(target);
                            state.player.slider_last_seek_t = now_t;
                        }
                        state.player.slider_was_dragging = true;
                    } else if state.player.slider_was_dragging {
                        let final_pos = if slider_resp.changed() {
                            pos as f64
                        } else {
                            state.player.slider_last_target
                        };
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.seek_absolute_exact(final_pos);
                        }
                        state.player.danmaku_engine.seek(final_pos);
                        state.player.slider_was_dragging = false;
                        state.player.slider_last_seek_t = -1.0;
                        if !state.player.pic_scrub_active {
                            state.player.scrub_preview_sec = None;
                        }
                    } else {
                        if !state.player.pic_scrub_active {
                            state.player.scrub_preview_sec = None;
                        }
                        if slider_resp.changed() {
                            let target = pos as f64;
                            if let Some(mpv) = &state.mpv {
                                let _ = mpv.seek_absolute_exact(target);
                            }
                            state.player.danmaku_engine.seek(target);
                        }
                    }
                    if slider_resp.hovered() {
                        if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
                            let ratio = ((ptr.x - slider_resp.rect.min.x)
                                / slider_resp.rect.width().max(1.0))
                            .clamp(0.0, 1.0);
                            let hover_sec = ratio as f64 * dur as f64;
                            let ch_name = state
                                .player
                                .chapters
                                .iter()
                                .find(|c| hover_sec >= c.from_sec && hover_sec <= c.to_sec)
                                .map(|c| format!(" · {}", c.title))
                                .unwrap_or_default();
                            slider_resp.on_hover_text(format!(
                                "{}{}",
                                format_duration(hover_sec as i64),
                                ch_name
                            ));
                        }
                    }
                }

                // Control buttons row — crisp M3 vector icons + anchor rects for popups!
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let play_icon = if mpv_state.paused || mpv_state.eof_reached { M3Icon::Play } else { M3Icon::Pause };
                    let play_tip = if mpv_state.eof_reached {
                        "重新播放 (Space)"
                    } else if mpv_state.paused {
                        "播放 (Space)"
                    } else {
                        "暂停 (Space)"
                    };
                    if m3_icon_button(ui, tokens, play_icon, false, 32.0, play_tip).clicked() {
                        if let Some(mpv) = &state.mpv {
                            toggle_play_or_replay(mpv);
                        }
                    }
                    if state.player.kind != PlayerKind::Live {
                        let show_pos = state
                            .player
                            .scrub_preview_sec
                            .unwrap_or(mpv_state.position);
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                format_duration(show_pos as i64),
                                format_duration(mpv_state.duration as i64)
                            ))
                            .color(Color32::LIGHT_GRAY)
                            .size(12.0),
                        );
                    } else {
                        ui.label(RichText::new("LIVE").color(tokens.primary).strong());
                    }

                    // Chapters popup button (vector icon + anchor)
                    if state.player.chapters.len() >= 2 && !state.player.mini_window {
                        let ch_resp = m3_icon_button(
                            ui,
                            tokens,
                            M3Icon::Chapters,
                            state.player.show_chapter_popup,
                            30.0,
                            "视频章节",
                        );
                        state.player.anchor_chapter = Some(ch_resp.rect);
                        if ch_resp.clicked() {
                            let next = !state.player.show_chapter_popup;
                            close_all_control_popups(state);
                            state.player.show_chapter_popup = next;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        if state.player.mini_window {
                            if m3_icon_button(ui, tokens, M3Icon::MiniWindow, false, 28.0, "退出小窗").clicked() {
                                state.player.mini_window = false;
                            }
                            return;
                        }

                        // Fullscreen toggle vector icon
                        let fs_icon = if state.player.fullscreen {
                            M3Icon::FullscreenExit
                        } else {
                            M3Icon::Fullscreen
                        };
                        let fs_tip = if state.player.fullscreen {
                            "退出全屏 (F / Esc)"
                        } else {
                            "全屏播放 (F)"
                        };
                        if m3_icon_button(ui, tokens, fs_icon, state.player.fullscreen, 32.0, fs_tip)
                            .clicked()
                        {
                            state.player.fullscreen = !state.player.fullscreen;
                        }

                        // Volume mute/unmute vector icon + M3 slider
                        let muted = mpv_state.muted || state.settings.player_volume <= 0.1;
                        let vol_icon = if muted {
                            M3Icon::VolumeMute
                        } else {
                            M3Icon::Volume
                        };
                        if m3_icon_button(
                            ui,
                            tokens,
                            vol_icon,
                            muted,
                            30.0,
                            if muted { "取消静音 (M)" } else { "静音 (M)" },
                        )
                        .clicked()
                        {
                            if let Some(mpv) = &state.mpv {
                                let _ = mpv.toggle_mute();
                            }
                        }
                        let mut vol = state.settings.player_volume as f32;
                        ui.allocate_ui(egui::vec2(84.0, 26.0), |ui| {
                            if m3_slider_f32(ui, tokens, None, &mut vol, 0.0..=100.0, "").changed() {
                                state.settings.player_volume = vol as f64;
                                if let Some(mpv) = &state.mpv {
                                    let _ = mpv.set_volume(vol as f64);
                                }
                            }
                        });

                        // Speed selector (VOD/Local) + anchor: dial needle rotated by speed, ✔ when open
                        if state.player.kind != PlayerKind::Live {
                            let sp_resp = m3_speed_button(
                                ui,
                                tokens,
                                Id::new("player-speed-btn"),
                                mpv_state.speed,
                                state.player.show_speed_popup,
                                "播放倍速",
                            );
                            state.player.anchor_speed = Some(sp_resp.rect);
                            if sp_resp.clicked() {
                                let next = !state.player.show_speed_popup;
                                close_all_control_popups(state);
                                state.player.show_speed_popup = next;
                            }
                        }

                        // Real-time GPU Super-Resolution quick toggle button + anchor
                        {
                            let sr_mode = state.settings.super_resolution_mode;
                            let sr_active = sr_mode != SuperResolutionMode::Off || state.player.show_sr_popup;
                            let sr_resp = m3_button(
                                ui,
                                tokens,
                                sr_mode.short_label(),
                                if sr_active {
                                    M3BtnVariant::Filled
                                } else {
                                    M3BtnVariant::Tonal
                                },
                            )
                            .on_hover_text(format!("实时 GPU 超分: {}", sr_mode.display_name()));
                            state.player.anchor_sr = Some(sr_resp.rect);
                            if sr_resp.clicked() {
                                let next = !state.player.show_sr_popup;
                                close_all_control_popups(state);
                                state.player.show_sr_popup = next;
                            }
                        }

                        // Quality selector (VOD / Live) + anchor
                        if state.player.kind == PlayerKind::Video
                            || state.player.kind == PlayerKind::Live
                        {
                            let q_lbl = if state.player.kind == PlayerKind::Video {
                                quality_label(state.player.current_qn).to_string()
                            } else {
                                "清晰度".to_string()
                            };
                            let q_resp = m3_button(
                                ui,
                                tokens,
                                &q_lbl,
                                if state.player.show_quality_popup {
                                    M3BtnVariant::Filled
                                } else {
                                    M3BtnVariant::Tonal
                                },
                            );
                            state.player.anchor_quality = Some(q_resp.rect);
                            if q_resp.clicked() {
                                let next = !state.player.show_quality_popup;
                                close_all_control_popups(state);
                                state.player.show_quality_popup = next;
                            }
                        }

                        // Subtitle selector vector icon + anchor
                        if !state.player.subtitles.is_empty() {
                            let sub_resp = m3_icon_button(
                                ui,
                                tokens,
                                M3Icon::Subtitle,
                                state.settings.subtitle_enabled || state.player.show_subtitle_popup,
                                32.0,
                                "字幕设置 (C)",
                            );
                            state.player.anchor_subtitle = Some(sub_resp.rect);
                            if sub_resp.clicked() {
                                let next = !state.player.show_subtitle_popup;
                                close_all_control_popups(state);
                                state.player.show_subtitle_popup = next;
                            }
                        }

                        // Danmaku settings vector icon + anchor
                        let dm_resp = m3_icon_button(
                            ui,
                            tokens,
                            M3Icon::Danmaku,
                            state.settings.danmaku_enabled || state.player.show_danmaku_popup,
                            32.0,
                            "弹幕设置 (D 开关)",
                        );
                        state.player.anchor_danmaku = Some(dm_resp.rect);
                        if dm_resp.clicked() {
                            let next = !state.player.show_danmaku_popup;
                            close_all_control_popups(state);
                            state.player.show_danmaku_popup = next;
                        }
                    });
                });
            });
        });
    }

    // Anchored Container-Transform Popups (vismos-style reveal right above their trigger buttons!)
    render_control_popups(state, ui.ctx(), tokens, total_rect, ctrl_rect.top());
}

fn close_all_control_popups(state: &mut AppState) {
    state.player.show_danmaku_popup = false;
    state.player.show_quality_popup = false;
    state.player.show_sr_popup = false;
    state.player.show_denoise_popup = false;
    state.player.show_speed_popup = false;
    state.player.show_subtitle_popup = false;
    state.player.show_chapter_popup = false;
}

/// Vismos-style Container-Transform morph popup anchored directly above its trigger button!
fn render_morph_popup(
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    id: Id,
    open: &mut bool,
    anchor_rect: Option<Rect>,
    bounds: Rect,
    ctrl_top_y: f32,
    target_w: f32,
    target_h: f32,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui, &mut bool),
) {
    let expand_t = spring(
        ctx,
        id.with("morph"),
        if *open { 1.0 } else { 0.0 },
        SpringSpec::EMPHASIZED_DECELERATE,
    );
    let t_clamped = expand_t.clamp(0.0, 1.0);
    if !*open && t_clamped <= 0.01 {
        return;
    }

    let origin = anchor_rect.unwrap_or_else(|| {
        Rect::from_center_size(pos2(bounds.right() - 120.0, ctrl_top_y + 20.0), vec2(40.0, 32.0))
    });
    let space_above = (origin.top() - bounds.top() - 16.0).max(0.0);
    let space_below = (bounds.bottom() - origin.bottom() - 16.0).max(0.0);
    let place_above = space_above >= target_h.min(200.0) || space_above >= space_below;
    let max_h = if place_above {
        (origin.top() - bounds.top() - 20.0).max(150.0)
    } else {
        (bounds.bottom() - origin.bottom() - 20.0).max(150.0)
    };
    let final_h = target_h.min(max_h);
    let target_cx = origin.center().x.clamp(
        bounds.left() + target_w * 0.5 + 12.0,
        bounds.right() - target_w * 0.5 - 12.0,
    );
    let target_cy = if place_above {
        (origin.top() - 10.0 - final_h * 0.5).max(bounds.top() + final_h * 0.5 + 10.0)
    } else {
        (origin.bottom() + 10.0 + final_h * 0.5).min(bounds.bottom() - final_h * 0.5 - 10.0)
    };
    let target_rect = Rect::from_center_size(pos2(target_cx, target_cy), vec2(target_w, final_h));

    let t = expand_t.clamp(0.0, 1.06);
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let cur_rect = Rect::from_center_size(
        pos2(
            lerp(origin.center().x, target_rect.center().x),
            lerp(origin.center().y, target_rect.center().y),
        ),
        vec2(
            lerp(origin.width(), target_rect.width()).max(20.0),
            lerp(origin.height(), target_rect.height()).max(20.0),
        ),
    );
    let cur_radius = (12.0 + 8.0 * t_clamped).round() as u8;
    let surface_blend = (t_clamped * 2.2).clamp(0.0, 1.0);
    let blended = lerp_color(tokens.primary_container, tokens.surface_container_high, surface_blend);
    let card_alpha = (t_clamped * 4.5).clamp(0.0, 1.0);
    let card_fill = Color32::from_rgba_unmultiplied(
        blended.r(),
        blended.g(),
        blended.b(),
        (card_alpha * 246.0).round() as u8,
    );

    let mut close_req = false;
    Area::new(id)
        .order(Order::Foreground)
        .constrain(false)
        .interactable(*open && t_clamped > 0.15)
        .fixed_pos(cur_rect.min)
        .show(ctx, |ui| {
            let clip = cur_rect.intersect(bounds);
            ui.set_clip_rect(clip);
            ui.painter().rect_filled(cur_rect, CornerRadius::same(cur_radius), card_fill);

            let content_alpha = ((t_clamped - 0.35) / 0.55).clamp(0.0, 1.0);
            if content_alpha > 0.02 {
                ui.set_opacity(content_alpha);
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(cur_rect.min, vec2(target_w, final_h))),
                    |ui| {
                        ui.set_clip_rect(clip);
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(title)
                                        .font(FontId::new(14.0, font_medium()))
                                        .color(tokens.on_surface),
                                );
                                ui.add_space(8.0);
                                egui::ScrollArea::vertical()
                                    .id_salt(id.with("scroll"))
                                    .max_height((final_h - 52.0).max(80.0))
                                    .show(ui, |ui| {
                                        add_contents(ui, &mut close_req);
                                    });
                            });
                    },
                );
            }
        });

    if close_req {
        *open = false;
    } else if *open
        && t_clamped > 0.08
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(ptr) = ctx.pointer_latest_pos()
        && !target_rect.contains(ptr)
        && !origin.contains(ptr)
    {
        *open = false;
    }
}

fn render_control_popups(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    bounds: Rect,
    ctrl_top_y: f32,
) {
    // 1. Quality Popup
    let mut show_q = state.player.show_quality_popup;
    let anchor_q = state.player.anchor_quality;
    let mut pick_vod_qn: Option<i32> = None;
    let mut pick_live_qn: Option<(bili_api::LiveRoomItem, i32)> = None;
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-quality"),
        &mut show_q,
        anchor_q,
        bounds,
        ctrl_top_y,
        196.0,
        240.0,
        "切换清晰度",
        |ui, close| {
            if state.player.kind == PlayerKind::Video {
                if let Some(ref pu) = state.player.playurl.clone() {
                    for &qn in &pu.accept_quality {
                        let active = state.player.current_qn == qn;
                        if m3_button(
                            ui,
                            tokens,
                            quality_label(qn),
                            if active { M3BtnVariant::Filled } else { M3BtnVariant::Text },
                        )
                        .clicked()
                        {
                            pick_vod_qn = Some(qn);
                            *close = true;
                        }
                        ui.add_space(2.0);
                    }
                }
            } else if state.player.kind == PlayerKind::Live {
                if let (Some(room), Some(info)) = (
                    state.player.live_room.clone(),
                    state.player.live_play_info.clone(),
                ) {
                    for opt in &info.accept_qn {
                        let active = info.current_qn == opt.qn;
                        if m3_button(
                            ui,
                            tokens,
                            &opt.desc,
                            if active { M3BtnVariant::Filled } else { M3BtnVariant::Text },
                        )
                        .clicked()
                        {
                            pick_live_qn = Some((room.clone(), opt.qn));
                            *close = true;
                        }
                        ui.add_space(2.0);
                    }
                }
            }
        },
    );
    state.player.show_quality_popup = show_q;
    if let Some(qn) = pick_vod_qn {
        if let Some(ref d) = state.player.detail {
            state.spawn_switch_video_quality(d.bvid.clone(), state.player.current_cid, qn);
        }
    }
    if let Some((room, qn)) = pick_live_qn {
        state.spawn_switch_live_quality(room, qn);
    }

    // 1.5 Real-Time GPU Super-Resolution Popup (Real AI CNNs + Lightweight Algorithms)
    let mut show_sr = state.player.show_sr_popup;
    let anchor_sr = state.player.anchor_sr;
    let mut sr_changed = false;
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-super-res"),
        &mut show_sr,
        anchor_sr,
        bounds,
        ctrl_top_y,
        312.0,
        388.0,
        "实时 GPU 超分 (AI / 算法)",
        |ui, _close| {
            ui.label(
                RichText::new("AI 神经网络超分 (真实训练 2x CNN)")
                    .size(tokens.fs(11.5))
                    .color(tokens.primary),
            );
            ui.add_space(3.0);
            // 只有磁盘上真实存在且启用的 AI 插件档位才显示（插件化后可被用户删除/禁用）
            let ai_modes = crate::video::super_res::available_ai_modes();
            // 当前选中的 AI 档位若插件已被删除/禁用，自动回退到关闭
            if state.settings.super_resolution_mode.is_ai()
                && !ai_modes.contains(&state.settings.super_resolution_mode)
            {
                state.settings.super_resolution_mode = SuperResolutionMode::Off;
                sr_changed = true;
            }
            for (mode, title, desc) in [
                (
                    SuperResolutionMode::AiFsrcnnx,
                    "AI · 实景高清超分 x2 (去色块+FSRCNNX)",
                    "14层 CNN + 压缩去色块/防振铃预处理 + Catmull-Rom 2x (真人/实拍/游戏推荐)",
                ),
                (
                    SuperResolutionMode::AiAnime4KCnn,
                    "AI · Anime4K CNN x2 (动漫/番剧)",
                    "9层真实训练 DenseNet-CReLU CNN + Depth-to-Space 2x (番剧/二次元强烈推荐)",
                ),
            ] {
                if !ai_modes.contains(&mode) {
                    continue;
                }
                let active = state.settings.super_resolution_mode == mode;
                let resp = m3_button(
                    ui,
                    tokens,
                    title,
                    if active { M3BtnVariant::Filled } else { M3BtnVariant::Tonal },
                )
                .on_hover_text(desc);
                if resp.clicked() {
                    state.settings.super_resolution_mode = mode;
                    sr_changed = true;
                }
                ui.add_space(3.0);
            }
            if ai_modes.is_empty() {
                ui.label(
                    RichText::new("未安装 AI 超分插件 · 可在「设置 → 插件」中添加或恢复")
                        .size(tokens.fs(11.5))
                        .color(tokens.on_surface_variant),
                );
                ui.add_space(3.0);
            }

            ui.add_space(5.0);
            ui.label(
                RichText::new("传统着色器算法 (极低开销)")
                    .size(tokens.fs(11.5))
                    .color(tokens.on_surface_variant),
            );
            ui.add_space(3.0);
            for (mode, title, desc) in [
                (SuperResolutionMode::Fsr1, "FSR 1.0 空间超分 (算法)", "AMD EASU + RCAS · 低开销放大"),
                (SuperResolutionMode::Cas, "CAS 对比度锐化 (算法)", "AMD FidelityFX CAS · 细节清晰零过冲"),
                (SuperResolutionMode::Anime4K, "Anime4K 梯度细化 (算法)", "轻量级线条推细"),
                (SuperResolutionMode::Off, "关闭 (原生画面)", "直接输出原画面"),
            ] {
                let active = state.settings.super_resolution_mode == mode;
                let resp = m3_button(
                    ui,
                    tokens,
                    title,
                    if active { M3BtnVariant::Filled } else { M3BtnVariant::Tonal },
                )
                .on_hover_text(desc);
                if resp.clicked() {
                    state.settings.super_resolution_mode = mode;
                    sr_changed = true;
                }
                ui.add_space(3.0);
            }
            if state.settings.super_resolution_mode != SuperResolutionMode::Off {
                ui.add_space(5.0);
                let slider_lbl = if state.settings.super_resolution_mode.is_ai() {
                    "AI 重建增益 (60% = 原版 1.0x)"
                } else {
                    "算法锐化强度"
                };
                if m3_slider_u32(
                    ui,
                    tokens,
                    slider_lbl,
                    &mut state.settings.super_resolution_sharpness,
                    0..=500,
                    "%",
                ) {
                    sr_changed = true;
                }
            }
        },
    );
    state.player.show_sr_popup = show_sr;
    if sr_changed {
        state.save_settings();
    }

    // 2. Speed Popup (Stops Slider)
    let mut show_sp = state.player.show_speed_popup;
    let anchor_sp = state.player.anchor_speed;
    let cur_sp = state.mpv.as_ref().map(|m| m.state().speed).unwrap_or(1.0);
    const SPEED_STOPS: [f64; 11] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-speed"),
        &mut show_sp,
        anchor_sp,
        bounds,
        ctrl_top_y,
        290.0,
        152.0,
        "倍速播放",
        |ui, close| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("当前倍速").size(12.0).color(tokens.on_surface_variant));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.2}x", cur_sp))
                            .size(14.0)
                            .color(tokens.primary),
                    );
                });
            });
            ui.add_space(4.0);
            let mut sp_idx = SPEED_STOPS
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| ((*a - cur_sp).abs()).total_cmp(&((*b - cur_sp).abs())))
                .map(|(i, _)| i)
                .unwrap_or(3);
            if m3_stops_slider(ui, tokens, Id::new("player-speed-stops"), &SPEED_STOPS, &mut sp_idx) {
                if let Some(mpv) = &state.mpv {
                    let _ = mpv.set_speed(SPEED_STOPS[sp_idx]);
                }
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("0.25x").size(11.0).color(tokens.on_surface_variant));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("4.00x").size(11.0).color(tokens.on_surface_variant));
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("自定义").size(12.0).color(tokens.on_surface_variant));
                ui.add(
                    egui::TextEdit::singleline(&mut state.player.custom_speed_input)
                        .desired_width(64.0),
                );
                if m3_button(ui, tokens, "应用", M3BtnVariant::Tonal).clicked() {
                    if let Ok(v) = state
                        .player
                        .custom_speed_input
                        .trim()
                        .trim_end_matches('x')
                        .parse::<f64>()
                    {
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.set_speed(v.clamp(0.25, 4.0));
                        }
                        *close = true;
                    }
                }
            });
        },
    );
    state.player.show_speed_popup = show_sp;

    // 3. Danmaku Settings Popup
    let mut show_dm = state.player.show_danmaku_popup;
    let anchor_dm = state.player.anchor_danmaku;
    let mut dm_changed = false;
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-danmaku"),
        &mut show_dm,
        anchor_dm,
        bounds,
        ctrl_top_y,
        286.0,
        396.0,
        "弹幕设置",
        |ui, _close| {
            dm_changed |= m3_switch_row(ui, tokens, "开启弹幕", &mut state.settings.danmaku_enabled);
            dm_changed |=
                m3_switch_row(ui, tokens, "圆角胶囊底衬", &mut state.settings.danmaku_pill_background);
            dm_changed |=
                m3_switch_row(ui, tokens, "智能屏蔽", &mut state.settings.danmaku_smart_filter);
            dm_changed |= m3_switch_row(ui, tokens, "彩色弹幕", &mut state.settings.danmaku_colorful);
            dm_changed |=
                m3_slider_u32(ui, tokens, "显示区域", &mut state.settings.danmaku_area_percent, 25..=100, "%");
            dm_changed |=
                m3_slider_u32(ui, tokens, "透明度", &mut state.settings.danmaku_opacity_percent, 20..=100, "%");
            dm_changed |= m3_slider_u32(
                ui,
                tokens,
                "字号",
                &mut state.settings.danmaku_font_scale_percent,
                50..=300,
                "%",
            );
            dm_changed |=
                m3_slider_u32(ui, tokens, "速度", &mut state.settings.danmaku_speed_level, 0..=4, "");
        },
    );
    state.player.show_danmaku_popup = show_dm;
    if dm_changed {
        state.save_settings();
    }

    // 4. Subtitle Popup
    let mut show_sub = state.player.show_subtitle_popup;
    let anchor_sub = state.player.anchor_subtitle;
    let mut load_sub: Option<bili_api::SubtitleTrack> = None;
    let mut sub_saved = false;
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-subtitle"),
        &mut show_sub,
        anchor_sub,
        bounds,
        ctrl_top_y,
        240.0,
        240.0,
        "字幕设置",
        |ui, close| {
            if m3_button(
                ui,
                tokens,
                "关闭字幕",
                if !state.settings.subtitle_enabled {
                    M3BtnVariant::Filled
                } else {
                    M3BtnVariant::Text
                },
            )
            .clicked()
            {
                state.settings.subtitle_enabled = false;
                sub_saved = true;
                *close = true;
            }
            let tracks = state.player.subtitles.clone();
            for tr in tracks {
                let active = state.settings.subtitle_enabled
                    && state
                        .player
                        .active_subtitle
                        .as_ref()
                        .is_some_and(|a| a.lan == tr.lan);
                if m3_button(
                    ui,
                    tokens,
                    &tr.lan_doc,
                    if active { M3BtnVariant::Filled } else { M3BtnVariant::Text },
                )
                .clicked()
                {
                    state.settings.subtitle_enabled = true;
                    state.settings.subtitle_lan = tr.lan.clone();
                    sub_saved = true;
                    load_sub = Some(tr);
                    *close = true;
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("延迟 {:.1}s", state.player.subtitle_delay_sec))
                        .size(12.0)
                        .color(tokens.on_surface_variant),
                );
                if ui.small_button("-0.2s").clicked() {
                    state.player.subtitle_delay_sec =
                        (state.player.subtitle_delay_sec - 0.2).clamp(-10.0, 10.0);
                }
                if ui.small_button("+0.2s").clicked() {
                    state.player.subtitle_delay_sec =
                        (state.player.subtitle_delay_sec + 0.2).clamp(-10.0, 10.0);
                }
            });
        },
    );
    state.player.show_subtitle_popup = show_sub;
    if sub_saved {
        state.save_settings();
    }
    if let Some(tr) = load_sub {
        state.send(AppCmd::LoadSubtitleTrack(tr));
    }

    // 5. Chapters Popup
    let mut show_ch = state.player.show_chapter_popup;
    let anchor_ch = state.player.anchor_chapter;
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-chapters"),
        &mut show_ch,
        anchor_ch,
        bounds,
        ctrl_top_y,
        280.0,
        280.0,
        "视频章节",
        |ui, close| {
            let chapters = state.player.chapters.clone();
            for ch in chapters {
                if ui
                    .button(format!("{}  {}", format_duration(ch.from_sec as i64), ch.title))
                    .clicked()
                {
                    if let Some(mpv) = &state.mpv {
                        let _ = mpv.seek_absolute(ch.from_sec);
                    }
                    *close = true;
                }
            }
        },
    );
    state.player.show_chapter_popup = show_ch;
}

fn render_vod_side_panel(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    window_alpha: f32,
) {
    let comment_lbl = format!("评论 ({})", state.player.comment_total);
    let old_tab = state.player.info_tab;
    if m3_underline_tabs(
        ui,
        tokens,
        egui::Id::new("player-info-tabs"),
        &[(0usize, "简介"), (1, comment_lbl.as_str())],
        &mut state.player.info_tab,
    ) {
        if state.player.info_tab != old_tab {
            state.player.prev_info_tab = Some(old_tab);
            state.player.info_tab_trans_dir = if state.player.info_tab > old_tab { 1.0 } else { -1.0 };
            spring_reset(ui.ctx(), Id::new("player-info-tab-trans"), 0.0, 0.0);
        }
        if state.player.info_tab == 1 && state.player.emotes.is_empty() {
            state.send(AppCmd::LoadEmotes);
        }
    }
    ui.add_space(10.0);

    // Lock parent panel rect FIRST so sliding child NEVER stretches or resizes the SidePanel!
    let content_rect = ui.available_rect_before_wrap();
    let _ = ui.allocate_rect(content_rect, Sense::hover());

    let trans_t = if state.player.prev_info_tab.is_some() {
        let t = spring(
            ui.ctx(),
            Id::new("player-info-tab-trans"),
            1.0,
            SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
        );
        if t >= 0.992 {
            state.player.prev_info_tab = None;
            1.0
        } else {
            t
        }
    } else {
        1.0
    };
    let t_clamped = trans_t.clamp(0.0, 1.0);
    let dir = state.player.info_tab_trans_dir;

    if let Some(prev) = state.player.prev_info_tab {
        let out_alpha = (1.0 - t_clamped * 1.45).clamp(0.0, 1.0);
        if out_alpha > 0.01 {
            let out_rect = Rect::from_min_size(
                content_rect.min + vec2(-22.0 * dir * t_clamped, 0.0),
                content_rect.size(),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("player-info-stable", prev))
                    .max_rect(out_rect),
            );
            child.set_clip_rect(content_rect);
            child.set_min_width(content_rect.width());
            child.set_max_width(content_rect.width());
            child.set_opacity(out_alpha * window_alpha);
            child.disable();
            render_vod_info_tab_body(state, &mut child, tokens, prev, out_alpha * window_alpha);
        }
    }

    let cur = state.player.info_tab;
    let in_alpha = if t_clamped < 0.999 {
        ((t_clamped - 0.08) / 0.92).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let in_rect = if t_clamped < 0.999 {
        Rect::from_min_size(
            content_rect.min + vec2(24.0 * dir * (1.0 - t_clamped), 0.0),
            content_rect.size(),
        )
    } else {
        content_rect
    };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("player-info-stable", cur))
            .max_rect(in_rect),
    );
    child.set_clip_rect(content_rect);
    child.set_min_width(content_rect.width());
    child.set_max_width(content_rect.width());
    if in_alpha < 0.999 {
        child.set_opacity(in_alpha * window_alpha);
    }
    render_vod_info_tab_body(state, &mut child, tokens, cur, in_alpha * window_alpha);
}

fn render_vod_info_tab_body(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    tab: usize,
    fade_alpha: f32,
) {
    if tab == 0 {
        let Some(detail) = state.player.detail.clone() else {
            ui.label("正在加载视频详情...");
            return;
        };
        let mut intro_clip = Rect::NOTHING;
        egui::ScrollArea::vertical().show(ui, |ui| {
            intro_clip = ui.clip_rect();
            // Breathing margin so the video title sits cleanly below the top scroll fade at rest
            ui.add_space(26.0);
            ui.label(
                RichText::new(&detail.title)
                    .strong()
                    .size(tokens.fs(15.0))
                    .line_height(Some(tokens.line_h(15.0))),
            );
            ui.add_space(5.0);
            // Row 1: Play icon + view count + Danmaku icon + count + publish date (vertically centered!)
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (play_r, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                draw_hollow_play_triangle(
                    ui.painter(),
                    pos2(play_r.center().x, play_r.center().y + 0.5),
                    8.0,
                    tokens.on_surface_variant,
                );
                ui.label(
                    RichText::new(format_count(detail.view))
                        .size(12.0)
                        .color(tokens.on_surface_variant),
                );
                ui.add_space(5.0);
                let (dm_r, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                draw_mini_danmaku_icon(
                    ui.painter(),
                    pos2(dm_r.center().x, dm_r.center().y + 0.5),
                    tokens.on_surface_variant,
                );
                ui.label(
                    RichText::new(format_count(detail.danmaku))
                        .size(12.0)
                        .color(tokens.on_surface_variant),
                );
                if detail.pubdate > 0 {
                    if let Some(dt) = chrono::DateTime::from_timestamp(detail.pubdate, 0) {
                        let local = dt.with_timezone(&chrono::Local);
                        ui.label(
                            RichText::new(format!("· {}", local.format("%Y-%m-%d %H:%M")))
                                .size(11.5)
                                .color(tokens.on_surface_variant),
                        );
                    }
                }
            });
            ui.label(
                RichText::new(&detail.bvid)
                    .size(11.0)
                    .color(tokens.on_surface_variant),
            );
            ui.add_space(8.0);

            // UP Card with 36x36 circular avatar!
            let up_face = state.request_image(&detail.author_face, ui.ctx());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if paint_circle_avatar(ui, tokens, up_face, 36.0, &detail.author_name).clicked() {
                    state.open_user_space(detail.author_mid);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(&detail.author_name)
                                    .font(FontId::new(14.0, font_medium()))
                                    .color(tokens.on_surface),
                            )
                            .sense(Sense::click()),
                        )
                        .clicked()
                    {
                        state.open_user_space(detail.author_mid);
                    }
                    ui.label(
                        RichText::new("UP 主")
                            .size(11.0)
                            .color(tokens.on_surface_variant),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let follow_lbl = if detail.is_following_up { "已关注" } else { "+ 关注" };
                    if m3_button(
                        ui,
                        tokens,
                        follow_lbl,
                        if detail.is_following_up {
                            M3BtnVariant::Tonal
                        } else {
                            M3BtnVariant::Filled
                        },
                    )
                    .clicked()
                    {
                        let target = !detail.is_following_up;
                        if let Some(d) = state.player.detail.as_mut() {
                            d.is_following_up = target;
                        }
                        state.send(AppCmd::ToggleFollowUp {
                            mid: detail.author_mid,
                            follow: target,
                        });
                    }
                });
            });

            ui.add_space(12.0);
            // Bilibili Native 5-Button Action Bar (matching screenshot 1) + Long-Press Like Triple Combo!
            {
                let now = Instant::now();
                let mut charge = 0.0_f32;
                let mut burst_t: Option<f32> = None;
                if let Some(bt) = state.player.triple_burst_at {
                    let el = bt.elapsed().as_secs_f32();
                    if el < 0.58 {
                        burst_t = Some((el / 0.58).clamp(0.0, 1.0));
                        ui.ctx().request_repaint();
                    } else {
                        state.player.triple_burst_at = None;
                    }
                }
                if let Some(st) = state.player.triple_press_started {
                    let held = st.elapsed().as_secs_f32();
                    if held >= 0.22 {
                        charge = ((held - 0.22) / 1.05).clamp(0.0, 1.0);
                        ui.ctx().request_repaint();
                    }
                }

                let like_cnt = format_count(detail.like);
                let coin_cnt = format_count(detail.coin);
                let fav_cnt = format_count(detail.favorite);
                let items: [(BiliActionIcon, &str, bool, bool, &str); 4] = [
                    (BiliActionIcon::Like, &like_cnt, detail.is_liked, true, "单击点赞 · 长按一键三连"),
                    (BiliActionIcon::Coin, &coin_cnt, detail.user_coins > 0, true, "投币"),
                    (BiliActionIcon::Favorite, &fav_cnt, detail.is_favored, true, "收藏"),
                    (
                        BiliActionIcon::MoreMenu,
                        "更多",
                        state.player.show_more_action_popup || state.player.show_download_modal,
                        false,
                        "下载视频与分享",
                    ),
                ];

                let avail_w = ui.available_width().max(240.0);
                let col_w = (avail_w / 4.0).floor();
                let mut action_to_run: Option<usize> = None;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (idx, (icon, label, active, in_triple, tip)) in items.iter().enumerate() {
                        let (slot, resp) =
                            ui.allocate_exact_size(vec2(col_w, 54.0), Sense::click_and_drag());
                        if idx == 1 {
                            state.player.anchor_coin = Some(slot);
                        } else if idx == 2 {
                            state.player.anchor_fav = Some(slot);
                        } else if idx == 3 {
                            state.player.anchor_more_action = Some(slot);
                            state.player.anchor_download = Some(slot);
                        }
                        let btn_id = Id::new(("bili-act-btn", idx));

                        // Long-press Like (idx == 0) triggers Triple Combo charge -> burst!
                        if idx == 0 {
                            if resp.is_pointer_button_down_on() {
                                if state.player.triple_press_started.is_none() {
                                    state.player.triple_press_started = Some(now);
                                    state.player.triple_triggered_in_hold = false;
                                }
                                let held = state
                                    .player
                                    .triple_press_started
                                    .map(|t| t.elapsed().as_secs_f32())
                                    .unwrap_or(0.0);
                                if held >= 0.22 {
                                    charge = ((held - 0.22) / 1.05).clamp(0.0, 1.0);
                                    ui.ctx().request_repaint();
                                }
                                if charge >= 1.0 && !state.player.triple_triggered_in_hold {
                                    state.player.triple_triggered_in_hold = true;
                                    state.player.triple_burst_at = Some(now);
                                    state.spawn_video_triple();
                                    if let Some(d) = state.player.detail.as_mut() {
                                        d.is_liked = true;
                                        d.is_favored = true;
                                        if d.user_coins == 0 {
                                            d.user_coins = 2;
                                        }
                                    }
                                    trigger_m3_ripple(ui.ctx(), btn_id, slot.center());
                                }
                            } else if let Some(st) = state.player.triple_press_started.take() {
                                let held = st.elapsed().as_secs_f32();
                                let triggered = state.player.triple_triggered_in_hold;
                                state.player.triple_triggered_in_hold = false;
                                if !triggered && held < 0.35 {
                                    trigger_m3_ripple(
                                        ui.ctx(),
                                        btn_id,
                                        resp.interact_pointer_pos().unwrap_or(slot.center()),
                                    );
                                    action_to_run = Some(0);
                                }
                            }
                        } else if resp.clicked() {
                            trigger_m3_ripple(
                                ui.ctx(),
                                btn_id,
                                resp.interact_pointer_pos().unwrap_or(slot.center()),
                            );
                            action_to_run = Some(idx);
                        }

                        // Subtle rounded hover + rounded ripple strictly inside slot
                        let hov = spring(
                            ui.ctx(),
                            btn_id.with("hov"),
                            if resp.hovered() { STATE_HOVER } else { 0.0 },
                            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                        );
                        let card_r = slot.shrink2(vec2(3.0, 1.0));
                        if hov > 0.002 {
                            ui.painter().rect_filled(
                                card_r,
                                CornerRadius::same(12),
                                Md3Tokens::state_layer(tokens.surface, tokens.on_surface, hov),
                            );
                        }
                        paint_m3_ripple_rounded(
                            ui.ctx(),
                            ui.painter(),
                            btn_id,
                            card_r,
                            12.0,
                            tokens.primary,
                        );

                        // Compute shake during charge + elastic pop scale during burst (or single-like jump)!
                        let mut icon_center = pos2(slot.center().x, slot.top() + 20.0);
                        let mut icon_scale = 1.0_f32;
                        if idx == 0 {
                            let ctx_t = ui.ctx().input(|i| i.time);
                            let prev_like = ui.ctx().data(|d| d.get_temp::<bool>(btn_id.with("like-prev")));
                            ui.ctx().data_mut(|d| d.insert_temp(btn_id.with("like-prev"), *active));
                            if *active && prev_like == Some(false) && burst_t.is_none() {
                                ui.ctx().data_mut(|d| d.insert_temp(btn_id.with("like-pop-t"), ctx_t));
                            }
                            if let Some(t0) = ui.ctx().data(|d| d.get_temp::<f64>(btn_id.with("like-pop-t"))) {
                                let elapsed = (ctx_t - t0) as f32;
                                if (0.0..0.38).contains(&elapsed) && burst_t.is_none() && charge <= 0.01 {
                                    let p = elapsed / 0.38;
                                    let wave = (p * std::f32::consts::PI).sin();
                                    icon_center.y -= 5.0 * wave * (1.0 - 0.35 * p);
                                    icon_scale *= 1.0 + 0.32 * wave * (1.0 - 0.30 * p);
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                        if *in_triple && charge > 0.01 && !state.player.triple_triggered_in_hold {
                            let t_sec = ui.ctx().input(|i| i.time as f32);
                            let amp = 1.2 + 2.6 * charge;
                            let phase = idx as f32 * 2.1;
                            icon_center.x += (t_sec * 46.0 + phase).sin() * amp;
                            icon_center.y += (t_sec * 54.0 + phase * 1.3).cos() * (amp * 0.75);
                            icon_scale = 1.0 + 0.08 * charge;

                            // Clockwise charging ring around Like / Coin / Favorite!
                            let ring_r = 16.5_f32;
                            let segs = ((charge * 36.0).ceil() as usize).max(2);
                            let mut ring_pts = Vec::with_capacity(segs + 1);
                            for k in 0..=segs {
                                let a = -std::f32::consts::FRAC_PI_2
                                    + (k as f32 / segs as f32) * std::f32::consts::TAU * charge;
                                ring_pts.push(pos2(
                                    icon_center.x + a.cos() * ring_r,
                                    icon_center.y + a.sin() * ring_r,
                                ));
                            }
                            ui.painter()
                                .add(egui::Shape::line(ring_pts, Stroke::new(2.2_f32, tokens.primary)));
                        }

                        if let Some(bt) = burst_t {
                            if *in_triple {
                                // Elastic pop "嘭!" + 8 radiating spark dots (no ring!)
                                icon_scale = 1.0 + 0.36 * (bt * std::f32::consts::PI).sin() * (1.0 - bt * 0.4);
                                let ring_a = ((1.0 - bt) * 210.0).round() as u8;
                                let ring_col = Color32::from_rgba_unmultiplied(
                                    tokens.primary.r(),
                                    tokens.primary.g(),
                                    tokens.primary.b(),
                                    ring_a,
                                );
                                for p_i in 0..8 {
                                    let a = (p_i as f32 / 8.0) * std::f32::consts::TAU + 0.25;
                                    let dist = 12.0 + bt * 16.0;
                                    let dot_r = (2.6 * (1.0 - bt)).max(0.5);
                                    ui.painter().circle_filled(
                                        pos2(icon_center.x + a.cos() * dist, icon_center.y + a.sin() * dist),
                                        dot_r,
                                        ring_col,
                                    );
                                }
                            }
                        }

                        let lit = *active || (*in_triple && (charge > 0.01 || burst_t.is_some()));
                        let fg = if lit {
                            tokens.primary
                        } else {
                            tokens.on_surface
                        };
                        draw_bili_action_icon(
                            ui.painter(),
                            icon_center,
                            *icon,
                            fg,
                            tokens.surface,
                            22.0 * icon_scale,
                        );
                        ui.painter().text(
                            pos2(slot.center().x, slot.bottom() - 9.0),
                            Align2::CENTER_CENTER,
                            *label,
                            FontId::proportional(11.5),
                            if lit { tokens.primary } else { tokens.on_surface_variant },
                        );
                        resp.on_hover_text(*tip);
                    }
                });

                match action_to_run {
                    Some(0) => state.spawn_video_like(),
                    Some(1) => {
                        let next = !state.player.show_coin_modal;
                        state.player.show_fav_modal = false;
                        state.player.show_download_modal = false;
                        state.player.show_more_action_popup = false;
                        state.player.show_coin_modal = next;
                        if next {
                            state.player.coin_selected_count = 1;
                            state.player.coin_also_like = true;
                        }
                    }
                    Some(2) => {
                        let next = !state.player.show_fav_modal;
                        state.player.show_coin_modal = false;
                        state.player.show_download_modal = false;
                        state.player.show_more_action_popup = false;
                        state.player.show_fav_modal = next;
                        if next {
                            state.player.fav_modal_synced = false;
                            state.send(AppCmd::LoadFavFolders);
                        }
                    }
                    Some(3) => {
                        let next = !state.player.show_more_action_popup;
                        state.player.show_coin_modal = false;
                        state.player.show_fav_modal = false;
                        state.player.show_download_modal = false;
                        state.player.show_more_action_popup = next;
                    }
                    _ => {}
                }
            }

            if !detail.desc.is_empty() {
                ui.add_space(6.0);
                let line_count = detail.desc.lines().count();
                let char_count = detail.desc.chars().count();
                let is_long = line_count > 3 || char_count > 84;
                if is_long && !state.player.desc_expanded {
                    let preview: String = detail
                        .desc
                        .lines()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join("\n");
                    let preview = if preview.chars().count() > 84 {
                        format!("{}…", preview.chars().take(84).collect::<String>())
                    } else {
                        format!("{}…", preview)
                    };
                    ui.label(
                        RichText::new(preview)
                            .size(tokens.fs(12.5))
                            .line_height(Some(tokens.line_h(12.5)))
                            .color(tokens.on_surface_variant),
                    );
                    if m3_button(ui, tokens, "展开", M3BtnVariant::Text).clicked() {
                        state.player.desc_expanded = true;
                    }
                } else {
                    ui.label(
                        RichText::new(&detail.desc)
                            .size(tokens.fs(12.5))
                            .line_height(Some(tokens.line_h(12.5)))
                            .color(tokens.on_surface_variant),
                    );
                    if is_long && m3_button(ui, tokens, "收起", M3BtnVariant::Text).clicked() {
                        state.player.desc_expanded = false;
                    }
                }
                let mut open_bv = None;
                let mut toast_msg = None;
                render_extracted_highlights(ui, tokens, &detail.desc, &mut open_bv, &mut toast_msg);
                if let Some(bv) = open_bv {
                    state.open_video(bv, 0);
                }
                if let Some(t) = toast_msg {
                    state.show_toast(t);
                }
            }

            if !detail.tags.is_empty() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for tag in &detail.tags {
                        let resp = ui
                            .small_button(format!("#{}", tag))
                            .on_hover_text("点击复制标签（Ctrl+点击搜索）");
                        if resp.clicked() {
                            if ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
                                state.search_input = tag.clone();
                                state.search_submitted = tag.clone();
                                state.settings.push_search_history(tag);
                                state.save_settings();
                                state.page = crate::state::PageKey::Search;
                                state.load_search(
                                    tag.clone(),
                                    crate::state::SearchTab::Video,
                                    bili_api::SearchVideoOrder::TotalRank,
                                    true,
                                );
                            } else {
                                ui.ctx().copy_text(tag.clone());
                                state.show_toast(format!("已复制标签 #{}", tag));
                            }
                        }
                    }
                });
            }

            // Multi-P selector
            if detail.pages.len() > 1 {
                ui.add_space(10.0);
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("分 P 列表 ({})", detail.pages.len()))
                                .font(FontId::new(14.0, font_medium()))
                                .color(tokens.on_surface),
                        );
                        ui.add_space(6.0);
                        for p in &detail.pages {
                            let active = p.cid == state.player.current_cid;
                            if ui
                                .selectable_label(active, format!("P{} {}", p.page, p.part))
                                .clicked()
                            {
                                state.player.loading_title = p.part.clone();
                                state.open_video(detail.bvid.clone(), p.cid);
                            }
                        }
                    });
            }

            // UGC Season Collection Card (matching user's reference screenshot!)
            if let Some(ref season) = detail.ugc_season {
                ui.add_space(10.0);
                let total_eps = season.episodes.len();
                let cur_idx = season
                    .episodes
                    .iter()
                    .position(|e| e.bvid == detail.bvid && (e.cid == state.player.current_cid || e.cid == 0))
                    .map(|i| i + 1)
                    .unwrap_or(1);
                let mut pick_ep: Option<(String, i64, String)> = None;
                let mut toggle_season: Option<(i64, bool, String)> = None;
                let is_sub = season.is_subscribed;
                let sub_btn_w = (80.0 * tokens.font_scale.max(1.0)).round();
                let sub_btn_h = (28.0 * tokens.font_scale.max(1.0)).round();

                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(0, 12))
                    .show(ui, |ui| {
                        // Header (padded horizontally)
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(14, 0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&season.title)
                                            .font(FontId::new(tokens.fs(15.0), font_medium()))
                                            .color(tokens.on_surface),
                                    );
                                    ui.label(
                                        RichText::new(format!("({}/{})", cur_idx, total_eps))
                                            .size(tokens.fs(13.0))
                                            .color(tokens.on_surface_variant),
                                    );
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}播放 · 简介", format_count(detail.view)))
                                            .size(tokens.fs(12.0))
                                            .color(tokens.on_surface_variant),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let (sub_r, sub_resp) =
                                            ui.allocate_exact_size(vec2(sub_btn_w, sub_btn_h), Sense::click());
                                        if sub_resp.clicked() {
                                            trigger_m3_ripple(
                                                ui.ctx(),
                                                sub_resp.id,
                                                sub_resp.interact_pointer_pos().unwrap_or(sub_r.center()),
                                            );
                                            if !state.nav_user.is_login {
                                                state.show_toast("请先登录后订阅合集");
                                            } else {
                                                toggle_season = Some((
                                                    season.id,
                                                    !is_sub,
                                                    season.title.clone(),
                                                ));
                                            }
                                        }
                                        let fill = if is_sub {
                                            if sub_resp.hovered() {
                                                Md3Tokens::state_layer(
                                                    tokens.primary_container,
                                                    tokens.on_primary_container,
                                                    0.08,
                                                )
                                            } else {
                                                tokens.primary_container
                                            }
                                        } else if sub_resp.hovered() {
                                            Color32::from_rgba_unmultiplied(
                                                tokens.primary.r(),
                                                tokens.primary.g(),
                                                tokens.primary.b(),
                                                30,
                                            )
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        ui.painter().rect_filled(sub_r, CornerRadius::same(6), fill);
                                        if !is_sub {
                                            ui.painter().rect_stroke(
                                                sub_r,
                                                CornerRadius::same(6),
                                                Stroke::new(1.2_f32, tokens.primary),
                                                StrokeKind::Inside,
                                            );
                                        }
                                        paint_m3_ripple_rounded(
                                            ui.ctx(),
                                            ui.painter(),
                                            sub_resp.id,
                                            sub_r,
                                            6.0,
                                            tokens.primary,
                                        );
                                        ui.painter().text(
                                            sub_r.center(),
                                            Align2::CENTER_CENTER,
                                            if is_sub { "已订阅" } else { "订阅合集" },
                                            FontId::new(tokens.fs(12.0), font_medium()),
                                            if is_sub {
                                                tokens.on_primary_container
                                            } else {
                                                tokens.primary
                                            },
                                        );
                                    });
                                });
                            });

                        ui.add_space(8.0);
                        // Scrollable episode rows (taller so ~10-11 items show at once)
                        let list_h = ((total_eps as f32 * 38.0).min(420.0)).max(152.0);
                        egui::ScrollArea::vertical()
                            .id_salt("ugc_season_list")
                            .min_scrolled_height(list_h)
                            .max_height(list_h)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (idx, ep) in season.episodes.iter().enumerate() {
                                    let active = ep.bvid == detail.bvid
                                        && (ep.cid == state.player.current_cid || ep.cid == 0);
                                    let is_loading = state
                                        .player
                                        .loading_bvid
                                        .as_deref()
                                        .is_some_and(|b| b == ep.bvid);
                                    let row_w = ui.available_width();
                                    let (row_r, row_resp) =
                                        ui.allocate_exact_size(vec2(row_w, 36.0), Sense::click());
                                    let row_id = Id::new(("ugc-ep", idx, &ep.bvid));
                                    if row_resp.clicked() {
                                        trigger_m3_ripple(
                                            ui.ctx(),
                                            row_id,
                                            row_resp.interact_pointer_pos().unwrap_or(row_r.center()),
                                        );
                                        pick_ep = Some((ep.bvid.clone(), ep.cid, ep.title.clone()));
                                    }

                                    // Active highlight tinted strip (matching screenshot)
                                    let row_bg = if active || is_loading {
                                        Color32::from_rgba_unmultiplied(
                                            tokens.primary.r(),
                                            tokens.primary.g(),
                                            tokens.primary.b(),
                                            38,
                                        )
                                    } else if row_resp.hovered() {
                                        Color32::from_rgba_unmultiplied(
                                            tokens.on_surface.r(),
                                            tokens.on_surface.g(),
                                            tokens.on_surface.b(),
                                            16,
                                        )
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    if row_bg != Color32::TRANSPARENT {
                                        ui.painter().rect_filled(row_r, CornerRadius::same(6), row_bg);
                                    }
                                    paint_m3_ripple_rounded(
                                        ui.ctx(),
                                        ui.painter(),
                                        row_id,
                                        row_r,
                                        6.0,
                                        tokens.primary,
                                    );

                                    let mut left_x = row_r.left() + 14.0;
                                    if active {
                                        draw_m3_icon(
                                            ui.painter(),
                                            pos2(left_x + 6.0, row_r.center().y),
                                            M3Icon::Equalizer,
                                            tokens.primary,
                                            12.0,
                                        );
                                        left_x += 20.0;
                                    }

                                    let dur_text = if is_loading {
                                        "加载中".to_string()
                                    } else if ep.duration_sec > 0 {
                                        format_duration(ep.duration_sec)
                                    } else {
                                        String::new()
                                    };
                                    let right_reserve = if dur_text.is_empty() { 14.0 } else { 54.0 };
                                    if !dur_text.is_empty() {
                                        ui.painter().text(
                                            pos2(row_r.right() - 14.0, row_r.center().y),
                                            Align2::RIGHT_CENTER,
                                            &dur_text,
                                            FontId::proportional(12.0),
                                            if is_loading {
                                                tokens.primary
                                            } else {
                                                tokens.on_surface_variant
                                            },
                                        );
                                    }

                                    let max_chars = (((row_r.right() - right_reserve - left_x) / 13.0)
                                        .floor() as usize)
                                        .max(10);
                                    let title_disp: String = if ep.title.chars().count() > max_chars {
                                        format!(
                                            "{}…",
                                            ep.title.chars().take(max_chars.saturating_sub(1)).collect::<String>()
                                        )
                                    } else {
                                        ep.title.clone()
                                    };
                                    let title_col = if active || is_loading {
                                        tokens.primary
                                    } else {
                                        tokens.on_surface
                                    };
                                    ui.painter().text(
                                        pos2(left_x, row_r.center().y),
                                        Align2::LEFT_CENTER,
                                        title_disp,
                                        FontId::new(13.0, font_medium()),
                                        title_col,
                                    );
                                }
                            });
                    });

                if let Some((bvid, cid, title)) = pick_ep {
                    state.player.loading_title = title;
                    state.open_video(bvid, cid);
                }
                if let Some((season_id, fav, title)) = toggle_season {
                    if let Some(d) = state.player.detail.as_mut() {
                        if let Some(s) = d.ugc_season.as_mut() {
                            if s.id == season_id {
                                s.is_subscribed = fav;
                            }
                        }
                    }
                    state.send(AppCmd::ToggleUgcSeasonFav {
                        season_id,
                        fav,
                        title,
                    });
                }
            }

            // Large YouTube-style Related Video Cards (adaptive 16:9 thumbnail + 2-line bold title + UP ✔ + ▷ views + relative time!)
            if state.settings.show_related_videos && !state.player.related.is_empty() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("相关推荐")
                        .font(FontId::new(tokens.fs(14.5), font_medium()))
                        .color(tokens.on_surface),
                );
                ui.add_space(8.0);
                let rel = state.player.related.clone();
                let mut pick_rel: Option<(String, i64, String)> = None;
                for (idx, v) in rel.iter().take(20).enumerate() {
                    let tex = state.request_image(&v.cover, ui.ctx());
                    let is_loading = state
                        .player
                        .loading_bvid
                        .as_deref()
                        .is_some_and(|b| b == v.bvid);
                    let is_followed = v.is_followed
                        || (v.author_mid > 0 && state.followed_mids.contains(&v.author_mid));

                    let row_w = ui.available_width().max(220.0);
                    let thumb_w = (row_w * 0.46).clamp(152.0, 224.0).round();
                    let thumb_h = (thumb_w * 9.0 / 16.0).round();
                    let row_h = (thumb_h + 14.0).max(102.0);

                    let (row_rect, row_resp) =
                        ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
                    let row_id = Id::new(("rel-card", idx, &v.bvid));
                    if row_resp.clicked() {
                        trigger_m3_ripple(
                            ui.ctx(),
                            row_id,
                            row_resp.interact_pointer_pos().unwrap_or(row_rect.center()),
                        );
                        pick_rel = Some((v.bvid.clone(), v.cid, v.title.clone()));
                    }

                    let hov = spring(
                        ui.ctx(),
                        row_id.with("hov"),
                        if row_resp.hovered() { 1.0 } else { 0.0 },
                        SpringSpec::EMPHASIZED_DECELERATE,
                    )
                    .clamp(0.0, 1.0);
                    if is_loading {
                        ui.painter().rect_filled(
                            row_rect,
                            CornerRadius::same(12),
                            Color32::from_rgba_unmultiplied(
                                tokens.primary.r(),
                                tokens.primary.g(),
                                tokens.primary.b(),
                                36,
                            ),
                        );
                    } else {
                        crate::ui::paint_ambient_card_backdrop(
                            ui.painter(),
                            row_rect,
                            tokens,
                            hov,
                            1.0,
                            12,
                        );
                    }
                    paint_m3_ripple_rounded(
                        ui.ctx(),
                        ui.painter(),
                        row_id,
                        row_rect,
                        12.0,
                        tokens.primary,
                    );

                    // Left large 16:9 YouTube thumbnail + bottom-right duration pill
                    let thumb_rect = Rect::from_min_size(
                        pos2(row_rect.left() + 6.0, row_rect.center().y - thumb_h * 0.5),
                        vec2(thumb_w, thumb_h),
                    );
                    let r = CornerRadius::same(10);
                    crate::ui::paint_cover_image(state, ui, thumb_rect, r, tex, tokens.surface_container_high);
                    crate::ui::paint_duration_pill(ui.painter(), tokens, thumb_rect, v.duration_sec, 6.0);
                    if is_loading {
                        ui.painter().rect_filled(thumb_rect, r, Color32::from_black_alpha(130));
                        ui.painter().text(
                            thumb_rect.center(),
                            Align2::CENTER_CENTER,
                            "加载中...",
                            FontId::new(tokens.fs(12.0), font_medium()),
                            Color32::WHITE,
                        );
                    }

                    // Right column (single shared clamped title & stat primitives!)
                    let text_left = thumb_rect.right() + 10.0;
                    let text_w = (row_rect.right() - text_left - 8.0).max(72.0);
                    let title_fs = tokens.fs(13.5);
                    let title_box_h = ((title_fs * 1.38).round() * 2.05).round();
                    let title_col = if is_loading { tokens.primary } else { tokens.on_surface };
                    let title_top = thumb_rect.top() + 1.0;
                    let title_clip = Rect::from_min_size(pos2(text_left, title_top), vec2(text_w, title_box_h));
                    let actual_title_h = crate::ui::paint_clamped_title(
                        ui.painter(),
                        title_clip,
                        &v.title,
                        title_fs,
                        title_col,
                        None,
                        tokens.primary,
                        2,
                    );

                    // Row 2: UP Author Name + Followed circular checkmark badge (`BBC News 中文 ✔`)
                    let meta_fs = tokens.fs(11.8);
                    let meta_font = FontId::proportional(meta_fs);
                    let up_top = title_top + actual_title_h + 6.0;
                    let up_h = (meta_fs * 1.4).max(16.0);
                    let up_rect = Rect::from_min_size(pos2(text_left, up_top), vec2(text_w, up_h));
                    let up_painter = ui.painter().with_clip_rect(up_rect);
                    let up_cy = up_rect.center().y;
                    let max_up_w = (text_w - if is_followed { 18.0 } else { 0.0 }).max(40.0);
                    let mut up_job = egui::text::LayoutJob::default();
                    up_job.wrap.max_width = max_up_w;
                    up_job.wrap.max_rows = 1;
                    up_job.wrap.break_anywhere = true;
                    up_job.wrap.overflow_character = Some('…');
                    up_job.append(
                        &v.author_name,
                        0.0,
                        egui::TextFormat::simple(meta_font.clone(), tokens.on_surface_variant),
                    );
                    let up_g = up_painter.layout_job(up_job);
                    let up_draw_w = up_g.size().x.min(max_up_w);
                    up_painter.galley(
                        pos2(text_left, up_cy - up_g.size().y * 0.5),
                        up_g,
                        tokens.on_surface_variant,
                    );
                    if is_followed {
                        crate::theme::draw_followed_check_badge(
                            &up_painter,
                            pos2(text_left + up_draw_w + 9.0, up_cy + 0.5),
                            5.5,
                            tokens.on_surface_variant,
                            tokens.surface,
                        );
                    }

                    // Row 3: Unified video stat row (`▷ 71万  2年前`)
                    let stat_top = up_rect.bottom() + 2.0;
                    let stat_rect = Rect::from_min_size(pos2(text_left, stat_top), vec2(text_w, up_h));
                    crate::ui::paint_video_stat_row(
                        ui.painter(),
                        stat_rect,
                        tokens,
                        v.view_count,
                        v.pubdate,
                        v.danmaku_count,
                        meta_fs,
                    );
                    ui.add_space(4.0);

                    ui.add_space(4.0);
                }
                if let Some((bvid, cid, title)) = pick_rel {
                    state.player.loading_title = title;
                    state.open_video(bvid, cid);
                }
            }
        });
        if intro_clip.is_positive() {
            crate::ui::paint_top_scroll_fade_alpha(ui.painter(), intro_clip, tokens.surface, fade_alpha);
        }
    } else {
        // Comments Tab — M3 Expressive Connected Toggle Group (Highlight + Shape Morphing, NO slider!)
        let oid = state.player.detail.as_ref().map(|d| d.aid).unwrap_or(0);
        let up_mid = state.player.detail.as_ref().map(|d| d.author_mid).unwrap_or(0);
        if m3_expressive_toggle_group(
            ui,
            tokens,
            egui::Id::new("player-comment-sort"),
            &[(3i32, "按热度"), (2, "按时间")],
            &mut state.player.comment_mode,
        ) {
            state.load_comments(oid, 1, state.player.comment_mode, true);
        }
        ui.add_space(6.0);

        // Top-level pseudo-comment composer card (shows your own avatar + input right above the feed!)
        egui::Frame::NONE
            .fill(tokens.surface_container_low)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::TOP), |ui| {
                        let my_face = state.nav_user.face.clone();
                        let my_name = if state.nav_user.uname.is_empty() {
                            "我".to_string()
                        } else {
                            state.nav_user.uname.clone()
                        };
                        let my_tex = state.request_image(&my_face, ui.ctx());
                        let _ = paint_circle_avatar(ui, tokens, my_tex, 28.0, &my_name);
                        ui.add_space(4.0);
                        let input_w = (ui.available_width() - 108.0).max(90.0);
                        let edit_resp = ui.add(
                            egui::TextEdit::multiline(&mut state.player.comment_input)
                                .desired_rows(1)
                                .desired_width(input_w)
                                .min_size(vec2(input_w, 30.0))
                                .vertical_align(egui::Align::Center)
                                .hint_text(crate::ui::dimmed_hint_text(tokens, "发一条友善的评论...")),
                        );
                        if m3_icon_button(
                            ui,
                            tokens,
                            M3Icon::Emote,
                            state.player.show_emote_panel,
                            30.0,
                            "选择表情",
                        )
                        .clicked()
                        {
                            state.player.show_emote_panel = !state.player.show_emote_panel;
                            if state.player.show_emote_panel && state.player.emotes.is_empty() {
                                state.send(AppCmd::LoadEmotes);
                            }
                        }
                        if m3_icon_button(
                            ui,
                            tokens,
                            M3Icon::Image,
                            !state.player.comment_pending_images.is_empty(),
                            30.0,
                            "添加图片 (最多3张)",
                        )
                        .clicked()
                        {
                            crate::ui::comments::pick_comment_images(
                                &mut state.player.comment_pending_images,
                            );
                        }
                        let enter_send = (edit_resp.lost_focus() || edit_resp.has_focus())
                            && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.ctrl);
                        let can_send = !state.player.comment_input.trim().is_empty()
                            || !state.player.comment_pending_images.is_empty();
                        if (enter_send
                            || m3_icon_button(ui, tokens, M3Icon::Send, false, 30.0, "发送评论 (Ctrl+Enter)")
                                .clicked())
                            && can_send
                            && oid > 0
                        {
                            let msg = state.player.comment_input.trim().to_string();
                            let pictures = std::mem::take(&mut state.player.comment_pending_images);
                            state.player.comment_input.clear();
                            state.send(AppCmd::PostComment {
                                target: crate::state::CommentTarget::Player,
                                oid,
                                comment_type: 1,
                                message: msg,
                                root: None,
                                parent: None,
                                pictures,
                            });
                        }
                    });
                    let preview = state.player.comment_input.clone();
                    if preview.contains('[') && preview.contains(']') {
                        ui.add_space(6.0);
                        crate::ui::comments::render_composer_emote_preview(
                            state, ui, tokens, &preview,
                        );
                    }
                    if !state.player.comment_pending_images.is_empty() {
                        ui.add_space(6.0);
                        let mut imgs = std::mem::take(&mut state.player.comment_pending_images);
                        crate::ui::comments::render_pending_images_strip(
                            state,
                            ui,
                            tokens,
                            &mut imgs,
                            "player_top",
                        );
                        state.player.comment_pending_images = imgs;
                    }
                });
            });

        if state.player.show_emote_panel {
            ui.add_space(6.0);
            if let Some(txt) = crate::ui::render_emote_picker_grid(state, ui, tokens, "player_top_emote") {
                state.player.comment_input.push_str(&txt);
            }
        }

        ui.add_space(6.0);
        crate::ui::comments::render_comment_thread_list(
            state,
            ui,
            tokens,
            crate::ui::comments::CommentThreadConfig {
                target: crate::state::CommentTarget::Player,
                oid,
                comment_type: 1,
                up_mid,
                scroll_id: Id::new("player_comments_scroll"),
                top_spacer: 26.0,
                fade_alpha: Some(fade_alpha),
                close_drawer_on_open_up: false,
            },
        );
    }
}

fn render_live_side_panel(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if let Some(room) = state.player.live_room.clone() {
        let face_tex = state.request_image(&room.face, ui.ctx());
        egui::Frame::NONE
            .fill(tokens.surface_container_low)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if paint_circle_avatar(ui, tokens, face_tex, 36.0, &room.uname).clicked() {
                        state.open_user_space(room.uid);
                    }
                    ui.vertical(|ui| {
                        if ui
                            .add(
                                egui::Label::new(
                                    RichText::new(&room.uname)
                                        .font(FontId::new(15.0, font_medium()))
                                        .color(tokens.on_surface),
                                )
                                .sense(Sense::click()),
                            )
                            .clicked()
                        {
                            state.open_user_space(room.uid);
                        }
                        ui.label(&room.title);
                        ui.label(
                            RichText::new(format!("{} · {}", room.area_name, room.watched_text))
                                .size(12.0)
                                .color(tokens.on_surface_variant),
                        );
                    });
                });
            });
    }
    ui.separator();

    // Real-time live chat list (with circular user avatars!)
    egui::ScrollArea::vertical()
        .id_salt("live_chat_scroll")
        .stick_to_bottom(true)
        .max_height((ui.available_height() - 44.0).max(120.0))
        .show(ui, |ui| {
            let chat = state.player.live_chat.clone();
            for m in chat {
                let face_tex = if !m.face.is_empty() {
                    state.request_image(&m.face, ui.ctx())
                } else {
                    None
                };
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if paint_circle_avatar(ui, tokens, face_tex, 22.0, &m.uname).clicked() && m.uid > 0 {
                        state.open_user_space(m.uid);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if m.is_admin {
                            ui.label(
                                RichText::new("[房管]")
                                    .color(Color32::from_rgb(0xF5, 0x9E, 0x0B))
                                    .strong()
                                    .size(11.5),
                            );
                        }
                        if !m.medal_name.is_empty() {
                            ui.label(
                                RichText::new(format!("[{} {}]", m.medal_name, m.medal_level))
                                    .color(color_from_u32(m.medal_color, 255))
                                    .size(11.0),
                            );
                        }
                        if ui
                            .add(
                                egui::Label::new(
                                    RichText::new(format!("{}:", m.uname))
                                        .strong()
                                        .size(12.5)
                                        .color(tokens.primary),
                                )
                                .sense(Sense::click()),
                            )
                            .clicked()
                            && m.uid > 0
                        {
                            state.open_user_space(m.uid);
                        }
                        ui.label(RichText::new(&m.text).size(12.5).color(tokens.on_surface));
                    });
                });
                ui.add_space(4.0);
            }
        });

    // Live danmaku input (max 20 chars, Enter to send)
    ui.horizontal(|ui| {
        let r = ui.add_sized(
            [(ui.available_width() - 68.0).max(120.0), 30.0],
            egui::TextEdit::singleline(&mut state.player.live_send_input)
                .char_limit(20)
                .hint_text("发条弹幕聊聊吧 (最多20字)..."),
        );
        if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            || ui.button("发送").clicked()
        {
            state.spawn_send_live_danmaku();
        }
    });
}

fn render_player_modals(state: &mut AppState, ctx: &egui::Context, tokens: &Md3Tokens) {
    let bounds = ctx.screen_rect();
    let fallback_y = bounds.bottom() - 60.0;

    // 1. Bilibili Web-style Coin Modal (anchored near Coin button!)
    {
        let mut show = state.player.show_coin_modal;
        let anchor = state.player.anchor_coin;
        let already_coins = state.player.detail.as_ref().map(|d| d.user_coins).unwrap_or(0);
        let max_can_add = (2 - already_coins).clamp(0, 2);
        let balance = state.nav_user.money;
        let mut submit_coin: Option<(i32, bool)> = None;

        render_morph_popup(
            ctx,
            tokens,
            Id::new("player-popup-coin"),
            &mut show,
            anchor,
            bounds,
            fallback_y,
            312.0,
            236.0,
            &format!("投币 · 余额 {:.0} 硬币", balance),
            |ui, close| {
                if max_can_add <= 0 {
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("已对该视频投满 2 枚硬币，感谢支持！")
                                .size(13.5)
                                .color(tokens.primary),
                        );
                        ui.add_space(12.0);
                        if m3_button(ui, tokens, "知道了", M3BtnVariant::Tonal).clicked() {
                            *close = true;
                        }
                    });
                    return;
                }

                if state.player.coin_selected_count > max_can_add {
                    state.player.coin_selected_count = max_can_add;
                }
                let sel_cnt = state.player.coin_selected_count.clamp(1, max_can_add);
                ui.label(
                    RichText::new(format!("给 UP 主投上 {} 枚硬币", sel_cnt))
                        .size(12.5)
                        .color(tokens.on_surface_variant),
                );
                ui.add_space(8.0);

                // Two side-by-side Bilibili Coin Cards (1 Coin / 2 Coins)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for cnt in [1i32, 2i32] {
                        let enabled = cnt <= max_can_add && balance >= cnt as f64;
                        let selected = sel_cnt == cnt;
                        let (r, resp) = ui.allocate_exact_size(vec2(134.0, 82.0), Sense::click());
                        let bg = if selected {
                            tokens.primary_container
                        } else {
                            tokens.surface_container
                        };
                        ui.painter().rect_filled(r, CornerRadius::same(14), bg);
                        if selected {
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(14),
                                Stroke::new(1.8, tokens.primary),
                                StrokeKind::Inside,
                            );
                        }
                        let fg = if !enabled {
                            tokens.on_surface_variant.linear_multiply(0.45)
                        } else if selected {
                            tokens.primary
                        } else {
                            tokens.on_surface
                        };
                        // Draw 1 or 2 coin icons
                        let cy = r.top() + 30.0;
                        if cnt == 1 {
                            draw_bili_action_icon(ui.painter(), pos2(r.center().x, cy), BiliActionIcon::Coin, fg, bg, 26.0);
                        } else {
                            draw_bili_action_icon(ui.painter(), pos2(r.center().x - 14.0, cy), BiliActionIcon::Coin, fg, bg, 24.0);
                            draw_bili_action_icon(ui.painter(), pos2(r.center().x + 14.0, cy), BiliActionIcon::Coin, fg, bg, 24.0);
                        }
                        let sub = if cnt == 1 {
                            "1 硬币"
                        } else if max_can_add < 2 {
                            "已投 1 枚"
                        } else {
                            "2 硬币"
                        };
                        ui.painter().text(
                            pos2(r.center().x, r.bottom() - 16.0),
                            Align2::CENTER_CENTER,
                            sub,
                            FontId::new(13.0, font_medium()),
                            fg,
                        );
                        if enabled && resp.clicked() {
                            state.player.coin_selected_count = cnt;
                        }
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.player.coin_also_like, "同时点赞内容");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if m3_button(ui, tokens, "确定投币", M3BtnVariant::Filled).clicked() {
                            submit_coin = Some((sel_cnt, state.player.coin_also_like));
                            *close = true;
                        }
                    });
                });
            },
        );
        state.player.show_coin_modal = show;
        if let Some((cnt, also_like)) = submit_coin {
            state.spawn_video_coin(cnt, also_like);
            if let Some(d) = state.player.detail.as_mut() {
                d.user_coins = (d.user_coins + cnt).min(2);
                d.coin += cnt as i64;
                if also_like && !d.is_liked {
                    d.is_liked = true;
                    d.like += 1;
                }
            }
        }
    }

    // 2. Favorite Modal (anchored near Favorite button + supports un-favoriting!)
    {
        let mut show = state.player.show_fav_modal;
        let anchor = state.player.anchor_fav;
        let folders = state.fav_folders.clone();
        let aid = state.player.detail.as_ref().map(|d| d.aid).unwrap_or(0);
        let is_favored = state.player.detail.as_ref().map(|d| d.is_favored).unwrap_or(false);

        if show && !state.player.fav_modal_synced && !folders.is_empty() {
            state.player.fav_checked_ids.clear();
            state.player.fav_initial_ids.clear();
            for f in &folders {
                if f.is_favored {
                    state.player.fav_checked_ids.insert(f.id);
                    state.player.fav_initial_ids.insert(f.id);
                }
            }
            if state.player.fav_checked_ids.is_empty() && is_favored {
                if let Some(first) = folders.first() {
                    state.player.fav_checked_ids.insert(first.id);
                    state.player.fav_initial_ids.insert(first.id);
                }
            }
            state.player.fav_modal_synced = true;
        }

        let mut apply_fav: Option<(Vec<i64>, Vec<i64>, bool)> = None;
        render_morph_popup(
            ctx,
            tokens,
            Id::new("player-popup-fav"),
            &mut show,
            anchor,
            bounds,
            fallback_y,
            290.0,
            280.0,
            "添加到收藏夹",
            |ui, close| {
                if folders.is_empty() {
                    ui.label(RichText::new("正在加载收藏夹...").color(tokens.on_surface_variant));
                } else {
                    for f in &folders {
                        let mut checked = state.player.fav_checked_ids.contains(&f.id);
                        if ui
                            .checkbox(&mut checked, format!("{} ({})", f.title, f.media_count))
                            .changed()
                        {
                            if checked {
                                state.player.fav_checked_ids.insert(f.id);
                            } else {
                                state.player.fav_checked_ids.remove(&f.id);
                            }
                        }
                        ui.add_space(4.0);
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if is_favored && m3_button(ui, tokens, "取消收藏", M3BtnVariant::Tonal).clicked() {
                        let all_ids: Vec<i64> = folders.iter().map(|f| f.id).collect();
                        apply_fav = Some((Vec::new(), all_ids, false));
                        *close = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if m3_button(ui, tokens, "确定", M3BtnVariant::Filled).clicked() {
                            let add: Vec<i64> = state
                                .player
                                .fav_checked_ids
                                .difference(&state.player.fav_initial_ids)
                                .copied()
                                .collect();
                            let del: Vec<i64> = state
                                .player
                                .fav_initial_ids
                                .difference(&state.player.fav_checked_ids)
                                .copied()
                                .collect();
                            let now_fav = !state.player.fav_checked_ids.is_empty();
                            apply_fav = Some((add, del, now_fav));
                            *close = true;
                        }
                    });
                });
            },
        );
        state.player.show_fav_modal = show;
        if let Some((add, del, now_fav)) = apply_fav {
            if aid > 0 && (!add.is_empty() || !del.is_empty()) {
                let c = state.client.clone();
                let add_c = add.clone();
                let del_c = del.clone();
                state.rt.spawn(async move {
                    let _ = c.deal_fav_resource(aid, &add_c, &del_c).await;
                });
                if let Some(d) = state.player.detail.as_mut() {
                    if d.is_favored && !now_fav {
                        d.favorite = (d.favorite - 1).max(0);
                    } else if !d.is_favored && now_fav {
                        d.favorite += 1;
                    }
                    d.is_favored = now_fav;
                }
                state.show_toast(if now_fav { "已更新收藏" } else { "已取消收藏" });
            }
        }
    }

    // 3. Download / Cache Modal (anchored near Cache button!)
    {
        let mut show = state.player.show_download_modal;
        let anchor = state.player.anchor_download;
        let mut start_dl: Option<(i32, std::path::PathBuf)> = None;
        render_morph_popup(
            ctx,
            tokens,
            Id::new("player-popup-download"),
            &mut show,
            anchor,
            bounds,
            fallback_y,
            310.0,
            260.0,
            "下载缓存 (DASH)",
            |ui, close| {
                let dir = state.settings.effective_download_dir(&state.paths);
                ui.label(
                    RichText::new(format!("保存位置: {}", dir.display()))
                        .size(11.5)
                        .color(tokens.on_surface_variant),
                );
                ui.add_space(4.0);
                if m3_icon_text_button(ui, tokens, M3Icon::Folder, "更改保存目录", false, "选择缓存目录").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        state.settings.download_dir = p.to_string_lossy().into_owned();
                        state.save_settings();
                    }
                }
                ui.add_space(8.0);
                ui.label(RichText::new("选择清晰度:").size(12.5).color(tokens.on_surface));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for &(qn, lbl) in QUALITY_OPTIONS {
                        let req_qn = if qn == 0 { 127 } else { qn };
                        if m3_button(ui, tokens, lbl, M3BtnVariant::Tonal).clicked() {
                            start_dl = Some((req_qn, state.settings.effective_download_dir(&state.paths)));
                            *close = true;
                        }
                    }
                });
            },
        );
        state.player.show_download_modal = show;
        if let Some((req_qn, d)) = start_dl {
            state.spawn_download_video(req_qn, d);
        }
    }

    // 4. Collapsible More Actions Menu (下载视频 / 分享)
    {
        let mut show = state.player.show_more_action_popup;
        let anchor = state.player.anchor_more_action;
        let mut open_dl = false;
        let mut copy_share = false;
        render_morph_popup(
            ctx,
            tokens,
            Id::new("player-popup-more-actions"),
            &mut show,
            anchor,
            bounds,
            fallback_y,
            210.0,
            136.0,
            "更多操作",
            |ui, close| {
                if m3_icon_text_button(
                    ui,
                    tokens,
                    M3Icon::Download,
                    "下载视频",
                    false,
                    "下载缓存 (DASH) 到视频目录",
                )
                .clicked()
                {
                    open_dl = true;
                    *close = true;
                }
                ui.add_space(6.0);
                if m3_icon_text_button(
                    ui,
                    tokens,
                    M3Icon::Copy,
                    "分享（复制链接）",
                    false,
                    "复制视频链接并提示",
                )
                .clicked()
                {
                    copy_share = true;
                    *close = true;
                }
            },
        );
        state.player.show_more_action_popup = show;
        if open_dl {
            state.player.show_download_modal = true;
        }
        if copy_share {
            if let Some(detail) = state.player.detail.as_ref() {
                let url = format!("https://www.bilibili.com/video/{}", detail.bvid);
                ctx.copy_text(url.clone());
                state.show_toast(format!("已复制：{}", url));
            }
        }
    }
}

fn handle_player_shortcuts(state: &mut AppState, ctx: &egui::Context) {
    if ctx.wants_keyboard_input() {
        return;
    }

    let (space, left, right, right_down, up, down, shift, alt, key_f, key_m, key_d, key_c, key_l, key_u, esc) =
        ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_down(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.modifiers.shift,
                i.modifiers.alt,
                i.key_pressed(egui::Key::F),
                i.key_pressed(egui::Key::M),
                i.key_pressed(egui::Key::D),
                i.key_pressed(egui::Key::C),
                i.key_pressed(egui::Key::L),
                i.key_pressed(egui::Key::U),
                i.key_pressed(egui::Key::Escape),
            )
        });

    if state.image_viewer.open && state.image_viewer.in_player_viewport {
        if esc {
            state.image_viewer.open = false;
        }
        return;
    }

    if esc {
        if state.player.fullscreen {
            state.player.fullscreen = false;
        } else if state.player.mini_window {
            state.player.mini_window = false;
        } else if state.player.fill_window {
            state.player.fill_window = false;
        } else {
            begin_close_player_window(state);
        }
        return;
    }

    if alt && left {
        if let Some(t) = state.player.history_stack.back() {
            navigate_player_target(state, t);
        }
        return;
    }
    if alt && right {
        if let Some(t) = state.player.history_stack.forward() {
            navigate_player_target(state, t);
        }
        return;
    }

    if space && state.player.kind != PlayerKind::Live {
        if let Some(mpv) = &state.mpv {
            toggle_play_or_replay(mpv);
        }
    }
    if left && state.player.kind != PlayerKind::Live {
        if let Some(mpv) = &state.mpv {
            let _ = mpv.seek_relative(if shift { -30.0 } else { -5.0 });
        }
    }
    if right && state.player.kind != PlayerKind::Live {
        if let Some(mpv) = &state.mpv {
            let _ = mpv.seek_relative(if shift { 30.0 } else { 5.0 });
        }
    }

    // Long-press Right Arrow fast-forward
    if right_down && state.player.kind != PlayerKind::Live && !shift {
        if !state.player.ff_active {
            if let Some(mpv) = &state.mpv {
                state.player.rate_before_ff = mpv.state().speed;
                let _ = mpv.set_speed(state.settings.fast_forward_rate);
                state.player.ff_active = true;
                state.player.osd_notice = Some((
                    format!("⏩ 长按倍速 {:.1}x", state.settings.fast_forward_rate),
                    Instant::now() + Duration::from_secs(1),
                ));
            }
        }
    } else if state.player.ff_active {
        state.player.ff_active = false;
        if let Some(mpv) = &state.mpv {
            let _ = mpv.set_speed(state.player.rate_before_ff);
        }
        state.player.osd_notice = Some((
            format!("已恢复 {:.2}x", state.player.rate_before_ff),
            Instant::now() + Duration::from_secs(1),
        ));
    }

    if up || down {
        let dir = if up { 1 } else { -1 };
        if state.player.ff_active {
            let next = step_fast_forward_rate(state.settings.fast_forward_rate, dir);
            state.settings.fast_forward_rate = next;
            state.save_settings();
            if let Some(mpv) = &state.mpv {
                let _ = mpv.set_speed(next);
            }
        } else if let Some(mpv) = &state.mpv {
            let nv = (state.settings.player_volume + dir as f64 * 5.0).clamp(0.0, 100.0);
            state.settings.player_volume = nv;
            let _ = mpv.set_volume(nv);
        }
    }

    if key_m {
        if let Some(mpv) = &state.mpv {
            let _ = mpv.toggle_mute();
        }
    }
    if key_f {
        state.player.fullscreen = !state.player.fullscreen;
        state.player.mini_window = false;
    }
    if key_d {
        state.settings.danmaku_enabled = !state.settings.danmaku_enabled;
        state.save_settings();
    }
    if key_c {
        state.settings.subtitle_enabled = !state.settings.subtitle_enabled;
        state.save_settings();
    }
    if key_l && state.player.kind == PlayerKind::Video {
        state.spawn_video_like();
    }
    if key_u {
        if let Some(d) = &state.player.detail {
            let mid = d.author_mid;
            state.open_user_space(mid);
        } else if let Some(r) = &state.player.live_room {
            let mid = r.uid;
            state.open_user_space(mid);
        }
    }
}

fn tick_player_policies(state: &mut AppState, _ctx: &egui::Context) {
    let Some(mpv) = state.mpv.clone() else { return };
    let st = mpv.state();

    if state.player.kind == PlayerKind::Video {
        // SponsorBlock auto-skip
        if state.settings.sponsor_block_enabled && !st.paused {
            let pos = st.position;
            let mut skip_seg = None;
            for seg in &state.player.sponsors {
                if pos >= seg.start_sec
                    && pos < seg.end_sec - 0.5
                    && !state.player.skipped_sponsor_uuids.contains(&seg.uuid)
                {
                    skip_seg = Some(seg.clone());
                    break;
                }
            }
            if let Some(seg) = skip_seg {
                state.player.skipped_sponsor_uuids.insert(seg.uuid.clone());
                let _ = mpv.seek_absolute(seg.end_sec);
                state.player.undo_sponsor_toast =
                    Some((seg, Instant::now() + Duration::from_secs(6)));
            }
        }

        // Save local progress & report cloud history every 15s
        if state.player.last_progress_report.elapsed() >= Duration::from_secs(15) && st.position > 3.0 {
            state.player.last_progress_report = Instant::now();
            if let Some(d) = &state.player.detail {
                state
                    .progress_store
                    .set(&d.bvid, state.player.current_cid, st.position);
                state.progress_store.save(&state.paths);
                state.send(AppCmd::ReportProgress {
                    aid: d.aid,
                    cid: state.player.current_cid,
                    sec: st.position as i64,
                });
            }
        }

        // Auto-play next strictly at true video end (never mid-video via 95% ratio, and respect user Cancel!)
        let settled = state.player.loading_bvid.is_none()
            && state.player.video_loaded_at.elapsed() >= Duration::from_secs(3);
        let not_cancelled =
            state.player.autoplay_cancelled_for_cid != Some(state.player.current_cid);
        let at_true_end = st.duration > 10.0
            && st.position > 3.0
            && (st.eof_reached || (st.duration - st.position) <= 1.2);
        if state.settings.auto_play_next
            && settled
            && not_cancelled
            && state.player.autoplay_countdown.is_none()
            && at_true_end
        {
            if let Some(next) = pick_next_autoplay_video(state) {
                state.player.autoplay_countdown = Some((next, Instant::now() + Duration::from_secs(5)));
            }
        }
    }
}

fn pick_next_autoplay_video(state: &AppState) -> Option<bili_api::VideoItem> {
    let detail = state.player.detail.as_ref()?;
    // 1. Multi-P next part
    if let Some(idx) = detail.pages.iter().position(|p| p.cid == state.player.current_cid) {
        if let Some(next_p) = detail.pages.get(idx + 1) {
            return Some(bili_api::VideoItem {
                bvid: detail.bvid.clone(),
                aid: detail.aid,
                cid: next_p.cid,
                title: format!("P{} {}", next_p.page, next_p.part),
                ..Default::default()
            });
        }
    }
    // 2. UGC Season next episode
    if let Some(ref s) = detail.ugc_season {
        if let Some(idx) = s.episodes.iter().position(|e| e.bvid == detail.bvid) {
            if let Some(ep) = s.episodes.get(idx + 1) {
                return Some(bili_api::VideoItem {
                    bvid: ep.bvid.clone(),
                    aid: ep.aid,
                    cid: ep.cid,
                    title: ep.title.clone(),
                    ..Default::default()
                });
            }
        }
    }
    // 3. First related video
    state.player.related.first().cloned()
}

fn navigate_player_target(state: &mut AppState, target: PlayerTarget) {
    match target {
        PlayerTarget::Video { bvid, cid } => state.send(AppCmd::PlayVideo {
            bvid,
            cid,
            record_history: false,
        }),
        PlayerTarget::Live { room_id } => state.send(AppCmd::PlayLive {
            room_id,
            record_history: false,
        }),
        PlayerTarget::Local { path } => {
            state.player.kind = PlayerKind::Local;
            state.player.local_path = Some(path.clone());
            if let Some(mpv) = &state.mpv {
                let _ = mpv.load_local(&path.to_string_lossy(), None);
            }
        }
    }
}

fn toggle_play_or_replay(mpv: &bili_mpv::MpvPlayer) {
    let st = mpv.state();
    let at_end = st.eof_reached || (st.duration > 1.0 && st.position >= st.duration - 0.8 && st.paused);
    if at_end {
        let _ = mpv.seek_absolute(0.0);
        let _ = mpv.set_pause(false);
    } else {
        let _ = mpv.toggle_pause();
    }
}

fn begin_close_player_window(state: &mut AppState) {
    if state.player.closing {
        return;
    }
    if state.image_viewer.in_player_viewport {
        state.image_viewer.open = false;
    }
    state.player.closing = true;
    state.player.close_started = Some(Instant::now());
    if state.player.fullscreen {
        state.player.fullscreen = false;
        crate::platform::set_player_window_fullscreen(false, true);
    }
    if let Some(mpv) = &state.mpv {
        let _ = mpv.set_pause(true);
    }
}

fn finalize_close_player_window(state: &mut AppState) {
    state.player.window_open = false;
    state.player.closing = false;
    state.player.close_started = None;
    state.player.open_started = None;
    state.player.viewport_warmup_frames = 0;
    state.player.fullscreen = false;
    state.player.mini_window = false;
    state.player.clear_video_frame_requested = true;
    crate::platform::reset_player_window_placement();
    if let Some(cancel) = state.player.live_ws_cancel.take() {
        let _ = cancel.send(());
    }
    if let Some(mpv) = &state.mpv {
        let _ = mpv.stop();
    }
}
