use bili_core::{format_bytes, format_count};
use egui::{CornerRadius, RichText, Stroke};

use crate::state::{AppCmd, AppState, EmbeddedPage, PageKey};
use crate::theme::Md3Tokens;
use crate::ui::{render_bangumi_grid, render_live_grid, render_video_grid};

pub fn render_mine_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if !state.nav_user.is_login {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.heading("未登录哔哩哔哩账号");
                ui.add_space(8.0);
                if ui.button("扫码登录").clicked() {
                    state.show_login_modal = true;
                    state.send(AppCmd::StartQrLogin);
                }
                ui.add_space(12.0);
                if ui.button("📁 查看本地离线缓存").clicked() {
                    state.page = PageKey::Cache;
                    state.send(AppCmd::ScanLocalCache);
                }
            });
        });
        return;
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        // User Header Card
        egui::Frame::NONE
            .fill(tokens.surface_container_low)
            .corner_radius(CornerRadius::same(16))
            .stroke(Stroke::new(1.0, tokens.outline_variant))
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let face_url = state.nav_user.face.clone();
                    if let Some(tid) = state.request_image(&face_url, ui.ctx()) {
                        ui.image((tid, egui::vec2(64.0, 64.0)));
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .link(RichText::new(&state.nav_user.uname).heading())
                                .clicked()
                            {
                                let mid = state.nav_user.mid;
                                state.open_user_space(mid);
                            }
                            ui.label(format!(
                                "Lv.{} · 硬币 {:.0}",
                                state.nav_user.level, state.nav_user.money
                            ));
                        });
                        ui.horizontal(|ui| {
                            let mid = state.nav_user.mid;
                            if ui
                                .button(format!("动态 {}", state.nav_user.dynamic_count))
                                .clicked()
                            {
                                state.embedded_stack.push(EmbeddedPage::UserCenter { mid, tab: 0 });
                                state.send(AppCmd::LoadDynamic {
                                    host_mid: Some(mid),
                                    reset: true,
                                });
                            }
                            if ui
                                .button(format!("关注 {}", state.nav_user.following))
                                .clicked()
                            {
                                state.embedded_stack.push(EmbeddedPage::UserCenter { mid, tab: 1 });
                                state.send(AppCmd::LoadFollowings {
                                    mid,
                                    page: 1,
                                    keyword: String::new(),
                                });
                            }
                            if ui
                                .button(format!("粉丝 {}", state.nav_user.follower))
                                .clicked()
                            {
                                state.embedded_stack.push(EmbeddedPage::UserCenter { mid, tab: 2 });
                                state.send(AppCmd::LoadFollowers { mid, page: 1 });
                            }
                        });
                    });
                });

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("🕒 历史记录").clicked() {
                        state.page = PageKey::History;
                        state.send(AppCmd::LoadHistoryVideo { reset: true });
                    }
                    if ui.button("⭐ 我的收藏").clicked() {
                        state.page = PageKey::Favorites;
                        state.send(AppCmd::LoadFavFolders);
                    }
                    if ui.button("📺 稍后再看").clicked() {
                        state.page = PageKey::WatchLater;
                        state.send(AppCmd::LoadWatchLater);
                    }
                    if ui.button("📚 我的订阅").clicked() {
                        state.page = PageKey::Subscription;
                        state.send(AppCmd::LoadSubscriptions { tab: 0, page: 1 });
                    }
                    if ui.button("📁 离线缓存").clicked() {
                        state.page = PageKey::Cache;
                        state.send(AppCmd::ScanLocalCache);
                    }
                });
            });

        ui.add_space(14.0);
        ui.heading("我的收藏夹");
        ui.add_space(6.0);
        let folders = state.fav_folders.clone();
        ui.horizontal_wrapped(|ui| {
            for f in folders {
                if ui
                    .button(format!("📁 {} ({})", f.title, f.media_count))
                    .clicked()
                {
                    state.fav_selected_id = f.id;
                    state.page = PageKey::Favorites;
                    state.send(AppCmd::LoadFavFolderVideos {
                        media_id: f.id,
                        keyword: String::new(),
                        page: 1,
                    });
                }
            }
        });
    });
}

pub fn render_history_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.horizontal(|ui| {
        if ui.selectable_label(state.history_tab == 0, "视频历史").clicked() {
            state.history_tab = 0;
            state.send(AppCmd::LoadHistoryVideo { reset: true });
        }
        if ui.selectable_label(state.history_tab == 1, "直播历史").clicked() {
            state.history_tab = 1;
            state.send(AppCmd::LoadHistoryLive { reset: true });
        }
        ui.add(
            egui::TextEdit::singleline(&mut state.history_search)
                .desired_width(200.0)
                .hint_text("搜索历史记录"),
        );
        if ui.button("清空全部历史").clicked() {
            state.send(AppCmd::ClearHistory);
        }
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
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
                if ui.button("加载更多历史").clicked() {
                    state.send(AppCmd::LoadHistoryVideo { reset: false });
                }
            });
        } else {
            let rooms = state.history_lives.clone();
            render_live_grid(state, ui, tokens, &rooms);
        }
    });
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
        if ui.button("🔄 重新扫描").clicked() {
            state.send(AppCmd::ScanLocalCache);
        }
        if ui.button("📂 打开下载目录").clicked() {
            let dir = state.settings.effective_download_dir(&state.paths);
            let _ = open::that(&dir);
        }
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        let files = state.local_cache_files.clone();
        if files.is_empty() {
            ui.label("暂无本地视频文件");
        }
        for f in files {
            egui::Frame::NONE
                .fill(tokens.surface_container_low)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&f.file_name).strong());
                        ui.label(format_bytes(f.size_bytes));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("🗑 删除").clicked() {
                                let _ = std::fs::remove_file(&f.path);
                                state.send(AppCmd::ScanLocalCache);
                            }
                            if ui.button("▶ 播放").clicked() {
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
    ui.horizontal(|ui| {
        for (idx, label) in [(0, "订阅合集"), (1, "追番"), (2, "追剧")] {
            if ui.selectable_label(state.sub_tab == idx, label).clicked() {
                state.sub_tab = idx;
                state.send(AppCmd::LoadSubscriptions { tab: idx, page: 1 });
            }
        }
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.sub_tab == 0 {
            let folders = state.sub_folders.clone();
            for f in folders {
                if ui
                    .button(format!("📚 {} ({} 个视频)", f.title, f.media_count))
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

    ui.horizontal(|ui| {
        let tabs = [
            (0, "聊天列表"),
            (1, "回复我的"),
            (2, "@我的"),
            (3, "收到的赞"),
        ];
        for (idx, label) in tabs {
            if ui.selectable_label(state.msg_tab == idx, label).clicked() {
                state.msg_tab = idx;
                match idx {
                    0 => state.send(AppCmd::LoadImSessions),
                    1 => state.send(AppCmd::LoadMsgFeed("reply".into())),
                    2 => state.send(AppCmd::LoadMsgFeed("at".into())),
                    3 => state.send(AppCmd::LoadMsgFeed("like".into())),
                    _ => {}
                }
            }
        }
    });
    ui.separator();

    if state.msg_tab == 0 {
        ui.columns(2, |cols| {
            cols[0].set_max_width(240.0);
            egui::ScrollArea::vertical()
                .id_salt("im_sessions")
                .show(&mut cols[0], |ui| {
                    let sessions = state.im_sessions.clone();
                    for s in sessions {
                        let badge = if s.unread_count > 0 {
                            format!(" ({})", s.unread_count)
                        } else {
                            String::new()
                        };
                        if ui
                            .selectable_label(
                                state.im_selected_talker == s.talker_id,
                                format!("{}{}\n{}", s.talker_name, badge, s.last_msg_preview),
                            )
                            .clicked()
                        {
                            state.im_selected_talker = s.talker_id;
                            state.send(AppCmd::LoadImMessages {
                                talker_id: s.talker_id,
                            });
                        }
                    }
                });

            cols[1].vertical(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt("im_chat_msgs")
                    .max_height((ui.available_height() - 48.0).max(120.0))
                    .show(ui, |ui| {
                        let my_uid = state.nav_user.mid;
                        let msgs = state.im_messages.clone();
                        for m in msgs {
                            let is_me = m.sender_uid == my_uid;
                            let txt = if m.is_recalled {
                                "[已撤回]".to_string()
                            } else if !m.content_text.is_empty() {
                                m.content_text.clone()
                            } else {
                                "[图片/富文本消息]".to_string()
                            };
                            ui.with_layout(
                                if is_me {
                                    egui::Layout::right_to_left(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Min)
                                },
                                |ui| {
                                    egui::Frame::NONE
                                        .fill(if is_me {
                                            tokens.primary_container
                                        } else {
                                            tokens.surface_container
                                        })
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(8.0)
                                        .show(ui, |ui| {
                                            ui.label(txt);
                                        });
                                },
                            );
                            ui.add_space(4.0);
                        }
                    });

                if state.im_selected_talker > 0 {
                    ui.horizontal(|ui| {
                        let r = ui.add_sized(
                            [(ui.available_width() - 80.0).max(120.0), 32.0],
                            egui::TextEdit::singleline(&mut state.im_input).hint_text("输入私信内容..."),
                        );
                        if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || ui.button("发送").clicked()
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
                }
            });
        });
    } else {
        let items = match state.msg_tab {
            1 => state.msg_feed_reply.clone(),
            2 => state.msg_feed_at.clone(),
            _ => state.msg_feed_like.clone(),
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            for it in items {
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.link(RichText::new(&it.user_name).strong()).clicked() {
                                state.open_user_space(it.user_mid);
                            }
                            if it.counts > 1 {
                                ui.label(format!("等 {} 人", it.counts));
                            }
                        });
                        if !it.content.is_empty() {
                            ui.label(&it.content);
                        }
                        if !it.title.is_empty() {
                            ui.label(RichText::new(&it.title).color(tokens.on_surface_variant));
                        }
                    });
                ui.add_space(6.0);
            }
        });
    }
}

pub fn render_user_space(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens, mid: i64) {
    if let Some(u) = state.space_user.clone() {
        egui::Frame::NONE
            .fill(tokens.surface_container_low)
            .corner_radius(CornerRadius::same(14))
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tid) = state.request_image(&u.face, ui.ctx()) {
                        ui.image((tid, egui::vec2(56.0, 56.0)));
                    }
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
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.selectable_label(state.space_tab == 0, "投稿").clicked() {
            state.space_tab = 0;
        }
        if ui.selectable_label(state.space_tab == 1, "图文动态").clicked() {
            state.space_tab = 1;
            state.send(AppCmd::LoadDynamic {
                host_mid: Some(mid),
                reset: true,
            });
        }
        if ui.selectable_label(state.space_tab == 2, "合集和系列").clicked() {
            state.space_tab = 2;
            state.send(AppCmd::LoadSpaceCollections(mid));
        }
        if state.space_tab == 0 {
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut state.space_video_kw)
                    .desired_width(150.0)
                    .hint_text("搜索 TA 的投稿"),
            );
            if ui.button("搜索").clicked() {
                state.space_video_page = 1;
                state.send(AppCmd::LoadSpaceVideos {
                    mid,
                    page: 1,
                    keyword: state.space_video_kw.clone(),
                    order: state.space_video_order.clone(),
                });
            }
            for (ord, lbl) in [("pubdate", "最新"), ("click", "最多播放"), ("stow", "最多收藏")] {
                if ui
                    .selectable_label(state.space_video_order == ord, lbl)
                    .clicked()
                {
                    state.space_video_order = ord.to_string();
                    state.space_video_page = 1;
                    state.send(AppCmd::LoadSpaceVideos {
                        mid,
                        page: 1,
                        keyword: state.space_video_kw.clone(),
                        order: state.space_video_order.clone(),
                    });
                }
            }
        }
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| match state.space_tab {
        0 => {
            let vids = state.space_videos.clone();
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
            for d in items {
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(&d.pub_time).size(11.5).color(tokens.on_surface_variant));
                        if !d.text.is_empty() {
                            ui.label(&d.text);
                        }
                        if let Some(ref v) = d.video {
                            if ui.button(format!("▶ {}", v.title)).clicked() {
                                state.open_video(v.bvid.clone(), v.cid);
                            }
                        }
                    });
                ui.add_space(6.0);
            }
        }
        _ => {
            let cols = state.space_collections.clone();
            for c in cols {
                if ui.button(format!("📚 {} ({} 个视频)", c.title, c.total)).clicked() {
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
            }
        }
    });
}

pub fn render_space_collection(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
) {
    ui.heading(format!("合集 · {}", title));
    ui.separator();
    egui::ScrollArea::vertical().show(ui, |ui| {
        let items = state.collection_archives.clone();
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
    ui.horizontal(|ui| {
        if ui.selectable_label(active_tab == 0, "动态").clicked() {
            active_tab = 0;
            state.send(AppCmd::LoadDynamic {
                host_mid: Some(mid),
                reset: true,
            });
        }
        if ui.selectable_label(active_tab == 1, "关注").clicked() {
            active_tab = 1;
            state.send(AppCmd::LoadFollowings {
                mid,
                page: 1,
                keyword: state.center_follow_kw.clone(),
            });
        }
        if ui.selectable_label(active_tab == 2, "粉丝").clicked() {
            active_tab = 2;
            state.send(AppCmd::LoadFollowers { mid, page: 1 });
        }
    });
    if let Some(EmbeddedPage::UserCenter { tab, .. }) = state.embedded_stack.last_mut() {
        *tab = active_tab;
    }
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| match active_tab {
        0 => {
            let items = state.dynamic_items.clone();
            for d in items {
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(&d.text);
                    });
                ui.add_space(4.0);
            }
        }
        1 => {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.center_follow_kw)
                        .hint_text("搜索关注列表"),
                );
                if ui.button("搜索").clicked() {
                    state.send(AppCmd::LoadFollowings {
                        mid,
                        page: 1,
                        keyword: state.center_follow_kw.clone(),
                    });
                }
            });
            let users = state.center_followings.clone();
            for u in users {
                if ui.link(format!("{} (UID {})", u.uname, u.mid)).clicked() {
                    state.open_user_space(u.mid);
                }
            }
        }
        _ => {
            let users = state.center_followers.clone();
            for u in users {
                if ui.link(format!("{} (UID {})", u.uname, u.mid)).clicked() {
                    state.open_user_space(u.mid);
                }
            }
        }
    });
}
