use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::quality_label;
use bili_core::{
    format_count, format_duration, is_near_end, step_fast_forward_rate, PlayerTarget,
    QUALITY_OPTIONS,
};
use eframe::glow::{self, HasContext};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Vec2, ViewportBuilder, ViewportCommand, ViewportId};
use parking_lot::Mutex;

use crate::state::{AppCmd, AppState, PlayerKind};
use crate::theme::{
    M3BtnVariant, Md3Tokens, WindowChromeAction, color_from_u32, draw_window_controls,
    font_medium, handle_frameless_resize, m3_button, m3_slider_f32, m3_slider_u32, m3_sliding_tabs,
    m3_switch_row,
};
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
        tokens.apply(vp_ctx);

        // Handle OS window close button
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            close_player_window(state);
            return;
        }

        let vp_maximized = vp_ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        handle_frameless_resize(vp_ctx, vp_ctx.screen_rect(), vp_maximized || state.player.fullscreen);

        // Sync fullscreen state with viewport
        vp_ctx.send_viewport_cmd(ViewportCommand::Fullscreen(state.player.fullscreen));

        // Keyboard shortcuts inside player viewport
        handle_player_shortcuts(state, vp_ctx);

        // Tick playback progress, SponsorBlock skip, and AutoPlay countdown
        tick_player_policies(state, vp_ctx);

        let show_right_panel =
            !state.player.fullscreen && !state.player.fill_window && !state.player.mini_window;

        // Custom Frameless M3 Player Title Bar (with Monet cat logo + drag + window controls!)
        if !state.player.fullscreen && !state.player.mini_window {
            egui::TopBottomPanel::top("player_top_bar")
                .show_separator_line(false)
                .exact_height(46.0)
                .frame(
                    egui::Frame::NONE
                        .fill(tokens.surface_container_low)
                        .inner_margin(egui::Margin::symmetric(12, 7)),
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
                        ui.add_space(6.0);

                        // Prev / Next history buttons (Alt+Left / Alt+Right)
                        ui.add_enabled_ui(state.player.history_stack.can_back(), |ui| {
                            if ui.small_button("上一部").clicked() {
                                if let Some(t) = state.player.history_stack.back() {
                                    navigate_player_target(state, t);
                                }
                            }
                        });
                        ui.add_enabled_ui(state.player.history_stack.can_forward(), |ui| {
                            if ui.small_button("下一部").clicked() {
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
                            // Custom frameless Minimize / Maximize / Close buttons
                            match draw_window_controls(ui, tokens, vp_maximized) {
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
                            ui.add_space(8.0);
                            if ui
                                .selectable_label(state.player.mini_window, "小窗置顶")
                                .clicked()
                            {
                                state.player.mini_window = !state.player.mini_window;
                                state.player.fullscreen = false;
                            }
                            if ui
                                .selectable_label(state.player.fill_window, "铺满窗口")
                                .clicked()
                            {
                                state.player.fill_window = !state.player.fill_window;
                            }
                            if state.player.kind == PlayerKind::Video
                                && ui
                                    .selectable_label(state.player.listen_mode, "听视频")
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

        // Right Info Panel (Video Info/Comments OR Live Anchor/Chat — borderless!)
        if show_right_panel {
            egui::SidePanel::right("player_info_panel")
                .show_separator_line(false)
                .resizable(true)
                .default_width(360.0)
                .min_width(280.0)
                .max_width(520.0)
                .frame(
                    egui::Frame::NONE
                        .fill(tokens.surface)
                        .inner_margin(egui::Margin::symmetric(12, 8)),
                )
                .show(vp_ctx, |ui| {
                    if state.player.kind == PlayerKind::Live {
                        render_live_side_panel(state, ui, tokens);
                    } else {
                        render_vod_side_panel(state, ui, tokens);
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

        // Request smooth 60fps repaint while playing video/danmaku
        if let Some(mpv) = &state.mpv {
            if !mpv.state().paused {
                vp_ctx.request_repaint_after(Duration::from_millis(16));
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
    let ctrl_h = if state.player.mini_window { 40.0 } else { 72.0 };
    let video_rect = Rect::from_min_max(
        total_rect.min,
        Pos2::new(total_rect.max.x, (total_rect.max.y - ctrl_h).max(total_rect.min.y + 80.0)),
    );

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

    // Bottom Control Bar
    let ctrl_rect = Rect::from_min_max(Pos2::new(total_rect.min.x, video_rect.max.y), total_rect.max);
    ui.painter().rect_filled(ctrl_rect, 0.0, Color32::from_rgb(20, 20, 26));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ctrl_rect), |ui| {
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
                        let ratio = ((ptr.x - slider_resp.rect.min.x) / slider_resp.rect.width().max(1.0)).clamp(0.0, 1.0);
                        let hover_sec = ratio as f64 * dur as f64;
                        let ch_name = state
                            .player
                            .chapters
                            .iter()
                            .find(|c| hover_sec >= c.from_sec && hover_sec <= c.to_sec)
                            .map(|c| format!(" · {}", c.title))
                            .unwrap_or_default();
                        slider_resp.on_hover_text(format!("{}{}", format_duration(hover_sec as i64), ch_name));
                    }
                }
            }

            // Control buttons row (zero unsupported emoji -> zero '?')
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let play_lbl = if mpv_state.paused { "播放" } else { "暂停" };
                if ui.small_button(play_lbl).clicked() {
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

                // Chapters popup button
                if state.player.chapters.len() >= 2 && !state.player.mini_window {
                    if ui.small_button("章节").clicked() {
                        state.player.show_chapter_popup = !state.player.show_chapter_popup;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(8.0);
                    if state.player.mini_window {
                        if ui.small_button("还原").clicked() {
                            state.player.mini_window = false;
                        }
                        if ui.small_button("关闭").clicked() {
                            close_player_window(state);
                        }
                        return;
                    }

                    if ui.small_button(if state.player.fullscreen { "退出全屏" } else { "全屏" }).clicked() {
                        state.player.fullscreen = !state.player.fullscreen;
                    }

                    // Volume
                    let mute_lbl = if mpv_state.muted || state.settings.player_volume <= 0.1 {
                        "静音"
                    } else {
                        "音量"
                    };
                    if ui.small_button(mute_lbl).clicked() {
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.toggle_mute();
                        }
                    }
                    let mut vol = state.settings.player_volume as f32;
                    ui.allocate_ui(egui::vec2(88.0, 26.0), |ui| {
                        if m3_slider_f32(ui, tokens, None, &mut vol, 0.0..=100.0, "").changed() {
                            state.settings.player_volume = vol as f64;
                            if let Some(mpv) = &state.mpv {
                                let _ = mpv.set_volume(vol as f64);
                            }
                        }
                    });

                    // Speed selector (VOD/Local)
                    if state.player.kind != PlayerKind::Live {
                        if ui.small_button(format!("{:.2}x", mpv_state.speed)).clicked() {
                            state.player.show_speed_popup = !state.player.show_speed_popup;
                        }
                    }

                    // Quality selector (VOD / Live)
                    if state.player.kind == PlayerKind::Video {
                        if ui.small_button(quality_label(state.player.current_qn)).clicked() {
                            state.player.show_quality_popup = !state.player.show_quality_popup;
                        }
                    } else if state.player.kind == PlayerKind::Live {
                        if ui.small_button("清晰度").clicked() {
                            state.player.show_quality_popup = !state.player.show_quality_popup;
                        }
                    }

                    // Subtitle selector
                    if !state.player.subtitles.is_empty() {
                        let sub_lbl = if state.settings.subtitle_enabled { "CC✓" } else { "CC" };
                        if ui.small_button(sub_lbl).clicked() {
                            state.player.show_subtitle_popup = !state.player.show_subtitle_popup;
                        }
                    }

                    // Danmaku toggle & settings
                    let dm_lbl = if state.settings.danmaku_enabled { "弹✓" } else { "弹" };
                    if ui.small_button(dm_lbl).clicked() {
                        state.player.show_danmaku_popup = !state.player.show_danmaku_popup;
                    }
                });
            });
        });
    });

    // ControlBar Popups
    render_control_popups(state, ui.ctx(), tokens);
}

fn render_control_popups(state: &mut AppState, ctx: &egui::Context, tokens: &Md3Tokens) {
    if state.player.show_quality_popup {
        egui::Window::new("切换清晰度")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                if state.player.kind == PlayerKind::Video {
                    if let Some(ref pu) = state.player.playurl.clone() {
                        for &qn in &pu.accept_quality {
                            if ui
                                .selectable_label(state.player.current_qn == qn, quality_label(qn))
                                .clicked()
                            {
                                state.player.show_quality_popup = false;
                                if let Some(ref d) = state.player.detail {
                                    state.spawn_switch_video_quality(
                                        d.bvid.clone(),
                                        state.player.current_cid,
                                        qn,
                                    );
                                }
                            }
                        }
                    }
                } else if state.player.kind == PlayerKind::Live {
                    if let (Some(room), Some(info)) = (
                        state.player.live_room.clone(),
                        state.player.live_play_info.clone(),
                    ) {
                        for opt in &info.accept_qn {
                            if ui
                                .selectable_label(info.current_qn == opt.qn, &opt.desc)
                                .clicked()
                            {
                                state.player.show_quality_popup = false;
                                state.spawn_switch_live_quality(room.clone(), opt.qn);
                            }
                        }
                    }
                }
                if ui.button("关闭").clicked() {
                    state.player.show_quality_popup = false;
                }
            });
    }

    if state.player.show_speed_popup {
        egui::Window::new("倍速播放")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for sp in [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0] {
                        if ui.button(format!("{}x", sp)).clicked() {
                            if let Some(mpv) = &state.mpv {
                                let _ = mpv.set_speed(sp);
                            }
                            state.player.show_speed_popup = false;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("自定义:");
                    ui.add(egui::TextEdit::singleline(&mut state.player.custom_speed_input).desired_width(60.0));
                    if ui.button("应用").clicked() {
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
                            state.player.show_speed_popup = false;
                        }
                    }
                });
            });
    }

    if state.player.show_danmaku_popup {
        egui::Window::new("弹幕设置")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                let mut ch = false;
                ch |= m3_switch_row(ui, tokens, "开启弹幕", &mut state.settings.danmaku_enabled);
                ch |= m3_switch_row(ui, tokens, "圆角胶囊底衬", &mut state.settings.danmaku_pill_background);
                ch |= m3_switch_row(ui, tokens, "智能屏蔽", &mut state.settings.danmaku_smart_filter);
                ch |= m3_switch_row(ui, tokens, "彩色弹幕", &mut state.settings.danmaku_colorful);
                ch |= m3_slider_u32(ui, tokens, "显示区域", &mut state.settings.danmaku_area_percent, 25..=100, "%");
                ch |= m3_slider_u32(ui, tokens, "透明度", &mut state.settings.danmaku_opacity_percent, 20..=100, "%");
                ch |= m3_slider_u32(ui, tokens, "字号", &mut state.settings.danmaku_font_scale_percent, 50..=300, "%");
                ch |= m3_slider_u32(ui, tokens, "速度", &mut state.settings.danmaku_speed_level, 0..=4, "");
                if ch {
                    state.save_settings();
                }
                if ui.button("关闭").clicked() {
                    state.player.show_danmaku_popup = false;
                }
            });
    }

    if state.player.show_subtitle_popup {
        egui::Window::new("字幕设置")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                if ui.selectable_label(!state.settings.subtitle_enabled, "关闭字幕").clicked() {
                    state.settings.subtitle_enabled = false;
                    state.save_settings();
                }
                let tracks = state.player.subtitles.clone();
                for tr in tracks {
                    let active = state.settings.subtitle_enabled
                        && state
                            .player
                            .active_subtitle
                            .as_ref()
                            .is_some_and(|a| a.lan == tr.lan);
                    if ui.selectable_label(active, &tr.lan_doc).clicked() {
                        state.settings.subtitle_enabled = true;
                        state.settings.subtitle_lan = tr.lan.clone();
                        state.save_settings();
                        state.send(AppCmd::LoadSubtitleTrack(tr));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(format!("延迟: {:.1}s", state.player.subtitle_delay_sec));
                    if ui.small_button("-0.2s").clicked() {
                        state.player.subtitle_delay_sec = (state.player.subtitle_delay_sec - 0.2).clamp(-10.0, 10.0);
                    }
                    if ui.small_button("+0.2s").clicked() {
                        state.player.subtitle_delay_sec = (state.player.subtitle_delay_sec + 0.2).clamp(-10.0, 10.0);
                    }
                });
                if ui.button("关闭").clicked() {
                    state.player.show_subtitle_popup = false;
                }
            });
    }

    if state.player.show_chapter_popup {
        egui::Window::new("视频章节")
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                let chapters = state.player.chapters.clone();
                for ch in chapters {
                    if ui
                        .button(format!("{}  {}", format_duration(ch.from_sec as i64), ch.title))
                        .clicked()
                    {
                        if let Some(mpv) = &state.mpv {
                            let _ = mpv.seek_absolute(ch.from_sec);
                        }
                        state.player.show_chapter_popup = false;
                    }
                }
                if ui.button("关闭").clicked() {
                    state.player.show_chapter_popup = false;
                }
            });
    }
}

fn render_vod_side_panel(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    let comment_lbl = format!("评论 ({})", state.player.comment_total);
    if m3_sliding_tabs(
        ui,
        tokens,
        egui::Id::new("player-info-tabs"),
        &[(0usize, "简介"), (1, comment_lbl.as_str())],
        &mut state.player.info_tab,
    ) && state.player.info_tab == 1
        && state.player.emotes.is_empty()
    {
        state.send(AppCmd::LoadEmotes);
    }
    ui.add_space(10.0);

    if state.player.info_tab == 0 {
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

            // UP Card
            ui.horizontal(|ui| {
                if ui.link(RichText::new(&detail.author_name).font(FontId::new(14.0, font_medium()))).clicked() {
                    state.open_user_space(detail.author_mid);
                }
                let follow_lbl = if detail.is_following_up { "已关注" } else { "+ 关注" };
                if ui.small_button(follow_lbl).clicked() {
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

            ui.add_space(8.0);
            // 2 clean rows of actions (zero emoji -> zero '?')
            ui.horizontal(|ui| {
                let like_lbl = if detail.is_liked {
                    format!("已赞 {}", format_count(detail.like))
                } else {
                    format!("点赞 {}", format_count(detail.like))
                };
                if m3_button(ui, tokens, &like_lbl, if detail.is_liked { M3BtnVariant::Filled } else { M3BtnVariant::Tonal }).clicked() {
                    state.spawn_video_like();
                }
                if m3_button(ui, tokens, "一键三连", M3BtnVariant::Tonal).clicked() {
                    state.spawn_video_triple();
                }
                if m3_button(ui, tokens, &format!("投币 {}", format_count(detail.coin)), M3BtnVariant::Tonal).clicked() {
                    state.player.show_coin_modal = true;
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.small_button(format!("收藏 {}", format_count(detail.favorite))).clicked() {
                    state.player.show_fav_modal = true;
                    state.send(AppCmd::LoadFavFolders);
                }
                if ui.small_button("稍后再看").clicked() {
                    state.send(AppCmd::AddWatchLater(detail.aid));
                }
                if ui.small_button("复制链接").clicked() {
                    ui.ctx()
                        .copy_text(format!("https://www.bilibili.com/video/{}", detail.bvid));
                    state.show_toast("已复制视频链接");
                }
                if ui.small_button("下载").clicked() {
                    state.player.show_download_modal = true;
                }
            });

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
                ui.separator();
                ui.label(RichText::new(format!("分 P 列表 ({})", detail.pages.len())).strong());
                for p in &detail.pages {
                    let active = p.cid == state.player.current_cid;
                    if ui
                        .selectable_label(active, format!("P{} {}", p.page, p.part))
                        .clicked()
                    {
                        state.open_video(detail.bvid.clone(), p.cid);
                    }
                }
            }

            // UGC Season episodes
            if let Some(ref season) = detail.ugc_season {
                ui.separator();
                ui.label(RichText::new(format!("合集 · {}", season.title)).strong());
                for ep in &season.episodes {
                    let active = ep.bvid == detail.bvid && ep.cid == state.player.current_cid;
                    if ui.selectable_label(active, &ep.title).clicked() {
                        state.open_video(ep.bvid.clone(), ep.cid);
                    }
                }
            }

            // Related videos with rounded cover thumbnails!
            if state.settings.show_related_videos && !state.player.related.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("相关推荐").font(FontId::new(14.0, font_medium())).color(tokens.on_surface));
                ui.add_space(6.0);
                let rel = state.player.related.clone();
                let mut pick_rel: Option<(String, i64)> = None;
                for v in rel.iter().take(20) {
                    let tex = state.request_image(&v.cover, ui.ctx());
                    let resp = ui
                        .horizontal(|ui| {
                            let (thumb_rect, thumb_resp) =
                                ui.allocate_exact_size(Vec2::new(112.0, 63.0), Sense::click());
                            let r = CornerRadius::same(8);
                            if let Some(tid) = tex {
                                let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                                ui.painter().add(egui::Shape::Rect(
                                    egui::epaint::RectShape::filled(thumb_rect, r, Color32::WHITE)
                                        .with_texture(tid, uv),
                                ));
                            } else {
                                ui.painter().rect_filled(thumb_rect, r, tokens.surface_container_high);
                            }
                            if v.duration_sec > 0 {
                                let ds = format_duration(v.duration_sec);
                                let dg = ui.painter().layout_no_wrap(ds, FontId::proportional(10.0), Color32::WHITE);
                                let pill = Rect::from_min_size(
                                    Pos2::new(thumb_rect.right() - dg.size().x - 10.0, thumb_rect.bottom() - dg.size().y - 6.0),
                                    dg.size() + Vec2::new(6.0, 2.0),
                                );
                                ui.painter().rect_filled(pill, CornerRadius::same(4), Color32::from_black_alpha(170));
                                ui.painter().galley(pill.min + Vec2::new(3.0, 1.0), dg, Color32::WHITE);
                            }
                            if thumb_resp.clicked() {
                                pick_rel = Some((v.bvid.clone(), v.cid));
                            }

                            ui.vertical(|ui| {
                                let t_short: String = if v.title.chars().count() > 28 {
                                    format!("{}…", v.title.chars().take(27).collect::<String>())
                                } else {
                                    v.title.clone()
                                };
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(t_short)
                                                .size(13.0)
                                                .color(tokens.on_surface),
                                        )
                                        .wrap()
                                        .sense(Sense::click()),
                                    )
                                    .clicked()
                                {
                                    pick_rel = Some((v.bvid.clone(), v.cid));
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{} · 播放 {}",
                                        v.author_name,
                                        format_count(v.view_count)
                                    ))
                                    .size(11.0)
                                    .color(tokens.on_surface_variant),
                                );
                            });
                        })
                        .response;
                    let _ = resp;
                    ui.add_space(6.0);
                }
                if let Some((bvid, cid)) = pick_rel {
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
                [(ui.available_width() - 95.0).max(120.0), 30.0],
                egui::TextEdit::singleline(&mut state.player.comment_input).hint_text("发一条友善的评论..."),
            );
            if ui.small_button("表情").clicked() {
                state.player.show_emote_panel = !state.player.show_emote_panel;
            }
            if ui.button("发送").clicked() && !state.player.comment_input.trim().is_empty() && oid > 0 {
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

        if state.player.show_emote_panel && !state.player.emotes.is_empty() {
            egui::ScrollArea::horizontal().max_height(80.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(pkg) = state.player.emotes.first() {
                        for em in pkg.emotes.iter().take(24) {
                            if ui.small_button(&em.text).clicked() {
                                state.player.comment_input.push_str(&em.text);
                            }
                        }
                    }
                });
            });
        }

        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let comments = state.player.comments.clone();
            for c in comments {
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.link(RichText::new(&c.uname).strong().size(13.0)).clicked() {
                                state.open_user_space(c.mid);
                            }
                            if c.is_up {
                                ui.label(RichText::new("UP").color(tokens.primary).strong().size(11.0));
                            }
                            if !c.location.is_empty() {
                                ui.label(RichText::new(&c.location).size(11.0).color(tokens.on_surface_variant));
                            }
                        });
                        ui.label(&c.message);
                        ui.horizontal(|ui| {
                            if ui.small_button(format!("赞 {}", c.like_count)).clicked() {
                                state.send(AppCmd::LikeComment {
                                    oid,
                                    comment_type: 1,
                                    rpid: c.rpid,
                                    like: !c.is_liked,
                                });
                            }
                            if ui.small_button("回复").clicked() {
                                state.player.reply_target = Some((c.rpid, c.rpid, c.uname.clone()));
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
                ui.add_space(6.0);
            }
        });
    }
}

fn render_live_side_panel(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if let Some(room) = state.player.live_room.clone() {
        egui::Frame::NONE
            .fill(tokens.surface_container_low)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(10.0)
            .show(ui, |ui| {
                if ui.link(RichText::new(&room.uname).strong().size(15.0)).clicked() {
                    state.open_user_space(room.uid);
                }
                ui.label(&room.title);
                ui.label(
                    RichText::new(format!("{} · {}", room.area_name, room.watched_text))
                        .size(12.0)
                        .color(tokens.on_surface_variant),
                );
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
    state.player.fullscreen = false;
    state.player.mini_window = false;
    if let Some(cancel) = state.player.live_ws_cancel.take() {
        let _ = cancel.send(());
    }
    if let Some(mpv) = &state.mpv {
        let _ = mpv.stop();
    }
}
