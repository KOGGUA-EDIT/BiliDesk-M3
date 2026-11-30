use bili_api::SearchVideoOrder;
use bili_core::format_count;
use egui::{CornerRadius, RichText, Stroke};

use crate::state::{AppCmd, AppState, SearchTab};
use crate::theme::Md3Tokens;
use crate::ui::{render_bangumi_grid, render_live_grid, render_video_grid};

pub fn render_dynamic_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if !state.nav_user.is_login {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.heading("登录后查看关注 UP 主动态");
                if ui.button("扫码登录").clicked() {
                    state.show_login_modal = true;
                    state.send(AppCmd::StartQrLogin);
                }
            });
        });
        return;
    }

    ui.columns(2, |cols| {
        // Left sidebar: UP list (narrower visual layout via ScrollArea)
        cols[0].set_max_width(240.0);
        cols[0].horizontal(|ui| {
            ui.label(RichText::new("关注列表").strong());
            ui.add(
                egui::TextEdit::singleline(&mut state.dynamic_up_search)
                    .desired_width(120.0)
                    .hint_text("筛选 UP"),
            );
        });
        cols[0].separator();

        egui::ScrollArea::vertical()
            .id_salt("dyn_up_list")
            .show(&mut cols[0], |ui| {
                if ui
                    .selectable_label(state.dynamic_selected_mid.is_none(), "📌 全部动态")
                    .clicked()
                {
                    state.dynamic_selected_mid = None;
                    state.send(AppCmd::LoadDynamic {
                        host_mid: None,
                        reset: true,
                    });
                }
                let kw = state.dynamic_up_search.to_lowercase();
                let portal = state.dynamic_portal.clone();
                for up in portal {
                    if !kw.is_empty() && !up.uname.to_lowercase().contains(&kw) {
                        continue;
                    }
                    let label = if up.has_update {
                        format!("● {}", up.uname)
                    } else {
                        up.uname.clone()
                    };
                    let selected = state.dynamic_selected_mid == Some(up.mid);
                    let resp = ui.selectable_label(selected, label);
                    if resp.clicked() {
                        state.dynamic_selected_mid = Some(up.mid);
                        state.send(AppCmd::LoadDynamic {
                            host_mid: Some(up.mid),
                            reset: true,
                        });
                    }
                    resp.context_menu(|ui| {
                        if ui.button("打开 UP 主主页").clicked() {
                            state.open_user_space(up.mid);
                            ui.close_menu();
                        }
                    });
                }
            });

        // Right column: Dynamic Feed
        cols[1].horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.dynamic_filter_kw)
                    .desired_width(220.0)
                    .hint_text("筛选本页动态（标题/正文/UP）"),
            );
            if ui
                .selectable_label(!state.settings.follow_card_wall, "动态流")
                .clicked()
            {
                state.settings.follow_card_wall = false;
                state.save_settings();
            }
            if ui
                .selectable_label(state.settings.follow_card_wall, "视频卡片墙")
                .clicked()
            {
                state.settings.follow_card_wall = true;
                state.save_settings();
            }
        });
        cols[1].separator();

        egui::ScrollArea::vertical()
            .id_salt("dyn_feed_scroll")
            .show(&mut cols[1], |ui| {
                let kw = state.dynamic_filter_kw.to_lowercase();
                let items: Vec<_> = state
                    .dynamic_items
                    .iter()
                    .filter(|d| {
                        if kw.is_empty() {
                            return true;
                        }
                        d.text.to_lowercase().contains(&kw)
                            || d.author_name.to_lowercase().contains(&kw)
                            || d.video
                                .as_ref()
                                .is_some_and(|v| v.title.to_lowercase().contains(&kw))
                    })
                    .cloned()
                    .collect();

                if state.settings.follow_card_wall {
                    let vids: Vec<_> = items.into_iter().filter_map(|d| d.video).collect();
                    render_video_grid(state, ui, tokens, &vids, false);
                } else {
                    for d in items {
                        egui::Frame::NONE
                            .fill(tokens.surface_container_low)
                            .corner_radius(CornerRadius::same(tokens.radius_md as u8))
                            .stroke(Stroke::new(1.0, tokens.outline_variant))
                            .inner_margin(12.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .link(RichText::new(&d.author_name).strong().size(14.0))
                                        .clicked()
                                    {
                                        state.open_user_space(d.author_mid);
                                    }
                                    ui.label(
                                        RichText::new(&d.pub_time)
                                            .size(11.5)
                                            .color(tokens.on_surface_variant),
                                    );
                                });
                                if !d.text.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(&d.text);
                                }
                                if let Some(ref v) = d.video {
                                    ui.add_space(6.0);
                                    if ui
                                        .button(format!("▶ 投稿视频：{}", v.title))
                                        .clicked()
                                    {
                                        state.open_video(v.bvid.clone(), v.cid);
                                    }
                                }
                                if let Some(rid) = d.live_room_id {
                                    ui.add_space(6.0);
                                    let t = d.live_title.as_deref().unwrap_or("正在直播");
                                    if ui.button(format!("🔴 直播间：{}", t)).clicked() {
                                        state.open_live(rid);
                                    }
                                }
                                if !d.images.is_empty() {
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for img_url in d.images.iter().take(4) {
                                            if let Some(tid) = state.request_image(img_url, ui.ctx()) {
                                                ui.image((tid, egui::vec2(120.0, 90.0)));
                                            }
                                        }
                                    });
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let like_txt = if d.is_liked {
                                        format!("❤ 已赞 {}", d.like_count)
                                    } else {
                                        format!("👍 {}", d.like_count)
                                    };
                                    if ui.small_button(like_txt).clicked() {
                                        state.send(AppCmd::ThumbDynamic {
                                            id: d.id_str.clone(),
                                            like: !d.is_liked,
                                        });
                                    }
                                    ui.label(
                                        RichText::new(format!("💬 {}", d.comment_count))
                                            .size(12.0)
                                            .color(tokens.on_surface_variant),
                                    );
                                    ui.label(
                                        RichText::new(format!("↪ {}", d.forward_count))
                                            .size(12.0)
                                            .color(tokens.on_surface_variant),
                                    );
                                });
                            });
                        ui.add_space(8.0);
                    }
                }
            });
    });
}

pub fn render_search_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    // Hot search & history when no query submitted
    if state.search_submitted.is_empty() {
        ui.heading("热搜榜单");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let trending = state.search_trending.clone();
            for (i, t) in trending.iter().enumerate() {
                let label = if t.badge.is_empty() {
                    format!("{}. {}", i + 1, t.show_name)
                } else {
                    format!("{}. {} [{}]", i + 1, t.show_name, t.badge)
                };
                if ui.button(label).clicked() {
                    state.search_input = t.keyword.clone();
                    state.search_submitted = t.keyword.clone();
                    state.settings.push_search_history(&t.keyword);
                    state.save_settings();
                    state.send(AppCmd::Search {
                        keyword: t.keyword.clone(),
                        tab: state.search_tab,
                        order: state.search_video_order,
                        reset: true,
                    });
                }
            }
        });
        ui.add_space(12.0);
        if !state.settings.search_history.is_empty() {
            ui.horizontal(|ui| {
                ui.heading("搜索历史");
                if ui.small_button("清空").clicked() {
                    state.settings.search_history.clear();
                    state.save_settings();
                }
            });
            ui.horizontal_wrapped(|ui| {
                let hist = state.settings.search_history.clone();
                for kw in hist {
                    if ui.button(&kw).clicked() {
                        state.search_input = kw.clone();
                        state.search_submitted = kw.clone();
                        state.send(AppCmd::Search {
                            keyword: kw,
                            tab: state.search_tab,
                            order: state.search_video_order,
                            reset: true,
                        });
                    }
                }
            });
        }
        return;
    }

    // 4 Kind Tabs + Video Sort Chips
    ui.horizontal(|ui| {
        let tabs = [
            (SearchTab::Video, "视频"),
            (SearchTab::Live, "直播"),
            (SearchTab::Bangumi, "番剧"),
            (SearchTab::User, "用户"),
        ];
        for (tab, label) in tabs {
            if ui
                .selectable_label(state.search_tab == tab, RichText::new(label).size(14.5).strong())
                .clicked()
            {
                state.search_tab = tab;
                state.send(AppCmd::Search {
                    keyword: state.search_submitted.clone(),
                    tab,
                    order: state.search_video_order,
                    reset: true,
                });
            }
        }

        if state.search_tab == SearchTab::Video {
            ui.separator();
            let orders = [
                (SearchVideoOrder::TotalRank, "综合排序"),
                (SearchVideoOrder::PubDate, "最新发布"),
                (SearchVideoOrder::Click, "最多播放"),
            ];
            for (ord, label) in orders {
                if ui
                    .selectable_label(state.search_video_order == ord, label)
                    .clicked()
                {
                    state.search_video_order = ord;
                    state.send(AppCmd::Search {
                        keyword: state.search_submitted.clone(),
                        tab: SearchTab::Video,
                        order: ord,
                        reset: true,
                    });
                }
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("改用网页版搜索 ↗").clicked() {
                let url = format!(
                    "https://search.bilibili.com/all?keyword={}",
                    urlencoding::encode(&state.search_submitted)
                );
                state.link_handler.open_external(&url);
            }
        });
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| match state.search_tab {
        SearchTab::Video => {
            let items = state.search_videos.clone();
            render_video_grid(state, ui, tokens, &items, false);
            ui.vertical_centered(|ui| {
                if ui.button("加载更多视频").clicked() {
                    state.send(AppCmd::Search {
                        keyword: state.search_submitted.clone(),
                        tab: SearchTab::Video,
                        order: state.search_video_order,
                        reset: false,
                    });
                }
            });
        }
        SearchTab::Live => {
            let items = state.search_lives.clone();
            render_live_grid(state, ui, tokens, &items);
        }
        SearchTab::Bangumi => {
            let items = state.search_bangumis.clone();
            render_bangumi_grid(state, ui, tokens, &items);
        }
        SearchTab::User => {
            let users = state.search_users.clone();
            for u in users {
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.link(RichText::new(&u.uname).strong().size(15.0)).clicked() {
                                state.open_user_space(u.mid);
                            }
                            ui.label(format!("Lv.{}", u.level));
                            ui.label(format!("粉丝 {}", format_count(u.fans)));
                            ui.label(format!("投稿 {}", u.videos));
                        });
                        if !u.sign.is_empty() {
                            ui.label(RichText::new(&u.sign).color(tokens.on_surface_variant));
                        }
                    });
                ui.add_space(6.0);
            }
        }
    });
}

pub fn render_bangumi_detail(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    let Some(detail) = state.bangumi_detail.clone() else {
        ui.spinner();
        return;
    };

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(tid) = state.request_image(&detail.cover, ui.ctx()) {
                ui.image((tid, egui::vec2(160.0, 214.0)));
            }
            ui.vertical(|ui| {
                ui.heading(&detail.title);
                if !detail.subtitle.is_empty() {
                    ui.label(RichText::new(&detail.subtitle).color(tokens.on_surface_variant));
                }
                ui.label(format!(
                    "{} · 评分 {} · 追番 {} · {}",
                    detail.season_type_name,
                    detail.score,
                    format_count(detail.follow_count),
                    detail.renewal_time
                ));
                ui.add_space(6.0);
                ui.label(&detail.evaluate);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(latest) = detail.episodes.last() {
                        if ui.button("▶ 播放最新一集").clicked() {
                            state.open_video(latest.bvid.clone(), latest.cid);
                        }
                    }
                    if ui.button("❤ 追番").clicked() {
                        state.send(AppCmd::ToggleBangumiFollow {
                            season_id: detail.season_id,
                            follow: true,
                        });
                    }
                    if ui.button("取消追番").clicked() {
                        state.send(AppCmd::ToggleBangumiFollow {
                            season_id: detail.season_id,
                            follow: false,
                        });
                    }
                });
            });
        });

        ui.separator();
        ui.heading(format!("选集 ({})", detail.episodes.len()));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for ep in &detail.episodes {
                let label = if ep.long_title.is_empty() {
                    format!("第 {} 话", ep.title)
                } else {
                    format!("{} {}", ep.title, ep.long_title)
                };
                if ui.button(label).clicked() {
                    state.open_video(ep.bvid.clone(), ep.cid);
                }
            }
        });
    });
}
