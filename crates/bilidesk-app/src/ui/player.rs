use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::quality_label;
use bili_core::{
    format_count, format_duration, is_near_end, step_fast_forward_rate, PlayerTarget,
    QUALITY_OPTIONS,
};
use eframe::glow::{self, HasContext};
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
    handle_frameless_resize, lerp_color, m3_button, m3_icon_button, m3_icon_text_button,
    m3_slider_f32, m3_slider_u32, m3_sliding_tabs, m3_switch_row, paint_m3_ripple_rounded, spring,
    spring_reset, trigger_m3_ripple, STATE_HOVER,
};
use crate::ui::paint_circle_avatar;
use crate::video::{windows_gl_get_proc_address, GlVideoRenderer};

pub fn render_player_viewport(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    gl_renderer: &Arc<Mutex<GlVideoRenderer>>,
) {
    if !state.player.window_open {
        return;
    }

    let title = match state.player.kind {
        PlayerKind::Video => state
            .player
            .detail
            .as_ref()
            .map(|d| format!("{} - BiliDesk-Q", d.title))
            .unwrap_or_else(|| "BiliDesk-Q 播放器".to_string()),
        PlayerKind::Live => state
            .player
            .live_room
            .as_ref()
            .map(|r| format!("[直播] {} - {}", r.uname, r.title))
            .unwrap_or_else(|| "BiliDesk-Q 直播间".to_string()),
        PlayerKind::Local => state
            .player
            .local_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| format!("{} - 本地播放", n.to_string_lossy()))
            .unwrap_or_else(|| "本地播放".to_string()),
        PlayerKind::None => "BiliDesk-Q 播放器".to_string(),
    };

    let mut builder = ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_visible(state.player.viewport_warmup_frames >= 2)
        .with_min_inner_size([320.0, 200.0]);

    if state.player.mini_window {
        builder = builder
            .with_inner_size([420.0, 236.0])
            .with_always_on_top();
    } else {
        builder = builder.with_inner_size([1240.0, 720.0]);
    }

    let vp_id = ViewportId::from_hash_of("bilidesk_player_viewport");
    let gl_ref = gl_renderer.clone();

    ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, _class| {
        // Apply theme & immediately fill dark backdrop on frame 1 to eliminate white flash!
        tokens.apply(vp_ctx);
        vp_ctx
            .layer_painter(LayerId::background())
            .rect_filled(vp_ctx.screen_rect(), 0.0, Color32::from_rgb(14, 14, 18));

        // 2-frame hidden warmup: let OpenGL swap a dark frame & DWM apply dark chrome before showing!
        if state.player.viewport_warmup_frames < 2 {
            state.player.viewport_warmup_frames = state.player.viewport_warmup_frames.saturating_add(1);
            crate::platform::sync_windows_dwm_chrome(tokens.is_dark);
            if state.player.viewport_warmup_frames >= 2 {
                vp_ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            }
            vp_ctx.request_repaint();
        }

        // Handle OS window close button
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            close_player_window(state);
            return;
        }

        let vp_maximized = vp_ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        handle_frameless_resize(vp_ctx, vp_ctx.screen_rect(), vp_maximized || state.player.fullscreen);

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

        // Sync fullscreen state with viewport
        vp_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(state.player.fullscreen));

        // Keyboard shortcuts inside player viewport
        handle_player_shortcuts(state, vp_ctx);

        // Tick playback progress, SponsorBlock skip, and AutoPlay countdown
        tick_player_policies(state, vp_ctx);

        // Animated right Info Panel width (FillWindow smooth slide animation!)
        let want_side_panel =
            !state.player.fullscreen && !state.player.fill_window && !state.player.mini_window;
        let side_w = spring(
            vp_ctx,
            Id::new("player-side-panel-w"),
            if want_side_panel { 360.0 } else { 0.0 },
            SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
        );

        // Custom Frameless M3 Player Title Bar (with Monet cat logo + drag + vector icons + window controls!)
        if !state.player.fullscreen && !state.player.mini_window {
            egui::TopBottomPanel::top("player_top_bar")
                .show_separator_line(false)
                .exact_height(48.0)
                .frame(
                    egui::Frame::NONE
                        .fill(tokens.surface_container_low)
                        .inner_margin(egui::Margin::symmetric(12, 5)),
                )
                .show(vp_ctx, |ui| {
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
                        vp_ctx.send_viewport_cmd(ViewportCommand::Maximized(!vp_maximized));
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
                                Color32::WHITE,
                            );
                        }
                        ui.add_space(4.0);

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
                                    vp_ctx.send_viewport_cmd(ViewportCommand::Maximized(!vp_maximized));
                                }
                                WindowChromeAction::Close => {
                                    close_player_window(state);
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

        // Right Info Panel with smooth spring width animation for FillWindow!
        if side_w > 6.0 && !state.player.fullscreen && !state.player.mini_window {
            let panel_alpha = ((side_w - 40.0) / 280.0).clamp(0.0, 1.0);
            egui::SidePanel::right("player_info_panel")
                .show_separator_line(false)
                .resizable(false)
                .exact_width(side_w.clamp(6.0, 380.0))
                .frame(
                    egui::Frame::NONE
                        .fill(tokens.surface)
                        .inner_margin(egui::Margin::symmetric(12, 8)),
                )
                .show(vp_ctx, |ui| {
                    ui.set_opacity(panel_alpha);
                    if side_w > 180.0 {
                        if state.player.kind == PlayerKind::Live {
                            render_live_side_panel(state, ui, tokens);
                        } else {
                            render_vod_side_panel(state, ui, tokens);
                        }
                    }
                });
        }

        // Central Video Surface + Overlays + Control Bar
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::BLACK))
            .show(vp_ctx, |ui| {
                render_video_stage(state, ui, tokens, &gl_ref);
            });

        // Modals (Coin / Fav / Download)
        render_player_modals(state, vp_ctx);

        // Drive danmaku & video at the display's native VSync refresh rate (60/120/144/240Hz)!
        if let Some(mpv) = &state.mpv {
            if !mpv.state().paused {
                vp_ctx.request_repaint();
            }
        }
    });
}

fn render_video_stage(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    gl_renderer: &Arc<Mutex<GlVideoRenderer>>,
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

    // Video area mouse interactions:
    // - Double click -> Fullscreen
    // - Single click -> Play/Pause (VOD/Local)
    // - Right click -> FillWindow toggle
    // - Scroll wheel -> Volume ±5 (or FF speed tier if long-press active)
    if video_resp.double_clicked() {
        state.player.fullscreen = !state.player.fullscreen;
        state.player.mini_window = false;
    } else if video_resp.clicked() && state.player.kind != PlayerKind::Live {
        if let Some(mpv) = &state.mpv {
            let _ = mpv.toggle_pause();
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

    // Render libmpv OpenGL video frame (unless Listen-only mode)
    if state.player.listen_mode {
        ui.painter().rect_filled(video_rect, 0.0, Color32::from_rgb(18, 18, 24));
        let st = state.mpv.as_ref().map(|m| m.state()).unwrap_or_default();
        ui.painter().text(
            video_rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("听视频模式 · {}", format_duration(st.position as i64)),
            FontId::proportional(20.0),
            tokens.primary,
        );
    } else if let Some(mpv) = state.mpv.clone() {
        let gl_r = gl_renderer.clone();
        let vp_ctx = ui.ctx().clone();
        let cb = egui::PaintCallback {
            rect: video_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |info, painter| {
                let gl = painter.gl();
                if !mpv.is_opengl_initialized() {
                    let c = vp_ctx.clone();
                    let _ = mpv.init_opengl(windows_gl_get_proc_address, move || {
                        c.request_repaint();
                    });
                }
                let vp = info.viewport_in_pixels();
                let w = vp.width_px.max(16);
                let h = vp.height_px.max(16);
                let mut guard = gl_r.lock();
                unsafe {
                    guard.ensure_fbo(gl, w, h);
                    if let Some(fbo) = guard.fbo {
                        let fbo_id = fbo.0.get() as i32;
                        // flip_y = true so OpenGL bottom-left FBO renders right-side-up!
                        let _ = mpv.render_to_fbo(fbo_id, w, h, true);
                        // Blit our FBO cleanly into the exact video rectangle on screen
                        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
                        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
                        gl.blit_framebuffer(
                            0,
                            0,
                            w,
                            h,
                            vp.left_px,
                            vp.from_bottom_px,
                            vp.left_px + vp.width_px,
                            vp.from_bottom_px + vp.height_px,
                            glow::COLOR_BUFFER_BIT,
                            glow::LINEAR,
                        );
                        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                    }
                }
            })),
        };
        ui.painter().add(cb);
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
                                }
                            });
                        });
                });
        }
    }

    // Immediate loading indicator overlay when user clicks a related video / switches episode!
    if state.player.loading_bvid.is_some() {
        let overlay = ui.painter();
        let pill_rect = Rect::from_center_size(video_rect.center(), vec2(220.0, 56.0));
        overlay.rect_filled(pill_rect, CornerRadius::same(16), Color32::from_black_alpha(185));
        draw_m3_polygon_loader(
            ui.ctx(),
            overlay,
            Id::new("player-loading-poly"),
            pos2(pill_rect.left() + 30.0, pill_rect.center().y),
            12.0,
            ui.ctx().input(|i| i.time as f32),
            tokens.primary,
        );
        let msg = if state.player.loading_title.is_empty() {
            "正在加载视频...".to_string()
        } else {
            let s: String = state.player.loading_title.chars().take(12).collect();
            format!("加载中 · {}…", s)
        };
        overlay.text(
            pos2(pill_rect.left() + 52.0, pill_rect.center().y),
            Align2::LEFT_CENTER,
            msg,
            FontId::new(13.0, font_medium()),
            Color32::WHITE,
        );
        ui.ctx().request_repaint();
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

    if ctrl_alpha > 0.015 {
        let bg_a = if state.player.fullscreen {
            (ctrl_alpha * 215.0).round() as u8
        } else {
            255
        };
        ui.painter()
            .rect_filled(ctrl_rect, 0.0, Color32::from_rgba_unmultiplied(18, 18, 24, bg_a));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ctrl_rect), |ui| {
            ui.set_opacity(ctrl_alpha);
            if ctrl_alpha < 0.2 {
                ui.disable();
            }
            ui.vertical(|ui| {
                // Progress Bar (VOD & Local only — M3 Expressive Slider!)
                if state.player.kind != PlayerKind::Live {
                    let dur = mpv_state.duration.max(0.01) as f32;
                    let mut pos = (mpv_state.position as f32).clamp(0.0, dur);
                    let slider_resp = m3_slider_f32(ui, tokens, None, &mut pos, 0.0..=dur, "");
                    if slider_resp.changed() {
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.seek_absolute(pos as f64);
                        }
                        state.player.danmaku_engine.seek(pos as f64);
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
                    let play_icon = if mpv_state.paused { M3Icon::Play } else { M3Icon::Pause };
                    let play_tip = if mpv_state.paused { "播放 (Space)" } else { "暂停 (Space)" };
                    if m3_icon_button(ui, tokens, play_icon, false, 32.0, play_tip).clicked() {
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.toggle_pause();
                        }
                    }
                    if state.player.kind != PlayerKind::Live {
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                format_duration(mpv_state.position as i64),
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
        SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
    );
    let t_clamped = expand_t.clamp(0.0, 1.0);
    if !*open && t_clamped <= 0.01 {
        return;
    }

    let origin = anchor_rect.unwrap_or_else(|| {
        Rect::from_center_size(pos2(bounds.right() - 120.0, ctrl_top_y + 20.0), vec2(40.0, 32.0))
    });
    let max_h = (ctrl_top_y - bounds.top() - 24.0).max(160.0);
    let final_h = target_h.min(max_h);
    let target_cx = origin.center().x.clamp(
        bounds.left() + target_w * 0.5 + 12.0,
        bounds.right() - target_w * 0.5 - 12.0,
    );
    let target_bottom = ctrl_top_y - 10.0;
    let target_rect = Rect::from_center_size(
        pos2(target_cx, target_bottom - final_h * 0.5),
        vec2(target_w, final_h),
    );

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
        .interactable(*open && t_clamped > 0.65)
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
        && t_clamped > 0.45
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

fn render_vod_side_panel(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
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

    // Symmetric horizontal slide + opacity fade between 简介 and 评论!
    let content_rect = ui.available_rect_before_wrap();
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
            let out_rect = content_rect.translate(vec2(-32.0 * dir * t_clamped, 0.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(("player-info-out", prev))
                    .max_rect(out_rect),
                |ui| {
                    ui.set_clip_rect(content_rect);
                    ui.set_opacity(out_alpha);
                    ui.disable();
                    render_vod_info_tab_body(state, ui, tokens, prev);
                },
            );
        }
    }

    let cur = state.player.info_tab;
    if t_clamped < 0.999 {
        let in_alpha = ((t_clamped - 0.08) / 0.92).clamp(0.0, 1.0);
        let in_rect = content_rect.translate(vec2(34.0 * dir * (1.0 - t_clamped), 0.0));
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt(("player-info-in", cur))
                .max_rect(in_rect),
            |ui| {
                ui.set_clip_rect(content_rect);
                ui.set_opacity(in_alpha);
                render_vod_info_tab_body(state, ui, tokens, cur);
            },
        );
    } else {
        render_vod_info_tab_body(state, ui, tokens, cur);
    }
}

fn render_vod_info_tab_body(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    tab: usize,
) {
    if tab == 0 {
        let Some(detail) = state.player.detail.clone() else {
            ui.label("正在加载视频详情...");
            return;
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(RichText::new(&detail.title).strong().size(15.0));
            ui.label(
                RichText::new(format!(
                    "播放 {} · 弹幕 {} · {}",
                    format_count(detail.view),
                    format_count(detail.danmaku),
                    detail.bvid
                ))
                .size(12.0)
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
                    Some(1) => state.player.show_coin_modal = true,
                    Some(2) => {
                        state.player.show_fav_modal = true;
                        state.send(AppCmd::LoadFavFolders);
                    }
                    Some(3) => state.player.show_download_modal = true,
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
                ui.label(RichText::new(&detail.desc).size(12.5).color(tokens.on_surface_variant));
            }

            if !detail.tags.is_empty() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for tag in &detail.tags {
                        if ui.small_button(format!("#{}", tag)).clicked() {
                            state.search_input = tag.clone();
                            state.search_submitted = tag.clone();
                            state.page = crate::state::PageKey::Search;
                            state.send(AppCmd::Search {
                                keyword: tag.clone(),
                                tab: crate::state::SearchTab::Video,
                                order: bili_api::SearchVideoOrder::TotalRank,
                                reset: true,
                            });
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

            // Related videos with rounded cover thumbnails + IMMEDIATE click ripple & loading feedback!
            if state.settings.show_related_videos && !state.player.related.is_empty() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("相关推荐")
                        .font(FontId::new(14.0, font_medium()))
                        .color(tokens.on_surface),
                );
                ui.add_space(6.0);
                let rel = state.player.related.clone();
                let mut pick_rel: Option<(String, i64, String)> = None;
                for (idx, v) in rel.iter().take(20).enumerate() {
                    let tex = state.request_image(&v.cover, ui.ctx());
                    let is_loading = state
                        .player
                        .loading_bvid
                        .as_deref()
                        .is_some_and(|b| b == v.bvid);
                    let row_w = ui.available_width();
                    let row_h = 78.0;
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
                        if row_resp.hovered() { STATE_HOVER } else { 0.0 },
                        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                    );
                    let bg = if is_loading {
                        Color32::from_rgba_unmultiplied(
                            tokens.primary.r(),
                            tokens.primary.g(),
                            tokens.primary.b(),
                            36,
                        )
                    } else if hov > 0.002 {
                        Md3Tokens::state_layer(tokens.surface, tokens.on_surface, hov)
                    } else {
                        Color32::TRANSPARENT
                    };
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(row_rect, CornerRadius::same(10), bg);
                    }
                    paint_m3_ripple_rounded(
                        ui.ctx(),
                        ui.painter(),
                        row_id,
                        row_rect,
                        10.0,
                        tokens.primary,
                    );

                    // Thumbnail on left (16:9 rounded)
                    let thumb_rect = Rect::from_min_size(
                        pos2(row_rect.left() + 4.0, row_rect.top() + 7.5),
                        vec2(112.0, 63.0),
                    );
                    let r = CornerRadius::same(8);
                    if let Some(tid) = tex {
                        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        ui.painter().add(egui::Shape::Rect(
                            egui::epaint::RectShape::filled(thumb_rect, r, Color32::WHITE)
                                .with_texture(tid, uv),
                        ));
                    } else {
                        ui.painter().rect_filled(thumb_rect, r, tokens.surface_container_high);
                    }
                    if v.duration_sec > 0 {
                        let ds = format_duration(v.duration_sec);
                        let dg = ui
                            .painter()
                            .layout_no_wrap(ds, FontId::proportional(10.0), Color32::WHITE);
                        let pill = Rect::from_min_size(
                            pos2(
                                thumb_rect.right() - dg.size().x - 10.0,
                                thumb_rect.bottom() - dg.size().y - 6.0,
                            ),
                            dg.size() + vec2(6.0, 2.0),
                        );
                        ui.painter().rect_filled(pill, CornerRadius::same(4), Color32::from_black_alpha(170));
                        ui.painter().galley(pill.min + vec2(3.0, 1.0), dg, Color32::WHITE);
                    }
                    if is_loading {
                        ui.painter().rect_filled(thumb_rect, r, Color32::from_black_alpha(130));
                        ui.painter().text(
                            thumb_rect.center(),
                            Align2::CENTER_CENTER,
                            "加载中...",
                            FontId::new(11.5, font_medium()),
                            Color32::WHITE,
                        );
                    }

                    // Right 3-row info matching screenshot 2: Title (2 lines) -> UP -> Views + Danmaku/Comments!
                    let text_left = thumb_rect.right() + 8.0;
                    let text_w = (row_rect.right() - text_left - 6.0).max(60.0);
                    let t_short: String = if v.title.chars().count() > 26 {
                        format!("{}…", v.title.chars().take(25).collect::<String>())
                    } else {
                        v.title.clone()
                    };
                    let title_clip = Rect::from_min_size(
                        pos2(text_left, row_rect.top() + 5.0),
                        vec2(text_w, 34.0),
                    );
                    let title_galley = ui.painter().layout(
                        t_short,
                        FontId::new(12.5, font_medium()),
                        if is_loading { tokens.primary } else { tokens.on_surface },
                        text_w,
                    );
                    ui.painter().with_clip_rect(title_clip).galley(
                        title_clip.min,
                        title_galley,
                        if is_loading { tokens.primary } else { tokens.on_surface },
                    );

                    // Row 2: UP badge/avatar + author name
                    let up_y = row_rect.bottom() - 28.0;
                    let up_face = state.request_image(&v.author_face, ui.ctx());
                    let av_r = Rect::from_min_size(pos2(text_left, up_y - 6.5), vec2(13.0, 13.0));
                    if let Some(tid) = up_face {
                        ui.painter().add(egui::Shape::Rect(
                            egui::epaint::RectShape::filled(av_r, CornerRadius::same(7), Color32::WHITE)
                                .with_texture(tid, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
                        ));
                    } else {
                        ui.painter().rect_stroke(
                            av_r,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, tokens.on_surface_variant),
                            StrokeKind::Middle,
                        );
                        ui.painter().text(
                            av_r.center(),
                            Align2::CENTER_CENTER,
                            "UP",
                            FontId::proportional(6.5),
                            tokens.on_surface_variant,
                        );
                    }
                    ui.painter().text(
                        pos2(text_left + 17.0, up_y),
                        Align2::LEFT_CENTER,
                        &v.author_name,
                        FontId::proportional(11.0),
                        tokens.on_surface_variant,
                    );

                    // Row 3: Mini play icon + view count + mini danmaku/comment icon + count
                    let stat_y = row_rect.bottom() - 12.0;
                    draw_mini_play_icon(
                        ui.painter(),
                        pos2(text_left + 6.0, stat_y),
                        tokens.on_surface_variant,
                    );
                    let v_txt = format_count(v.view_count);
                    let vg = ui.painter().layout_no_wrap(
                        v_txt,
                        FontId::proportional(11.0),
                        tokens.on_surface_variant,
                    );
                    let vw = vg.size().x;
                    ui.painter().galley(
                        pos2(text_left + 15.0, stat_y - vg.size().y * 0.5),
                        vg,
                        tokens.on_surface_variant,
                    );
                    let dm_x = text_left + 15.0 + vw + 12.0;
                    draw_mini_danmaku_icon(
                        ui.painter(),
                        pos2(dm_x, stat_y),
                        tokens.on_surface_variant,
                    );
                    ui.painter().text(
                        pos2(dm_x + 9.0, stat_y),
                        Align2::LEFT_CENTER,
                        format_count(v.danmaku_count),
                        FontId::proportional(11.0),
                        tokens.on_surface_variant,
                    );

                    ui.add_space(4.0);
                }
                if let Some((bvid, cid, title)) = pick_rel {
                    state.player.loading_title = title;
                    state.open_video(bvid, cid);
                }
            }
        });
    } else {
        // Comments Tab
        let oid = state.player.detail.as_ref().map(|d| d.aid).unwrap_or(0);
        if m3_sliding_tabs(
            ui,
            tokens,
            egui::Id::new("player-comment-sort"),
            &[(3i32, "按热度"), (2, "按时间")],
            &mut state.player.comment_mode,
        ) {
            state.send(AppCmd::LoadComments {
                oid,
                comment_type: 1,
                mode: state.player.comment_mode,
                reset: true,
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_sized(
                [(ui.available_width() - 78.0).max(120.0), 32.0],
                egui::TextEdit::singleline(&mut state.player.comment_input).hint_text("发一条友善的评论..."),
            );
            if m3_icon_button(
                ui,
                tokens,
                M3Icon::Emote,
                state.player.show_emote_panel,
                32.0,
                "选择表情",
            )
            .clicked()
            {
                state.player.show_emote_panel = !state.player.show_emote_panel;
                if state.player.show_emote_panel && state.player.emotes.is_empty() {
                    state.send(AppCmd::LoadEmotes);
                }
            }
            if m3_icon_button(ui, tokens, M3Icon::Send, false, 32.0, "发送评论").clicked()
                && !state.player.comment_input.trim().is_empty()
                && oid > 0
            {
                let msg = state.player.comment_input.trim().to_string();
                state.player.comment_input.clear();
                let (root, parent) = match state.player.reply_target.take() {
                    Some((r, p, _)) => (Some(r), Some(p)),
                    None => (None, None),
                };
                state.send(AppCmd::PostComment {
                    oid,
                    comment_type: 1,
                    message: msg,
                    root,
                    parent,
                });
            }
        });

        if state.player.show_emote_panel {
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(tokens.surface_container_low)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(8.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("comment_emote_picker")
                        .max_height(110.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                let mut had_remote = false;
                                for pkg in state.player.emotes.iter().take(2) {
                                    for em in pkg.emotes.iter().take(24) {
                                        had_remote = true;
                                        if ui.small_button(&em.text).clicked() {
                                            state.player.comment_input.push_str(&em.text);
                                        }
                                    }
                                }
                                if !had_remote {
                                    // Built-in popular Bilibili emotes immediately usable even before login/fetch!
                                    const FALLBACK_EMOTES: &[&str] = &[
                                        "[doge]", "[笑哭]", "[点赞]", "[妙啊]", "[吃瓜]", "[打call]",
                                        "[支持]", "[星星眼]", "[脱单doge]", "[滑稽]", "[喜极而泣]",
                                        "[思考]", "[藏狐]", "[OK]", "[鼓掌]", "[加油]", "[捂眼]",
                                        "[大哭]", "[疑惑]", "[歪嘴]",
                                    ];
                                    for &em in FALLBACK_EMOTES {
                                        if ui.small_button(em).clicked() {
                                            state.player.comment_input.push_str(em);
                                        }
                                    }
                                }
                            });
                        });
                });
        }

        ui.add_space(6.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let comments = state.player.comments.clone();
            for c in comments {
                let avatar_tex = state.request_image(&c.avatar, ui.ctx());
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if paint_circle_avatar(ui, tokens, avatar_tex, 30.0, &c.uname).clicked() {
                                state.open_user_space(c.mid);
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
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
                                        ui.label(
                                            RichText::new("UP")
                                                .color(tokens.primary)
                                                .strong()
                                                .size(11.0),
                                        );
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
                                ui.label(RichText::new(&c.message).size(13.0).color(tokens.on_surface));
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if m3_icon_text_button(
                                        ui,
                                        tokens,
                                        M3Icon::ThumbUp,
                                        &format!("{}", c.like_count),
                                        c.is_liked,
                                        "点赞评论",
                                    )
                                    .clicked()
                                    {
                                        state.send(AppCmd::LikeComment {
                                            oid,
                                            comment_type: 1,
                                            rpid: c.rpid,
                                            like: !c.is_liked,
                                        });
                                    }
                                    if ui.small_button("回复").clicked() {
                                        state.player.reply_target =
                                            Some((c.rpid, c.rpid, c.uname.clone()));
                                        state.player.comment_input = format!("回复 @{} : ", c.uname);
                                    }
                                    if c.mid == state.nav_user.mid && ui.small_button("删除").clicked() {
                                        state.send(AppCmd::DeleteComment {
                                            oid,
                                            comment_type: 1,
                                            rpid: c.rpid,
                                        });
                                    }
                                });
                            });
                        });
                    });
                ui.add_space(6.0);
            }
        });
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

    // Real-time live chat list
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .max_height((ui.available_height() - 44.0).max(120.0))
        .show(ui, |ui| {
            let chat = state.player.live_chat.clone();
            for m in chat {
                ui.horizontal_wrapped(|ui| {
                    if m.is_admin {
                        ui.label(RichText::new("[房管]").color(Color32::from_rgb(0xF5, 0x9E, 0x0B)).strong());
                    }
                    if !m.medal_name.is_empty() {
                        ui.label(
                            RichText::new(format!("[{} {}]", m.medal_name, m.medal_level))
                                .color(color_from_u32(m.medal_color, 255))
                                .size(11.5),
                        );
                    }
                    ui.label(RichText::new(format!("{}: ", m.uname)).strong().color(tokens.primary));
                    ui.label(&m.text);
                });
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

fn render_player_modals(state: &mut AppState, ctx: &egui::Context) {
    if state.player.show_coin_modal {
        egui::Window::new("给视频投币")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("投 1 枚硬币").clicked() {
                        state.spawn_video_coin(1, true);
                        state.player.show_coin_modal = false;
                    }
                    if ui.button("投 2 枚硬币").clicked() {
                        state.spawn_video_coin(2, true);
                        state.player.show_coin_modal = false;
                    }
                    if ui.button("取消").clicked() {
                        state.player.show_coin_modal = false;
                    }
                });
            });
    }

    if state.player.show_fav_modal {
        egui::Window::new("收藏到收藏夹")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                let folders = state.fav_folders.clone();
                let aid = state.player.detail.as_ref().map(|d| d.aid).unwrap_or(0);
                for f in folders {
                    if ui.button(format!("⭐ {} ({})", f.title, f.media_count)).clicked() && aid > 0 {
                        let c = state.client.clone();
                        state.rt.spawn(async move {
                            let _ = c.deal_fav_resource(aid, &[f.id], &[]).await;
                        });
                        state.show_toast(format!("已收藏到「{}」", f.title));
                        state.player.show_fav_modal = false;
                    }
                }
                if ui.button("关闭").clicked() {
                    state.player.show_fav_modal = false;
                }
            });
    }

    if state.player.show_download_modal {
        egui::Window::new("下载视频 (DASH 无损合流)")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                let dir = state.settings.effective_download_dir(&state.paths);
                ui.label(format!("保存位置: {}", dir.display()));
                if ui.button("更改保存目录...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        state.settings.download_dir = p.to_string_lossy().into_owned();
                        state.save_settings();
                    }
                }
                ui.separator();
                ui.label("选择下载清晰度:");
                ui.horizontal_wrapped(|ui| {
                    for &(qn, lbl) in QUALITY_OPTIONS {
                        let req_qn = if qn == 0 { 127 } else { qn };
                        if ui.button(lbl).clicked() {
                            let d = state.settings.effective_download_dir(&state.paths);
                            state.spawn_download_video(req_qn, d);
                            state.player.show_download_modal = false;
                        }
                    }
                });
                if ui.button("取消").clicked() {
                    state.player.show_download_modal = false;
                }
            });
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
            close_player_window(state);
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
            let _ = mpv.toggle_pause();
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

        // Auto-play next on EOF
        if state.settings.auto_play_next
            && state.player.autoplay_countdown.is_none()
            && (st.eof_reached || is_near_end(st.position, st.duration))
            && st.duration > 10.0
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

fn close_player_window(state: &mut AppState) {
    state.player.window_open = false;
    state.player.viewport_warmup_frames = 0;
    state.player.fullscreen = false;
    state.player.mini_window = false;
    if let Some(cancel) = state.player.live_ws_cancel.take() {
        let _ = cancel.send(());
    }
    if let Some(mpv) = &state.mpv {
        let _ = mpv.stop();
    }
}
