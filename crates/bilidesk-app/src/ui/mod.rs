pub mod browse;
pub mod comments;
pub mod home;
pub mod personal;
pub mod player;
pub mod settings;

use std::time::{Duration, Instant};

use bili_api::{BangumiItem, LiveRoomItem, VideoItem, PARTITIONS};
use bili_core::{format_bytes, format_count, format_duration, should_filter_video};
use egui::{
    Align2, Area, Color32, CornerRadius, FontId, Id, Order, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2, ViewportCommand, pos2, vec2,
};

use crate::state::{AppCmd, AppState, EmbeddedPage, PageKey};
use crate::theme::{
    M3BtnVariant, M3Icon, Md3Tokens, RailIcon, SpringSpec, WindowChromeAction,
    build_highlighted_layout_job, draw_animated_refresh_icon, draw_followed_check_badge,
    draw_hollow_play_triangle, draw_m3_icon, draw_window_controls, font_medium, lerp_color,
    m3_button, m3_expandable_search_bar_anchored, m3_icon_button, m3_nav_rail,
    paint_m3_ripple_rounded, spring, spring_reset, trigger_m3_refresh_anim, trigger_m3_ripple, STATE_HOVER, TYPE_BODY_MEDIUM, TYPE_BODY_SMALL,
    TYPE_HEADLINE_SMALL, TYPE_LABEL_MEDIUM, TYPE_LABEL_SMALL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RailDest {
    Home,
    Dynamic,
    Mine,
    Settings,
}

fn page_order_index(p: PageKey) -> i32 {
    match p {
        PageKey::Home | PageKey::Region | PageKey::Search => 0,
        PageKey::Dynamic => 1,
        PageKey::Mine
        | PageKey::History
        | PageKey::Favorites
        | PageKey::WatchLater
        | PageKey::Cache
        | PageKey::Subscription
        | PageKey::Messages => 2,
        PageKey::Settings => 3,
    }
}

pub fn switch_page(state: &mut AppState, ctx: &egui::Context, next: PageKey) {
    if state.page == next && state.embedded_stack.is_empty() {
        return;
    }
    state.stop_hover_preview();
    let dir = if page_order_index(next) >= page_order_index(state.page) {
        1.0
    } else {
        -1.0
    };
    state.prev_page = Some(state.page);
    state.page_trans_dir = dir;
    state.page = next;
    state.embedded_stack.clear();
    spring_reset(ctx, Id::new("bili-page-trans"), 0.0, 0.0);
}

pub fn render_main_window(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    is_maximized: bool,
    hide_rail_logo: bool,
) {
    // Poll QR login every 2 seconds when login modal is open
    if state.show_login_modal {
        if let Some(ref qr) = state.qr_session {
            if state.last_qr_poll.elapsed() >= Duration::from_secs(2) {
                state.last_qr_poll = Instant::now();
                state.send(AppCmd::PollQrLogin(qr.qrcode_key.clone()));
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
        refresh_current_page(state);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if state.image_viewer.open && !state.image_viewer.in_player_viewport {
            state.image_viewer.open = false;
        } else if state.dyn_comments.open {
            state.dyn_comments.open = false;
        } else if state.card_menu_open.is_some() {
            state.card_menu_open = None;
        } else if state.show_partition_overlay {
            state.show_partition_overlay = false;
        } else if state.show_filter_popup {
            state.show_filter_popup = false;
        } else if state.search_expanded {
            state.search_expanded = false;
        } else if !state.embedded_stack.is_empty() {
            state.embedded_stack.pop();
        }
    }

    let win_r: u8 = if is_maximized { 0 } else { 14 };

    // Left Navigation Rail — matching original BiliDesk layout:
    // Top: Monet-recolored original cat logo (toggles 30-channel Partition panel)
    // Vertically centered: 首页 / 动态 / 我的 / 设置 with shared bouncy sliding pill
    egui::SidePanel::left("bili_nav_rail")
        .resizable(false)
        .show_separator_line(false)
        .exact_width(68.0)
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface_container_low)
                .corner_radius(CornerRadius { nw: win_r, sw: win_r, ne: 0, se: 0 })
                .inner_margin(egui::Margin::symmetric(10, 14)),
        )
        .show(ctx, |ui| {
            let total_h = ui.available_height();
            ui.vertical_centered(|ui| {
                // Top-left original BiliDesk rounded cat logo (Monet-recolored!)
                let (logo_rect, logo_resp) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                ctx.data_mut(|d| d.insert_temp(Id::new("bili-rail-logo-rect"), logo_rect));
                if !hide_rail_logo {
                    if let Some(ref tex) = state.monet_logo_tex {
                        ui.painter().image(
                            tex.id(),
                            logo_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        ui.painter().rect_filled(logo_rect, CornerRadius::same(12), tokens.primary);
                    }
                }
                if logo_resp.on_hover_text("点击展开/收起全部分区导航").clicked() {
                    state.show_partition_overlay = !state.show_partition_overlay;
                }

                // Push the 4 core nav items down to match original BiliDesk centered-left rhythm
                // (4 icon-only items: 4 * 48 + 3 * 8 = 216)
                let spacer = ((total_h - 44.0 - 216.0) * 0.42).max(28.0);
                ui.add_space(spacer);

                let mut rail_cur = match state.page {
                    PageKey::Dynamic => RailDest::Dynamic,
                    PageKey::Mine
                    | PageKey::History
                    | PageKey::Favorites
                    | PageKey::WatchLater
                    | PageKey::Cache
                    | PageKey::Subscription => RailDest::Mine,
                    PageKey::Settings => RailDest::Settings,
                    _ => RailDest::Home,
                };
                // 导航栏为图标-only：第三项文字只作为悬停 Tooltip 使用
                let rail_items = [
                    (RailDest::Home, RailIcon::Home, "首页"),
                    (RailDest::Dynamic, RailIcon::Dynamic, "动态"),
                    (RailDest::Mine, RailIcon::Mine, "我的"),
                    (RailDest::Settings, RailIcon::Settings, "设置"),
                ];
                if m3_nav_rail(ui, tokens, &rail_items, &mut rail_cur) {
                    match rail_cur {
                        RailDest::Home => switch_page(state, ctx, PageKey::Home),
                        RailDest::Dynamic => {
                            switch_page(state, ctx, PageKey::Dynamic);
                            if state.dynamic_items.is_empty() {
                                state.send(AppCmd::LoadDynamicPortal);
                                state.load_dynamic(None, true);
                            }
                        }
                        RailDest::Mine => {
                            switch_page(state, ctx, PageKey::Mine);
                            if state.fav_folders.is_empty() && state.nav_user.is_login {
                                state.send(AppCmd::LoadFavFolders);
                            }
                        }
                        RailDest::Settings => switch_page(state, ctx, PageKey::Settings),
                    }
                }
            });
        });

    // Top Custom Frameless Title & Action Bar (NO borders!)
    let top_bar_h = ((36.0 * tokens.font_scale.max(1.0)).round() + 20.0).max(56.0);
    egui::TopBottomPanel::top("bili_top_bar")
        .show_separator_line(false)
        .exact_height(top_bar_h)
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface)
                .corner_radius(CornerRadius { nw: 0, sw: 0, ne: win_r, se: 0 })
                .inner_margin(egui::Margin::symmetric(18, 9)),
        )
        .show(ctx, |ui| {
            let bar_rect = ui.max_rect();
            // Background drag region for moving frameless window
            let drag_rect = Rect::from_min_max(
                bar_rect.min,
                pos2(bar_rect.right() - 120.0, bar_rect.bottom()),
            );
            let drag_resp = ui.interact(drag_rect, Id::new("bili-top-drag"), Sense::click_and_drag());
            if drag_resp.double_clicked() {
                crate::platform::toggle_main_window_maximize(tokens.is_dark);
            } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }

            ui.horizontal_centered(|ui| {
                // Back button when inside embedded detail or secondary page
                if !state.embedded_stack.is_empty()
                    || matches!(
                        state.page,
                        PageKey::Region
                            | PageKey::Search
                            | PageKey::History
                            | PageKey::Favorites
                            | PageKey::WatchLater
                            | PageKey::Cache
                            | PageKey::Subscription
                            | PageKey::Messages
                    )
                {
                    if m3_button(ui, tokens, "← 返回", M3BtnVariant::Tonal).clicked() {
                        if !state.embedded_stack.is_empty() {
                            state.embedded_stack.pop();
                        } else {
                            state.page = PageKey::Home;
                        }
                    }
                    ui.add_space(6.0);
                }

                // Page title + greeting kaomoji (like original BiliDesk)
                let page_title = current_page_title(state);
                ui.label(
                    RichText::new(page_title)
                        .font(FontId::new(TYPE_HEADLINE_SMALL, font_medium()))
                        .color(tokens.on_surface),
                );
                if state.page == PageKey::Home && state.embedded_stack.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(greeting_kaomoji())
                            .size(TYPE_BODY_SMALL)
                            .color(tokens.on_surface_variant),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Custom frameless window buttons (strictly Minimize / Maximize / Close left-to-right, isolated id_salt="main")
                    match draw_window_controls(ui, tokens, is_maximized, "main") {
                        WindowChromeAction::Minimize => {
                            if !crate::platform::linux_minimize_window("bilidesk-app") {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }
                        }
                        WindowChromeAction::ToggleMaximize => {
                            #[cfg(target_os = "windows")]
                            crate::platform::toggle_main_window_maximize(tokens.is_dark);
                            #[cfg(not(target_os = "windows"))]
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                        }
                        WindowChromeAction::Close => {
                            state.stop_hover_preview();
                            state.player.window_open = false;
                            state.player.closing = false;
                            if let Some(cancel) = state.player.live_ws_cancel.take() {
                                let _ = cancel.send(());
                            }
                            if let Some(mpv) = &state.mpv {
                                let _ = mpv.stop();
                            }
                            crate::platform::hide_all_process_windows();
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        WindowChromeAction::None => {}
                    }

                    ui.add_space(10.0);

                    // Account circular avatar button (replaces plain text pill in top bar)
                    if state.nav_user.is_login {
                        let face_url = state.nav_user.face.clone();
                        let uname = state.nav_user.uname.clone();
                        let level = state.nav_user.level;
                        let tex = state.request_image(&face_url, ctx);
                        let av_resp = paint_circle_avatar(ui, tokens, tex, 36.0, &uname);
                        let av_hov = spring(
                            ctx,
                            Id::new("bili-top-avatar-hov"),
                            if av_resp.hovered() { 1.0 } else { 0.0 },
                            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                        );
                        if av_hov > 0.02 {
                            let ring_col = Color32::from_rgba_unmultiplied(
                                tokens.primary.r(),
                                tokens.primary.g(),
                                tokens.primary.b(),
                                (av_hov * 180.0) as u8,
                            );
                            ui.painter().circle_stroke(
                                av_resp.rect.center(),
                                18.5,
                                egui::Stroke::new(2.0, ring_col),
                            );
                        }
                        let tip = format!("{} · Lv.{}", uname, level);
                        if av_resp.on_hover_text(tip).clicked() {
                            let mid = state.nav_user.mid;
                            state.open_user_space(mid);
                        }
                    } else if m3_button(ui, tokens, "扫码登录", M3BtnVariant::Filled).clicked() {
                        state.show_login_modal = true;
                        state.qr_session = None;
                        state.send(AppCmd::StartQrLogin);
                    }

                    ui.add_space(6.0);

                    // Single-window / multi-window playback toggle button
                    let sw_on = state.settings.single_window_mode;
                    let sw_icon = if sw_on {
                        M3Icon::SingleWindow
                    } else {
                        M3Icon::MultiWindow
                    };
                    let sw_tip = if sw_on {
                        "当前：单窗口模式（点击切换为独立播放窗口）"
                    } else {
                        "当前：独立窗口模式（点击切换为单窗口内嵌播放）"
                    };
                    if m3_icon_button(ui, tokens, sw_icon, sw_on, 34.0, sw_tip).clicked() {
                        state.settings.single_window_mode = !sw_on;
                        state.save_settings();
                        state.show_toast(if state.settings.single_window_mode {
                            "已切换为单窗口播放模式"
                        } else {
                            "已切换为独立播放窗口模式"
                        });
                    }

                    ui.add_space(6.0);

                    // Collapsible border-expanding search bar (magnifying glass pinned on FAR RIGHT)
                    let keep_rect = state.search_dropdown_rect;
                    let (submitted_kw, bar_rect) = m3_expandable_search_bar_anchored(
                        ui,
                        tokens,
                        Id::new("bili-global-search"),
                        &mut state.search_input,
                        &mut state.search_expanded,
                        "搜索视频、直播、番剧、UP 主或 BV 号...",
                        340.0,
                        keep_rect,
                    );
                    state.search_bar_rect = Some(bar_rect);
                    if let Some(kw) = submitted_kw {
                        state.search_expanded = false;
                        submit_global_search(state, kw);
                    }
                });
            });
        });

    // Download Progress Banner (borderless tonal bar)
    if let Some(ref prog) = state.active_download.clone() {
        let dl_h = ((36.0 * tokens.font_scale.max(1.0)).round() + 12.0).max(40.0);
        egui::TopBottomPanel::bottom("download_banner")
            .show_separator_line(false)
            .exact_height(dl_h)
            .frame(
                egui::Frame::NONE
                    .fill(tokens.surface_container_high)
                    .inner_margin(egui::Margin::symmetric(18, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let pct = if prog.total_bytes > 0 {
                        (prog.downloaded_bytes as f32 / prog.total_bytes as f32).clamp(0.0, 1.0)
                    } else if prog.done {
                        1.0
                    } else {
                        0.0
                    };
                    ui.label(format!("⬇ [{}] {}", prog.stage, prog.title));
                    ui.add(egui::ProgressBar::new(pct).desired_width(180.0).show_percentage());
                    if prog.total_bytes > 0 {
                        ui.label(format!(
                            "{} / {}",
                            format_bytes(prog.downloaded_bytes),
                            format_bytes(prog.total_bytes)
                        ));
                    }
                    if prog.done && m3_button(ui, tokens, "关闭", M3BtnVariant::Text).clicked() {
                        state.active_download = None;
                    }
                });
            });
    }

    // Main Content Area with Symmetric Vertical Page Transition (outgoing up+fade-out, incoming up+fade-in)
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface)
                .corner_radius(CornerRadius { nw: 0, sw: 0, ne: 0, se: win_r })
                .inner_margin(egui::Margin::symmetric(20, 6)),
        )
        .show(ctx, |ui| {
            let content_rect = ui.available_rect_before_wrap();
            if let Some(embedded) = state.embedded_stack.last().cloned() {
                match embedded {
                    EmbeddedPage::UserSpace(mid) => personal::render_user_space(state, ui, tokens, mid),
                    EmbeddedPage::Bangumi(_) => browse::render_bangumi_detail(state, ui, tokens),
                    EmbeddedPage::SpaceCollection { title, .. } => {
                        personal::render_space_collection(state, ui, tokens, &title)
                    }
                    EmbeddedPage::UserCenter { mid, tab } => {
                        personal::render_user_center(state, ui, tokens, mid, tab)
                    }
                }
            } else {
                let trans_t = if state.prev_page.is_some() {
                    let t = spring(
                        ctx,
                        Id::new("bili-page-trans"),
                        1.0,
                        SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
                    );
                    if t >= 0.992 {
                        state.prev_page = None;
                        1.0
                    } else {
                        t
                    }
                } else {
                    1.0
                };

                let t_clamped = trans_t.clamp(0.0, 1.0);
                let dir = state.page_trans_dir;

                // Outgoing page: slides up (-28dp * dir * t) and fades out (1.0 -> 0.0)
                // IMPORTANT: Use identical stable `id_salt(("bili-page-stable", page as usize))`
                // across outgoing, incoming, and settled states so ScrollArea preserves exact
                // scroll offset throughout the transition with zero end-of-animation jump!
                if let Some(prev) = state.prev_page {
                    let out_alpha = (1.0 - t_clamped * 1.4).clamp(0.0, 1.0);
                    if out_alpha > 0.01 {
                        let out_rect = content_rect.translate(vec2(0.0, -28.0 * dir * t_clamped));
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .id_salt(("bili-page-stable", prev as usize))
                                .max_rect(out_rect),
                            |ui| {
                                ui.set_clip_rect(content_rect);
                                ui.set_opacity(out_alpha);
                                ui.disable();
                                render_page_body(state, ui, tokens, prev);
                            },
                        );
                    }
                }

                // Incoming / settled page: same stable id_salt preserves live scroll offset!
                let cur = state.page;
                let in_alpha = if t_clamped < 0.999 {
                    ((t_clamped - 0.08) / 0.92).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let in_rect = if t_clamped < 0.999 {
                    content_rect.translate(vec2(0.0, 30.0 * dir * (1.0 - t_clamped)))
                } else {
                    content_rect
                };
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .id_salt(("bili-page-stable", cur as usize))
                        .max_rect(in_rect),
                    |ui| {
                        ui.set_clip_rect(content_rect);
                        if in_alpha < 0.999 {
                            ui.set_opacity(in_alpha);
                        }
                        render_page_body(state, ui, tokens, cur);
                    },
                );
            }
        });

    // Bottom-right floating vertical toolbar cluster (matching original BiliDesk preview!)
    render_floating_toolbar(state, ctx, tokens);

    // Native in-app Dynamic Comments Drawer & Lightbox Image Viewer overlays
    browse::render_dynamic_comments_drawer(state, ctx, tokens);
    render_image_viewer_overlay(state, ctx, tokens, false);

    // Search History & Trending Dropdown anchored right below the expanded top search bar
    if state.search_expanded {
        if let Some(bar_rect) = state.search_bar_rect {
            let drop_w = bar_rect.width().max(320.0);
            let drop_pos = pos2(bar_rect.right() - drop_w, bar_rect.bottom() + 6.0);
            let mut pick_kw: Option<String> = None;
            let mut del_hist_idx: Option<usize> = None;
            let mut clear_hist = false;

            let area_resp = Area::new(Id::new("bili_search_history_dropdown"))
                .order(Order::Foreground)
                .fixed_pos(drop_pos)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(tokens.surface_container_high)
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(drop_w - 28.0);
                            if !state.settings.search_history.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("搜索历史")
                                            .font(FontId::new(13.0, font_medium()))
                                            .color(tokens.on_surface),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if m3_button(ui, tokens, "清空", M3BtnVariant::Text).clicked() {
                                            clear_hist = true;
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    let hist = state.settings.search_history.clone();
                                    for (idx, kw) in hist.iter().take(12).enumerate() {
                                        let base_bg = tokens.surface_container;
                                        let fg = tokens.on_surface;
                                        let bg_slot = ui.painter().add(egui::Shape::Noop);
                                        let frame_resp = egui::Frame::NONE
                                            .corner_radius(CornerRadius::same(12))
                                            .inner_margin(egui::Margin::symmetric(8, 4))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(kw)
                                                                    .size(12.0)
                                                                    .color(fg),
                                                            )
                                                            .selectable(false)
                                                            .sense(Sense::click()),
                                                        )
                                                        .clicked()
                                                    {
                                                        pick_kw = Some(kw.clone());
                                                    }
                                                    if m3_icon_button(ui, tokens, M3Icon::Close, false, 16.0, "删除")
                                                        .clicked()
                                                    {
                                                        del_hist_idx = Some(idx);
                                                    }
                                                });
                                            });
                                        let chip_rect = frame_resp.response.rect;
                                        let chip_hov = ui.rect_contains_pointer(chip_rect);
                                        let hov = spring(
                                            ctx,
                                            Id::new(("search-drop-hist-hov", idx)),
                                            if chip_hov { STATE_HOVER } else { 0.0 },
                                            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                                        );
                                        let bg = if hov > 0.002 {
                                            Md3Tokens::state_layer(base_bg, fg, hov)
                                        } else {
                                            base_bg
                                        };
                                        ui.painter().set(
                                            bg_slot,
                                            egui::Shape::rect_filled(chip_rect, CornerRadius::same(12), bg),
                                        );
                                    }
                                });
                                ui.add_space(10.0);
                            }

                            if !state.search_trending.is_empty() {
                                ui.label(
                                    RichText::new("热搜推荐")
                                        .font(FontId::new(13.0, font_medium()))
                                        .color(tokens.on_surface),
                                );
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    let trending = state.search_trending.clone();
                                    for (i, t) in trending.iter().take(8).enumerate() {
                                        let lbl = if t.badge.is_empty() {
                                            format!("{}. {}", i + 1, t.show_name)
                                        } else {
                                            format!("{}. {} [{}]", i + 1, t.show_name, t.badge)
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(RichText::new(lbl).size(12.0))
                                                    .corner_radius(CornerRadius::same(10)),
                                            )
                                            .clicked()
                                        {
                                            pick_kw = Some(t.keyword.clone());
                                        }
                                    }
                                });
                            }
                        });
                });
            state.search_dropdown_rect = Some(area_resp.response.rect);

            if clear_hist {
                state.settings.search_history.clear();
                state.save_settings();
            } else if let Some(idx) = del_hist_idx {
                if idx < state.settings.search_history.len() {
                    state.settings.search_history.remove(idx);
                    state.save_settings();
                }
            }
            if let Some(kw) = pick_kw {
                state.search_input = kw.clone();
                state.search_expanded = false;
                submit_global_search(state, kw);
            }
        }
    } else {
        state.search_dropdown_rect = None;
    }

    // Partition 30-channel Overlay (borderless tonal sheet)
    if state.show_partition_overlay {
        egui::Window::new("全部分区导航")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::LEFT_TOP, vec2(86.0, 62.0))
            .frame(
                egui::Frame::NONE
                    .fill(tokens.surface_container_high)
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("全部分区")
                            .font(FontId::new(16.0, font_medium()))
                            .color(tokens.on_surface),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if m3_button(ui, tokens, "关闭", M3BtnVariant::Text).clicked() {
                            state.show_partition_overlay = false;
                        }
                    });
                });
                ui.add_space(8.0);
                egui::Grid::new("partition_grid").spacing([8.0, 8.0]).show(ui, |ui| {
                    for (idx, ch) in PARTITIONS.iter().enumerate() {
                        if ui.add_sized([96.0, 34.0], egui::Button::new(ch.name)).clicked() {
                            state.show_partition_overlay = false;
                            state.embedded_stack.clear();
                            state.page = PageKey::Region;
                            state.region_tid = ch.tid;
                            state.region_name = ch.name.to_string();
                            state.send(AppCmd::LoadRegion {
                                tid: ch.tid,
                                name: ch.name.to_string(),
                                display_id: 1,
                                reset: true,
                            });
                        }
                        if (idx + 1) % 5 == 0 {
                            ui.end_row();
                        }
                    }
                });
            });
    }

    // Filter Popup — Vismos-style Container-Transform morph card expanding from the Filter button!
    {
        let expand_t = spring(
            ctx,
            Id::new("bili-filter-morph"),
            if state.show_filter_popup { 1.0 } else { 0.0 },
            SpringSpec::EMPHASIZED_DECELERATE,
        );
        let t_clamped = expand_t.clamp(0.0, 1.0);
        if state.show_filter_popup || t_clamped > 0.01 {
            let screen = ctx.screen_rect();
            let origin = state.anchor_filter_btn.unwrap_or_else(|| {
                Rect::from_center_size(pos2(screen.right() - 38.0, screen.bottom() - 40.0), vec2(40.0, 40.0))
            });
            let target_w = 400.0_f32.min((screen.width() - 96.0).max(260.0));
            let target_h = 330.0_f32.min((screen.height() - 96.0).max(220.0));
            let target_rect = Rect::from_min_size(
                pos2(
                    (origin.left() - target_w - 12.0).max(screen.left() + 86.0),
                    (origin.bottom() - target_h).max(screen.top() + 64.0),
                ),
                vec2(target_w, target_h),
            );
            let t = t_clamped;
            let lerp = |a: f32, b: f32| a + (b - a) * t;
            let cur_rect = Rect::from_center_size(
                pos2(
                    lerp(origin.center().x, target_rect.center().x),
                    lerp(origin.center().y, target_rect.center().y),
                ),
                vec2(
                    lerp(origin.width(), target_rect.width()).max(24.0),
                    lerp(origin.height(), target_rect.height()).max(24.0),
                ),
            );
            let cur_r = (12.0 + 8.0 * t_clamped).round() as u8;
            let blended = lerp_color(
                tokens.primary_container,
                tokens.surface_container_high,
                (t_clamped * 2.2).clamp(0.0, 1.0),
            );
            let card_fill = Color32::from_rgba_unmultiplied(
                blended.r(),
                blended.g(),
                blended.b(),
                ((t_clamped * 4.5).clamp(0.0, 1.0) * 248.0).round() as u8,
            );

            Area::new(Id::new("bili-filter-morph-area"))
                .order(Order::Foreground)
                .constrain(false)
                .interactable(state.show_filter_popup && t_clamped > 0.15)
                .fixed_pos(cur_rect.min)
                .show(ctx, |ui| {
                    let clip = cur_rect.intersect(screen);
                    ui.set_clip_rect(clip);
                    ui.painter().rect_filled(cur_rect, CornerRadius::same(cur_r), card_fill);

                    let content_alpha = ((t_clamped - 0.35) / 0.55).clamp(0.0, 1.0);
                    if content_alpha > 0.02 {
                        ui.set_opacity(content_alpha);
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(Rect::from_min_size(cur_rect.min, vec2(target_w, target_h))),
                            |ui| {
                                ui.set_clip_rect(clip);
                                egui::Frame::NONE
                                    .inner_margin(egui::Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("内容屏蔽设置")
                                                    .font(FontId::new(15.0, font_medium()))
                                                    .color(tokens.on_surface),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if m3_button(ui, tokens, "关闭", M3BtnVariant::Text).clicked() {
                                                        state.show_filter_popup = false;
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                        egui::ScrollArea::vertical()
                                            .id_salt("filter_morph_scroll")
                                            .max_height(target_h - 68.0)
                                            .show(ui, |ui| {
                                                let sanitize_ime = |s: &mut String, lost_or_enter: bool| {
                                                    if lost_or_enter && s.contains('\'') {
                                                        // Strip Windows Chinese IME preedit pinyin separator apostrophes
                                                        *s = s.replace('\'', "");
                                                    }
                                                };
                                                let label_w = 92.0;
                                                let btn_w = 88.0;
                                                let full_w = ui.available_width().max(260.0);
                                                let input_full_w = (full_w - label_w - 8.0).max(120.0);
                                                let input_btn_w = (full_w - btn_w - 8.0).max(120.0);

                                                ui.horizontal(|ui| {
                                                    ui.add_sized([label_w, 28.0], egui::Label::new("快速标题屏蔽:"));
                                                    let r = ui.add_sized(
                                                        [input_full_w, 28.0],
                                                        egui::TextEdit::singleline(&mut state.settings.filter_title_keyword)
                                                            .hint_text("实时过滤标题关键词..."),
                                                    );
                                                    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                                    sanitize_ime(&mut state.settings.filter_title_keyword, enter || r.lost_focus());
                                                    if r.changed() || enter {
                                                        state.save_settings();
                                                    }
                                                });
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([label_w, 28.0], egui::Label::new("快速 UP 屏蔽:"));
                                                    let r = ui.add_sized(
                                                        [input_full_w, 28.0],
                                                        egui::TextEdit::singleline(&mut state.settings.filter_up_keyword)
                                                            .hint_text("实时过滤 UP 主名称..."),
                                                    );
                                                    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                                    sanitize_ime(&mut state.settings.filter_up_keyword, enter || r.lost_focus());
                                                    if r.changed() || enter {
                                                        state.save_settings();
                                                    }
                                                });
                                                ui.add_space(10.0);
                                                ui.horizontal(|ui| {
                                                    let r = ui.add_sized(
                                                        [input_btn_w, 32.0],
                                                        egui::TextEdit::singleline(&mut state.new_block_title_input)
                                                            .hint_text("添加永久屏蔽标题词..."),
                                                    );
                                                    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                                    sanitize_ime(&mut state.new_block_title_input, enter || r.lost_focus());
                                                    if (enter || m3_button(ui, tokens, "+ 标题词", M3BtnVariant::Tonal).clicked())
                                                        && !state.new_block_title_input.trim().is_empty()
                                                    {
                                                        let kw = state.new_block_title_input.trim().replace('\'', "");
                                                        if !kw.is_empty() {
                                                            state.settings.filter_blocked_titles.push(kw);
                                                            state.new_block_title_input.clear();
                                                            state.save_settings();
                                                        }
                                                    }
                                                });
                                                if !state.settings.filter_blocked_titles.is_empty() {
                                                    ui.add_space(4.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        let mut remove_idx = None;
                                                        for (i, kw) in state.settings.filter_blocked_titles.iter().enumerate() {
                                                            if ui.small_button(format!("{} ×", kw)).clicked() {
                                                                remove_idx = Some(i);
                                                            }
                                                        }
                                                        if let Some(i) = remove_idx {
                                                            state.settings.filter_blocked_titles.remove(i);
                                                            state.save_settings();
                                                        }
                                                    });
                                                }
                                                ui.add_space(6.0);
                                                ui.horizontal(|ui| {
                                                    let r = ui.add_sized(
                                                        [input_btn_w, 32.0],
                                                        egui::TextEdit::singleline(&mut state.new_block_up_input)
                                                            .hint_text("添加永久屏蔽 UP 主..."),
                                                    );
                                                    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                                    sanitize_ime(&mut state.new_block_up_input, enter || r.lost_focus());
                                                    if (enter || m3_button(ui, tokens, "+ UP 主", M3BtnVariant::Tonal).clicked())
                                                        && !state.new_block_up_input.trim().is_empty()
                                                    {
                                                        let up = state.new_block_up_input.trim().replace('\'', "");
                                                        if !up.is_empty() {
                                                            state.settings.filter_blocked_ups.push(up);
                                                            state.new_block_up_input.clear();
                                                            state.save_settings();
                                                        }
                                                    }
                                                });
                                                if state.nav_user.is_login {
                                                    ui.add_space(4.0);
                                                    if m3_button(ui, tokens, "从账号导入黑名单", M3BtnVariant::Text).clicked() {
                                                        state.send(AppCmd::ImportBlacklist);
                                                    }
                                                }
                                                if !state.settings.filter_blocked_ups.is_empty() {
                                                    ui.add_space(4.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        let mut remove_idx = None;
                                                        for (i, up) in state.settings.filter_blocked_ups.iter().enumerate() {
                                                            if ui.small_button(format!("{} ×", up)).clicked() {
                                                                remove_idx = Some(i);
                                                            }
                                                        }
                                                        if let Some(i) = remove_idx {
                                                            state.settings.filter_blocked_ups.remove(i);
                                                            state.save_settings();
                                                        }
                                                    });
                                                }
                                            });
                                    });
                            },
                        );
                    }
                });

            if state.show_filter_popup
                && t_clamped > 0.08
                && ctx.input(|i| i.pointer.any_pressed())
                && let Some(ptr) = ctx.pointer_latest_pos()
                && !target_rect.contains(ptr)
                && !origin.contains(ptr)
            {
                state.show_filter_popup = false;
            }
        }
    }

    // QR Login Modal (with spring scale pop-in animation when QR code loads!)
    if state.show_login_modal {
        egui::Window::new("哔哩哔哩扫码登录")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    let box_sz = 204.0_f32;
                    if let Some(ref qr) = state.qr_session {
                        let scale = spring(
                            ctx,
                            Id::new(("m3-qr-scale", state.qr_loaded_gen)),
                            1.0,
                            SpringSpec::EMPHASIZED_DECELERATE,
                        )
                        .clamp(0.65, 1.0);
                        let alpha = ((scale - 0.62) / 0.32).clamp(0.0, 1.0);
                        draw_qrcode_animated(ui, &qr.url, box_sz, scale, alpha);
                    } else {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(box_sz), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(14), tokens.surface_container);
                        crate::theme::draw_m3_polygon_loader(
                            ctx,
                            ui.painter(),
                            Id::new("qr-loading-poly"),
                            r.center(),
                            18.0,
                            ctx.input(|i| i.time as f32),
                            tokens.primary,
                        );
                    }
                    ui.add_space(8.0);
                    ui.label(&state.qr_status_text);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("登录凭据将仅保存在本机用户数据目录（BiliDesk-M3/session.json）以维持登录态")
                            .size(tokens.fs(11.0))
                            .color(tokens.on_surface_variant),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if m3_button(ui, tokens, "刷新二维码", M3BtnVariant::Tonal).clicked() {
                            state.qr_session = None;
                            state.send(AppCmd::StartQrLogin);
                        }
                        if m3_button(ui, tokens, "取消", M3BtnVariant::Text).clicked() {
                            state.show_login_modal = false;
                        }
                    });
                });
            });
    }

    // Toast Notification Overlay
    render_toast_overlay(state, ctx, tokens);
}

pub fn render_toast_overlay(state: &mut AppState, ctx: &egui::Context, tokens: &Md3Tokens) {
    if let Some(ref toast) = state.toast {
        if Instant::now() < toast.until {
            let max_w = (ctx.screen_rect().width() - 48.0).clamp(240.0, 560.0);
            let (fill, fg, stroke) = if tokens.is_dark {
                (
                    tokens.surface_container_highest,
                    tokens.on_surface,
                    egui::Stroke::new(1.0, tokens.outline_variant.gamma_multiply(0.55)),
                )
            } else {
                (
                    Color32::from_rgb(49, 48, 51),
                    Color32::from_rgb(244, 239, 244),
                    egui::Stroke::NONE,
                )
            };
            Area::new(Id::new("md3_toast"))
                .order(Order::Tooltip)
                .interactable(false)
                .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
                .show(ctx, |ui| {
                    ui.set_max_width(max_w);
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .shadow(egui::Shadow {
                            offset: [0, 4],
                            blur: 16,
                            spread: 0,
                            color: Color32::from_black_alpha(if tokens.is_dark { 120 } else { 70 }),
                        })
                        .corner_radius(CornerRadius::same(20))
                        .inner_margin(egui::Margin::symmetric(20, 10))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&toast.text)
                                        .color(fg)
                                        .font(FontId::new(TYPE_BODY_MEDIUM, font_medium())),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                });
        } else {
            state.toast = None;
        }
    }
}

fn render_page_body(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens, page: PageKey) {
    match page {
        PageKey::Home => home::render_home_page(state, ui, tokens),
        PageKey::Region => home::render_region_page(state, ui, tokens),
        PageKey::Dynamic => browse::render_dynamic_page(state, ui, tokens),
        PageKey::Search => browse::render_search_page(state, ui, tokens),
        PageKey::Mine => personal::render_mine_page(state, ui, tokens),
        PageKey::History => personal::render_history_page(state, ui, tokens),
        PageKey::Favorites => personal::render_favorites_page(state, ui, tokens),
        PageKey::WatchLater => personal::render_watch_later_page(state, ui, tokens),
        PageKey::Cache => personal::render_cache_page(state, ui, tokens),
        PageKey::Subscription => personal::render_subscription_page(state, ui, tokens),
        PageKey::Messages => personal::render_messages_page(state, ui, tokens),
        PageKey::Settings => settings::render_settings_page(state, ui, tokens),
    }
}

/// True GPU-interpolated smooth top-edge gradient feather with synchronized opacity multiplier!
pub fn paint_top_scroll_fade_alpha(
    painter: &egui::Painter,
    rect: Rect,
    bg: Color32,
    alpha_mul: f32,
) {
    let alpha_mul = alpha_mul.clamp(0.0, 1.0);
    if alpha_mul <= 0.01 {
        return;
    }
    let fade_h = 38.0_f32.min(rect.height() * 0.25);
    if fade_h <= 4.0 {
        return;
    }
    let x0 = rect.left() - 1.0;
    let x1 = rect.right() + 1.0;
    let y0 = rect.top() - 1.0;
    let ys = rect.top() + 5.0; // Solid 6px cover hides hard scroll clip seam completely
    let y1 = y0 + fade_h * 0.36;
    let y2 = y0 + fade_h * 0.68;
    let y3 = y0 + fade_h;

    let col = |a: f32| {
        Color32::from_rgba_unmultiplied(
            bg.r(),
            bg.g(),
            bg.b(),
            (a * alpha_mul).round().clamp(0.0, 255.0) as u8,
        )
    };
    let c0 = col(255.0);
    let c1 = col(195.0);
    let c2 = col(82.0);
    let c3 = col(0.0);

    let mut mesh = egui::Mesh::default();
    let rows = [(y0, c0), (ys, c0), (y1, c1), (y2, c2), (y3, c3)];
    for (y, c) in rows {
        mesh.colored_vertex(pos2(x0, y), c);
        mesh.colored_vertex(pos2(x1, y), c);
    }
    for r in 0..4u32 {
        let a = r * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
}

pub fn paint_top_scroll_fade(painter: &egui::Painter, rect: Rect, bg: Color32) {
    paint_top_scroll_fade_alpha(painter, rect, bg, 1.0);
}

fn render_floating_toolbar(state: &mut AppState, ctx: &egui::Context, tokens: &Md3Tokens) {
    let in_embedded = !state.embedded_stack.is_empty();
    let show_filter = !in_embedded && matches!(state.page, PageKey::Home | PageKey::Region);
    if !show_filter && state.show_filter_popup {
        state.show_filter_popup = false;
    }
    let show_refresh = !matches!(state.page, PageKey::Settings) || in_embedded;
    let show_theme = !matches!(state.page, PageKey::Settings) || in_embedded;
    let show_messages = !matches!(state.page, PageKey::Messages) || in_embedded;
    let show_player = state.player.kind != crate::state::PlayerKind::None;

    if !show_filter && !show_refresh && !show_theme && !show_messages && !show_player {
        return;
    }

    let unread = state.unread.reply + state.unread.at + state.unread.like + state.unread.im_follow;
    Area::new(Id::new("bili_floating_cluster"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -20.0))
        .show(ctx, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                if show_player {
                    if floating_tool_btn(
                        ui,
                        tokens,
                        M3Icon::Play,
                        "回到播放器",
                        Some(tokens.primary_container),
                        0,
                    )
                    .0
                    {
                        state.player.window_open = true;
                        state.player.closing = false;
                        state.player.close_started = None;
                    }
                }
                if show_refresh
                    && floating_tool_btn(ui, tokens, M3Icon::Refresh, "刷新当前页面 (F5)", None, 0).0
                {
                    refresh_current_page(state);
                }
                if show_theme {
                    let theme_icon = if tokens.is_dark { M3Icon::Sun } else { M3Icon::Moon };
                    if floating_tool_btn(ui, tokens, theme_icon, "切换深色 / 浅色主题", None, 0).0 {
                        state.settings.theme_mode = if tokens.is_dark {
                            bili_core::ThemeMode::Light
                        } else {
                            bili_core::ThemeMode::Dark
                        };
                        state.save_settings();
                    }
                }
                if show_messages
                    && floating_tool_btn(ui, tokens, M3Icon::Mail, "消息中心", None, unread).0
                {
                    switch_page(state, ctx, PageKey::Messages);
                    state.send(AppCmd::LoadImSessions);
                    state.msg_feed_loading = true;
                    state.send(AppCmd::LoadMsgFeed("reply".into()));
                }
                if show_filter {
                    let (f_clicked, f_rect) = floating_tool_btn(
                        ui,
                        tokens,
                        M3Icon::Filter,
                        "屏蔽词过滤",
                        if state.show_filter_popup {
                            Some(tokens.primary_container)
                        } else {
                            None
                        },
                        0,
                    );
                    state.anchor_filter_btn = Some(f_rect);
                    if f_clicked {
                        state.show_filter_popup = !state.show_filter_popup;
                    }
                }
            });
        });
}

fn floating_tool_btn(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    icon: M3Icon,
    tip: &str,
    custom_bg: Option<Color32>,
    badge: i64,
) -> (bool, Rect) {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
    if resp.clicked() {
        let origin = resp.interact_pointer_pos().unwrap_or(rect.center());
        trigger_m3_ripple(ui.ctx(), resp.id, origin);
    }
    let hov = spring(
        ui.ctx(),
        resp.id.with("fh"),
        if resp.hovered() { STATE_HOVER } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );
    let base = custom_bg.unwrap_or(tokens.surface_container_high);
    let bg = if hov > 0.002 {
        Md3Tokens::state_layer(base, tokens.on_surface, hov)
    } else {
        base
    };
    let fg = if custom_bg.is_some() {
        tokens.primary
    } else {
        tokens.on_surface
    };
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    paint_m3_ripple_rounded(ui.ctx(), ui.painter(), resp.id, rect, 12.0, tokens.primary);
    if icon == M3Icon::Refresh {
        if resp.clicked() {
            trigger_m3_refresh_anim(ui.ctx(), resp.id);
        }
        draw_animated_refresh_icon(ui.ctx(), ui.painter(), resp.id, rect.center(), 18.0, fg);
    } else {
        draw_m3_icon(ui.painter(), rect.center(), icon, fg, 18.0);
    }
    if badge > 0 {
        let b_pos = pos2(rect.right() - 4.0, rect.top() + 4.0);
        ui.painter().circle_filled(b_pos, 8.0, tokens.error);
        ui.painter().text(
            b_pos,
            Align2::CENTER_CENTER,
            format!("{}", badge.min(99)),
            FontId::proportional(9.5),
            tokens.on_error,
        );
    }
    (resp.on_hover_text(tip).clicked(), rect)
}

fn current_page_title(state: &AppState) -> String {
    if let Some(emb) = state.embedded_stack.last() {
        return match emb {
            EmbeddedPage::UserSpace(_) => "主页".into(),
            EmbeddedPage::Bangumi(_) => "番剧详情".into(),
            EmbeddedPage::SpaceCollection { title, .. } => title.clone(),
            EmbeddedPage::UserCenter { .. } => "个人中心".into(),
        };
    }
    match state.page {
        PageKey::Home => "首页".into(),
        PageKey::Dynamic => "动态".into(),
        PageKey::Region => format!("分区 · {}", state.region_name),
        PageKey::Search => "搜索".into(),
        PageKey::Mine => "我的".into(),
        PageKey::History => "历史记录".into(),
        PageKey::Favorites => "我的收藏".into(),
        PageKey::WatchLater => "稍后再看".into(),
        PageKey::Cache => "离线缓存".into(),
        PageKey::Subscription => "我的订阅".into(),
        PageKey::Messages => "消息中心".into(),
        PageKey::Settings => "设置".into(),
    }
}

fn greeting_kaomoji() -> &'static str {
    let hour = chrono::Local::now().format("%H").to_string().parse::<u32>().unwrap_or(12);
    // 纯 ASCII 颜文字: 原先用的泰文/韩文/阿拉伯文字形在项目字体里缺失, 会渲染成方框
    match hour {
        5..=11 => "早上好 (^_^)/",
        12..=13 => "中午好 (o^_~)/",
        14..=17 => "下午好 (^o^)/",
        18..=22 => "晚上好 (^v^)/",
        _ => "夜深了 (-_-)zzz",
    }
}

pub fn submit_global_search(state: &mut AppState, kw: String) {
    let trimmed = kw.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    match bili_core::parse_bili_link(&trimmed) {
        bili_core::ParsedBiliLink::VideoBvid(bvid) => state.open_video(bvid, 0),
        bili_core::ParsedBiliLink::LiveRoom(rid) => state.open_live(rid),
        bili_core::ParsedBiliLink::UserSpace(mid) => state.open_user_space(mid),
        bili_core::ParsedBiliLink::BangumiSeason(sid) => state.open_bangumi(sid),
        _ => {
            state.embedded_stack.clear();
            state.page = PageKey::Search;
            state.search_input = trimmed.clone();
            state.search_submitted = trimmed.clone();
            state.settings.push_search_history(&trimmed);
            state.save_settings();
            let tab = state.search_tab;
            let order = state.search_video_order;
            state.load_search(trimmed, tab, order, true);
        }
    }
}

pub fn refresh_current_page(state: &mut AppState) {
    match state.page {
        PageKey::Home => match state.home_tab {
            crate::state::HomeTab::Recommend => state.load_recommend(true),
            crate::state::HomeTab::Popular => state.load_popular(true),
            crate::state::HomeTab::Live => {
                state.load_live_home(state.live_parent_area, state.live_sub_area, true);
            }
            crate::state::HomeTab::Cinema => state.send(AppCmd::LoadCinema),
            crate::state::HomeTab::Bangumi => state.send(AppCmd::LoadBangumiHome),
        },
        PageKey::Region => state.send(AppCmd::LoadRegion {
            tid: state.region_tid,
            name: state.region_name.clone(),
            display_id: 1,
            reset: true,
        }),
        PageKey::Dynamic => {
            let mid = state.dynamic_selected_mid;
            state.load_dynamic(mid, true);
        }
        PageKey::History => {
            if state.history_tab == 0 {
                state.send(AppCmd::LoadHistoryVideo { page: 1, reset: true });
            } else {
                state.send(AppCmd::LoadHistoryLive { reset: true });
            }
        }
        PageKey::Favorites => state.send(AppCmd::LoadFavFolders),
        PageKey::WatchLater => state.send(AppCmd::LoadWatchLater),
        PageKey::Cache => state.send(AppCmd::ScanLocalCache),
        PageKey::Messages => state.send(AppCmd::LoadImSessions),
        _ => {}
    }
}

pub fn draw_qrcode_animated(ui: &mut egui::Ui, data: &str, box_size: f32, scale: f32, alpha: f32) {
    let Ok(code) = qrcode::QrCode::new(data.as_bytes()) else {
        ui.label("二维码生成失败");
        return;
    };
    let width = code.width();
    let (slot_rect, _) = ui.allocate_exact_size(Vec2::splat(box_size), Sense::hover());
    let cur_size = (box_size * scale).max(16.0);
    let rect = Rect::from_center_size(slot_rect.center(), Vec2::splat(cur_size));
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, Color32::from_rgba_unmultiplied(255, 255, 255, a));
    let margin = 10.0 * scale;
    let cell = (cur_size - margin * 2.0) / width as f32;
    let dark = Color32::from_rgba_unmultiplied(0, 0, 0, a);
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == qrcode::Color::Dark {
                let r = Rect::from_min_size(
                    rect.min + vec2(margin + x as f32 * cell, margin + y as f32 * cell),
                    Vec2::splat(cell + 0.3),
                );
                painter.rect_filled(r, 0.0, dark);
            }
        }
    }
}

/// Draw a true circular avatar image (with Monet initial fallback when texture is loading/empty).
pub fn paint_circle_avatar(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    tex: Option<egui::TextureId>,
    size: f32,
    fallback_name: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let r = CornerRadius::same((size * 0.5).ceil() as u8);
    if let Some(tid) = tex {
        let uv = cover_aspect_uv(ui.ctx(), tid, rect);
        ui.painter().add(egui::Shape::Rect(
            egui::epaint::RectShape::filled(rect, r, Color32::WHITE).with_texture(tid, uv),
        ));
    } else {
        ui.painter().rect_filled(rect, r, tokens.primary_container);
        let initial = fallback_name
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "U".into());
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            FontId::new((size * 0.48).clamp(9.0, 16.0), font_medium()),
            tokens.on_primary_container,
        );
    }
    resp
}

/// Unified aspect-preserving (`object-fit: cover`) rounded image renderer with automatic
/// smooth opacity fade-in (`0 -> 1` over 320ms) on top of a solid placeholder fill.
pub fn paint_cover_image(
    state: &AppState,
    ui: &egui::Ui,
    rect: Rect,
    cr: CornerRadius,
    tex: Option<egui::TextureId>,
    placeholder: Color32,
) {
    if let Some(tid) = tex {
        let fade = state.texture_fade_alpha(tid, ui.ctx());
        if fade < 0.999 {
            ui.painter().rect_filled(rect, cr, placeholder);
        }
        let uv = cover_aspect_uv(ui.ctx(), tid, rect);
        let tint = Color32::from_white_alpha((fade * 255.0).round().clamp(0.0, 255.0) as u8);
        ui.painter().add(egui::Shape::Rect(
            egui::epaint::RectShape::filled(rect, cr, tint).with_texture(tid, uv),
        ));
    } else {
        ui.painter().rect_filled(rect, cr, placeholder);
    }
}

/// Compute CSS `object-fit: cover` UV rect so non-16:9 covers (e.g. Bilibili's common 16:10 or 4:3
/// thumbnails) NEVER get stretched horizontally or squashed vertically!
pub fn cover_aspect_uv(ctx: &egui::Context, tid: egui::TextureId, target: Rect) -> Rect {
    let box_w = target.width().max(1.0);
    let box_h = target.height().max(1.0);
    let box_aspect = box_w / box_h;
    let tex_size = ctx.tex_manager().read().meta(tid).map(|m| m.size);
    let Some([tw, th]) = tex_size else {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    };
    if tw == 0 || th == 0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let img_aspect = tw as f32 / th as f32;
    if (img_aspect - box_aspect).abs() < 0.01 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    if img_aspect > box_aspect {
        // Image is wider than container -> crop left/right symmetrically
        let keep_u = (box_aspect / img_aspect).clamp(0.05, 1.0);
        let pad_u = (1.0 - keep_u) * 0.5;
        Rect::from_min_max(pos2(pad_u, 0.0), pos2(1.0 - pad_u, 1.0))
    } else {
        // Image is taller than container (e.g. 16:10 or 4:3 in 16:9 box) -> crop top/bottom symmetrically
        let keep_v = (img_aspect / box_aspect).clamp(0.05, 1.0);
        let pad_v = (1.0 - keep_v) * 0.5;
        Rect::from_min_max(pos2(0.0, pad_v), pos2(1.0, 1.0 - pad_v))
    }
}

/// Single-source-of-truth YouTube/M3E ambient tinted hover backdrop painted behind ANY card
/// (Video grid, Live grid, Bangumi grid, Related videos, User cards).
pub fn paint_ambient_card_backdrop(
    painter: &egui::Painter,
    rect: Rect,
    tokens: &Md3Tokens,
    hov_t: f32,
    alpha_mul: f32,
    radius: u8,
) {
    if hov_t <= 0.01 {
        return;
    }
    let ambient_base = Md3Tokens::state_layer(
        tokens.surface_container_high,
        tokens.primary,
        if tokens.is_dark { 0.14 } else { 0.08 },
    );
    let ambient_col = Color32::from_rgba_unmultiplied(
        ambient_base.r(),
        ambient_base.g(),
        ambient_base.b(),
        (hov_t * alpha_mul * if tokens.is_dark { 205.0 } else { 225.0 }).round() as u8,
    );
    painter.rect_filled(rect, CornerRadius::same(radius), ambient_col);
}

/// Single-source-of-truth bottom-right duration pill (`5:37`) painted onto any video thumbnail.
pub fn paint_duration_pill(
    painter: &egui::Painter,
    tokens: &Md3Tokens,
    thumb_rect: Rect,
    duration_sec: i64,
    bottom_y_offset: f32,
) {
    if duration_sec <= 0 {
        return;
    }
    let dur_s = format_duration(duration_sec);
    let dg = painter.layout_no_wrap(
        dur_s,
        FontId::new(tokens.fs(11.0), font_medium()),
        Color32::WHITE,
    );
    let pill = Rect::from_min_size(
        pos2(
            thumb_rect.right() - dg.size().x - 16.0,
            thumb_rect.bottom() - dg.size().y - bottom_y_offset - 4.0,
        ),
        dg.size() + vec2(10.0, 4.0),
    );
    painter.rect_filled(pill, CornerRadius::same(5), Color32::from_black_alpha(195));
    painter.galley(pill.min + vec2(5.0, 2.0), dg, Color32::WHITE);
}

/// Single-source-of-truth clamped multi-line title painter with optional search keyword highlight
/// and strict `max_rows` ellipsis (never half-clips an overflowing extra row!). Returns drawn height.
#[allow(clippy::too_many_arguments)]
pub fn paint_clamped_title(
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    font_size: f32,
    color: Color32,
    highlight_kw: Option<&str>,
    hl_col: Color32,
    max_rows: usize,
) -> f32 {
    let font = FontId::new(font_size, font_medium());
    let mut job = if let Some(kw) = highlight_kw.filter(|k| !k.is_empty()) {
        build_highlighted_layout_job(title, kw, font, color, hl_col, rect.width())
    } else {
        let mut j = egui::text::LayoutJob::default();
        j.wrap.max_width = rect.width();
        let mut fmt = egui::TextFormat::simple(font, color);
        fmt.line_height = Some((font_size * 1.38).round());
        j.append(title, 0.0, fmt);
        j
    };
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = painter.layout_job(job);
    let actual_h = galley.size().y.min(rect.height());
    painter.with_clip_rect(rect).galley(rect.min, galley, color);
    actual_h
}

/// Single-source-of-truth video stat row (`▷ 71万  2年前`, falling back to danmaku if pubdate is absent).
pub fn paint_video_stat_row(
    painter: &egui::Painter,
    rect: Rect,
    tokens: &Md3Tokens,
    view_count: i64,
    pubdate: i64,
    danmaku_count: i64,
    font_size: f32,
) {
    let p = painter.with_clip_rect(rect);
    let cy = rect.center().y;
    let font = FontId::proportional(font_size);
    let mut x = rect.left();

    if view_count > 0 {
        draw_hollow_play_triangle(&p, pos2(x + 4.0, cy + 0.5), 7.2, tokens.on_surface_variant);
        x += 11.0;
        let vg = p.layout_no_wrap(format_count(view_count), font.clone(), tokens.on_surface_variant);
        let vw = vg.size().x;
        p.galley(pos2(x, cy - vg.size().y * 0.5), vg, tokens.on_surface_variant);
        x += vw + 8.0;
    }

    let rel_t = format_relative_time(pubdate);
    if !rel_t.is_empty() {
        let rg = p.layout_no_wrap(rel_t, font, tokens.on_surface_variant);
        p.galley(pos2(x, cy - rg.size().y * 0.5), rg, tokens.on_surface_variant);
    } else if danmaku_count > 0 {
        let dg = p.layout_no_wrap(
            format!("{}弹幕", format_count(danmaku_count)),
            font,
            tokens.on_surface_variant,
        );
        p.galley(pos2(x, cy - dg.size().y * 0.5), dg, tokens.on_surface_variant);
    }
}

/// Single-source-of-truth User Card Row (used by Search Users, Following List, and Followers List!).
pub fn render_user_card_row(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    u: &bili_api::UserCard,
    highlight_kw: Option<&str>,
) {
    let card_alpha = state.card_fade_alpha(&format!("uc:{}", u.mid), ui.ctx());
    let tex = state.resolve_up_face(u.mid, &u.face, ui.ctx());
    let hl_col = search_highlight_color(tokens);
    let is_followed = u.is_followed || (u.mid > 0 && state.followed_mids.contains(&u.mid));

    ui.scope(|ui| {
        if card_alpha < 0.999 {
            ui.set_opacity(card_alpha);
        }
        crate::theme::m3_card(ui, tokens, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                if paint_circle_avatar(ui, tokens, tex, 48.0, &u.uname).clicked() && u.mid > 0 {
                    state.open_user_space(u.mid);
                }
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let info_w = (ui.available_width() - 96.0).max(150.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let name_font = FontId::new(tokens.fs(15.5), font_medium());
                        let name_clicked = if let Some(kw) = highlight_kw.filter(|k| !k.is_empty()) {
                            let job = build_highlighted_layout_job(
                                &u.uname,
                                kw,
                                name_font,
                                tokens.on_surface,
                                hl_col,
                                info_w,
                            );
                            ui.add(egui::Label::new(job).sense(Sense::click())).clicked()
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&u.uname)
                                        .font(name_font)
                                        .color(tokens.on_surface),
                                )
                                .sense(Sense::click()),
                            )
                            .clicked()
                        };
                        if name_clicked && u.mid > 0 {
                            state.open_user_space(u.mid);
                        }
                        if is_followed {
                            let (chk_r, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                            draw_followed_check_badge(
                                ui.painter(),
                                chk_r.center(),
                                6.0,
                                tokens.primary,
                                tokens.on_primary,
                            );
                        }
                        if u.level > 0 {
                            egui::Frame::NONE
                                .fill(tokens.primary_container)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("Lv.{}", u.level))
                                            .size(tokens.fs(11.0))
                                            .color(tokens.primary),
                                    );
                                });
                        }
                        if u.fans > 0 || u.videos > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "粉丝 {} · 投稿 {}",
                                    format_count(u.fans),
                                    u.videos
                                ))
                                .size(tokens.fs(12.0))
                                .color(tokens.on_surface_variant),
                            );
                        } else if u.mid > 0 {
                            ui.label(
                                RichText::new(format!("UID {}", u.mid))
                                    .size(tokens.fs(11.5))
                                    .color(tokens.on_surface_variant),
                            );
                        }
                    });

                    if !u.official_desc.is_empty() {
                        ui.label(
                            RichText::new(format!("认证：{}", u.official_desc))
                                .size(tokens.fs(12.0))
                                .color(tokens.primary),
                        );
                    }

                    let bio = if u.sign.trim().is_empty() {
                        "这个人很懒，什么都没有写".to_string()
                    } else {
                        let single = u.sign.replace(['\r', '\n'], " ");
                        if single.chars().count() > 80 {
                            format!("{}…", single.chars().take(79).collect::<String>())
                        } else {
                            single
                        }
                    };
                    if let Some(kw) = highlight_kw.filter(|k| !k.is_empty()) {
                        let sign_job = build_highlighted_layout_job(
                            &bio,
                            kw,
                            FontId::proportional(tokens.fs(12.5)),
                            tokens.on_surface_variant,
                            hl_col,
                            info_w,
                        );
                        ui.label(sign_job);
                    } else {
                        ui.label(
                            RichText::new(bio)
                                .size(tokens.fs(12.5))
                                .line_height(Some(tokens.line_h(12.5)))
                                .color(tokens.on_surface_variant),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if m3_button(ui, tokens, "进主页", M3BtnVariant::Tonal).clicked() && u.mid > 0 {
                        state.open_user_space(u.mid);
                    }
                });
            });
        });
    });
    ui.add_space(8.0);
}

/// Accent blue highlight color for matching search keywords (crisp contrast in both dark & light themes).
pub fn search_highlight_color(tokens: &Md3Tokens) -> Color32 {
    if tokens.is_dark {
        Color32::from_rgb(0x4D, 0xA6, 0xFF)
    } else {
        Color32::from_rgb(0x00, 0x68, 0xD6)
    }
}

/// Format a Unix timestamp into concise YouTube-style relative time ("4周前", "2天前", "3小时前").
pub fn format_relative_time(pubdate: i64) -> String {
    if pubdate <= 0 {
        return String::new();
    }
    let now = chrono::Utc::now().timestamp();
    let diff = (now - pubdate).max(0);
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3600 {
        format!("{}分钟前", diff / 60)
    } else if diff < 86400 {
        format!("{}小时前", diff / 3600)
    } else if diff < 86400 * 7 {
        format!("{}天前", diff / 86400)
    } else if diff < 86400 * 30 {
        format!("{}周前", diff / (86400 * 7))
    } else if diff < 86400 * 365 {
        format!("{}个月前", diff / (86400 * 30))
    } else {
        format!("{}年前", diff / (86400 * 365))
    }
}

/// YouTube-inspired M3E Video Card Grid:
/// - Clean 16:9 thumbnail with bottom-right duration pill + smooth hover ambient backdrop
/// - Built-in Videoshot hover storyboard preview with bottom progress bar & pointer scrubbing
/// - Below thumbnail: 36px circular UP avatar + 2-line bold title + `UP · ▷ 播放量 · 相对时间` + `⋮` More menu!
pub fn render_video_grid(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    items: &[VideoItem],
    apply_filter: bool,
) {
    render_video_grid_hl(state, ui, tokens, items, apply_filter, None);
}

pub fn render_video_grid_hl(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    items: &[VideoItem],
    apply_filter: bool,
    highlight_kw: Option<&str>,
) {
    // Reserve 10px horizontal breathing margin on both edges so leftmost/rightmost card
    // ambient hover backdrops (`card_rect.expand(8.0)`) are NEVER clipped by ScrollArea!
    let edge_pad = 10.0_f32;
    let avail = (ui.available_width() - edge_pad * 2.0).max(260.0);
    let cols = if state.settings.card_columns > 0 {
        state.settings.card_columns as usize
    } else {
        ((avail / 300.0).floor() as usize).clamp(2, 5)
    };
    let spacing = 18.0;
    let card_w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(200.0);
    let cover_h = (card_w * 9.0 / 16.0).round();
    let title_fs = tokens.fs(14.0);
    let meta_fs = tokens.fs(12.0);
    let title_box_h = (title_fs * 2.85).max(38.0).round();
    let info_h = (title_box_h + meta_fs * 1.55 + 14.0).max(66.0);
    let card_total_h = cover_h + 10.0 + info_h;
    let hl_col = search_highlight_color(tokens);

    let filtered: Vec<&VideoItem> = items
        .iter()
        .filter(|v| {
            if !apply_filter {
                return true;
            }
            !should_filter_video(
                &v.title,
                &v.author_name,
                &state.settings.filter_title_keyword,
                &state.settings.filter_up_keyword,
                &state.settings.filter_blocked_titles,
                &state.settings.filter_blocked_ups,
            )
        })
        .collect();

    let mut open_vid: Option<(String, i64)> = None;
    let mut open_up: Option<i64> = None;
    let mut add_wl: Option<i64> = None;
    let mut block_up: Option<String> = None;
    let mut copy_link: Option<String> = None;
    let mut hovered_card_now: Option<(i64, String, i64)> = None;
    let mut menu_video_item: Option<(VideoItem, String)> = None;

    for (row_idx, row) in filtered.chunks(cols).enumerate() {
        ui.horizontal_top(|ui| {
            ui.add_space(edge_pad);
            ui.spacing_mut().item_spacing.x = spacing;
            for (col_idx, v) in row.iter().enumerate() {
                let item_idx = row_idx * cols + col_idx;
                let resolved_bvid = if !v.bvid.is_empty() {
                    v.bvid.clone()
                } else if v.aid > 0 {
                    bili_api::av_to_bv(v.aid)
                } else {
                    String::new()
                };
                let fade_key = if !resolved_bvid.is_empty() {
                    format!("v:{}", resolved_bvid)
                } else {
                    format!("v:{}", v.aid)
                };
                let card_alpha = state.card_fade_alpha(&fade_key, ui.ctx());
                let cover_tex = state.request_image(&v.cover, ui.ctx());
                let face_tex = state.resolve_up_face(v.author_mid, &v.author_face, ui.ctx());
                let is_followed = v.is_followed
                    || (v.author_mid > 0 && state.followed_mids.contains(&v.author_mid));

                if state
                    .card_menu_open
                    .as_ref()
                    .is_some_and(|(k, _)| *k == fade_key)
                {
                    menu_video_item = Some(((*v).clone(), resolved_bvid.clone()));
                }

                // Allocate full card slot so we can paint YouTube's ambient tinted backdrop behind the ENTIRE card!
                let (card_rect, card_bg_sense) =
                    ui.allocate_exact_size(vec2(card_w, card_total_h), Sense::hover());
                let card_id = ui.make_persistent_id(("yt-card", item_idx, &fade_key));
                let ptr_in_card = ui
                    .ctx()
                    .pointer_latest_pos()
                    .is_some_and(|p| card_rect.expand(4.0).contains(p))
                    && ui.rect_contains_pointer(card_rect.expand(4.0));
                let menu_open_here = state
                    .card_menu_open
                    .as_ref()
                    .is_some_and(|(k, _)| *k == fade_key);
                let is_hovered = card_bg_sense.hovered() || ptr_in_card || menu_open_here;
                let hov_t = spring(
                    ui.ctx(),
                    card_id.with("hov"),
                    if is_hovered { 1.0 } else { 0.0 },
                    SpringSpec::EMPHASIZED_DECELERATE,
                )
                .clamp(0.0, 1.0);

                // YouTube Ambient Hover Card Backdrop (single shared primitive across all card grids!)
                paint_ambient_card_backdrop(
                    ui.painter(),
                    card_rect.expand(8.0 * hov_t),
                    tokens,
                    hov_t,
                    card_alpha,
                    14,
                );

                ui.scope_builder(
                    egui::UiBuilder::new()
                        .id_salt(("yt-card-body", item_idx, &fade_key))
                        .max_rect(card_rect),
                    |ui| {
                        if card_alpha < 0.999 {
                            ui.set_opacity(card_alpha);
                        }
                        ui.set_width(card_w);

                        // 1. Clean 16:9 Thumbnail with YouTube-exact Hover Preview:
                        // - Auto-plays smoothly without cursor jumping;
                        // - Only dragging/clicking the bottom progress bar controls progress (with mini storyboard popup!);
                        // - Top-right Volume mute/unmute & CC subtitle toggle buttons!
                        let thumb_rect = Rect::from_min_size(card_rect.min, vec2(card_w, cover_h));
                        let r = CornerRadius::same(crate::theme::SHAPE_MD as u8);

                        // Register base thumbnail click FIRST so overlay Volume/CC/Scrub widgets
                        // registered AFTER sit on top in egui hit-testing and receive clicks cleanly!
                        let thumb_resp =
                            ui.interact(thumb_rect, card_id.with("thumb"), Sense::click());

                        let is_preview_target = state.hover_preview.as_ref().is_some_and(|hp| {
                            hp.aid == v.aid && hp.started_at.elapsed().as_secs_f32() >= 0.35
                        });

                        // Interactive overlay rects (registered AFTER thumb_resp so buttons & scrub bar win hit-testing!)
                        let mut overlay_consumed_click = false;
                        let vol_rect = Rect::from_min_size(
                            pos2(thumb_rect.right() - 38.0, thumb_rect.top() + 8.0),
                            vec2(30.0, 30.0),
                        );
                        let cc_rect = Rect::from_min_size(
                            pos2(thumb_rect.right() - 38.0, thumb_rect.top() + 44.0),
                            vec2(30.0, 24.0),
                        );
                        let bar_hit_rect = Rect::from_min_max(
                            pos2(thumb_rect.left() + 6.0, thumb_rect.bottom() - 16.0),
                            pos2(thumb_rect.right() - 6.0, thumb_rect.bottom()),
                        );

                        let mut bar_hovered = false;
                        let mut bar_hover_frac: Option<f32> = None;
                        let mut bar_seek_frac: Option<f32> = None;
                        let mut vol_resp_opt = None;
                        let mut cc_resp_opt = None;

                        if is_preview_target {
                            let vol_resp = ui.interact(vol_rect, card_id.with("p_vol"), Sense::click());
                            if vol_resp.clicked() {
                                overlay_consumed_click = true;
                                state.hover_muted = !state.hover_muted;
                                if let Some(ref mpv) = state.hover_mpv {
                                    let _ = mpv.set_mute(state.hover_muted || state.player.window_open);
                                    let _ = mpv.set_volume(state.settings.player_volume);
                                }
                            }
                            vol_resp_opt = Some(vol_resp);

                            let cc_resp = ui.interact(cc_rect, card_id.with("p_cc"), Sense::click());
                            if cc_resp.clicked() {
                                overlay_consumed_click = true;
                                state.hover_cc_enabled = !state.hover_cc_enabled;
                            }
                            cc_resp_opt = Some(cc_resp);

                            let bar_resp =
                                ui.interact(bar_hit_rect, card_id.with("p_bar"), Sense::click_and_drag());
                            if bar_resp.hovered() || bar_resp.dragged() {
                                bar_hovered = true;
                                if let Some(ptr) = ui.ctx().pointer_latest_pos() {
                                    let f = ((ptr.x - bar_hit_rect.left())
                                        / bar_hit_rect.width().max(1.0))
                                    .clamp(0.0, 0.999);
                                    bar_hover_frac = Some(f);
                                    if bar_resp.clicked() || bar_resp.dragged() {
                                        overlay_consumed_click = true;
                                        bar_seek_frac = Some(f);
                                    }
                                }
                            }
                        }

                        let vol_hov_any = vol_resp_opt.as_ref().is_some_and(|r| r.hovered());
                        let cc_hov_any = cc_resp_opt.as_ref().is_some_and(|r| r.hovered());
                        let ptr_in_thumb = !menu_open_here
                            && (thumb_resp.hovered()
                                || vol_hov_any
                                || cc_hov_any
                                || bar_hovered
                                || ui.rect_contains_pointer(thumb_rect));
                        if ptr_in_thumb && v.aid > 0 {
                            hovered_card_now = Some((v.aid, resolved_bvid.clone(), v.cid));
                        }

                        // Apply seek ONLY when user explicitly clicked or dragged the bottom progress bar!
                        if let Some(sf) = bar_seek_frac {
                            let dur = state
                                .hover_mpv
                                .as_ref()
                                .map(|m| m.state().duration)
                                .filter(|&d| d > 0.5)
                                .unwrap_or(v.duration_sec.max(1) as f64);
                            let target_sec = sf as f64 * dur;
                            if let Some(ref mpv) = state.hover_mpv {
                                let _ = mpv.seek_absolute_fast(target_sec);
                            }
                            if let Some(ref mut hp) = state.hover_preview {
                                hp.scrub_frac = Some(sf);
                            }
                        }

                        // Paint thumbnail layer: Live hover video frame -> Videoshot fallback -> Static cover
                        let mut preview_drawn = false;
                        let mut cur_frac: Option<f32> = None;
                        let mut cur_sec: f64 = 0.0;
                        let mut total_dur: f64 = v.duration_sec.max(1) as f64;

                        if is_preview_target {
                            // 1) Try live libmpv software video frame first (do NOT gate on `!mpv_st.idle`!)
                            let stream_loaded = state
                                .hover_preview
                                .as_ref()
                                .is_some_and(|hp| hp.stream_loaded);
                            if stream_loaded {
                                if let Some(ref mpv) = state.hover_mpv.clone() {
                                    let mpv_st = mpv.state();
                                    if mpv_st.duration > 0.5 {
                                        total_dur = mpv_st.duration;
                                    }
                                    if let Some((vtid, _)) = state
                                        .hover_renderer
                                        .lock()
                                        .update_and_get(ui.ctx(), mpv, 480, 270, false, false)
                                    {
                                        let uv = cover_aspect_uv(ui.ctx(), vtid, thumb_rect);
                                        ui.painter().add(egui::Shape::Rect(
                                            egui::epaint::RectShape::filled(thumb_rect, r, Color32::WHITE)
                                                .with_texture(vtid, uv),
                                        ));
                                        preview_drawn = true;
                                        cur_sec = mpv_st.position.max(0.0);
                                        cur_frac = Some((cur_sec / total_dur.max(0.1)).clamp(0.0, 1.0) as f32);
                                        ui.ctx().request_repaint();
                                    }
                                }
                            }

                            // 2) Seamless fallback to auto-playing Videoshot storyboard while video stream starts!
                            if !preview_drawn {
                                if let Some(Some(vs)) = state.videoshot_cache.get(&v.aid).cloned() {
                                    let per_sheet = (vs.img_x_len.max(1) * vs.img_y_len.max(1)) as usize;
                                    let total_frames = if !vs.index_sec.is_empty() {
                                        vs.index_sec.len()
                                    } else {
                                        vs.images.len() * per_sheet
                                    };
                                    if total_frames > 0 && !vs.images.is_empty() {
                                        let frac = if let Some(sf) =
                                            state.hover_preview.as_ref().and_then(|hp| hp.scrub_frac)
                                        {
                                            sf.clamp(0.0, 0.999)
                                        } else {
                                            let elapsed = state
                                                .hover_preview
                                                .as_ref()
                                                .map(|hp| (hp.started_at.elapsed().as_secs_f32() - 0.40).max(0.0))
                                                .unwrap_or(0.0);
                                            let cycle = (total_frames as f32 / 1.8).clamp(6.0, 32.0);
                                            (elapsed % cycle) / cycle
                                        };
                                        let frame_idx = ((frac * total_frames as f32).floor() as usize)
                                            .min(total_frames - 1);
                                        let sheet_idx = (frame_idx / per_sheet).min(vs.images.len() - 1);
                                        let in_sheet = frame_idx % per_sheet;
                                        let col = in_sheet % vs.img_x_len.max(1) as usize;
                                        let row_i = in_sheet / vs.img_x_len.max(1) as usize;
                                        if let Some(sheet_tid) =
                                            state.request_image_original(&vs.images[sheet_idx], ui.ctx())
                                        {
                                            let u0 = col as f32 / vs.img_x_len.max(1) as f32;
                                            let u1 = (col + 1) as f32 / vs.img_x_len.max(1) as f32;
                                            let v0 = row_i as f32 / vs.img_y_len.max(1) as f32;
                                            let v1 = (row_i + 1) as f32 / vs.img_y_len.max(1) as f32;
                                            let uv = Rect::from_min_max(pos2(u0, v0), pos2(u1, v1));
                                            ui.painter().add(egui::Shape::Rect(
                                                egui::epaint::RectShape::filled(thumb_rect, r, Color32::WHITE)
                                                    .with_texture(sheet_tid, uv),
                                            ));
                                            preview_drawn = true;
                                            cur_frac = Some(frac);
                                            cur_sec = vs
                                                .index_sec
                                                .get(frame_idx)
                                                .copied()
                                                .map(|s| s as f64)
                                                .unwrap_or(frac as f64 * total_dur);
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                }
                            }
                        }

                        if !preview_drawn {
                            paint_cover_image(
                                state,
                                ui,
                                thumb_rect,
                                r,
                                cover_tex,
                                tokens.surface_container_high,
                            );
                        }

                        // YouTube Hover Overlays: Top-right Volume & CC buttons + Live CC captions + Interactive bottom progress bar!
                        if is_preview_target {
                            // Top-right Volume / Mute circular pill
                            let vol_hov = vol_resp_opt.as_ref().is_some_and(|r| r.hovered());
                            ui.painter().rect_filled(
                                vol_rect,
                                CornerRadius::same(15),
                                Color32::from_rgba_unmultiplied(12, 12, 16, if vol_hov { 225 } else { 175 }),
                            );
                            draw_m3_icon(
                                ui.painter(),
                                vol_rect.center(),
                                if state.hover_muted { M3Icon::VolumeMute } else { M3Icon::Volume },
                                Color32::WHITE,
                                15.0,
                            );
                            if let Some(vr) = vol_resp_opt {
                                vr.on_hover_text(if state.hover_muted { "取消静音" } else { "静音" });
                            }

                            // Top-right CC Subtitle badge pill (white fill when ON, dark translucent when OFF!)
                            let cc_hov = cc_resp_opt.as_ref().is_some_and(|r| r.hovered());
                            let (cc_bg, cc_fg) = if state.hover_cc_enabled {
                                (Color32::from_rgba_unmultiplied(255, 255, 255, 238), Color32::from_rgb(18, 18, 22))
                            } else {
                                (Color32::from_rgba_unmultiplied(12, 12, 16, if cc_hov { 225 } else { 175 }), Color32::WHITE)
                            };
                            ui.painter().rect_filled(cc_rect, CornerRadius::same(6), cc_bg);
                            draw_m3_icon(ui.painter(), cc_rect.center(), M3Icon::Subtitle, cc_fg, 16.0);
                            if let Some(cr) = cc_resp_opt {
                                cr.on_hover_text(if state.hover_cc_enabled { "关闭 CC 字幕" } else { "开启 CC 字幕" });
                            }

                            // Live CC subtitle caption box near bottom of thumbnail
                            if state.hover_cc_enabled {
                                if let Some(ref hp) = state.hover_preview {
                                    if let Some(cue) = hp
                                        .subtitle_cues
                                        .iter()
                                        .find(|c| cur_sec >= c.from_sec && cur_sec <= c.to_sec)
                                    {
                                        let sub_w = (thumb_rect.width() - 28.0).max(80.0);
                                        let sg = ui.painter().layout(
                                            cue.content.clone(),
                                            FontId::new(tokens.fs(12.0), font_medium()),
                                            Color32::WHITE,
                                            sub_w,
                                        );
                                        let box_sz = sg.size() + vec2(14.0, 8.0);
                                        let cap_rect = Rect::from_min_size(
                                            pos2(
                                                thumb_rect.left() + 10.0,
                                                (thumb_rect.bottom() - box_sz.y - 18.0).max(thumb_rect.top() + 8.0),
                                            ),
                                            box_sz,
                                        );
                                        ui.painter().rect_filled(
                                            cap_rect,
                                            CornerRadius::same(6),
                                            Color32::from_black_alpha(188),
                                        );
                                        ui.painter().galley(cap_rect.min + vec2(7.0, 4.0), sg, Color32::WHITE);
                                    }
                                }
                            }

                            // Interactive bottom progress bar (YouTube red-accent + thumb knob on bar hover/drag!)
                            let track_h = if bar_hovered { 4.5_f32 } else { 3.0_f32 };
                            let track_y = thumb_rect.bottom() - 6.0;
                            let track_rect = Rect::from_min_max(
                                pos2(bar_hit_rect.left(), track_y - track_h * 0.5),
                                pos2(bar_hit_rect.right(), track_y + track_h * 0.5),
                            );
                            ui.painter().rect_filled(
                                track_rect,
                                CornerRadius::same(2),
                                Color32::from_white_alpha(95),
                            );
                            let disp_frac = bar_hover_frac.or(cur_frac).unwrap_or(0.0).clamp(0.0, 1.0);
                            if disp_frac > 0.002 {
                                let fill_w = (track_rect.width() * disp_frac).max(4.0);
                                let fill_rect = Rect::from_min_size(track_rect.min, vec2(fill_w, track_h));
                                ui.painter().rect_filled(
                                    fill_rect,
                                    CornerRadius::same(2),
                                    Color32::from_rgb(0xFF, 0x1E, 0x4D),
                                );
                            }
                            if bar_hovered {
                                let knob_x = track_rect.left() + track_rect.width() * disp_frac;
                                ui.painter().circle_filled(
                                    pos2(knob_x, track_y),
                                    5.5,
                                    Color32::from_rgb(0xFF, 0x1E, 0x4D),
                                );
                                // Floating YouTube-style mini storyboard preview box above the scrub bar!
                                if let Some(hf) = bar_hover_frac {
                                    let preview_sec = (hf as f64 * total_dur).round() as i64;
                                    let mini_w = 112.0_f32.min(thumb_rect.width() - 16.0);
                                    let mini_h = (mini_w * 9.0 / 16.0).round();
                                    let cx = knob_x.clamp(
                                        thumb_rect.left() + mini_w * 0.5 + 8.0,
                                        thumb_rect.right() - mini_w * 0.5 - 8.0,
                                    );
                                    let mini_rect = Rect::from_min_size(
                                        pos2(cx - mini_w * 0.5, (track_y - mini_h - 26.0).max(thumb_rect.top() + 6.0)),
                                        vec2(mini_w, mini_h),
                                    );
                                    ui.painter().rect_filled(mini_rect, CornerRadius::same(6), Color32::from_rgb(16, 16, 20));
                                    if let Some(Some(vs)) = state.videoshot_cache.get(&v.aid).cloned() {
                                        let per_sheet = (vs.img_x_len.max(1) * vs.img_y_len.max(1)) as usize;
                                        let total_frames = if !vs.index_sec.is_empty() {
                                            vs.index_sec.len()
                                        } else {
                                            vs.images.len() * per_sheet
                                        };
                                        if total_frames > 0 && !vs.images.is_empty() {
                                            let fi = ((hf * total_frames as f32).floor() as usize).min(total_frames - 1);
                                            let si = (fi / per_sheet).min(vs.images.len() - 1);
                                            let ins = fi % per_sheet;
                                            let col = ins % vs.img_x_len.max(1) as usize;
                                            let row_i = ins / vs.img_x_len.max(1) as usize;
                                            if let Some(stid) = state.request_image_original(&vs.images[si], ui.ctx()) {
                                                let uv = Rect::from_min_max(
                                                    pos2(col as f32 / vs.img_x_len.max(1) as f32, row_i as f32 / vs.img_y_len.max(1) as f32),
                                                    pos2((col + 1) as f32 / vs.img_x_len.max(1) as f32, (row_i + 1) as f32 / vs.img_y_len.max(1) as f32),
                                                );
                                                ui.painter().add(egui::Shape::Rect(
                                                    egui::epaint::RectShape::filled(mini_rect, CornerRadius::same(6), Color32::WHITE)
                                                        .with_texture(stid, uv),
                                                ));
                                            }
                                        }
                                    }
                                    ui.painter().rect_stroke(
                                        mini_rect,
                                        CornerRadius::same(6),
                                        Stroke::new(1.5_f32, Color32::WHITE),
                                        StrokeKind::Outside,
                                    );
                                    let ts_g = ui.painter().layout_no_wrap(
                                        format_duration(preview_sec),
                                        FontId::new(tokens.fs(11.0), font_medium()),
                                        Color32::WHITE,
                                    );
                                    let ts_pill = Rect::from_center_size(
                                        pos2(cx, mini_rect.bottom() + 10.0),
                                        ts_g.size() + vec2(10.0, 3.0),
                                    );
                                    ui.painter().rect_filled(ts_pill, CornerRadius::same(4), Color32::from_black_alpha(200));
                                    ui.painter().galley(ts_pill.center() - ts_g.size() * 0.5, ts_g, Color32::WHITE);
                                }
                            }
                        }

                        // Bottom-right duration badge (single shared primitive!)
                        if !bar_hovered {
                            paint_duration_pill(
                                ui.painter(),
                                tokens,
                                thumb_rect,
                                v.duration_sec,
                                if is_preview_target { 11.0 } else { 7.0 },
                            );
                        }

                        if thumb_resp.clicked() && !overlay_consumed_click && !resolved_bvid.is_empty() {
                            open_vid = Some((resolved_bvid.clone(), v.cid));
                        }
                        thumb_resp.context_menu(|ui| {
                            if !resolved_bvid.is_empty() && ui.button("播放视频").clicked() {
                                open_vid = Some((resolved_bvid.clone(), v.cid));
                                ui.close_menu();
                            }
                            if v.aid > 0 && ui.button("保存到“稍后再看”").clicked() {
                                add_wl = Some(v.aid);
                                ui.close_menu();
                            }
                            if v.author_mid > 0 && ui.button("打开 UP 主主页").clicked() {
                                open_up = Some(v.author_mid);
                                ui.close_menu();
                            }
                            if !resolved_bvid.is_empty() && ui.button("分享（复制链接）").clicked() {
                                copy_link = Some(format!("https://www.bilibili.com/video/{}", resolved_bvid));
                                ui.close_menu();
                            }
                            if !v.author_name.is_empty() && ui.button("不要推荐此 UP 主").clicked() {
                                block_up = Some(v.author_name.clone());
                                ui.close_menu();
                            }
                        });

                        // 2. YouTube-Style 3-Column Info Row below thumbnail: [36px Avatar] [2-line Title + Meta] [⋮ Menu]
                        let info_top = thumb_rect.bottom() + 10.0;
                        let av_sz = 36.0_f32;
                        let av_rect = Rect::from_min_size(pos2(card_rect.left(), info_top + 1.0), vec2(av_sz, av_sz));
                        let av_resp = ui.interact(av_rect, card_id.with("av"), Sense::click());
                        let av_r = CornerRadius::same((av_sz * 0.5).ceil() as u8);
                        if let Some(tid) = face_tex {
                            let fade = state.texture_fade_alpha(tid, ui.ctx());
                            if fade < 0.999 {
                                ui.painter().rect_filled(av_rect, av_r, tokens.primary_container);
                            }
                            let uv = cover_aspect_uv(ui.ctx(), tid, av_rect);
                            let tint = Color32::from_white_alpha((fade * 255.0).round() as u8);
                            ui.painter().add(egui::Shape::Rect(
                                egui::epaint::RectShape::filled(av_rect, av_r, tint)
                                    .with_texture(tid, uv),
                            ));
                        } else {
                            ui.painter().rect_filled(av_rect, av_r, tokens.primary_container);
                            let initial = v
                                .author_name
                                .chars()
                                .next()
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "U".into());
                            ui.painter().text(
                                av_rect.center(),
                                Align2::CENTER_CENTER,
                                initial,
                                FontId::new(15.0, font_medium()),
                                tokens.on_primary_container,
                            );
                        }
                        if av_resp.clicked() && v.author_mid > 0 {
                            open_up = Some(v.author_mid);
                        }

                        // Right `⋮` MoreVert button (28x28 circular hover!)
                        let more_sz = 28.0_f32;
                        let more_rect = Rect::from_min_size(
                            pos2(card_rect.right() - more_sz, info_top),
                            vec2(more_sz, more_sz),
                        );
                        let more_resp = ui.interact(more_rect, card_id.with("more"), Sense::click());
                        if more_resp.hovered() || menu_open_here {
                            ui.painter().rect_filled(
                                more_rect,
                                CornerRadius::same((more_sz * 0.5) as u8),
                                Color32::from_rgba_unmultiplied(
                                    tokens.on_surface.r(),
                                    tokens.on_surface.g(),
                                    tokens.on_surface.b(),
                                    if menu_open_here { 38 } else { 22 },
                                ),
                            );
                        }
                        draw_m3_icon(
                            ui.painter(),
                            more_rect.center(),
                            M3Icon::MoreVert,
                            if more_resp.hovered() || menu_open_here {
                                tokens.on_surface
                            } else {
                                tokens.on_surface_variant
                            },
                            15.0,
                        );
                        if more_resp.on_hover_text("更多操作").clicked() {
                            if menu_open_here {
                                state.card_menu_open = None;
                            } else {
                                state.card_menu_open =
                                    Some((fade_key.clone(), pos2(more_rect.right(), more_rect.bottom() + 4.0)));
                            }
                        }

                        // Middle column: 2-line Title (single shared clamped title primitive!)
                        let text_left = av_rect.right() + 10.0;
                        let text_w = (more_rect.left() - text_left - 4.0).max(60.0);
                        let title_rect = Rect::from_min_size(pos2(text_left, info_top), vec2(text_w, title_box_h));
                        let title_resp = ui.interact(title_rect, card_id.with("title"), Sense::click());
                        let actual_title_h = paint_clamped_title(
                            ui.painter(),
                            title_rect,
                            &v.title,
                            title_fs,
                            tokens.on_surface,
                            highlight_kw,
                            hl_col,
                            2,
                        );
                        if title_resp.clicked() && !resolved_bvid.is_empty() {
                            open_vid = Some((resolved_bvid.clone(), v.cid));
                        }

                        // Metadata line painted with crisp vector checkmark (for followed UPs) + crisp hollow vector play triangle (NO □!)
                        let meta_y = info_top + actual_title_h + 4.0;
                        let meta_h = (meta_fs * 1.45).max(16.0);
                        let meta_rect = Rect::from_min_size(pos2(text_left, meta_y), vec2(text_w, meta_h));
                        let meta_resp = ui.interact(meta_rect, card_id.with("meta"), Sense::click());
                        let meta_painter = ui.painter().with_clip_rect(meta_rect);
                        let cy = meta_rect.center().y;
                        let meta_font = FontId::proportional(meta_fs);

                        let rel_t = format_relative_time(v.pubdate);
                        let view_s = if v.view_count > 0 {
                            format_count(v.view_count)
                        } else {
                            String::new()
                        };
                        let view_g = if !view_s.is_empty() {
                            Some(meta_painter.layout_no_wrap(view_s, meta_font.clone(), tokens.on_surface_variant))
                        } else {
                            None
                        };
                        let rel_g = if !rel_t.is_empty() {
                            Some(meta_painter.layout_no_wrap(rel_t, meta_font.clone(), tokens.on_surface_variant))
                        } else {
                            None
                        };
                        let right_reserve = view_g.as_ref().map(|g| 16.0 + g.size().x).unwrap_or(0.0)
                            + rel_g.as_ref().map(|g| 7.0 + g.size().x).unwrap_or(0.0)
                            + if is_followed { 18.0 } else { 0.0 };
                        let max_name_w = (text_w - right_reserve).max(46.0);

                        let mut name_job = if let Some(kw) = highlight_kw.filter(|k| !k.is_empty()) {
                            build_highlighted_layout_job(
                                &v.author_name,
                                kw,
                                meta_font.clone(),
                                tokens.on_surface_variant,
                                hl_col,
                                max_name_w,
                            )
                        } else {
                            let mut j = egui::text::LayoutJob::default();
                            j.wrap.max_width = max_name_w;
                            j.append(
                                &v.author_name,
                                0.0,
                                egui::TextFormat::simple(meta_font.clone(), tokens.on_surface_variant),
                            );
                            j
                        };
                        name_job.wrap.max_rows = 1;
                        name_job.wrap.break_anywhere = true;
                        let name_g = meta_painter.layout_job(name_job);
                        let name_draw_w = name_g.size().x.min(max_name_w);
                        let name_clip = Rect::from_min_size(pos2(text_left, meta_rect.top()), vec2(name_draw_w, meta_h));
                        meta_painter.with_clip_rect(name_clip).galley(
                            pos2(text_left, cy - name_g.size().y * 0.5),
                            name_g,
                            tokens.on_surface_variant,
                        );
                        let mut cur_x = text_left + name_draw_w;

                        // Followed account circular checkmark badge (`sanchezae ✔`)!
                        if is_followed {
                            cur_x += 9.0;
                            draw_followed_check_badge(
                                &meta_painter,
                                pos2(cur_x, cy + 0.5),
                                5.6,
                                tokens.on_surface_variant,
                                tokens.surface,
                            );
                            cur_x += 7.0;
                        }

                        // Crisp hollow vector play triangle + view count (replaces Unicode ▷ so NEVER renders as □!)
                        if let Some(vg) = view_g {
                            cur_x += 8.0;
                            draw_hollow_play_triangle(
                                &meta_painter,
                                pos2(cur_x + 3.0, cy + 0.5),
                                7.2,
                                tokens.on_surface_variant,
                            );
                            cur_x += 10.0;
                            let vw = vg.size().x;
                            meta_painter.galley(
                                pos2(cur_x, cy - vg.size().y * 0.5),
                                vg,
                                tokens.on_surface_variant,
                            );
                            cur_x += vw;
                        }

                        // Relative publish time (`7小时前` / `3天前`)
                        if let Some(rg) = rel_g {
                            cur_x += 7.0;
                            meta_painter.galley(
                                pos2(cur_x, cy - rg.size().y * 0.5),
                                rg,
                                tokens.on_surface_variant,
                            );
                        }

                        if meta_resp.clicked() && v.author_mid > 0 {
                            open_up = Some(v.author_mid);
                        }
                    },
                );
            }
        });
        ui.add_space(18.0);
    }

    // Update YouTube live video + videoshot hover preview state machine
    if let Some((aid, bvid, cid)) = hovered_card_now {
        let same = state.hover_preview.as_ref().is_some_and(|hp| hp.aid == aid);
        if !same {
            // Switch preview target cleanly
            if let Some(ref mpv) = state.hover_mpv {
                let _ = mpv.set_mute(true);
                let _ = mpv.stop();
            }
            state.hover_renderer.lock().clear();
            state.hover_preview = Some(crate::state::HoverPreviewState {
                aid,
                bvid,
                cid,
                started_at: Instant::now(),
                last_seen_at: Instant::now(),
                requested: false,
                stream_loaded: false,
                scrub_frac: None,
                subtitle_cues: Vec::new(),
            });
            ui.ctx().request_repaint_after(Duration::from_millis(420));
        } else if let Some(ref mut hp) = state.hover_preview {
            hp.last_seen_at = Instant::now();
            let elapsed = hp.started_at.elapsed().as_secs_f32();
            if elapsed < 0.35 {
                ui.ctx().request_repaint_after(Duration::from_millis(80));
            } else if !hp.requested {
                hp.requested = true;
                let req_bvid = hp.bvid.clone();
                state.send(AppCmd::LoadCardHoverPreview {
                    aid,
                    bvid: req_bvid,
                    cid,
                });
            }
        }
    } else if let Some(ref hp) = state.hover_preview {
        // Brief 140ms grace window so crossing between thumbnail & overlay controls doesn't flicker
        if hp.last_seen_at.elapsed() >= Duration::from_millis(140) {
            state.stop_hover_preview();
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
    }

    // Floating YouTube-style `⋮` More Menu popup!
    if let (Some((_, anchor_tr)), Some((mv, mv_bvid))) = (state.card_menu_open.clone(), menu_video_item) {
        let menu_w = 196.0_f32;
        let screen = ui.ctx().screen_rect();
        let pos_x = (anchor_tr.x - menu_w).clamp(screen.left() + 8.0, screen.right() - menu_w - 8.0);
        let pos_y = anchor_tr.y.clamp(screen.top() + 8.0, screen.bottom() - 210.0);
        let mut close_menu = false;
        let area_resp = Area::new(Id::new("yt_card_more_menu"))
            .order(Order::Foreground)
            .fixed_pos(pos2(pos_x, pos_y))
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(tokens.surface_container_highest)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(6, 6))
                    .show(ui, |ui| {
                        ui.set_width(menu_w - 12.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let mut menu_row = |ui: &mut egui::Ui, icon: M3Icon, label: &str| -> bool {
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(8),
                                    Md3Tokens::state_layer(tokens.surface_container_highest, tokens.on_surface, STATE_HOVER),
                                );
                            }
                            draw_m3_icon(ui.painter(), pos2(r.left() + 18.0, r.center().y), icon, tokens.on_surface, 15.0);
                            ui.painter().text(
                                pos2(r.left() + 38.0, r.center().y),
                                Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(tokens.fs(13.0)),
                                tokens.on_surface,
                            );
                            resp.clicked()
                        };
                        if !mv_bvid.is_empty() && menu_row(ui, M3Icon::Play, "播放视频") {
                            open_vid = Some((mv_bvid.clone(), mv.cid));
                            close_menu = true;
                        }
                        if mv.aid > 0 && menu_row(ui, M3Icon::WatchLater, "保存到“稍后再看”") {
                            add_wl = Some(mv.aid);
                            close_menu = true;
                        }
                        if mv.author_mid > 0 && menu_row(ui, M3Icon::Home, "打开 UP 主主页") {
                            open_up = Some(mv.author_mid);
                            close_menu = true;
                        }
                        if !mv_bvid.is_empty() && menu_row(ui, M3Icon::Share, "分享（复制链接）") {
                            copy_link = Some(format!("https://www.bilibili.com/video/{}", mv_bvid));
                            close_menu = true;
                        }
                        if !mv.author_name.is_empty() && menu_row(ui, M3Icon::Close, "不要推荐此 UP 主") {
                            block_up = Some(mv.author_name.clone());
                            close_menu = true;
                        }
                    });
            });
        if close_menu {
            state.card_menu_open = None;
        } else if ui.ctx().input(|i| i.pointer.any_pressed())
            && let Some(ptr) = ui.ctx().pointer_latest_pos()
            && !area_resp.response.rect.contains(ptr)
        {
            state.card_menu_open = None;
        }
    }

    if let Some((bvid, cid)) = open_vid {
        state.card_menu_open = None;
        state.open_video(bvid, cid);
    }
    if let Some(mid) = open_up {
        state.card_menu_open = None;
        state.open_user_space(mid);
    }
    if let Some(aid) = add_wl {
        state.send(AppCmd::AddWatchLater(aid));
    }
    if let Some(link) = copy_link {
        ui.ctx().copy_text(link);
        state.show_toast("已复制视频链接");
    }
    if let Some(up) = block_up {
        if !state.settings.filter_blocked_ups.contains(&up) {
            state.settings.filter_blocked_ups.push(up.clone());
            state.save_settings();
            state.show_toast(format!("已屏蔽 UP 主「{}」", up));
        }
    }
}

pub fn render_live_grid(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    rooms: &[LiveRoomItem],
) {
    render_live_grid_hl(state, ui, tokens, rooms, None);
}

pub fn render_live_grid_hl(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    rooms: &[LiveRoomItem],
    highlight_kw: Option<&str>,
) {
    let edge_pad = 10.0_f32;
    let avail = (ui.available_width() - edge_pad * 2.0).max(260.0);
    let cols = ((avail / 270.0).floor() as usize).clamp(2, 5);
    let spacing = 18.0;
    let card_w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(190.0);
    let cover_h = (card_w * 9.0 / 16.0).round();
    let title_fs = tokens.fs(14.0);
    let meta_fs = tokens.fs(12.0);
    let title_box_h = (title_fs * 2.85).max(38.0).round();
    let info_h = (title_box_h + meta_fs * 1.55 + 12.0).max(64.0);
    let card_total_h = cover_h + 10.0 + info_h;
    let hl_col = search_highlight_color(tokens);
    let mut open_room = None;

    for (row_idx, row) in rooms.chunks(cols).enumerate() {
        ui.horizontal_top(|ui| {
            ui.add_space(edge_pad);
            ui.spacing_mut().item_spacing.x = spacing;
            for (col_idx, r) in row.iter().enumerate() {
                let item_idx = row_idx * cols + col_idx;
                let card_alpha = state.card_fade_alpha(&format!("l:{}", r.room_id), ui.ctx());
                let tex = state.request_image(&r.cover, ui.ctx());
                let face_tex = state.request_image(&r.face, ui.ctx());
                let (card_rect, card_resp) =
                    ui.allocate_exact_size(vec2(card_w, card_total_h), Sense::click());
                let card_id = ui.make_persistent_id(("yt-live-card", item_idx, r.room_id));
                let hov_t = spring(
                    ui.ctx(),
                    card_id.with("hov"),
                    if card_resp.hovered() { 1.0 } else { 0.0 },
                    SpringSpec::EMPHASIZED_DECELERATE,
                )
                .clamp(0.0, 1.0);
                paint_ambient_card_backdrop(
                    ui.painter(),
                    card_rect.expand(8.0 * hov_t),
                    tokens,
                    hov_t,
                    card_alpha,
                    14,
                );

                let thumb_rect = Rect::from_min_size(card_rect.min, vec2(card_w, cover_h));
                let cr = CornerRadius::same(crate::theme::SHAPE_MD as u8);
                paint_cover_image(state, ui, thumb_rect, cr, tex, tokens.surface_container_high);

                // Bottom-right LIVE red pill (YouTube Live style!)
                let lg = ui.painter().layout_no_wrap(
                    format!("LIVE · {}", format_count(r.online)),
                    FontId::new(tokens.fs(11.0), font_medium()),
                    Color32::WHITE,
                );
                let lpill = Rect::from_min_size(
                    pos2(
                        thumb_rect.right() - lg.size().x - 16.0,
                        thumb_rect.bottom() - lg.size().y - 10.0,
                    ),
                    lg.size() + vec2(10.0, 4.0),
                );
                ui.painter().rect_filled(
                    lpill,
                    CornerRadius::same(5),
                    Color32::from_rgba_unmultiplied(220, 38, 60, 225),
                );
                ui.painter().galley(lpill.min + vec2(5.0, 2.0), lg, Color32::WHITE);

                // YouTube-style 36px Avatar + 2-line title + streamer/area metadata
                let info_top = thumb_rect.bottom() + 10.0;
                let av_sz = 36.0_f32;
                let av_rect = Rect::from_min_size(pos2(card_rect.left(), info_top + 1.0), vec2(av_sz, av_sz));
                let av_r = CornerRadius::same((av_sz * 0.5).ceil() as u8);
                paint_cover_image(state, ui, av_rect, av_r, face_tex, tokens.primary_container);

                let text_left = av_rect.right() + 10.0;
                let text_w = (card_rect.right() - text_left).max(60.0);
                let title_font = FontId::new(title_fs, font_medium());
                let mut tjob = if let Some(kw) = highlight_kw.filter(|k| !k.is_empty()) {
                    build_highlighted_layout_job(&r.title, kw, title_font, tokens.on_surface, hl_col, text_w)
                } else {
                    let mut j = egui::text::LayoutJob::default();
                    j.wrap.max_width = text_w;
                    let mut fmt = egui::TextFormat::simple(title_font, tokens.on_surface);
                    fmt.line_height = Some((title_fs * 1.38).round());
                    j.append(&r.title, 0.0, fmt);
                    j
                };
                tjob.wrap.max_rows = 2;
                tjob.wrap.break_anywhere = true;
                tjob.wrap.overflow_character = Some('…');
                let tg = ui.painter().layout_job(tjob);
                let actual_th = tg.size().y.min(title_box_h);
                let trect = Rect::from_min_size(pos2(text_left, info_top), vec2(text_w, title_box_h));
                ui.painter().with_clip_rect(trect).galley(trect.min, tg, tokens.on_surface);

                let meta_txt = if r.area_name.is_empty() {
                    r.uname.clone()
                } else {
                    format!("{} · {}", r.uname, r.area_name)
                };
                let mut mjob = if let Some(kw) = highlight_kw.filter(|k| !k.is_empty()) {
                    build_highlighted_layout_job(&meta_txt, kw, FontId::proportional(meta_fs), tokens.on_surface_variant, hl_col, text_w)
                } else {
                    let mut j = egui::text::LayoutJob::default();
                    j.wrap.max_width = text_w;
                    j.append(&meta_txt, 0.0, egui::TextFormat::simple(FontId::proportional(meta_fs), tokens.on_surface_variant));
                    j
                };
                mjob.wrap.max_rows = 1;
                mjob.wrap.break_anywhere = true;
                mjob.wrap.overflow_character = Some('…');
                let mg = ui.painter().layout_job(mjob);
                let mrect = Rect::from_min_size(pos2(text_left, info_top + actual_th + 4.0), vec2(text_w, meta_fs * 1.45));
                ui.painter().with_clip_rect(mrect).galley(mrect.min, mg, tokens.on_surface_variant);

                if card_resp.clicked() {
                    open_room = Some(r.room_id);
                }
            }
        });
        ui.add_space(18.0);
    }

    if let Some(rid) = open_room {
        state.open_live(rid);
    }
}

pub fn render_bangumi_grid(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    items: &[BangumiItem],
) {
    render_bangumi_grid_hl(state, ui, tokens, items, None);
}

pub fn render_bangumi_grid_hl(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    items: &[BangumiItem],
    highlight_kw: Option<&str>,
) {
    let edge_pad = 10.0_f32;
    let avail = (ui.available_width() - edge_pad * 2.0).max(260.0);
    let cols = ((avail / 180.0).floor() as usize).clamp(3, 7);
    let spacing = 16.0;
    let card_w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(140.0);
    let cover_h = (card_w * 4.0 / 3.0).round();
    let title_fs = tokens.fs(13.5);
    let meta_fs = tokens.fs(11.5);
    let title_box_h = (title_fs * 2.8).max(36.0).round();
    let card_total_h = cover_h + 8.0 + title_box_h + meta_fs * 1.45 + 6.0;
    let hl_col = search_highlight_color(tokens);
    let mut open_sid = None;

    for (row_idx, row) in items.chunks(cols).enumerate() {
        ui.horizontal_top(|ui| {
            ui.add_space(edge_pad);
            ui.spacing_mut().item_spacing.x = spacing;
            for (col_idx, b) in row.iter().enumerate() {
                let item_idx = row_idx * cols + col_idx;
                let card_alpha = state.card_fade_alpha(&format!("b:{}", b.season_id), ui.ctx());
                let tex = state.request_image(&b.cover, ui.ctx());
                let (card_rect, card_resp) =
                    ui.allocate_exact_size(vec2(card_w, card_total_h), Sense::click());
                let card_id = ui.make_persistent_id(("yt-bangumi-card", item_idx, b.season_id));
                let hov_t = spring(
                    ui.ctx(),
                    card_id.with("hov"),
                    if card_resp.hovered() { 1.0 } else { 0.0 },
                    SpringSpec::EMPHASIZED_DECELERATE,
                )
                .clamp(0.0, 1.0);
                paint_ambient_card_backdrop(
                    ui.painter(),
                    card_rect.expand(8.0 * hov_t),
                    tokens,
                    hov_t,
                    card_alpha,
                    14,
                );

                let cover_rect = Rect::from_min_size(card_rect.min, vec2(card_w, cover_h));
                let cr = CornerRadius::same(crate::theme::SHAPE_MD as u8);
                paint_cover_image(state, ui, cover_rect, cr, tex, tokens.surface_container_high);

                // Bottom-right score/badge pill matching YouTube/M3E card rhythm
                let badge_txt = if !b.score.is_empty() {
                    format!("{}分", b.score)
                } else {
                    b.badge.clone()
                };
                if !badge_txt.is_empty() {
                    let bg_g = ui.painter().layout_no_wrap(
                        badge_txt,
                        FontId::new(tokens.fs(11.0), font_medium()),
                        Color32::WHITE,
                    );
                    let pill = Rect::from_min_size(
                        pos2(
                            cover_rect.right() - bg_g.size().x - 14.0,
                            cover_rect.bottom() - bg_g.size().y - 10.0,
                        ),
                        bg_g.size() + vec2(8.0, 4.0),
                    );
                    ui.painter().rect_filled(pill, CornerRadius::same(5), Color32::from_black_alpha(190));
                    ui.painter().galley(pill.min + vec2(4.0, 2.0), bg_g, Color32::WHITE);
                }

                let title_rect = Rect::from_min_size(
                    pos2(card_rect.left(), cover_rect.bottom() + 8.0),
                    vec2(card_w, title_box_h),
                );
                let actual_th = paint_clamped_title(
                    ui.painter(),
                    title_rect,
                    &b.title,
                    title_fs,
                    tokens.on_surface,
                    highlight_kw,
                    hl_col,
                    2,
                );

                let sub = if !b.index_show.is_empty() {
                    &b.index_show
                } else {
                    &b.progress
                };
                if !sub.is_empty() {
                    let sub_rect = Rect::from_min_size(
                        pos2(card_rect.left(), title_rect.top() + actual_th + 3.0),
                        vec2(card_w, meta_fs * 1.45),
                    );
                    let mut sjob = egui::text::LayoutJob::default();
                    sjob.wrap.max_width = card_w;
                    sjob.wrap.max_rows = 1;
                    sjob.wrap.break_anywhere = true;
                    sjob.wrap.overflow_character = Some('…');
                    sjob.append(
                        sub,
                        0.0,
                        egui::TextFormat::simple(FontId::proportional(meta_fs), tokens.on_surface_variant),
                    );
                    let sg = ui.painter().layout_job(sjob);
                    ui.painter().with_clip_rect(sub_rect).galley(sub_rect.min, sg, tokens.on_surface_variant);
                }

                if card_resp.clicked() {
                    open_sid = Some(b.season_id);
                }
            }
        });
        ui.add_space(16.0);
    }

    if let Some(sid) = open_sid {
        state.open_bangumi(sid);
    }
}

/// Native in-app M3E Lightbox Image Viewer (replaces browser redirects when clicking dynamic/comment images).
/// Supports smooth open/close spring scale+fade animation, wheel zoom, drag-to-pan,
/// double-click zoom toggle, keyboard Left/Right/Esc, copy link & open original.
pub fn render_image_viewer_overlay(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
    is_player_vp: bool,
) {
    let want_open = state.image_viewer.open
        && !state.image_viewer.urls.is_empty()
        && state.image_viewer.in_player_viewport == is_player_vp;
    let open_t = spring(
        ctx,
        Id::new(("bili-img-lightbox-open", is_player_vp)),
        if want_open { 1.0 } else { 0.0 },
        SpringSpec { damping: 0.92, stiffness: 300.0 },
    )
    .clamp(0.0, 1.0);

    if (!want_open && open_t < 0.01) || state.image_viewer.urls.is_empty() {
        return;
    }

    let total = state.image_viewer.urls.len();
    if state.image_viewer.index >= total {
        state.image_viewer.index = total - 1;
    }

    // Keyboard Left / Right navigation (only while open)
    if want_open && total > 1 {
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            state.image_viewer.index = (state.image_viewer.index + total - 1) % total;
            state.image_viewer.zoom = 1.0;
            state.image_viewer.pan = Vec2::ZERO;
        } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            state.image_viewer.index = (state.image_viewer.index + 1) % total;
            state.image_viewer.zoom = 1.0;
            state.image_viewer.pan = Vec2::ZERO;
        }
    }

    let cur_url = state.image_viewer.urls[state.image_viewer.index].clone();
    // Request crisp full-res original image (fallback to cached thumbnail while loading!)
    let hi_tex = state.request_image_original(&cur_url, ctx);
    let fallback_tex = if hi_tex.is_none() {
        state.request_image_hd(&cur_url, ctx).or_else(|| state.request_image(&cur_url, ctx))
    } else {
        None
    };
    let active_tex = hi_tex.or(fallback_tex);

    let screen = ctx.screen_rect();
    let mut close_req = false;
    let mut nav_delta: i32 = 0;

    let anim_scale = 0.86 + 0.14 * open_t;
    let alpha_u8 = (open_t * 255.0).round().clamp(0.0, 255.0) as u8;
    let scrim_a = (open_t * 214.0).round().clamp(0.0, 255.0) as u8;

    Area::new(Id::new(("bili_image_lightbox_overlay", is_player_vp)))
        .order(Order::Tooltip)
        .constrain(false)
        .interactable(want_open)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.set_clip_rect(screen);
            let (bg_rect, bg_resp) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
            // Animated dim backdrop scrim
            ui.painter().rect_filled(bg_rect, CornerRadius::ZERO, Color32::from_black_alpha(scrim_a));

            // Scroll wheel zooms image cleanly (when open)
            if want_open {
                let scroll_y = ctx.input(|i| i.raw_scroll_delta.y);
                if scroll_y.abs() > 0.1 {
                    let factor = if scroll_y > 0.0 { 1.14 } else { 1.0 / 1.14 };
                    state.image_viewer.zoom = (state.image_viewer.zoom * factor).clamp(0.5, 5.0);
                    if state.image_viewer.zoom <= 1.02 {
                        state.image_viewer.pan = Vec2::ZERO;
                    }
                }
            }

            // Compute fitted image rectangle with smooth spring open/close scale & vertical settle
            let avail_w = (screen.width() - 120.0).max(200.0);
            let avail_h = (screen.height() - 120.0).max(160.0);
            let mut img_rect = Rect::from_center_size(screen.center(), vec2(320.0, 220.0));
            let y_lift = (1.0 - open_t) * 18.0;

            if let Some(tid) = active_tex {
                let [tw, th] = ctx
                    .tex_manager()
                    .read()
                    .meta(tid)
                    .map(|m| m.size)
                    .unwrap_or([800, 600]);
                let tw = (tw as f32).max(1.0);
                let th = (th as f32).max(1.0);
                let fit = (avail_w / tw).min(avail_h / th).min(1.5);
                let disp_w = tw * fit * state.image_viewer.zoom * anim_scale;
                let disp_h = th * fit * state.image_viewer.zoom * anim_scale;
                img_rect = Rect::from_center_size(
                    screen.center() + state.image_viewer.pan + vec2(0.0, y_lift),
                    vec2(disp_w, disp_h),
                );
                let tex_fade = state.texture_fade_alpha(tid, ctx);
                let img_a = (open_t * tex_fade * 255.0).round().clamp(0.0, 255.0) as u8;
                ui.painter().add(egui::Shape::Rect(
                    egui::epaint::RectShape::filled(
                        img_rect,
                        CornerRadius::same(10),
                        Color32::from_white_alpha(img_a),
                    )
                    .with_texture(tid, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
                ));
            } else {
                crate::theme::draw_m3_polygon_loader(
                    ctx,
                    ui.painter(),
                    Id::new(("lightbox-loader", is_player_vp)),
                    screen.center(),
                    16.0,
                    ctx.input(|i| i.time as f32),
                    Color32::from_rgba_unmultiplied(
                        tokens.primary.r(),
                        tokens.primary.g(),
                        tokens.primary.b(),
                        alpha_u8,
                    ),
                );
                ctx.request_repaint();
            }

            // Drag to pan when zoomed in; double-click toggles 1x <-> 2x; click outside image closes!
            if want_open {
                if bg_resp.dragged_by(egui::PointerButton::Primary) && state.image_viewer.zoom > 1.01 {
                    state.image_viewer.pan += bg_resp.drag_delta();
                } else if bg_resp.double_clicked() {
                    if state.image_viewer.zoom > 1.2 {
                        state.image_viewer.zoom = 1.0;
                        state.image_viewer.pan = Vec2::ZERO;
                    } else {
                        state.image_viewer.zoom = 2.0;
                    }
                } else if bg_resp.clicked() {
                    if let Some(ptr) = bg_resp.interact_pointer_pos() {
                        if !img_rect.contains(ptr) {
                            close_req = true;
                        }
                    }
                }
                let u_ctx = cur_url.clone();
                bg_resp.context_menu(|ui| {
                    if ui.button("复制图片").clicked() {
                        state.send(AppCmd::CopyImageToClipboard { url: u_ctx.clone() });
                        ui.close_menu();
                    }
                    if ui.button("另存为...").clicked() {
                        let default_name = u_ctx
                            .split('?')
                            .next()
                            .and_then(|s| s.rsplit('/').next())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("image.jpg")
                            .to_string();
                        if let Some(dest) = rfd::FileDialog::new()
                            .set_file_name(&default_name)
                            .save_file()
                        {
                            state.send(AppCmd::SaveImageAs {
                                url: u_ctx.clone(),
                                dest,
                            });
                        }
                        ui.close_menu();
                    }
                    if ui.button("下载图片").clicked() {
                        state.send(AppCmd::DownloadImageToDefault { url: u_ctx.clone() });
                        ui.close_menu();
                    }
                });
            }

            // Left / Right Prev & Next circular arrows for multi-image galleries
            if total > 1 {
                let left_r = Rect::from_center_size(pos2(screen.left() + 44.0, screen.center().y), vec2(44.0, 44.0));
                let l_resp = ui.interact(left_r, Id::new(("lightbox_prev", is_player_vp)), Sense::click());
                let l_bg_a = ((if l_resp.hovered() { 195.0 } else { 135.0 }) * open_t).round() as u8;
                ui.painter().circle_filled(left_r.center(), 22.0, Color32::from_black_alpha(l_bg_a));
                draw_m3_icon(ui.painter(), left_r.center(), M3Icon::Prev, Color32::from_white_alpha(alpha_u8), 18.0);
                if want_open && l_resp.on_hover_text("上一张 (←)").clicked() {
                    nav_delta = -1;
                }

                let right_r = Rect::from_center_size(pos2(screen.right() - 44.0, screen.center().y), vec2(44.0, 44.0));
                let r_resp = ui.interact(right_r, Id::new(("lightbox_next", is_player_vp)), Sense::click());
                let r_bg_a = ((if r_resp.hovered() { 195.0 } else { 135.0 }) * open_t).round() as u8;
                ui.painter().circle_filled(right_r.center(), 22.0, Color32::from_black_alpha(r_bg_a));
                draw_m3_icon(ui.painter(), right_r.center(), M3Icon::Next, Color32::from_white_alpha(alpha_u8), 18.0);
                if want_open && r_resp.on_hover_text("下一张 (→)").clicked() {
                    nav_delta = 1;
                }
            }

            // Top floating M3E toolbar pill (Zoom, Copy URL, Download, Open in Browser, Close)
            let bar_pos = pos2(screen.right() - 332.0, screen.top() + 18.0 - (1.0 - open_t) * 14.0);
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(Rect::from_min_size(bar_pos, vec2(316.0, 44.0))),
                |ui| {
                    ui.set_opacity(open_t);
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(24, 24, 30, 224))
                        .corner_radius(CornerRadius::same(22))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.horizontal_centered(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if m3_icon_button(ui, tokens, M3Icon::ZoomOut, false, 30.0, "缩小").clicked() {
                                    state.image_viewer.zoom = (state.image_viewer.zoom / 1.25).clamp(0.5, 5.0);
                                    if state.image_viewer.zoom <= 1.02 {
                                        state.image_viewer.pan = Vec2::ZERO;
                                    }
                                }
                                let z_txt = format!("{}%", (state.image_viewer.zoom * 100.0).round() as i32);
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(z_txt)
                                                .size(tokens.fs(12.0))
                                                .color(Color32::WHITE),
                                        )
                                        .selectable(false)
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_text("重置缩放")
                                    .clicked()
                                {
                                    state.image_viewer.zoom = 1.0;
                                    state.image_viewer.pan = Vec2::ZERO;
                                }
                                if m3_icon_button(ui, tokens, M3Icon::ZoomIn, false, 30.0, "放大").clicked() {
                                    state.image_viewer.zoom = (state.image_viewer.zoom * 1.25).clamp(0.5, 5.0);
                                }
                                if m3_icon_button(ui, tokens, M3Icon::Copy, false, 30.0, "复制图片链接").clicked() {
                                    ctx.copy_text(cur_url.clone());
                                    state.show_toast("已复制图片链接");
                                }
                                if m3_icon_button(ui, tokens, M3Icon::Download, false, 30.0, "下载图片").clicked() {
                                    state.send(AppCmd::DownloadImageToDefault {
                                        url: cur_url.clone(),
                                    });
                                }
                                if m3_icon_button(ui, tokens, M3Icon::ExternalLink, false, 30.0, "在浏览器打开原图").clicked() {
                                    let _ = open::that(&cur_url);
                                }
                                if m3_icon_button(ui, tokens, M3Icon::Close, false, 30.0, "关闭 (Esc)").clicked() {
                                    close_req = true;
                                }
                            });
                        });
                },
            );

            // Bottom index indicator pill (e.g. `2 / 6`)
            if total > 1 {
                let idx_txt = format!("{} / {}", state.image_viewer.index + 1, total);
                let g = ui.painter().layout_no_wrap(
                    idx_txt,
                    FontId::new(tokens.fs(13.0), font_medium()),
                    Color32::from_white_alpha(alpha_u8),
                );
                let pill = Rect::from_center_size(
                    pos2(screen.center().x, screen.bottom() - 32.0 + (1.0 - open_t) * 10.0),
                    g.size() + vec2(22.0, 10.0),
                );
                ui.painter().rect_filled(
                    pill,
                    CornerRadius::same(14),
                    Color32::from_black_alpha((180.0 * open_t).round() as u8),
                );
                ui.painter().galley(
                    pill.center() - g.size() * 0.5,
                    g,
                    Color32::from_white_alpha(alpha_u8),
                );
            }
        });

    if nav_delta != 0 && total > 1 {
        let next = if nav_delta > 0 {
            (state.image_viewer.index + 1) % total
        } else {
            (state.image_viewer.index + total - 1) % total
        };
        state.image_viewer.index = next;
        state.image_viewer.zoom = 1.0;
        state.image_viewer.pan = Vec2::ZERO;
    }
    if close_req {
        state.image_viewer.open = false;
    }
}

/// Subtle low-brightness placeholder text for comment/reply TextEdits so it never competes with real input.
pub fn dimmed_hint_text(tokens: &Md3Tokens, text: impl Into<String>) -> RichText {
    let c = tokens.on_surface_variant;
    let alpha = if tokens.is_dark { 112 } else { 132 };
    RichText::new(text.into()).color(Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha))
}

/// Shared real-image Bilibili Emote Picker (package tabs + scrollable image grid for inline & big stickers).
pub fn render_emote_picker_grid(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    id_salt: &str,
) -> Option<String> {
    if state.player.emotes.is_empty() {
        let req_key = Id::new("bili_emotes_requested_once");
        let already = ui.ctx().data_mut(|d| d.get_temp::<bool>(req_key).unwrap_or(false));
        if !already {
            ui.ctx().data_mut(|d| d.insert_temp(req_key, true));
            state.send(AppCmd::LoadEmotes);
        }
    }

    let mut picked: Option<String> = None;
    let tab_key = Id::new(("bili_emote_pkg_tab", id_salt));
    let pkgs: Vec<bili_api::EmotePackage> = state.player.emotes.clone();

    egui::Frame::NONE
        .fill(tokens.surface_container_low)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(8, 8))
        .show(ui, |ui| {
            if pkgs.is_empty() {
                ui.horizontal(|ui| {
                    let (lr, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    crate::theme::draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new(("emote-loading-poly", id_salt)),
                        lr.center(),
                        7.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.label(
                        RichText::new("正在加载哔哩哔哩表情包...")
                            .size(tokens.fs(12.0))
                            .color(tokens.on_surface_variant),
                    );
                });
                ui.ctx().request_repaint();
                return;
            }

            let mut active_idx = ui
                .ctx()
                .data_mut(|d| d.get_temp::<usize>(tab_key).unwrap_or(0))
                .min(pkgs.len().saturating_sub(1));

            // Package switcher tabs
            egui::ScrollArea::horizontal()
                .id_salt(("emote_tabs", id_salt))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (idx, pkg) in pkgs.iter().take(12).enumerate() {
                            let sel = idx == active_idx;
                            let label: String = pkg.text.chars().take(8).collect();
                            let fill = if sel {
                                tokens.primary_container
                            } else {
                                tokens.surface_container
                            };
                            let fg = if sel {
                                tokens.on_primary_container
                            } else {
                                tokens.on_surface_variant
                            };
                            let btn = ui.add(
                                egui::Button::new(
                                    RichText::new(label).size(tokens.fs(11.5)).color(fg),
                                )
                                .fill(fill)
                                .corner_radius(CornerRadius::same(8)),
                            );
                            if btn.clicked() {
                                active_idx = idx;
                                ui.ctx().data_mut(|d| d.insert_temp(tab_key, active_idx));
                            }
                        }
                    });
                });

            ui.add_space(6.0);

            // Real emote image grid for active package
            let active_pkg = &pkgs[active_idx];
            egui::ScrollArea::vertical()
                .id_salt(("emote_grid", id_salt, active_idx))
                .max_height(136.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for em in &active_pkg.emotes {
                            let tile_sz = if em.size >= 2 { 44.0 } else { 30.0 };
                            let (er, eresp) =
                                ui.allocate_exact_size(vec2(tile_sz, tile_sz), Sense::click());
                            if eresp.hovered() {
                                ui.painter().rect_filled(
                                    er.expand(2.0),
                                    CornerRadius::same(8),
                                    tokens.surface_container_high,
                                );
                            }
                            if let Some(tid) = (!em.url.is_empty())
                                .then(|| state.request_image(&em.url, ui.ctx()))
                                .flatten()
                            {
                                ui.painter().add(egui::Shape::Rect(
                                    egui::epaint::RectShape::filled(
                                        er,
                                        CornerRadius::same(6),
                                        Color32::WHITE,
                                    )
                                    .with_texture(
                                        tid,
                                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    ),
                                ));
                            } else {
                                ui.painter().rect_filled(
                                    er,
                                    CornerRadius::same(6),
                                    tokens.surface_container,
                                );
                                let short: String = em
                                    .text
                                    .trim_matches(|c| c == '[' || c == ']')
                                    .chars()
                                    .take(2)
                                    .collect();
                                ui.painter().text(
                                    er.center(),
                                    Align2::CENTER_CENTER,
                                    short,
                                    FontId::proportional(10.0),
                                    tokens.on_surface_variant,
                                );
                            }
                            if eresp.on_hover_text(&em.text).clicked() {
                                picked = Some(em.text.clone());
                            }
                        }
                    });
                });
        });

    picked
}

#[derive(Clone)]
enum CommentToken<'a> {
    Text(&'a str),
    Emote(bili_api::EmoteItem),
}

fn split_comment_emote_tokens<'a>(
    line: &'a str,
    comment_emotes: &std::collections::HashMap<String, bili_api::EmoteItem>,
    fallback_pkgs: &[bili_api::EmotePackage],
) -> Vec<CommentToken<'a>> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut seg_start = 0usize;

    let find_emote = |tok: &str| -> Option<bili_api::EmoteItem> {
        if let Some(em) = comment_emotes.get(tok) {
            return Some(em.clone());
        }
        for pkg in fallback_pkgs {
            if let Some(em) = pkg.emotes.iter().find(|e| e.text == tok && !e.url.is_empty()) {
                return Some(em.clone());
            }
        }
        None
    };

    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(rel_end) = line[i..].find(']') {
                let end = i + rel_end + 1;
                let candidate = &line[i..end];
                if let Some(em) = find_emote(candidate) {
                    if i > seg_start {
                        out.push(CommentToken::Text(&line[seg_start..i]));
                    }
                    out.push(CommentToken::Emote(em));
                    i = end;
                    seg_start = end;
                    continue;
                }
            }
        }
        i += line[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    if seg_start < line.len() {
        out.push(CommentToken::Text(&line[seg_start..]));
    }
    out
}

/// Render comment / sub-reply text with real inline Bilibili emotes (`[打call]`, `[doge]`)
/// and dedicated rounded cards for large Bilibili stickers (`size >= 2`).
pub fn render_comment_rich_body(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    text: &str,
    comment_emotes: &std::collections::HashMap<String, bili_api::EmoteItem>,
    base_fs: f32,
) {
    // Lazily populate global emote catalog if text mentions `[...]` without embedded emote metadata
    if comment_emotes.is_empty()
        && state.player.emotes.is_empty()
        && text.contains('[')
        && text.contains(']')
    {
        let req_key = Id::new("bili_emotes_requested_once");
        let already = ui.ctx().data_mut(|d| d.get_temp::<bool>(req_key).unwrap_or(false));
        if !already {
            ui.ctx().data_mut(|d| d.insert_temp(req_key, true));
            state.send(AppCmd::LoadEmotes);
        }
    }

    let fallback_pkgs: Vec<bili_api::EmotePackage> = if text.contains('[') {
        state.player.emotes.clone()
    } else {
        Vec::new()
    };

    let fs = tokens.fs(base_fs);
    let lh = tokens.line_h(base_fs);
    let inline_em_sz = (fs * 1.48).clamp(18.0, 30.0).round();
    let mut big_stickers: Vec<bili_api::EmoteItem> = Vec::new();

    for line in text.split('\n') {
        let tokens_vec = split_comment_emote_tokens(line, comment_emotes, &fallback_pkgs);
        let has_inline_emote = tokens_vec
            .iter()
            .any(|t| matches!(t, CommentToken::Emote(em) if em.size <= 1));
        let has_big_emote = tokens_vec
            .iter()
            .any(|t| matches!(t, CommentToken::Emote(em) if em.size >= 2));

        if !has_inline_emote && !has_big_emote {
            ui.label(
                RichText::new(line)
                    .size(fs)
                    .line_height(Some(lh))
                    .color(tokens.on_surface),
            );
            continue;
        }

        let has_visible_inline = tokens_vec.iter().any(|t| match t {
            CommentToken::Text(s) => !s.trim().is_empty(),
            CommentToken::Emote(em) => em.size <= 1,
        });

        if has_visible_inline {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, (lh - fs).max(2.0) * 0.5);
                for tok in &tokens_vec {
                    match tok {
                        CommentToken::Text(seg) => {
                            if !seg.is_empty() {
                                ui.label(
                                    RichText::new(*seg)
                                        .size(fs)
                                        .line_height(Some(lh))
                                        .color(tokens.on_surface),
                                );
                            }
                        }
                        CommentToken::Emote(em) if em.size <= 1 => {
                            let (er, eresp) = ui.allocate_exact_size(
                                vec2(inline_em_sz, inline_em_sz),
                                Sense::hover(),
                            );
                            if let Some(tid) = state.request_image(&em.url, ui.ctx()) {
                                ui.painter().add(egui::Shape::Rect(
                                    egui::epaint::RectShape::filled(
                                        er,
                                        CornerRadius::same(3),
                                        Color32::WHITE,
                                    )
                                    .with_texture(
                                        tid,
                                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    ),
                                ));
                            } else {
                                ui.painter().rect_filled(
                                    er,
                                    CornerRadius::same(4),
                                    tokens.surface_container_high,
                                );
                            }
                            eresp.on_hover_text(&em.text);
                        }
                        CommentToken::Emote(em) => {
                            big_stickers.push(em.clone());
                        }
                    }
                }
            });
        } else {
            for tok in tokens_vec {
                if let CommentToken::Emote(em) = tok {
                    if em.size >= 2 {
                        big_stickers.push(em);
                    }
                }
            }
        }
    }

    if !big_stickers.is_empty() {
        ui.add_space(4.0);
        let urls: Vec<String> = big_stickers.iter().map(|e| e.url.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (idx, em) in big_stickers.iter().enumerate() {
                let (sr, sresp) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::click());
                ui.painter().rect_filled(
                    sr,
                    CornerRadius::same(10),
                    tokens.surface_container,
                );
                if let Some(tid) = state.request_image(&em.url, ui.ctx()) {
                    let uv = cover_aspect_uv(ui.ctx(), tid, sr.shrink(2.0));
                    ui.painter().add(egui::Shape::Rect(
                        egui::epaint::RectShape::filled(
                            sr.shrink(2.0),
                            CornerRadius::same(8),
                            Color32::WHITE,
                        )
                        .with_texture(tid, uv),
                    ));
                }
                if sresp.on_hover_text(&em.text).clicked() {
                    state.open_image_viewer(urls.clone(), idx);
                }
            }
        });
    }
}
