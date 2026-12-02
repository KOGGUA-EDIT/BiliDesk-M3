use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::quality_label;
use bili_core::{
    format_count, format_duration, is_near_end, step_fast_forward_rate, PlayerTarget,
    QUALITY_OPTIONS,
};
use egui::{
    Align2, Area, Color32, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use parking_lot::Mutex;

use crate::state::{AppCmd, AppState, PlayerKind};
use crate::theme::{
    BiliActionIcon, M3BtnVariant, M3Icon, Md3Tokens, SpringSpec, WindowChromeAction,
    color_from_u32, draw_bili_action_icon, draw_m3_icon, draw_m3_polygon_loader,
    draw_mini_danmaku_icon, draw_mini_play_icon, draw_window_controls, font_medium,
    handle_frameless_resize, lerp_color, m3_button, m3_expressive_toggle_group, m3_icon_button,
    m3_icon_text_button, m3_slider_f32, m3_slider_u32, m3_sliding_tabs, m3_switch_row,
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
        .with_visible(true)
        .with_decorations(false)
        .with_transparent(true)
        .with_min_inner_size([320.0, 200.0]);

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

        let vp_maximized =
            crate::platform::is_player_window_maximized()
                || vp_ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let screen_rect = vp_ctx.screen_rect();
        handle_frameless_resize(vp_ctx, screen_rect, vp_maximized || state.player.fullscreen);

        // Paint synchronized rounded surface + multi-layer MD3 drop shadow on transparent Vulkan canvas
        // (Windows DWM delayed drop shadow is disabled via DWMNCRP_DISABLED, so shadow & content move in 100% lockstep!)
        let win_r: u8 = if vp_maximized || state.player.fullscreen { 0 } else { 14 };
        let bg_painter = vp_ctx.layer_painter(LayerId::background());
        if win_r > 0 {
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

        // Track pointer movement for fullscreen auto-hide control bar
        if let Some(p) = vp_ctx.pointer_latest_pos() {
            let moved = state
                .player
                .last_pointer_pos
                .map(|prev| prev.distance_sq(p) > 2.0)
                .unwrap_or(true);
            if moved {
                state.player.last_pointer_move = Instant::now();
                state.player.last_pointer_pos = Some(p);
            }
        }
        if vp_ctx.input(|i| i.pointer.any_pressed()) {
            state.player.last_pointer_move = Instant::now();
        }

        // Sync true borderless fullscreen (Win32 native on Windows, ViewportCommand on macOS/Linux)
        #[cfg(target_os = "windows")]
        crate::platform::set_player_window_fullscreen(state.player.fullscreen, tokens.is_dark);
        #[cfg(not(target_os = "windows"))]
        vp_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(state.player.fullscreen));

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
        if !state.player.fullscreen && !state.player.mini_window {
            let bar_fill = Color32::from_rgba_unmultiplied(
                tokens.surface_container_low.r(),
                tokens.surface_container_low.g(),
                tokens.surface_container_low.b(),
                (window_alpha * 255.0).round() as u8,
            );
            egui::TopBottomPanel::top("player_top_bar")
                .show_separator_line(false)
                .exact_height(48.0)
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

                        // Top-left "Back to Home" house icon button!
                        if m3_icon_button(ui, tokens, M3Icon::Home, false, 30.0, "回到首页").clicked() {
                            state.page = crate::state::PageKey::Home;
                            state.embedded_stack.clear();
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
                                    vp_ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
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
            .show(vp_ctx, |ui| {
                ui.set_opacity(window_alpha);
                render_video_stage(state, ui, tokens, &vr_ref, window_alpha, win_r, bottom_right_r);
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
        if !state.player.closing {
            render_player_modals(state, vp_ctx, tokens);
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
    });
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
    let ctrl_h = if state.player.mini_window { 42.0 } else { 76.0 };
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
        let tex_info = video_renderer.lock().update_and_get(
            ui.ctx(),
            &mpv,
            target_w,
            target_h,
            state.player.fullscreen,
        );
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
            ui.painter().image(
                tid,
                draw_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::from_rgba_unmultiplied(255, 255, 255, (window_alpha * 255.0).round() as u8),
            );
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

    // Bottom-center Subtitle Overlay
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
            let pos = Pos2::new(
                video_rect.center().x - galley.size().x * 0.5,
                video_rect.max.y - galley.size().y - 18.0,
            );
            let bg = Rect::from_min_size(pos - Vec2::new(10.0, 4.0), galley.size() + Vec2::new(20.0, 8.0));
            painter.rect_filled(bg, 8.0, Color32::from_black_alpha(175));
            painter.galley(pos, galley, Color32::WHITE);
        }
    }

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

    // Bottom Control Bar:
    // - Windowed: docked cleanly beneath video_rect
    // - Fullscreen: floats over bottom of video_rect and auto-hides smoothly after 2.5s of pointer inactivity!
    let ctrl_rect = Rect::from_min_max(
        Pos2::new(total_rect.min.x, (total_rect.max.y - ctrl_h).max(total_rect.min.y)),
        total_rect.max,
    );
    let any_popup_open = state.player.show_danmaku_popup
        || state.player.show_quality_popup
        || state.player.show_speed_popup
        || state.player.show_subtitle_popup
        || state.player.show_chapter_popup;
    let pointer_on_ctrl = ui
        .ctx()
        .pointer_latest_pos()
        .is_some_and(|p| ctrl_rect.expand(10.0).contains(p));
    let idle_sec = state.player.last_pointer_move.elapsed().as_secs_f32();
    let want_ctrl_alpha = if !state.player.fullscreen {
        1.0
    } else if any_popup_open || pointer_on_ctrl || idle_sec < 2.5 {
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
    if state.player.fullscreen && idle_sec < 2.7 && !any_popup_open {
        ui.ctx().request_repaint_after(Duration::from_millis(120));
    }

    let eff_ctrl_alpha = (ctrl_alpha * window_alpha).clamp(0.0, 1.0);
    if eff_ctrl_alpha > 0.01 {
        let base_a = if state.player.fullscreen { 215.0 } else { 255.0 };
        let bg_a = (eff_ctrl_alpha * base_a).round().clamp(0.0, 255.0) as u8;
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

                        // Speed selector (VOD/Local) + anchor
                        if state.player.kind != PlayerKind::Live {
                            let sp_resp = m3_icon_text_button(
                                ui,
                                tokens,
                                M3Icon::Speed,
                                &format!("{:.2}x", mpv_state.speed),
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

    // 2. Speed Popup
    let mut show_sp = state.player.show_speed_popup;
    let anchor_sp = state.player.anchor_speed;
    let cur_sp = state.mpv.as_ref().map(|m| m.state().speed).unwrap_or(1.0);
    render_morph_popup(
        ctx,
        tokens,
        Id::new("player-popup-speed"),
        &mut show_sp,
        anchor_sp,
        bounds,
        ctrl_top_y,
        244.0,
        210.0,
        "倍速播放",
        |ui, close| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for sp in [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0] {
                    let active = (cur_sp - sp).abs() < 0.02;
                    if m3_button(
                        ui,
                        tokens,
                        &format!("{}x", sp),
                        if active { M3BtnVariant::Filled } else { M3BtnVariant::Tonal },
                    )
                    .clicked()
                    {
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.set_speed(sp);
                        }
                        *close = true;
                    }
                }
            });
            ui.add_space(8.0);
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
    if m3_sliding_tabs(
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
                let (play_r, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                draw_mini_play_icon(
                    ui.painter(),
                    pos2(play_r.center().x, play_r.center().y + 0.5),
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
                let items: [(BiliActionIcon, &str, bool, bool, &str); 5] = [
                    (BiliActionIcon::Like, &like_cnt, detail.is_liked, true, "单击点赞 · 长按一键三连"),
                    (BiliActionIcon::Coin, &coin_cnt, detail.user_coins > 0, true, "投币"),
                    (BiliActionIcon::Favorite, &fav_cnt, detail.is_favored, true, "收藏"),
                    (BiliActionIcon::Cache, "缓存", false, false, "下载缓存 (DASH)"),
                    (BiliActionIcon::Share, "分享", false, false, "复制视频链接"),
                ];

                let avail_w = ui.available_width().max(260.0);
                let col_w = (avail_w / 5.0).floor();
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

                        // Compute shake during charge + elastic pop scale during burst!
                        let mut icon_center = pos2(slot.center().x, slot.top() + 20.0);
                        let mut icon_scale = 1.0_f32;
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
                                // Elastic pop "嘭!" + 8 radiating spark dots + expanding ring!
                                icon_scale = 1.0 + 0.36 * (bt * std::f32::consts::PI).sin() * (1.0 - bt * 0.4);
                                let ring_a = ((1.0 - bt) * 210.0).round() as u8;
                                let ring_col = Color32::from_rgba_unmultiplied(
                                    tokens.primary.r(),
                                    tokens.primary.g(),
                                    tokens.primary.b(),
                                    ring_a,
                                );
                                ui.painter().circle_stroke(
                                    icon_center,
                                    13.0 + bt * 15.0,
                                    Stroke::new((2.4 * (1.0 - bt)).max(0.6), ring_col),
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
                        state.player.show_fav_modal = next;
                        if next {
                            state.player.fav_modal_synced = false;
                            state.send(AppCmd::LoadFavFolders);
                        }
                    }
                    Some(3) => {
                        let next = !state.player.show_download_modal;
                        state.player.show_coin_modal = false;
                        state.player.show_fav_modal = false;
                        state.player.show_download_modal = next;
                    }
                    Some(4) => {
                        ui.ctx()
                            .copy_text(format!("https://www.bilibili.com/video/{}", detail.bvid));
                        state.show_toast("已复制视频链接");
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
                        if ui.small_button(format!("#{}", tag)).clicked() {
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
                                            .font(FontId::new(15.0, font_medium()))
                                            .color(tokens.on_surface),
                                    );
                                    ui.label(
                                        RichText::new(format!("({}/{})", cur_idx, total_eps))
                                            .size(13.0)
                                            .color(tokens.on_surface_variant),
                                    );
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}播放 · 简介", format_count(detail.view)))
                                            .size(12.0)
                                            .color(tokens.on_surface_variant),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let (sub_r, sub_resp) =
                                            ui.allocate_exact_size(vec2(76.0, 26.0), Sense::click());
                                        if sub_resp.clicked() {
                                            trigger_m3_ripple(
                                                ui.ctx(),
                                                sub_resp.id,
                                                sub_resp.interact_pointer_pos().unwrap_or(sub_r.center()),
                                            );
                                            state.show_toast(format!("已订阅合集「{}」", season.title));
                                        }
                                        let fill = if sub_resp.hovered() {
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
                                        ui.painter().rect_stroke(
                                            sub_r,
                                            CornerRadius::same(6),
                                            Stroke::new(1.2_f32, tokens.primary),
                                            StrokeKind::Inside,
                                        );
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
                                            "订阅合集",
                                            FontId::new(12.0, font_medium()),
                                            tokens.primary,
                                        );
                                    });
                                });
                            });

                        ui.add_space(8.0);
                        // Scrollable episode rows
                        egui::ScrollArea::vertical()
                            .id_salt("ugc_season_list")
                            .max_height(236.0)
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
                    } else if hov > 0.01 {
                        let ambient_base = Md3Tokens::state_layer(
                            tokens.surface_container_high,
                            tokens.primary,
                            if tokens.is_dark { 0.14 } else { 0.08 },
                        );
                        let ambient_col = Color32::from_rgba_unmultiplied(
                            ambient_base.r(),
                            ambient_base.g(),
                            ambient_base.b(),
                            (hov * if tokens.is_dark { 205.0 } else { 225.0 }).round() as u8,
                        );
                        ui.painter().rect_filled(row_rect, CornerRadius::same(12), ambient_col);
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
                    if let Some(tid) = tex {
                        let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, thumb_rect);
                        ui.painter().add(egui::Shape::Rect(
                            egui::epaint::RectShape::filled(thumb_rect, r, Color32::WHITE)
                                .with_texture(tid, uv),
                        ));
                    } else {
                        ui.painter().rect_filled(thumb_rect, r, tokens.surface_container_high);
                    }
                    if v.duration_sec > 0 {
                        let ds = format_duration(v.duration_sec);
                        let dg = ui.painter().layout_no_wrap(
                            ds,
                            FontId::new(tokens.fs(11.0), font_medium()),
                            Color32::WHITE,
                        );
                        let pill = Rect::from_min_size(
                            pos2(
                                thumb_rect.right() - dg.size().x - 14.0,
                                thumb_rect.bottom() - dg.size().y - 9.0,
                            ),
                            dg.size() + vec2(8.0, 3.0),
                        );
                        ui.painter().rect_filled(
                            pill,
                            CornerRadius::same(5),
                            Color32::from_black_alpha(195),
                        );
                        ui.painter().galley(pill.min + vec2(4.0, 1.5), dg, Color32::WHITE);
                    }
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

                    // Right column (YouTube exact rhythm): Bold 2-line Title -> UP [✔] -> [▷] views + relative time
                    let text_left = thumb_rect.right() + 10.0;
                    let text_w = (row_rect.right() - text_left - 8.0).max(72.0);
                    let title_fs = tokens.fs(13.5);
                    let title_lh = (title_fs * 1.35).round();
                    let title_box_h = (title_lh * 2.05).round();
                    let title_col = if is_loading { tokens.primary } else { tokens.on_surface };
                    let mut title_job = egui::text::LayoutJob::default();
                    title_job.wrap.max_width = text_w;
                    title_job.wrap.max_rows = 2;
                    title_job.wrap.break_anywhere = true;
                    title_job.wrap.overflow_character = Some('…');
                    let mut tfmt = egui::TextFormat::simple(FontId::new(title_fs, font_medium()), title_col);
                    tfmt.line_height = Some(title_lh);
                    title_job.append(&v.title, 0.0, tfmt);
                    let title_galley = ui.painter().layout_job(title_job);
                    let actual_title_h = title_galley.size().y.min(title_box_h);
                    let title_top = thumb_rect.top() + 1.0;
                    let title_clip = Rect::from_min_size(pos2(text_left, title_top), vec2(text_w, title_box_h));
                    ui.painter().with_clip_rect(title_clip).galley(
                        title_clip.min,
                        title_galley,
                        title_col,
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

                    // Row 3: Crisp hollow vector play triangle + view count + relative publish time (`▷ 71万  2年前`)
                    let stat_top = up_rect.bottom() + 2.0;
                    let stat_rect = Rect::from_min_size(pos2(text_left, stat_top), vec2(text_w, up_h));
                    let stat_painter = ui.painter().with_clip_rect(stat_rect);
                    let stat_cy = stat_rect.center().y;
                    let mut sx = text_left;
                    if v.view_count > 0 {
                        crate::theme::draw_hollow_play_triangle(
                            &stat_painter,
                            pos2(sx + 4.0, stat_cy + 0.5),
                            7.2,
                            tokens.on_surface_variant,
                        );
                        sx += 11.0;
                        let vg = stat_painter.layout_no_wrap(
                            format_count(v.view_count),
                            meta_font.clone(),
                            tokens.on_surface_variant,
                        );
                        let vw = vg.size().x;
                        stat_painter.galley(
                            pos2(sx, stat_cy - vg.size().y * 0.5),
                            vg,
                            tokens.on_surface_variant,
                        );
                        sx += vw + 8.0;
                    }
                    let rel_t = crate::ui::format_relative_time(v.pubdate);
                    if !rel_t.is_empty() {
                        let rg = stat_painter.layout_no_wrap(
                            rel_t,
                            meta_font,
                            tokens.on_surface_variant,
                        );
                        stat_painter.galley(
                            pos2(sx, stat_cy - rg.size().y * 0.5),
                            rg,
                            tokens.on_surface_variant,
                        );
                    } else if v.danmaku_count > 0 {
                        let dg = stat_painter.layout_no_wrap(
                            format!("{}弹幕", format_count(v.danmaku_count)),
                            meta_font,
                            tokens.on_surface_variant,
                        );
                        stat_painter.galley(
                            pos2(sx, stat_cy - dg.size().y * 0.5),
                            dg,
                            tokens.on_surface_variant,
                        );
                    }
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
                ui.horizontal(|ui| {
                    let my_face = state.nav_user.face.clone();
                    let my_name = if state.nav_user.uname.is_empty() {
                        "我".to_string()
                    } else {
                        state.nav_user.uname.clone()
                    };
                    let my_tex = state.request_image(&my_face, ui.ctx());
                    let _ = paint_circle_avatar(ui, tokens, my_tex, 28.0, &my_name);
                    ui.add_space(4.0);
                    let edit_resp = ui.add_sized(
                        [(ui.available_width() - 74.0).max(100.0), 30.0],
                        egui::TextEdit::singleline(&mut state.player.comment_input)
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
                    let enter_send = (edit_resp.lost_focus() || edit_resp.has_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (enter_send
                        || m3_icon_button(ui, tokens, M3Icon::Send, false, 30.0, "发送评论").clicked())
                        && !state.player.comment_input.trim().is_empty()
                        && oid > 0
                    {
                        let msg = state.player.comment_input.trim().to_string();
                        state.player.comment_input.clear();
                        state.send(AppCmd::PostComment {
                            target: crate::state::CommentTarget::Player,
                            oid,
                            comment_type: 1,
                            message: msg,
                            root: None,
                            parent: None,
                        });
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
        // Place top scroll fade strictly aligned to the exact inner ScrollArea clip_rect & fade_alpha!
        let mut comment_clip = Rect::NOTHING;
        let mut load_more_comments_trigger = false;
        let scroll_out = egui::ScrollArea::vertical().id_salt("player_comments_scroll").show(ui, |ui| {
            comment_clip = ui.clip_rect();
            ui.add_space(26.0);
            let comments = state.player.comments.clone();
            let my_mid = state.nav_user.mid;
            let my_face = state.nav_user.face.clone();
            let my_uname = if state.nav_user.uname.is_empty() {
                "我".to_string()
            } else {
                state.nav_user.uname.clone()
            };
            // Token-calibrated opaque thread color on `surface_container_low` (balanced contrast in dark & light themes!)
            let thread_col = Md3Tokens::state_layer(
                tokens.surface_container_low,
                tokens.outline_variant,
                if tokens.is_dark { 0.85 } else { 0.92 },
            );
            let thread_stroke = Stroke::new(1.35_f32, thread_col);
            let sub_av_sz = 22.0_f32;
            let l1_indent_px = sub_av_sz + crate::theme::SPACE_2; // avatar + 8dp token = 30dp
            let l2_indent_px = l1_indent_px + sub_av_sz; // nested avatar indent = 52dp

            let mut toggle_like_rpid: Option<i64> = None;
            let mut toggle_dislike_rpid: Option<i64> = None;
            let mut delete_rpid: Option<i64> = None;
            let mut open_bv: Option<String> = None;
            let mut toast_msg: Option<String> = None;

            for c in comments {
                let avatar_tex = state.request_image(&c.avatar, ui.ctx());
                let is_expanded = state.player.expanded_replies.contains_key(&c.rpid);
                let is_loading_rep = state.player.loading_replies.contains(&c.rpid);
                let reply_count = c.rcount.max(c.sub_replies.len() as i64);

                // Default: automatically show the 1 most-liked sub-reply! Clicking "展开更多" loads all.
                let sub_list: Vec<bili_api::CommentItem> =
                    if let Some(exp) = state.player.expanded_replies.get(&c.rpid) {
                        exp.clone()
                    } else if let Some(top_sub) = c
                        .sub_replies
                        .iter()
                        .max_by_key(|s| s.like_count)
                        .cloned()
                    {
                        vec![top_sub]
                    } else {
                        Vec::new()
                    };
                let inline_replying_here = state
                    .player
                    .inline_reply_target
                    .as_ref()
                    .is_some_and(|(root, _, _)| *root == c.rpid);
                let has_thread = is_expanded || !sub_list.is_empty() || reply_count > 0 || is_loading_rep || inline_replying_here;
                let can_delete_root = my_mid > 0 && (c.mid == my_mid || (up_mid > 0 && my_mid == up_mid));

                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        let mut root_av_rect = Rect::NOTHING;
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let av_resp = paint_circle_avatar(ui, tokens, avatar_tex, 30.0, &c.uname);
                            root_av_rect = av_resp.rect;
                            if av_resp.clicked() {
                                state.open_user_space(c.mid);
                            }
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(&c.uname)
                                                    .font(FontId::new(13.0, font_medium()))
                                                    .color(tokens.on_surface),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        state.open_user_space(c.mid);
                                    }
                                    if c.is_up {
                                        egui::Frame::NONE
                                            .fill(tokens.primary_container)
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(egui::Margin::symmetric(5, 1))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("UP")
                                                        .color(tokens.primary)
                                                        .strong()
                                                        .size(10.0),
                                                );
                                            });
                                    }
                                    if c.is_top {
                                        egui::Frame::NONE
                                            .fill(tokens.secondary_container)
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(egui::Margin::symmetric(5, 1))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("置顶")
                                                        .color(tokens.on_secondary_container)
                                                        .size(10.0),
                                                );
                                            });
                                    }
                                    if !c.location.is_empty() {
                                        ui.label(
                                            RichText::new(&c.location)
                                                .size(11.0)
                                                .color(tokens.on_surface_variant),
                                        );
                                    }
                                });
                                ui.add_space(2.0);

                                // Collapse comments longer than 40 characters until expanded (with real Bilibili emotes & stickers!)
                                let char_len = c.message.chars().count();
                                let text_expanded = state.player.expanded_comment_texts.contains(&c.rpid);
                                if char_len > 40 && !text_expanded {
                                    let preview: String =
                                        format!("{}…", c.message.chars().take(40).collect::<String>());
                                    crate::ui::render_comment_rich_body(
                                        state,
                                        ui,
                                        tokens,
                                        &preview,
                                        &c.emotes,
                                        13.0,
                                    );
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new("展开")
                                                    .size(tokens.fs(12.0))
                                                    .color(tokens.primary),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        state.player.expanded_comment_texts.insert(c.rpid);
                                    }
                                } else {
                                    crate::ui::render_comment_rich_body(
                                        state,
                                        ui,
                                        tokens,
                                        &c.message,
                                        &c.emotes,
                                        13.0,
                                    );
                                    if char_len > 40
                                        && ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new("收起")
                                                        .size(tokens.fs(12.0))
                                                        .color(tokens.primary),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .clicked()
                                    {
                                        state.player.expanded_comment_texts.remove(&c.rpid);
                                    }
                                }

                                // Comment picture attachments -> native Lightbox!
                                if !c.pictures.is_empty() {
                                    ui.add_space(4.0);
                                    let urls: Vec<String> =
                                        c.pictures.iter().map(|p| p.url.clone()).collect();
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                        for (pi, u) in urls.iter().enumerate() {
                                            let (pr, presp) =
                                                ui.allocate_exact_size(vec2(76.0, 76.0), Sense::click());
                                            if let Some(tid) = state.request_image(u, ui.ctx()) {
                                                let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, pr);
                                                ui.painter().add(egui::Shape::Rect(
                                                    egui::epaint::RectShape::filled(
                                                        pr,
                                                        CornerRadius::same(8),
                                                        Color32::WHITE,
                                                    )
                                                    .with_texture(tid, uv),
                                                ));
                                            } else {
                                                ui.painter().rect_filled(
                                                    pr,
                                                    CornerRadius::same(8),
                                                    tokens.surface_container_high,
                                                );
                                            }
                                            if presp.on_hover_text("查看大图").clicked() {
                                                state.open_image_viewer(urls.clone(), pi);
                                            }
                                        }
                                    });
                                }

                                // Highlighted callout box for links / phones / key points in comment
                                render_extracted_highlights(
                                    ui,
                                    tokens,
                                    &c.message,
                                    &mut open_bv,
                                    &mut toast_msg,
                                );

                                // "UP主觉得很赞" badge!
                                if c.up_liked {
                                    ui.add_space(4.0);
                                    egui::Frame::NONE
                                        .fill(tokens.primary_container)
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new("UP主觉得很赞")
                                                    .size(10.5)
                                                    .color(tokens.on_primary_container),
                                            );
                                        });
                                }

                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    // Like button
                                    if m3_icon_text_button(
                                        ui,
                                        tokens,
                                        M3Icon::ThumbUp,
                                        &format!("{}", c.like_count),
                                        c.is_liked,
                                        if c.is_liked { "取消点赞" } else { "点赞评论" },
                                    )
                                    .clicked()
                                    {
                                        toggle_like_rpid = Some(c.rpid);
                                    }
                                    // Dislike button
                                    if m3_icon_button(
                                        ui,
                                        tokens,
                                        M3Icon::ThumbDown,
                                        c.is_disliked,
                                        26.0,
                                        if c.is_disliked { "取消点踩" } else { "点踩" },
                                    )
                                    .clicked()
                                    {
                                        toggle_dislike_rpid = Some(c.rpid);
                                    }
                                    // Speech-bubble reply icon button -> opens inline pseudo-comment box!
                                    let rep_active = state
                                        .player
                                        .inline_reply_target
                                        .as_ref()
                                        .is_some_and(|(r, p, _)| *r == c.rpid && *p == c.rpid);
                                    if m3_icon_button(
                                        ui,
                                        tokens,
                                        M3Icon::ChatBubble,
                                        rep_active,
                                        26.0,
                                        "回复这条评论",
                                    )
                                    .clicked()
                                    {
                                        if rep_active {
                                            state.player.inline_reply_target = None;
                                            state.player.inline_reply_input.clear();
                                        } else {
                                            state.player.inline_reply_target =
                                                Some((c.rpid, c.rpid, c.uname.clone()));
                                            state.player.inline_reply_input.clear();
                                            state.player.show_inline_emote = false;
                                        }
                                    }
                                    // Trash delete button when permitted (author or video UP)
                                    if can_delete_root
                                        && m3_icon_button(
                                            ui,
                                            tokens,
                                            M3Icon::Trash,
                                            false,
                                            26.0,
                                            "删除评论",
                                        )
                                        .clicked()
                                    {
                                        delete_rpid = Some(c.rpid);
                                    }
                                });
                            });
                        });

                        // YouTube-style threaded sub-replies (continuous single-stroke trunks + pixel-aligned arcs!)
                        if has_thread {
                            let trunk_x = root_av_rect.center().x.round() + 0.5;
                            let trunk_top_y = root_av_rect.bottom() + 4.0;
                            let mut l1_branches: Vec<(f32, f32)> = Vec::new();
                            let mut prev_l1_av: Option<(i64, Rect)> = None;
                            let mut l2_group: Option<(f32, f32, Vec<(f32, f32)>)> = None;

                            let flush_trunk_and_branches =
                                |painter: &egui::Painter, x: f32, top_y: f32, branches: &[(f32, f32)]| {
                                    if branches.is_empty() {
                                        return;
                                    }
                                    let last_idx = branches.len() - 1;
                                    for (i, &(cy, target_x)) in branches.iter().enumerate() {
                                        let r = 8.0_f32.min((target_x - x).max(2.0) * 0.6);
                                        let mut pts = Vec::with_capacity(12);
                                        if i == last_idx {
                                            if top_y < cy - r {
                                                pts.push(pos2(x, top_y));
                                            }
                                            pts.push(pos2(x, cy - r));
                                        } else {
                                            pts.push(pos2(x, cy - r));
                                        }
                                        for k in 1..=8 {
                                            let a = std::f32::consts::PI
                                                - (k as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                                            pts.push(pos2(x + r + a.cos() * r, (cy - r) + a.sin() * r));
                                        }
                                        pts.push(pos2(target_x, cy));
                                        painter.add(egui::Shape::line(pts, thread_stroke));
                                    }
                                };

                            if !sub_list.is_empty() {
                                ui.add_space(6.0);
                            }
                            for sub in &sub_list {
                                let is_nested = sub.parent != 0
                                    && sub.parent != c.rpid
                                    && (sub.message.starts_with("回复 @")
                                        || prev_l1_av.is_some_and(|(pid, _)| pid == sub.parent));
                                let indent_px = if is_nested { l2_indent_px } else { l1_indent_px };
                                let sub_tex = state.request_image(&sub.avatar, ui.ctx());
                                let mut sub_av_rect = Rect::NOTHING;
                                let can_delete_sub =
                                    my_mid > 0 && (sub.mid == my_mid || (up_mid > 0 && my_mid == up_mid));

                                ui.horizontal_top(|ui| {
                                    ui.add_space(indent_px);
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let av_r = paint_circle_avatar(ui, tokens, sub_tex, 22.0, &sub.uname);
                                    sub_av_rect = av_r.rect;
                                    if av_r.clicked() {
                                        state.open_user_space(sub.mid);
                                    }
                                    ui.vertical(|ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            if ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(&sub.uname)
                                                            .font(FontId::new(12.0, font_medium()))
                                                            .color(tokens.on_surface),
                                                    )
                                                    .sense(Sense::click()),
                                                )
                                                .clicked()
                                            {
                                                state.open_user_space(sub.mid);
                                            }
                                            if sub.is_up {
                                                egui::Frame::NONE
                                                    .fill(tokens.primary_container)
                                                    .corner_radius(CornerRadius::same(4))
                                                    .inner_margin(egui::Margin::symmetric(4, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new("UP")
                                                                .color(tokens.primary)
                                                                .strong()
                                                                .size(9.5),
                                                        );
                                                    });
                                            }
                                            if sub.up_liked {
                                                egui::Frame::NONE
                                                    .fill(tokens.primary_container)
                                                    .corner_radius(CornerRadius::same(4))
                                                    .inner_margin(egui::Margin::symmetric(5, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new("UP主觉得很赞")
                                                                .size(9.5)
                                                                .color(tokens.on_primary_container),
                                                        );
                                                    });
                                            }
                                        });
                                        // Collapse long sub-replies (>40 chars) with real Bilibili emotes & stickers!
                                        let sub_chars = sub.message.chars().count();
                                        let sub_exp = state.player.expanded_comment_texts.contains(&sub.rpid);
                                        if sub_chars > 40 && !sub_exp {
                                            let prev: String = format!(
                                                "{}…",
                                                sub.message.chars().take(40).collect::<String>()
                                            );
                                            crate::ui::render_comment_rich_body(
                                                state,
                                                ui,
                                                tokens,
                                                &prev,
                                                &sub.emotes,
                                                12.5,
                                            );
                                            if ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new("展开")
                                                            .size(tokens.fs(11.5))
                                                            .color(tokens.primary),
                                                    )
                                                    .sense(Sense::click()),
                                                )
                                                .clicked()
                                            {
                                                state.player.expanded_comment_texts.insert(sub.rpid);
                                            }
                                        } else {
                                            crate::ui::render_comment_rich_body(
                                                state,
                                                ui,
                                                tokens,
                                                &sub.message,
                                                &sub.emotes,
                                                12.5,
                                            );
                                            if sub_chars > 40
                                                && ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new("收起")
                                                                .size(tokens.fs(11.5))
                                                                .color(tokens.primary),
                                                        )
                                                        .sense(Sense::click()),
                                                    )
                                                    .clicked()
                                            {
                                                state.player.expanded_comment_texts.remove(&sub.rpid);
                                            }
                                        }
                                        render_extracted_highlights(
                                            ui,
                                            tokens,
                                            &sub.message,
                                            &mut open_bv,
                                            &mut toast_msg,
                                        );
                                        ui.add_space(2.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            if m3_icon_text_button(
                                                ui,
                                                tokens,
                                                M3Icon::ThumbUp,
                                                &format!("{}", sub.like_count),
                                                sub.is_liked,
                                                "点赞回复",
                                            )
                                            .clicked()
                                            {
                                                toggle_like_rpid = Some(sub.rpid);
                                            }
                                            if m3_icon_button(
                                                ui,
                                                tokens,
                                                M3Icon::ThumbDown,
                                                sub.is_disliked,
                                                24.0,
                                                "点踩",
                                            )
                                            .clicked()
                                            {
                                                toggle_dislike_rpid = Some(sub.rpid);
                                            }
                                            let sub_rep_active = state
                                                .player
                                                .inline_reply_target
                                                .as_ref()
                                                .is_some_and(|(r, p, _)| *r == c.rpid && *p == sub.rpid);
                                            if m3_icon_button(
                                                ui,
                                                tokens,
                                                M3Icon::ChatBubble,
                                                sub_rep_active,
                                                24.0,
                                                "回复这条评论",
                                            )
                                            .clicked()
                                            {
                                                if sub_rep_active {
                                                    state.player.inline_reply_target = None;
                                                    state.player.inline_reply_input.clear();
                                                } else {
                                                    state.player.inline_reply_target =
                                                        Some((c.rpid, sub.rpid, sub.uname.clone()));
                                                    state.player.inline_reply_input.clear();
                                                    state.player.show_inline_emote = false;
                                                }
                                            }
                                            if can_delete_sub
                                                && m3_icon_button(
                                                    ui,
                                                    tokens,
                                                    M3Icon::Trash,
                                                    false,
                                                    24.0,
                                                    "删除评论",
                                                )
                                                .clicked()
                                            {
                                                delete_rpid = Some(sub.rpid);
                                            }
                                        });
                                    });
                                });

                                let cy = sub_av_rect.center().y;
                                let target_x = sub_av_rect.left() - 3.0;
                                if is_nested {
                                    if let Some((_, p_rect)) = prev_l1_av {
                                        let sub_x = p_rect.center().x.round() + 0.5;
                                        let sub_top = p_rect.bottom() + 2.0;
                                        match &mut l2_group {
                                            Some((x, _, list)) if (*x - sub_x).abs() < 1.0 => {
                                                list.push((cy, target_x));
                                            }
                                            _ => {
                                                if let Some((ox, ot, list)) = l2_group.take() {
                                                    flush_trunk_and_branches(ui.painter(), ox, ot, &list);
                                                }
                                                l2_group = Some((sub_x, sub_top, vec![(cy, target_x)]));
                                            }
                                        }
                                    } else {
                                        l1_branches.push((cy, target_x));
                                    }
                                } else {
                                    if let Some((ox, ot, list)) = l2_group.take() {
                                        flush_trunk_and_branches(ui.painter(), ox, ot, &list);
                                    }
                                    l1_branches.push((cy, target_x));
                                    prev_l1_av = Some((sub.rpid, sub_av_rect));
                                }
                                ui.add_space(4.0);
                            }

                            if let Some((ox, ot, list)) = l2_group.take() {
                                flush_trunk_and_branches(ui.painter(), ox, ot, &list);
                            }

                            // Inline pseudo-comment composer card right inside this comment thread (strictly vertical inside!)
                            if let Some((root_id, parent_id, target_name)) =
                                state.player.inline_reply_target.clone()
                            {
                                if root_id == c.rpid {
                                    let mut composer_av_rect = Rect::NOTHING;
                                    ui.add_space(6.0);
                                    ui.horizontal_top(|ui| {
                                        ui.add_space(30.0);
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let my_tex = state.request_image(&my_face, ui.ctx());
                                        let av_r = paint_circle_avatar(ui, tokens, my_tex, 22.0, &my_uname);
                                        composer_av_rect = av_r.rect;
                                        let box_w = ui.available_width().max(150.0);
                                        egui::Frame::NONE
                                            .fill(tokens.surface_container_high)
                                            .corner_radius(CornerRadius::same(14))
                                            .inner_margin(egui::Margin::symmetric(10, 8))
                                            .show(ui, |ui| {
                                                let inner_w = (box_w - 20.0).max(130.0);
                                                ui.vertical(|ui| {
                                                    ui.set_width(inner_w);
                                                    ui.spacing_mut().item_spacing.y = 6.0;
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(format!("回复 @{}", target_name))
                                                                .size(tokens.fs(11.5))
                                                                .color(tokens.primary),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(egui::Align::Center),
                                                            |ui| {
                                                                if m3_icon_button(
                                                                    ui,
                                                                    tokens,
                                                                    M3Icon::Close,
                                                                    false,
                                                                    20.0,
                                                                    "关闭",
                                                                )
                                                                .clicked()
                                                                {
                                                                    state.player.inline_reply_target = None;
                                                                    state.player.inline_reply_input.clear();
                                                                    state.player.show_inline_emote = false;
                                                                }
                                                            },
                                                        );
                                                    });

                                                    let ed = ui.add(
                                                        egui::TextEdit::multiline(
                                                            &mut state.player.inline_reply_input,
                                                        )
                                                        .desired_rows(2)
                                                        .desired_width(inner_w)
                                                        .hint_text(crate::ui::dimmed_hint_text(
                                                            tokens,
                                                            format!("回复 @{}... (Ctrl+Enter 发送)", target_name),
                                                        )),
                                                    );

                                                    let action_row_h = (36.0 * tokens.font_scale.max(1.0)).round();
                                                    ui.allocate_ui_with_layout(
                                                        vec2(inner_w, action_row_h),
                                                        egui::Layout::left_to_right(egui::Align::Center),
                                                        |ui| {
                                                            if m3_icon_button(
                                                                ui,
                                                                tokens,
                                                                M3Icon::Emote,
                                                                state.player.show_inline_emote,
                                                                action_row_h,
                                                                "插入表情",
                                                            )
                                                            .clicked()
                                                            {
                                                                state.player.show_inline_emote =
                                                                    !state.player.show_inline_emote;
                                                                if state.player.show_inline_emote
                                                                    && state.player.emotes.is_empty()
                                                                {
                                                                    state.send(AppCmd::LoadEmotes);
                                                                }
                                                            }
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(egui::Align::Center),
                                                                |ui| {
                                                                    let ctrl_enter = ed.has_focus()
                                                                        && ui.input(|i| {
                                                                            i.modifiers.ctrl
                                                                                && i.key_pressed(egui::Key::Enter)
                                                                        });
                                                                    if (ctrl_enter
                                                                        || m3_button(
                                                                            ui,
                                                                            tokens,
                                                                            "发送",
                                                                            M3BtnVariant::Filled,
                                                                        )
                                                                        .clicked())
                                                                        && !state
                                                                            .player
                                                                            .inline_reply_input
                                                                            .trim()
                                                                            .is_empty()
                                                                        && oid > 0
                                                                    {
                                                                        let raw = state
                                                                            .player
                                                                            .inline_reply_input
                                                                            .trim()
                                                                            .to_string();
                                                                        let msg = if parent_id != root_id
                                                                            && !raw.starts_with("回复 @")
                                                                        {
                                                                            format!("回复 @{} : {}", target_name, raw)
                                                                        } else {
                                                                            raw
                                                                        };
                                                                        state.player.inline_reply_input.clear();
                                                                        state.player.inline_reply_target = None;
                                                                        state.player.show_inline_emote = false;
                                                                        state.send(AppCmd::PostComment {
                                                                            target: crate::state::CommentTarget::Player,
                                                                            oid,
                                                                            comment_type: 1,
                                                                            message: msg,
                                                                            root: Some(root_id),
                                                                            parent: Some(parent_id),
                                                                        });
                                                                    }
                                                                    if m3_button(
                                                                        ui,
                                                                        tokens,
                                                                        "取消",
                                                                        M3BtnVariant::Text,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        state.player.inline_reply_target = None;
                                                                        state.player.inline_reply_input.clear();
                                                                        state.player.show_inline_emote = false;
                                                                    }
                                                                },
                                                            );
                                                        },
                                                    );

                                                    if state.player.show_inline_emote {
                                                        if let Some(em) = crate::ui::render_emote_picker_grid(
                                                            state,
                                                            ui,
                                                            tokens,
                                                            "player_inline_emote",
                                                        ) {
                                                            state.player.inline_reply_input.push_str(&em);
                                                        }
                                                    }
                                                });
                                            });
                                    });
                                    if composer_av_rect.is_positive() {
                                        l1_branches.push((
                                            composer_av_rect.center().y,
                                            composer_av_rect.left() - 3.0,
                                        ));
                                    }
                                }
                            }

                            // Expand more / Load more / Collapse sub-replies controls
                            let remaining_when_collapsed =
                                reply_count.saturating_sub(sub_list.len() as i64);
                            if is_loading_rep || (!is_expanded && remaining_when_collapsed > 0) || is_expanded {
                                ui.horizontal(|ui| {
                                    ui.add_space(30.0);
                                    if is_loading_rep {
                                        let (lr, _) =
                                            ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                                        draw_m3_polygon_loader(
                                            ui.ctx(),
                                            ui.painter(),
                                            Id::new(("sub-rep-poly", c.rpid)),
                                            lr.center(),
                                            7.5,
                                            ui.ctx().input(|i| i.time as f32),
                                            tokens.primary,
                                        );
                                        ui.label(
                                            RichText::new("正在加载回复...")
                                                .size(12.0)
                                                .color(tokens.on_surface_variant),
                                        );
                                        ui.ctx().request_repaint();
                                    } else if !is_expanded && remaining_when_collapsed > 0 {
                                        if m3_button(
                                            ui,
                                            tokens,
                                            &format!("展开更多 {} 条回复", remaining_when_collapsed),
                                            M3BtnVariant::Text,
                                        )
                                        .clicked()
                                        {
                                            state.player.loading_replies.insert(c.rpid);
                                            state.send(AppCmd::LoadSubReplies {
                                                target: crate::state::CommentTarget::Player,
                                                oid,
                                                comment_type: 1,
                                                root_rpid: c.rpid,
                                                page: 1,
                                            });
                                        }
                                    } else if is_expanded {
                                        let has_more = state
                                            .player
                                            .reply_has_more
                                            .get(&c.rpid)
                                            .copied()
                                            .unwrap_or(false);
                                        if has_more
                                            && m3_button(ui, tokens, "加载更多回复", M3BtnVariant::Text)
                                                .clicked()
                                        {
                                            let next_pg = state
                                                .player
                                                .reply_pages
                                                .get(&c.rpid)
                                                .copied()
                                                .unwrap_or(1)
                                                + 1;
                                            state.player.loading_replies.insert(c.rpid);
                                            state.send(AppCmd::LoadSubReplies {
                                                target: crate::state::CommentTarget::Player,
                                                oid,
                                                comment_type: 1,
                                                root_rpid: c.rpid,
                                                page: next_pg,
                                            });
                                        }
                                        if m3_button(ui, tokens, "收起回复", M3BtnVariant::Text).clicked()
                                        {
                                            state.player.expanded_replies.remove(&c.rpid);
                                        }
                                    }
                                });
                            }

                            flush_trunk_and_branches(
                                ui.painter(),
                                trunk_x,
                                trunk_top_y,
                                &l1_branches,
                            );
                        }
                    });
                ui.add_space(6.0);
            }

            if state.player.loading_more_comments {
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(120.0, 34.0), Sense::hover());
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("comments-more-poly"),
                        r.center(),
                        11.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                });
            } else if !state.player.comment_is_end && !state.player.comments.is_empty() {
                ui.add_space(16.0);
            }

            if let Some(rpid) = toggle_like_rpid {
                state.toggle_comment_like(oid, 1, rpid);
            }
            if let Some(rpid) = toggle_dislike_rpid {
                state.toggle_comment_dislike(oid, 1, rpid);
            }
            if let Some(rpid) = delete_rpid {
                state.delete_comment_item(oid, 1, rpid);
            }
            if let Some(bv) = open_bv {
                state.open_video(bv, 0);
            }
            if let Some(t) = toast_msg {
                state.show_toast(t);
            }
        });

        // Auto-load next page of comments when scrolled near bottom
        let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        if max_scroll > 40.0
            && scroll_out.state.offset.y >= max_scroll - 160.0
            && !state.player.comment_is_end
            && !state.player.loading_more_comments
            && !state.player.comments.is_empty()
        {
            load_more_comments_trigger = true;
        }
        if load_more_comments_trigger {
            state.load_comments(oid, 1, state.player.comment_mode, false);
        }

        if comment_clip.is_positive() {
            crate::ui::paint_top_scroll_fade_alpha(
                ui.painter(),
                comment_clip,
                tokens.surface,
                fade_alpha,
            );
        }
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
