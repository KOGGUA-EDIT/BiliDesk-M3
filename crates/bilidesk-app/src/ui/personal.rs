use bili_core::{format_bytes, format_count};
use chrono::{Local, TimeZone};
use egui::{Align2, Color32, CornerRadius, FontId, Id, Rect, RichText, Sense, pos2, vec2};

use crate::state::{AppCmd, AppState, EmbeddedPage, PageKey};
use crate::theme::{
    M3BtnVariant, M3Icon, Md3Tokens, SpringSpec, draw_m3_polygon_loader, font_medium, m3_button,
    m3_card, m3_icon_text_button, m3_sliding_icon_tabs, m3_sliding_tabs, spring, spring_reset,
};
use crate::ui::{
    paint_circle_avatar, paint_top_scroll_fade, render_bangumi_grid, render_live_grid,
    render_video_grid,
};

fn format_msg_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        dt.format("%H:%M").to_string()
    } else if dt.format("%Y").to_string() == now.format("%Y").to_string() {
        dt.format("%m-%d %H:%M").to_string()
    } else {
        dt.format("%Y-%m-%d").to_string()
    }
}

fn load_mine_tab_data(state: &mut AppState, tab: usize) {
    match tab {
        0 => {
            if state.history_videos.is_empty() {
                state.send(AppCmd::LoadHistoryVideo { page: 1, reset: true });
            }
        }
        1 => {
            if state.fav_folders.is_empty() {
                state.send(AppCmd::LoadFavFolders);
            } else if state.fav_videos.is_empty() && state.fav_selected_id > 0 {
                state.send(AppCmd::LoadFavFolderVideos {
                    media_id: state.fav_selected_id,
                    keyword: state.fav_search.clone(),
                    page: 1,
                });
            }
        }
        2 => {
            if state.watch_later_items.is_empty() {
                state.send(AppCmd::LoadWatchLater);
            }
        }
        3 => {
            if state.sub_folders.is_empty() && state.sub_bangumis.is_empty() {
                state.send(AppCmd::LoadSubscriptions {
                    tab: state.sub_tab,
                    page: 1,
                });
            }
        }
        4 => {
            if state.local_cache_files.is_empty() {
                state.send(AppCmd::ScanLocalCache);
            }
        }
        _ => {}
    }
}

pub fn render_mine_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if !state.nav_user.is_login {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.heading("未登录哔哩哔哩账号");
                ui.add_space(10.0);
                if m3_button(ui, tokens, "扫码登录", M3BtnVariant::Filled).clicked() {
                    state.show_login_modal = true;
                    state.send(AppCmd::StartQrLogin);
                }
                ui.add_space(12.0);
                if m3_icon_text_button(
                    ui,
                    tokens,
                    M3Icon::Folder,
                    "查看本地离线缓存",
                    false,
                    "浏览已缓存的本地视频",
                )
                .clicked()
                {
                    state.page = PageKey::Cache;
                    state.send(AppCmd::ScanLocalCache);
                }
            });
        });
        return;
    }

    // Symmetrical User Profile Header Card (fixed compact 68px height so tabs show cleanly below!)
    m3_card(ui, tokens, |ui| {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 68.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let face_url = state.nav_user.face.clone();
                let uname = state.nav_user.uname.clone();
                let tex = state.request_image(&face_url, ui.ctx());
                if paint_circle_avatar(ui, tokens, tex, 60.0, &uname).clicked() {
                    let mid = state.nav_user.mid;
                    state.open_user_space(mid);
                }

                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .link(
                                RichText::new(&state.nav_user.uname)
                                    .font(FontId::new(20.0, font_medium()))
                                    .color(tokens.on_surface),
                            )
                            .clicked()
                        {
                            let mid = state.nav_user.mid;
                            state.open_user_space(mid);
                        }
                        ui.add_space(6.0);
                        egui::Frame::NONE
                            .fill(tokens.primary_container)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Lv.{}", state.nav_user.level))
                                        .size(12.0)
                                        .color(tokens.primary),
                                );
                            });
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "硬币 {:.0} · UID {}",
                            state.nav_user.money, state.nav_user.mid
                        ))
                        .size(13.0)
                        .color(tokens.on_surface_variant),
                    );
                });

                // Right-aligned symmetrical stat pills
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mid = state.nav_user.mid;
                    if m3_button(
                        ui,
                        tokens,
                        &format!("粉丝 {}", format_count(state.nav_user.follower)),
                        M3BtnVariant::Tonal,
                    )
                    .clicked()
                    {
                        state.embedded_stack.push(EmbeddedPage::UserCenter { mid, tab: 2 });
                        state.send(AppCmd::LoadFollowers { mid, page: 1 });
                    }
                    ui.add_space(6.0);
                    if m3_button(
                        ui,
                        tokens,
                        &format!("关注 {}", format_count(state.nav_user.following)),
                        M3BtnVariant::Tonal,
                    )
                    .clicked()
                    {
                        state.embedded_stack.push(EmbeddedPage::UserCenter { mid, tab: 1 });
                        state.send(AppCmd::LoadFollowings {
                            mid,
                            page: 1,
                            keyword: String::new(),
                        });
                    }
                    ui.add_space(6.0);
                    if m3_button(
                        ui,
                        tokens,
                        &format!("动态 {}", format_count(state.nav_user.dynamic_count)),
                        M3BtnVariant::Tonal,
                    )
                    .clicked()
                    {
                        state.embedded_stack.push(EmbeddedPage::UserCenter { mid, tab: 0 });
                        state.dynamic_selected_mid = Some(mid);
                        state.dynamic_items.clear();
                        state.load_dynamic(Some(mid), true);
                    }
                });
            },
        );
    });

    ui.add_space(12.0);

    // Horizontal sliding icon tab bar (like left nav rail, zero ripple, crisp vector icons)
    let mine_items = [
        (0usize, M3Icon::History, "历史记录"),
        (1, M3Icon::Star, "我的收藏"),
        (2, M3Icon::WatchLater, "稍后再看"),
        (3, M3Icon::Subscribe, "我的订阅"),
        (4, M3Icon::Folder, "离线缓存"),
    ];
    let old_tab = state.mine_tab;
    if m3_sliding_icon_tabs(ui, tokens, Id::new("mine-main-tabs"), &mine_items, &mut state.mine_tab) {
        state.prev_mine_tab = Some(old_tab);
        state.mine_tab_trans_dir = if state.mine_tab >= old_tab { 1.0 } else { -1.0 };
        spring_reset(ui.ctx(), Id::new("mine-tab-trans"), 0.0, 0.0);
        load_mine_tab_data(state, state.mine_tab);
    }
    // Auto-load initial active tab once when Mine opens
    if state.mine_tab == 0 && state.history_videos.is_empty() && state.history_lives.is_empty() {
        static MINE_INIT_SENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !MINE_INIT_SENT.swap(true, std::sync::atomic::Ordering::Relaxed) {
            state.send(AppCmd::LoadHistoryVideo { page: 1, reset: true });
        }
    }

    ui.add_space(10.0);

    // Animated horizontal sliding sub-panel area
    let content_rect = ui.available_rect_before_wrap();
    let trans_t = if state.prev_mine_tab.is_some() {
        let t = spring(
            ui.ctx(),
            Id::new("mine-tab-trans"),
            1.0,
            SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
        );
        if t >= 0.992 {
            state.prev_mine_tab = None;
            1.0
        } else {
            t
        }
    } else {
        1.0
    };
    let t_clamped = trans_t.clamp(0.0, 1.0);
    let dir = state.mine_tab_trans_dir;

    if let Some(prev) = state.prev_mine_tab {
        let out_alpha = (1.0 - t_clamped * 1.4).clamp(0.0, 1.0);
        if out_alpha > 0.01 {
            let out_rect = content_rect.translate(vec2(-32.0 * dir * t_clamped, 0.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(("mine-sub-stable", prev))
                    .max_rect(out_rect),
                |ui| {
                    ui.set_clip_rect(content_rect);
                    ui.set_min_width(content_rect.width());
                    ui.set_opacity(out_alpha);
                    ui.disable();
                    render_mine_subtab(state, ui, tokens, prev);
                },
            );
        }
    }

    let cur = state.mine_tab;
    let in_alpha = if t_clamped < 0.999 {
        ((t_clamped - 0.08) / 0.92).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let in_rect = if t_clamped < 0.999 {
        content_rect.translate(vec2(32.0 * dir * (1.0 - t_clamped), 0.0))
    } else {
        content_rect
    };
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(("mine-sub-stable", cur))
            .max_rect(in_rect),
        |ui| {
            ui.set_clip_rect(content_rect);
            ui.set_min_width(content_rect.width());
            if in_alpha < 0.999 {
                ui.set_opacity(in_alpha);
            }
            render_mine_subtab(state, ui, tokens, cur);
        },
    );
}

fn render_mine_subtab(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens, tab: usize) {
    match tab {
        0 => render_history_page(state, ui, tokens),
        1 => render_favorites_page(state, ui, tokens),
        2 => render_watch_later_page(state, ui, tokens),
        3 => render_subscription_page(state, ui, tokens),
        _ => render_cache_page(state, ui, tokens),
    }
}

pub fn render_history_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.horizontal(|ui| {
        if m3_sliding_tabs(
            ui,
            tokens,
            Id::new("hist-tabs"),
            &[(0usize, "视频历史"), (1, "直播历史")],
            &mut state.history_tab,
        ) {
            if state.history_tab == 0 {
                state.send(AppCmd::LoadHistoryVideo { page: 1, reset: true });
            } else {
                state.send(AppCmd::LoadHistoryLive { reset: true });
            }
        }
        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::singleline(&mut state.history_search)
                .desired_width(200.0)
                .hint_text("搜索历史记录"),
        );
        if m3_button(ui, tokens, "清空全部历史", M3BtnVariant::Text).clicked() {
            state.send(AppCmd::ClearHistory);
        }
    });
    ui.add_space(10.0);

    let scroll_out = egui::ScrollArea::vertical().id_salt("hist_scroll").show(ui, |ui| {
        let kw = state.history_search.to_lowercase();
        if state.history_tab == 0 {
            let items: Vec<_> = state
                .history_videos
                .iter()
                .filter(|v| {
                    kw.is_empty()
                        || v.title.to_lowercase().contains(&kw)
                        || v.author_name.to_lowercase().contains(&kw)
                })
                .cloned()
                .collect();
            render_video_grid(state, ui, tokens, &items, false);
            ui.vertical_centered(|ui| {
                if state.loading_more_history {
                    let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), Sense::hover());
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("hist-more-poly"),
                        r.center(),
                        13.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                }
            });
            ui.add_space(24.0);
        } else {
            let rooms = state.history_lives.clone();
            render_live_grid(state, ui, tokens, &rooms);
        }
    });
    if state.history_tab == 0 && !state.history_videos.is_empty() && !state.loading_more_history {
        let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        if max_scroll > 40.0 && scroll_out.state.offset.y >= max_scroll - 220.0 {
            state.loading_more_history = true;
            let pg = state.history_page.max(2);
            state.send(AppCmd::LoadHistoryVideo {
                page: pg,
                reset: false,
            });
        }
    }
}

pub fn render_favorites_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.horizontal_wrapped(|ui| {
        let folders = state.fav_folders.clone();
        for f in folders {
            if ui
                .selectable_label(
                    state.fav_selected_id == f.id,
                    format!("{} ({})", f.title, f.media_count),
                )
                .clicked()
            {
                state.fav_selected_id = f.id;
                state.fav_page = 1;
                state.fav_videos.clear();
                state.fav_loading = true;
                state.send(AppCmd::LoadFavFolderVideos {
                    media_id: f.id,
                    keyword: state.fav_search.clone(),
                    page: 1,
                });
            }
        }
    });

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.fav_search)
                .desired_width(180.0)
                .hint_text("搜索当前收藏夹"),
        );
        if ui.button("搜索").clicked() {
            state.fav_page = 1;
            state.send(AppCmd::LoadFavFolderVideos {
                media_id: state.fav_selected_id,
                keyword: state.fav_search.clone(),
                page: 1,
            });
        }
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut state.fav_new_folder_name)
                .desired_width(140.0)
                .hint_text("新建收藏夹名"),
        );
        ui.checkbox(&mut state.fav_new_folder_private, "私密");
        if ui.button("+ 新建").clicked() && !state.fav_new_folder_name.trim().is_empty() {
            let title = state.fav_new_folder_name.trim().to_string();
            state.fav_new_folder_name.clear();
            state.send(AppCmd::CreateFavFolder {
                title,
                is_private: state.fav_new_folder_private,
            });
        }
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.fav_loading {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
            draw_m3_polygon_loader(
                ui.ctx(),
                ui.painter(),
                Id::new("fav-loading-poly"),
                r.center(),
                18.0,
                ui.ctx().input(|i| i.time as f32),
                tokens.primary,
            );
            ui.ctx().request_repaint();
            return;
        }
        let items = state.fav_videos.clone();
        render_video_grid(state, ui, tokens, &items, false);
        ui.horizontal(|ui| {
            if state.fav_page > 1 && ui.button("上一页").clicked() {
                state.fav_page -= 1;
                state.send(AppCmd::LoadFavFolderVideos {
                    media_id: state.fav_selected_id,
                    keyword: state.fav_search.clone(),
                    page: state.fav_page,
                });
            }
            ui.label(format!("第 {} 页 (共 {} 条)", state.fav_page, state.fav_total));
            if ui.button("下一页").clicked() {
                state.fav_page += 1;
                state.send(AppCmd::LoadFavFolderVideos {
                    media_id: state.fav_selected_id,
                    keyword: state.fav_search.clone(),
                    page: state.fav_page,
                });
            }
        });
    });
}

pub fn render_watch_later_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.horizontal(|ui| {
        ui.heading(format!("稍后再看 ({})", state.watch_later_items.len()));
        if ui.button("清空稍后再看").clicked() {
            state.send(AppCmd::ClearWatchLater);
        }
    });
    ui.separator();
    egui::ScrollArea::vertical().show(ui, |ui| {
        let items = state.watch_later_items.clone();
        render_video_grid(state, ui, tokens, &items, false);
    });
}

pub fn render_cache_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.horizontal(|ui| {
        ui.heading(format!("本地离线缓存 ({})", state.local_cache_files.len()));
        ui.add_space(8.0);
        if m3_icon_text_button(ui, tokens, M3Icon::Refresh, "重新扫描", false, "重新扫描本地缓存目录").clicked() {
            state.send(AppCmd::ScanLocalCache);
        }
        if m3_icon_text_button(ui, tokens, M3Icon::Folder, "打开下载目录", false, "在资源管理器中打开目录").clicked() {
            let dir = state.settings.effective_download_dir(&state.paths);
            let _ = open::that(&dir);
        }
    });
    ui.add_space(8.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        let files = state.local_cache_files.clone();
        if files.is_empty() {
            ui.label(RichText::new("暂无本地视频文件").color(tokens.on_surface_variant));
        }
        for f in files {
            egui::Frame::NONE
                .fill(tokens.surface_container_low)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&f.file_name).strong());
                        ui.label(RichText::new(format_bytes(f.size_bytes)).color(tokens.on_surface_variant));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if m3_button(ui, tokens, "删除", M3BtnVariant::Text).clicked() {
                                let _ = std::fs::remove_file(&f.path);
                                state.send(AppCmd::ScanLocalCache);
                            }
                            if m3_icon_text_button(ui, tokens, M3Icon::Play, "播放", true, "播放本地视频").clicked() {
                                state.open_local(f.path.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
    });
}

pub fn render_subscription_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if m3_sliding_tabs(
        ui,
        tokens,
        Id::new("sub-tabs"),
        &[(0usize, "订阅合集"), (1, "追番"), (2, "追剧")],
        &mut state.sub_tab,
    ) {
        state.send(AppCmd::LoadSubscriptions {
            tab: state.sub_tab,
            page: 1,
        });
    }
    ui.add_space(10.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.sub_tab == 0 {
            let folders = state.sub_folders.clone();
            ui.horizontal_wrapped(|ui| {
                for f in folders {
                    if m3_icon_text_button(
                        ui,
                        tokens,
                        M3Icon::Folder,
                        &format!("{} ({} 个视频)", f.title, f.media_count),
                        false,
                        "查看合集视频",
                    )
                    .clicked()
                    {
                        state.embedded_stack.push(EmbeddedPage::SpaceCollection {
                            mid: f.mid,
                            id: f.id,
                            is_season: true,
                            title: f.title.clone(),
                        });
                        state.send(AppCmd::OpenSpaceCollection {
                            mid: f.mid,
                            id: f.id,
                            is_season: true,
                            title: f.title,
                        });
                    }
                }
            });
        } else {
            let bangumis = state.sub_bangumis.clone();
            render_bangumi_grid(state, ui, tokens, &bangumis);
        }
    });
}

pub fn render_messages_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if !state.nav_user.is_login {
        ui.centered_and_justified(|ui| ui.heading("请先登录后查看消息"));
        return;
    }

    if m3_sliding_tabs(
        ui,
        tokens,
        Id::new("msg-tabs"),
        &[(0usize, "聊天列表"), (1, "回复我的"), (2, "@我的"), (3, "收到的赞")],
        &mut state.msg_tab,
    ) {
        match state.msg_tab {
            0 => state.send(AppCmd::LoadImSessions),
            1 => {
                state.msg_feed_reply.clear();
                state.msg_feed_loading = true;
                state.send(AppCmd::LoadMsgFeed("reply".into()));
            }
            2 => {
                state.msg_feed_at.clear();
                state.msg_feed_loading = true;
                state.send(AppCmd::LoadMsgFeed("at".into()));
            }
            3 => {
                state.msg_feed_like.clear();
                state.msg_feed_loading = true;
                state.send(AppCmd::LoadMsgFeed("like".into()));
            }
            _ => {}
        }
    }
    ui.add_space(10.0);

    if state.msg_tab == 0 {
        let total_rect = ui.available_rect_before_wrap();
        let left_w = 270.0_f32.min((total_rect.width() * 0.34).max(200.0));
        let gap = 12.0;
        let left_rect = Rect::from_min_size(total_rect.min, vec2(left_w, total_rect.height()));
        let right_rect = Rect::from_min_max(
            pos2(left_rect.right() + gap, total_rect.top()),
            total_rect.max,
        );

        // Left: Session list with circular avatars, unread badge & timestamp
        ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            egui::ScrollArea::vertical()
                .id_salt("im_sessions")
                .show(ui, |ui| {
                    let sessions = state.im_sessions.clone();
                    for s in sessions {
                        let is_sel = state.im_selected_talker == s.talker_id;
                        let bg = if is_sel {
                            tokens.primary_container
                        } else {
                            tokens.surface_container_low
                        };
                        let frame_resp = egui::Frame::NONE
                            .fill(bg)
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let tex = state.request_image(&s.talker_face, ui.ctx());
                                    let _ = paint_circle_avatar(ui, tokens, tex, 40.0, &s.talker_name);
                                    ui.add_space(6.0);
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            let name_col = if is_sel {
                                                tokens.on_primary_container
                                            } else {
                                                tokens.on_surface
                                            };
                                            ui.label(
                                                RichText::new(&s.talker_name)
                                                    .font(FontId::new(13.5, font_medium()))
                                                    .color(name_col),
                                            );
                                            if s.unread_count > 0 {
                                                egui::Frame::NONE
                                                    .fill(tokens.error)
                                                    .corner_radius(CornerRadius::same(8))
                                                    .inner_margin(egui::Margin::symmetric(5, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(format!("{}", s.unread_count))
                                                                .size(10.5)
                                                                .color(Color32::WHITE),
                                                        );
                                                    });
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let t = format_msg_time(s.at_time);
                                                    if !t.is_empty() {
                                                        ui.label(
                                                            RichText::new(t)
                                                                .size(10.5)
                                                                .color(tokens.on_surface_variant),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                        let preview = s
                                            .last_msg_preview
                                            .lines()
                                            .next()
                                            .unwrap_or("")
                                            .chars()
                                            .take(26)
                                            .collect::<String>();
                                        ui.label(
                                            RichText::new(preview)
                                                .size(12.0)
                                                .color(tokens.on_surface_variant),
                                        );
                                    });
                                });
                            });
                        let resp = ui.interact(
                            frame_resp.response.rect,
                            Id::new(("im_sess_card", s.talker_id)),
                            Sense::click(),
                        );
                        if resp.clicked() {
                            if state.im_selected_talker != s.talker_id {
                                state.im_selected_talker = s.talker_id;
                                state.im_messages.clear();
                                state.im_loading = true;
                                state.im_has_more = true;
                                state.im_loading_more = false;
                                state.send(AppCmd::LoadImMessages {
                                    talker_id: s.talker_id,
                                    end_seqno: None,
                                });
                            }
                        }
                        ui.add_space(6.0);
                    }
                });
        });

        // Right: Chat history fills all space above a PERMANENT bottom-pinned input bar!
        ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            let input_bar_h = 48.0;
            let chat_rect = Rect::from_min_max(
                right_rect.min,
                pos2(right_rect.right(), (right_rect.bottom() - input_bar_h - 6.0).max(right_rect.top() + 60.0)),
            );
            let input_rect = Rect::from_min_max(
                pos2(right_rect.left(), chat_rect.bottom() + 6.0),
                right_rect.max,
            );

            let talker_face = state
                .im_sessions
                .iter()
                .find(|s| s.talker_id == state.im_selected_talker)
                .map(|s| s.talker_face.clone())
                .unwrap_or_default();
            let my_face = state.nav_user.face.clone();
            let my_uid = state.nav_user.mid;

            ui.scope_builder(egui::UiBuilder::new().max_rect(chat_rect), |ui| {
                ui.set_clip_rect(chat_rect);
                if state.im_loading {
                    let center = chat_rect.center();
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("im-chat-loading-poly"),
                        center - vec2(0.0, 12.0),
                        18.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.painter().text(
                        center + vec2(0.0, 22.0),
                        egui::Align2::CENTER_CENTER,
                        "正在加载对话...",
                        FontId::proportional(12.5),
                        tokens.on_surface_variant,
                    );
                    ui.ctx().request_repaint();
                } else {
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(("im_chat_msgs", state.im_selected_talker))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add_space(6.0);
                        if state.im_loading_more {
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("正在加载更早消息...")
                                        .size(11.5)
                                        .color(tokens.on_surface_variant),
                                );
                            });
                            ui.add_space(4.0);
                        } else if state.im_has_more && !state.im_messages.is_empty() {
                            ui.vertical_centered(|ui| {
                                if m3_button(ui, tokens, "加载更早消息", M3BtnVariant::Text).clicked() {
                                    if let Some(first) = state.im_messages.first() {
                                        state.im_loading_more = true;
                                        state.send(AppCmd::LoadImMessages {
                                            talker_id: state.im_selected_talker,
                                            end_seqno: Some(first.msg_seqno),
                                        });
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                        let msgs = state.im_messages.clone();
                        for m in msgs {
                            let is_me = m.sender_uid == my_uid;
                            let face_url = if is_me { &my_face } else { &talker_face };
                            let ts_str = format_msg_time(m.timestamp);
                            ui.with_layout(
                                if is_me {
                                    egui::Layout::right_to_left(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Min)
                                },
                                |ui| {
                                    // Circular avatar next to message bubble
                                    let tex = state.request_image(face_url, ui.ctx());
                                    let av_name = if is_me { &state.nav_user.uname } else { "U" };
                                    if paint_circle_avatar(ui, tokens, tex, 32.0, av_name).clicked()
                                        && m.sender_uid > 0
                                    {
                                        state.open_user_space(m.sender_uid);
                                    }

                                    ui.add_space(6.0);
                                    let col_layout = if is_me {
                                        egui::Layout::top_down(egui::Align::Max)
                                    } else {
                                        egui::Layout::top_down(egui::Align::Min)
                                    };
                                    ui.with_layout(col_layout, |ui| {
                                        if !ts_str.is_empty() {
                                            ui.label(
                                                RichText::new(&ts_str)
                                                    .size(10.5)
                                                    .color(tokens.on_surface_variant),
                                            );
                                        }
                                        egui::Frame::NONE
                                            .fill(if is_me {
                                                tokens.primary_container
                                            } else {
                                                tokens.surface_container
                                            })
                                            .corner_radius(CornerRadius::same(14))
                                            .inner_margin(egui::Margin::symmetric(12, 8))
                                            .show(ui, |ui| {
                                                ui.set_max_width((chat_rect.width() * 0.72).max(220.0));
                                                if m.is_recalled {
                                                    ui.label(
                                                        RichText::new("[已撤回]")
                                                            .color(tokens.on_surface_variant),
                                                    );
                                                } else if let Some(ref img_url) = m.image_url {
                                                    let img_sz = vec2(280.0, 188.0);
                                                    let (ir, img_resp) =
                                                        ui.allocate_exact_size(img_sz, Sense::click());
                                                    if let Some(tid) = state.request_image_hd(img_url, ui.ctx()) {
                                                        let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, ir);
                                                        ui.painter().add(egui::Shape::Rect(
                                                            egui::epaint::RectShape::filled(
                                                                ir,
                                                                CornerRadius::same(10),
                                                                Color32::WHITE,
                                                            )
                                                            .with_texture(tid, uv),
                                                        ));
                                                    } else {
                                                        ui.painter().rect_filled(
                                                            ir,
                                                            CornerRadius::same(10),
                                                            tokens.surface_container_high,
                                                        );
                                                        ui.painter().text(
                                                            ir.center(),
                                                            Align2::CENTER_CENTER,
                                                            "图片加载中...",
                                                            FontId::proportional(12.0),
                                                            tokens.on_surface_variant,
                                                        );
                                                    }
                                                    if img_resp.on_hover_text("点击在浏览器查看原图").clicked() {
                                                        let _ = open::that(img_url);
                                                    }
                                                } else if !m.share_title.is_empty()
                                                    || m.share_bvid.is_some()
                                                    || m.share_thumb.is_some()
                                                {
                                                    // Expanded shared video / dynamic card (large 16:9 cover with play overlay!)
                                                    let card_w = (chat_rect.width() * 0.62).clamp(260.0, 380.0);
                                                    let card_h = (card_w * 9.0 / 16.0).round();
                                                    if let Some(ref thumb) = m.share_thumb {
                                                        let (tr, tresp) = ui.allocate_exact_size(
                                                            vec2(card_w, card_h),
                                                            Sense::click(),
                                                        );
                                                        let thumb_tex = state.request_image_hd(thumb, ui.ctx());
                                                        crate::ui::paint_cover_image(
                                                            state,
                                                            ui,
                                                            tr,
                                                            CornerRadius::same(10),
                                                            thumb_tex,
                                                            tokens.surface_container_high,
                                                        );
                                                        if m.share_bvid.is_some() {
                                                            ui.painter().circle_filled(
                                                                tr.center(),
                                                                20.0,
                                                                Color32::from_black_alpha(155),
                                                            );
                                                            crate::theme::draw_m3_icon(
                                                                ui.painter(),
                                                                tr.center() + vec2(1.5, 0.0),
                                                                M3Icon::Play,
                                                                Color32::WHITE,
                                                                15.0,
                                                            );
                                                        }
                                                        if tresp.clicked() {
                                                            if let Some(ref bvid) = m.share_bvid {
                                                                state.open_video(bvid.clone(), 0);
                                                            } else if let Some(ref url) = m.share_url {
                                                                let _ = open::that(url);
                                                            }
                                                        }
                                                        ui.add_space(6.0);
                                                    }
                                                    if !m.share_title.is_empty() {
                                                        ui.label(
                                                            RichText::new(&m.share_title)
                                                                .font(FontId::new(14.0, font_medium()))
                                                                .color(tokens.on_surface),
                                                        );
                                                    }
                                                    if !m.content_text.is_empty() {
                                                        ui.label(
                                                            RichText::new(&m.content_text)
                                                                .size(12.0)
                                                                .color(tokens.on_surface_variant),
                                                        );
                                                    }
                                                    if let Some(ref bvid) = m.share_bvid {
                                                        ui.add_space(5.0);
                                                        if m3_icon_text_button(
                                                            ui,
                                                            tokens,
                                                            M3Icon::Play,
                                                            "播放转发视频",
                                                            true,
                                                            bvid,
                                                        )
                                                        .clicked()
                                                        {
                                                            state.open_video(bvid.clone(), 0);
                                                        }
                                                    } else if let Some(ref url) = m.share_url {
                                                        ui.add_space(5.0);
                                                        if m3_button(ui, tokens, "查看转发内容", M3BtnVariant::Tonal)
                                                            .clicked()
                                                        {
                                                            let _ = open::that(url);
                                                        }
                                                    }
                                                } else if !m.content_text.is_empty() {
                                                    crate::ui::render_comment_rich_body(
                                                        state,
                                                        ui,
                                                        tokens,
                                                        &m.content_text,
                                                        &std::collections::HashMap::new(),
                                                        13.5,
                                                    );
                                                } else {
                                                    ui.label(
                                                        RichText::new(format!("[消息类型 {}]", m.msg_type))
                                                            .color(tokens.on_surface_variant),
                                                    );
                                                }
                                            });
                                    });
                                },
                            );
                            ui.add_space(6.0);
                        }
                    });
                    // Auto-load older messages when scrolled to the very top of a long chat
                    if scroll_out.content_size.y > scroll_out.inner_rect.height() + 80.0
                        && scroll_out.state.offset.y <= 4.0
                        && state.im_has_more
                        && !state.im_loading_more
                        && !state.im_messages.is_empty()
                    {
                        if let Some(first) = state.im_messages.first() {
                            state.im_loading_more = true;
                            state.send(AppCmd::LoadImMessages {
                                talker_id: state.im_selected_talker,
                                end_seqno: Some(first.msg_seqno),
                            });
                        }
                    }
                    // Only show top fade when actually scrolled down -> short chats NEVER get obscured!
                    let fade_alpha = (scroll_out.state.offset.y / 24.0).clamp(0.0, 1.0);
                    crate::ui::paint_top_scroll_fade_alpha(
                        ui.painter(),
                        chat_rect,
                        tokens.surface,
                        fade_alpha,
                    );
                }
            });

            // Always pinned to the bottom of the right pane!
            ui.scope_builder(egui::UiBuilder::new().max_rect(input_rect), |ui| {
                ui.set_clip_rect(input_rect);
                if state.im_selected_talker > 0 {
                    egui::Frame::NONE
                        .fill(tokens.surface_container_low)
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal_centered(|ui| {
                                let r = ui.add_sized(
                                    [(ui.available_width() - 84.0).max(120.0), 34.0],
                                    egui::TextEdit::singleline(&mut state.im_input)
                                        .hint_text("输入私信内容..."),
                                );
                                if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || m3_button(ui, tokens, "发送", M3BtnVariant::Filled).clicked()
                                {
                                    let txt = state.im_input.trim().to_string();
                                    if !txt.is_empty() {
                                        state.im_input.clear();
                                        state.send(AppCmd::SendImText {
                                            talker_id: state.im_selected_talker,
                                            text: txt,
                                        });
                                    }
                                }
                            });
                        });
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("请在左侧选择一个会话开始聊天")
                                .color(tokens.on_surface_variant),
                        );
                    });
                }
            });
        });
    } else {
        let items = match state.msg_tab {
            1 => state.msg_feed_reply.clone(),
            2 => state.msg_feed_at.clone(),
            _ => state.msg_feed_like.clone(),
        };
        let is_reply_tab = state.msg_tab == 1;
        let feed_rect = ui.available_rect_before_wrap();
        if state.msg_feed_loading && items.is_empty() {
            draw_m3_polygon_loader(
                ui.ctx(),
                ui.painter(),
                Id::new("msg-feed-loading-poly"),
                feed_rect.center(),
                18.0,
                ui.ctx().input(|i| i.time as f32),
                tokens.primary,
            );
            ui.ctx().request_repaint();
            return;
        }
        egui::ScrollArea::vertical().id_salt(("msg_feed_scroll", state.msg_tab)).show(ui, |ui| {
            for (idx, it) in items.iter().enumerate() {
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // Circular user avatar
                            let tex = state.request_image(&it.user_face, ui.ctx());
                            if paint_circle_avatar(ui, tokens, tex, 40.0, &it.user_name).clicked()
                                && it.user_mid > 0
                            {
                                state.open_user_space(it.user_mid);
                            }

                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .link(
                                            RichText::new(&it.user_name)
                                                .font(FontId::new(14.0, font_medium()))
                                                .color(tokens.on_surface),
                                        )
                                        .clicked()
                                    {
                                        state.open_user_space(it.user_mid);
                                    }
                                    if it.counts > 1 {
                                        ui.label(
                                            RichText::new(format!("等 {} 人", it.counts))
                                                .size(12.0)
                                                .color(tokens.on_surface_variant),
                                        );
                                    }
                                    let t_str = format_msg_time(it.time);
                                    if !t_str.is_empty() {
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(t_str)
                                                .size(11.5)
                                                .color(tokens.on_surface_variant),
                                        );
                                    }
                                });
                                if !it.content.is_empty() {
                                    ui.add_space(3.0);
                                    crate::ui::render_comment_rich_body(
                                        state,
                                        ui,
                                        tokens,
                                        &it.content,
                                        &std::collections::HashMap::new(),
                                        13.5,
                                    );
                                }
                                if !it.title.is_empty() {
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(&it.title)
                                            .size(12.5)
                                            .color(tokens.on_surface_variant),
                                    );
                                }
                                // Reply & Like action bar for Reply tab (and open link)
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if is_reply_tab && it.subject_id > 0 && it.source_id > 0 {
                                        let ctype = if it.business_id > 0 { it.business_id } else { 1 };
                                        let like_lbl = if it.is_liked { "已赞" } else { "点赞" };
                                        if m3_icon_text_button(
                                            ui,
                                            tokens,
                                            M3Icon::ThumbUp,
                                            like_lbl,
                                            it.is_liked,
                                            "点赞该回复",
                                        )
                                        .clicked()
                                        {
                                            let next_like = !it.is_liked;
                                            if let Some(slot) = state.msg_feed_reply.get_mut(idx) {
                                                slot.is_liked = next_like;
                                            }
                                            state.send(AppCmd::LikeComment {
                                                target: crate::state::CommentTarget::Player,
                                                oid: it.subject_id,
                                                comment_type: ctype,
                                                rpid: it.source_id,
                                                like: next_like,
                                            });
                                        }
                                        let replying = state.msg_reply_target_id == Some(it.id);
                                        if m3_icon_text_button(
                                            ui,
                                            tokens,
                                            M3Icon::Reply,
                                            "回复",
                                            replying,
                                            "快捷回复该评论",
                                        )
                                        .clicked()
                                        {
                                            if replying {
                                                state.msg_reply_target_id = None;
                                            } else {
                                                state.msg_reply_target_id = Some(it.id);
                                                state.msg_reply_input.clear();
                                            }
                                        }
                                    }
                                    if !it.target_uri.is_empty()
                                        && m3_button(ui, tokens, "查看原文", M3BtnVariant::Text).clicked()
                                    {
                                        match bili_core::parse_bili_link(&it.target_uri) {
                                            bili_core::ParsedBiliLink::VideoBvid(bvid) => {
                                                state.open_video(bvid, 0);
                                            }
                                            _ => {
                                                let _ = open::that(&it.target_uri);
                                            }
                                        }
                                    }
                                });
                                // Inline quick-reply input box
                                if is_reply_tab && state.msg_reply_target_id == Some(it.id) {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        let r = ui.add_sized(
                                            [260.0, 32.0],
                                            egui::TextEdit::singleline(&mut state.msg_reply_input)
                                                .hint_text(format!("回复 @{}...", it.user_name)),
                                        );
                                        if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                            || m3_button(ui, tokens, "发送回复", M3BtnVariant::Filled).clicked()
                                        {
                                            let txt = state.msg_reply_input.trim().to_string();
                                            if !txt.is_empty() {
                                                let ctype = if it.business_id > 0 { it.business_id } else { 1 };
                                                let root = if it.root_id > 0 { it.root_id } else { it.source_id };
                                                state.send(AppCmd::PostComment {
                                                    target: crate::state::CommentTarget::Player,
                                                    oid: it.subject_id,
                                                    comment_type: ctype,
                                                    message: txt,
                                                    root: Some(root),
                                                    parent: Some(it.source_id),
                                                    pictures: Vec::new(),
                                                });
                                                state.msg_reply_input.clear();
                                                state.msg_reply_target_id = None;
                                                state.show_toast("回复已发送");
                                            }
                                        }
                                    });
                                }
                            });

                            // Optional right-side reference thumbnail
                            if let Some(ref img_url) = it.image_url {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                    if let Some(tid) = state.request_image(img_url, ui.ctx()) {
                                        ui.add(
                                            egui::Image::new((tid, vec2(84.0, 54.0)))
                                                .corner_radius(CornerRadius::same(8)),
                                        );
                                    }
                                });
                            }
                        });
                    });
                ui.add_space(8.0);
            }
        });
    }
}

pub fn render_user_space(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens, mid: i64) {
    if let Some(u) = state.space_user.clone() {
        let top_tex = if !u.top_photo.is_empty() {
            state.request_image(&u.top_photo, ui.ctx())
        } else {
            None
        };
        let bg_slot = ui.painter().add(egui::Shape::Noop);
        let card_resp = egui::Frame::NONE
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(14))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let tex = state.request_image(&u.face, ui.ctx());
                    let _ = paint_circle_avatar(ui, tokens, tex, 56.0, &u.uname);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.heading(&u.uname);
                            ui.label(format!("Lv.{} · UID {}", u.level, u.mid));
                            if !u.vip_label.is_empty() {
                                ui.label(RichText::new(&u.vip_label).color(tokens.primary));
                            }
                            if state.nav_user.mid != mid {
                                let label = if u.is_followed { "已关注" } else { "+ 关注" };
                                if ui.button(label).clicked() {
                                    state.send(AppCmd::ToggleFollowUp {
                                        mid,
                                        follow: !u.is_followed,
                                    });
                                }
                            }
                        });
                        ui.label(format!(
                            "关注 {} · 粉丝 {}",
                            format_count(u.following),
                            format_count(u.fans)
                        ));
                        if !u.sign.is_empty() {
                            ui.label(RichText::new(&u.sign).color(tokens.on_surface_variant));
                        }
                    });
                });
            });

        let card_rect = card_resp.response.rect;
        let mut bg_shapes = vec![egui::Shape::rect_filled(
            card_rect,
            CornerRadius::same(14),
            tokens.surface_container_low,
        )];
        if let Some(tid) = top_tex {
            let img_sz = ui
                .ctx()
                .tex_manager()
                .read()
                .meta(tid)
                .map(|m| m.size)
                .unwrap_or([16, 9]);
            let banner_left = (card_rect.left() + card_rect.width() * 0.34).min(card_rect.right());
            let banner_rect = Rect::from_min_max(pos2(banner_left, card_rect.top()), card_rect.max);
            if banner_rect.width() > 24.0 && banner_rect.height() > 16.0 {
                let tw = img_sz[0].max(1) as f32;
                let th = img_sz[1].max(1) as f32;
                let tex_aspect = tw / th;
                let box_aspect = banner_rect.width() / banner_rect.height();
                let uv = if box_aspect > tex_aspect {
                    let vh = (tex_aspect / box_aspect).clamp(0.0, 1.0);
                    let y0 = (1.0 - vh) * 0.5;
                    Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + vh))
                } else {
                    let vw = (box_aspect / tex_aspect).clamp(0.0, 1.0);
                    let x0 = (1.0 - vw) * 0.5;
                    Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + vw, 1.0))
                };
                let fade = state.texture_fade_alpha(tid, ui.ctx());
                let alpha_u8 = (fade * 230.0).round().clamp(0.0, 255.0) as u8;
                bg_shapes.push(egui::Shape::Rect(
                    egui::epaint::RectShape::filled(
                        banner_rect,
                        CornerRadius {
                            nw: 0,
                            sw: 0,
                            ne: 14,
                            se: 14,
                        },
                        Color32::from_white_alpha(alpha_u8),
                    )
                    .with_texture(tid, uv),
                ));

                // Smooth horizontal gradient scrim from left card color into right-side banner
                let base = tokens.surface_container_low;
                let c0 = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 255);
                let c1 = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 195);
                let c2 = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 70);
                let c3 = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 20);
                let x0 = banner_rect.left();
                let x1 = banner_rect.left() + banner_rect.width() * 0.30;
                let x2 = banner_rect.left() + banner_rect.width() * 0.65;
                let x3 = banner_rect.right();
                let yt = banner_rect.top();
                let yb = banner_rect.bottom();
                let mut mesh = egui::Mesh::default();
                for &(x, col) in &[(x0, c0), (x1, c1), (x2, c2), (x3, c3)] {
                    mesh.colored_vertex(pos2(x, yt), col);
                    mesh.colored_vertex(pos2(x, yb), col);
                }
                for seg in 0..3u32 {
                    let i = seg * 2;
                    mesh.add_triangle(i, i + 2, i + 1);
                    mesh.add_triangle(i + 1, i + 2, i + 3);
                }
                bg_shapes.push(egui::Shape::mesh(mesh));
            }
        }
        ui.painter().set(bg_slot, egui::Shape::Vec(bg_shapes));
    }

    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        if m3_sliding_tabs(
            ui,
            tokens,
            Id::new("space-tabs"),
            &[(0usize, "投稿"), (1, "图文动态"), (2, "合集和系列")],
            &mut state.space_tab,
        ) {
            if state.space_tab == 1 {
                state.dynamic_selected_mid = Some(mid);
                state.dynamic_items.clear();
                state.load_dynamic(Some(mid), true);
            } else if state.space_tab == 2 {
                state.send(AppCmd::LoadSpaceCollections(mid));
            }
        }
        if state.space_tab == 0 {
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.space_video_kw)
                    .desired_width(150.0)
                    .hint_text("搜索 TA 的投稿"),
            );
            if m3_button(ui, tokens, "搜索", M3BtnVariant::Tonal).clicked() {
                state.space_video_page = 1;
                state.send(AppCmd::LoadSpaceVideos {
                    mid,
                    page: 1,
                    keyword: state.space_video_kw.clone(),
                    order: state.space_video_order.clone(),
                });
            }
            let mut ord_idx = match state.space_video_order.as_str() {
                "click" => 1usize,
                "stow" => 2usize,
                _ => 0usize,
            };
            if m3_sliding_tabs(
                ui,
                tokens,
                Id::new("space-ord-tabs"),
                &[(0usize, "最新"), (1, "最多播放"), (2, "最多收藏")],
                &mut ord_idx,
            ) {
                state.space_video_order = match ord_idx {
                    1 => "click",
                    2 => "stow",
                    _ => "pubdate",
                }
                .to_string();
                state.space_video_page = 1;
                state.send(AppCmd::LoadSpaceVideos {
                    mid,
                    page: 1,
                    keyword: state.space_video_kw.clone(),
                    order: state.space_video_order.clone(),
                });
            }
        }
    });
    ui.add_space(10.0);

    let owner_face = state
        .space_user
        .as_ref()
        .map(|u| u.face.clone())
        .unwrap_or_default();
    let owner_name = state
        .space_user
        .as_ref()
        .map(|u| u.uname.clone())
        .unwrap_or_default();

    let content_rect = ui.available_rect_before_wrap();
    let scroll_out = egui::ScrollArea::vertical().id_salt(("space_scroll", mid, state.space_tab)).show(ui, |ui| {
        ui.add_space(6.0);
        match state.space_tab {
        0 => {
            let mut vids = state.space_videos.clone();
            for v in &mut vids {
                if v.author_face.is_empty() && !owner_face.is_empty() {
                    v.author_face = owner_face.clone();
                }
                if v.author_name.is_empty() && !owner_name.is_empty() {
                    v.author_name = owner_name.clone();
                }
                if v.author_mid == 0 {
                    v.author_mid = mid;
                }
            }
            render_video_grid(state, ui, tokens, &vids, false);
            ui.horizontal(|ui| {
                if state.space_video_page > 1 && ui.button("上一页").clicked() {
                    state.space_video_page -= 1;
                    state.send(AppCmd::LoadSpaceVideos {
                        mid,
                        page: state.space_video_page,
                        keyword: state.space_video_kw.clone(),
                        order: state.space_video_order.clone(),
                    });
                }
                ui.label(format!(
                    "第 {} 页 (共 {} 个投稿)",
                    state.space_video_page, state.space_video_total
                ));
                if ui.button("下一页").clicked() {
                    state.space_video_page += 1;
                    state.send(AppCmd::LoadSpaceVideos {
                        mid,
                        page: state.space_video_page,
                        keyword: state.space_video_kw.clone(),
                        order: state.space_video_order.clone(),
                    });
                }
            });
        }
        1 => {
            let items = state.dynamic_items.clone();
            let max_w = ui.available_width().min(820.0).max(320.0);
            for d in &items {
                ui.allocate_ui_with_layout(
                    vec2(max_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(max_w);
                        crate::ui::browse::render_dynamic_card(state, ui, tokens, d);
                    },
                );
                ui.add_space(12.0);
            }
            if state.loading_more_dynamic {
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), Sense::hover());
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("space-dyn-more-poly"),
                        r.center(),
                        13.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                });
            }
        }
        _ => {
            let cols = state.space_collections.clone();
            for c in cols {
                let lbl = format!("{} ({} 个视频)", c.title, c.total);
                if m3_icon_text_button(ui, tokens, M3Icon::Folder, &lbl, false, "打开合集").clicked() {
                    state.embedded_stack.push(EmbeddedPage::SpaceCollection {
                        mid,
                        id: c.id,
                        is_season: c.is_season,
                        title: c.title.clone(),
                    });
                    state.send(AppCmd::OpenSpaceCollection {
                        mid,
                        id: c.id,
                        is_season: c.is_season,
                        title: c.title,
                    });
                }
                ui.add_space(6.0);
            }
        }
        }
    });
    crate::ui::paint_top_scroll_fade(ui.painter(), content_rect, tokens.surface);
    if state.space_tab == 1 {
        let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        if max_scroll > 40.0
            && scroll_out.state.offset.y >= max_scroll - 240.0
            && state.dynamic_has_more
            && !state.loading_more_dynamic
            && !state.dynamic_items.is_empty()
        {
            state.load_dynamic(Some(mid), false);
        }
    }
}

pub fn render_space_collection(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
) {
    let heading_txt = if title.starts_with("合集") {
        title.to_string()
    } else {
        format!("合集 · {}", title)
    };
    ui.heading(heading_txt);
    ui.separator();
    let owner_face = state
        .space_user
        .as_ref()
        .map(|u| u.face.clone())
        .unwrap_or_default();
    let owner_name = state
        .space_user
        .as_ref()
        .map(|u| u.uname.clone())
        .unwrap_or_default();
    let owner_mid = state.space_user.as_ref().map(|u| u.mid).unwrap_or(0);
    egui::ScrollArea::vertical().show(ui, |ui| {
        let mut items = state.collection_archives.clone();
        for v in &mut items {
            if v.author_face.is_empty() && !owner_face.is_empty() {
                v.author_face = owner_face.clone();
            }
            if v.author_name.is_empty() && !owner_name.is_empty() {
                v.author_name = owner_name.clone();
            }
            if v.author_mid == 0 && owner_mid > 0 {
                v.author_mid = owner_mid;
            }
        }
        render_video_grid(state, ui, tokens, &items, false);
    });
}

pub fn render_user_center(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    mid: i64,
    initial_tab: usize,
) {
    let mut active_tab = initial_tab;
    if m3_sliding_tabs(
        ui,
        tokens,
        Id::new("ucenter-tabs"),
        &[(0usize, "动态"), (1, "关注"), (2, "粉丝")],
        &mut active_tab,
    ) {
        match active_tab {
            0 => {
                state.dynamic_selected_mid = Some(mid);
                state.dynamic_items.clear();
                state.load_dynamic(Some(mid), true);
            }
            1 => state.send(AppCmd::LoadFollowings {
                mid,
                page: 1,
                keyword: state.center_follow_kw.clone(),
            }),
            _ => state.send(AppCmd::LoadFollowers { mid, page: 1 }),
        }
    }
    if let Some(EmbeddedPage::UserCenter { tab, .. }) = state.embedded_stack.last_mut() {
        *tab = active_tab;
    }
    ui.add_space(10.0);

    let scroll_out = egui::ScrollArea::vertical()
        .id_salt(("ucenter_scroll", mid, active_tab))
        .show(ui, |ui| match active_tab {
            0 => {
                if state.dynamic_loading && state.dynamic_items.is_empty() {
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::hover());
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("uc-dyn-init-poly"),
                        r.center(),
                        16.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                } else {
                    let items = state.dynamic_items.clone();
                    let max_w = ui.available_width().min(820.0).max(320.0);
                    for d in &items {
                        ui.allocate_ui_with_layout(
                            vec2(max_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_width(max_w);
                                crate::ui::browse::render_dynamic_card(state, ui, tokens, d);
                            },
                        );
                        ui.add_space(12.0);
                    }
                    if state.loading_more_dynamic {
                        ui.vertical_centered(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), Sense::hover());
                            draw_m3_polygon_loader(
                                ui.ctx(),
                                ui.painter(),
                                Id::new("uc-dyn-more-poly"),
                                r.center(),
                                13.0,
                                ui.ctx().input(|i| i.time as f32),
                                tokens.primary,
                            );
                            ui.ctx().request_repaint();
                        });
                    }
                    ui.add_space(24.0);
                }
            }
            1 => {
                ui.horizontal(|ui| {
                    let ed = ui.add_sized(
                        [240.0, 34.0],
                        egui::TextEdit::singleline(&mut state.center_follow_kw)
                            .vertical_align(egui::Align::Center)
                            .hint_text("搜索关注列表..."),
                    );
                    let enter = (ed.lost_focus() || ed.has_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if enter || m3_button(ui, tokens, "搜索", M3BtnVariant::Tonal).clicked() {
                        state.send(AppCmd::LoadFollowings {
                            mid,
                            page: 1,
                            keyword: state.center_follow_kw.clone(),
                        });
                    }
                });
                ui.add_space(10.0);
                let users = state.center_followings.clone();
                render_relation_user_cards(state, ui, tokens, &users);
            }
            _ => {
                let users = state.center_followers.clone();
                render_relation_user_cards(state, ui, tokens, &users);
            }
        });

    if active_tab == 0 {
        let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        if max_scroll > 40.0
            && scroll_out.state.offset.y >= max_scroll - 240.0
            && state.dynamic_has_more
            && !state.loading_more_dynamic
            && !state.dynamic_items.is_empty()
        {
            state.load_dynamic(Some(mid), false);
        }
    }
}

/// Full user relation cards (unified single-source-of-truth `render_user_card_row`)!
fn render_relation_user_cards(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    users: &[bili_api::UserCard],
) {
    if users.is_empty() {
        ui.label(RichText::new("暂无列表数据").color(tokens.on_surface_variant));
        return;
    }
    for u in users {
        crate::ui::render_user_card_row(state, ui, tokens, u, None);
    }
}
