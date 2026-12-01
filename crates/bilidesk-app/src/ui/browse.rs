use bili_api::SearchVideoOrder;
use bili_core::format_count;
use egui::{CornerRadius, Id, RichText, Sense, vec2};

use crate::state::{AppCmd, AppState, SearchTab};
use crate::theme::{
    M3BtnVariant, M3Icon, Md3Tokens, SpringSpec, draw_m3_icon, draw_m3_polygon_loader, lerp_color,
    m3_button, m3_card, m3_expandable_search_bar_with_hint, m3_icon_text_button, m3_sliding_tabs,
    spring, spring_reset, spring_with_velocity, STATE_HOVER,
};
use crate::ui::{
    paint_circle_avatar, paint_top_scroll_fade, render_bangumi_grid, render_live_grid,
    render_video_grid,
};

pub fn render_dynamic_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if !state.nav_user.is_login {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.heading("登录后查看关注 UP 主动态");
                ui.add_space(8.0);
                if m3_button(ui, tokens, "扫码登录", M3BtnVariant::Filled).clicked() {
                    state.show_login_modal = true;
                    state.send(AppCmd::StartQrLogin);
                }
            });
        });
        return;
    }

    let total_rect = ui.available_rect_before_wrap();
    let left_w = 248.0_f32.min((total_rect.width() * 0.28).max(190.0));
    let gap = 14.0;
    let left_rect = egui::Rect::from_min_size(total_rect.min, vec2(left_w, total_rect.height()));
    let right_rect = egui::Rect::from_min_max(
        egui::pos2(left_rect.right() + gap, total_rect.top()),
        total_rect.max,
    );

    // Left column: Following UP list + Collapsible M3 Search Pill (fixed 40px header height!)
    ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
        ui.set_clip_rect(left_rect);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 40.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if !state.dynamic_up_search_expanded {
                    ui.label(RichText::new("关注列表").size(16.0).color(tokens.on_surface));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let _ = m3_expandable_search_bar_with_hint(
                        ui,
                        tokens,
                        Id::new("dyn-up-expand-search"),
                        &mut state.dynamic_up_search,
                        &mut state.dynamic_up_search_expanded,
                        "搜索关注 UP...",
                        (left_w - 8.0).clamp(150.0, 232.0),
                    );
                });
            },
        );
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("dyn_up_list")
            .show(ui, |ui| {
                // Build unified row list: [None ("全部动态"), Some(up)...] with ONE shared bouncy sliding pill!
                let kw = state.dynamic_up_search.to_lowercase();
                let portal = state.dynamic_portal.clone();
                let filtered: Vec<_> = portal
                    .into_iter()
                    .filter(|up| kw.is_empty() || up.uname.to_lowercase().contains(&kw))
                    .collect();

                let row_h = 38.0_f32;
                let gap_y = 4.0_f32;
                let row_w = ui.available_width().max(140.0);
                let total_rows = 1 + filtered.len();
                let mut rects = Vec::with_capacity(total_rows);
                let mut resps = Vec::with_capacity(total_rows);
                let mut selected_idx = 0usize;

                for idx in 0..total_rows {
                    let (r, resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
                    let is_sel = if idx == 0 {
                        state.dynamic_selected_mid.is_none()
                    } else {
                        state.dynamic_selected_mid == Some(filtered[idx - 1].mid)
                    };
                    if is_sel {
                        selected_idx = idx;
                    }
                    rects.push(r);
                    resps.push(resp);
                    if idx + 1 < total_rows {
                        ui.add_space(gap_y);
                    }
                }

                // Shared bouncy vertical sliding pill indicator (like left Nav Rail!)
                if let Some(sel_r) = rects.get(selected_idx) {
                    let target_rel_y = sel_r.center().y - rects[0].top();
                    let (pill_rel_y, vel_y) = spring_with_velocity(
                        ui.ctx(),
                        Id::new("dyn-up-pill-y"),
                        target_rel_y,
                        SpringSpec::EXPRESSIVE_SLIDE_PILL,
                    );
                    let stretch = (vel_y.abs() * 0.010).clamp(0.0, 7.0);
                    let pill_rect = egui::Rect::from_center_size(
                        egui::pos2(sel_r.center().x, rects[0].top() + pill_rel_y),
                        vec2(row_w, (row_h + stretch).min(row_h + 7.0)),
                    );
                    ui.painter().rect_filled(
                        pill_rect,
                        CornerRadius::same(12),
                        tokens.primary_container,
                    );
                }

                // Draw hover layers + row contents on top of the shared sliding pill
                let mut pick_mid: Option<Option<i64>> = None;
                for idx in 0..total_rows {
                    let r = rects[idx];
                    let resp = &resps[idx];
                    let is_sel = idx == selected_idx;
                    let hov = spring(
                        ui.ctx(),
                        Id::new(("dyn-up-hov", idx)),
                        if resp.hovered() && !is_sel { STATE_HOVER } else { 0.0 },
                        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                    );
                    if hov > 0.002 {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(12),
                            egui::Color32::from_rgba_unmultiplied(
                                tokens.on_surface.r(),
                                tokens.on_surface.g(),
                                tokens.on_surface.b(),
                                (hov * 255.0).round() as u8,
                            ),
                        );
                    }
                    let sel_fx = spring(
                        ui.ctx(),
                        Id::new(("dyn-up-fx", idx)),
                        if is_sel { 1.0 } else { 0.0 },
                        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                    );
                    let fg = lerp_color(tokens.on_surface, tokens.primary, sel_fx);

                    if idx == 0 {
                        draw_m3_icon(
                            ui.painter(),
                            egui::pos2(r.left() + 20.0, r.center().y),
                            M3Icon::Home,
                            fg,
                            15.0,
                        );
                        ui.painter().text(
                            egui::pos2(r.left() + 38.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            "全部动态",
                            egui::FontId::new(13.5, crate::theme::font_medium()),
                            fg,
                        );
                        if resp.clicked() && !is_sel {
                            pick_mid = Some(None);
                        }
                    } else {
                        let up = &filtered[idx - 1];
                        let av_rect = egui::Rect::from_center_size(
                            egui::pos2(r.left() + 20.0, r.center().y),
                            vec2(26.0, 26.0),
                        );
                        if let Some(tid) = state.request_image(&up.face, ui.ctx()) {
                            let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, av_rect);
                            ui.painter().add(egui::Shape::Rect(
                                egui::epaint::RectShape::filled(
                                    av_rect,
                                    CornerRadius::same(13),
                                    egui::Color32::WHITE,
                                )
                                .with_texture(tid, uv),
                            ));
                        } else {
                            ui.painter().circle_filled(av_rect.center(), 13.0, tokens.surface_container_high);
                        }
                        let short_name: String = up.uname.chars().take(12).collect();
                        ui.painter().text(
                            egui::pos2(r.left() + 40.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            short_name,
                            egui::FontId::proportional(13.0),
                            fg,
                        );
                        if up.has_update {
                            ui.painter().circle_filled(
                                egui::pos2(r.right() - 12.0, r.center().y),
                                3.5,
                                tokens.primary,
                            );
                        }
                        if resp.clicked() && !is_sel {
                            pick_mid = Some(Some(up.mid));
                        }
                        let up_mid = up.mid;
                        resp.context_menu(|ui| {
                            if ui.button("打开 UP 主主页").clicked() {
                                state.open_user_space(up_mid);
                                ui.close_menu();
                            }
                        });
                    }
                }

                if let Some(next_mid) = pick_mid {
                    if let Some(m) = next_mid {
                        // Mark this UP's dynamic update dot as read AND persist across restarts!
                        for u in &mut state.dynamic_portal {
                            if u.mid == m {
                                u.has_update = false;
                            }
                        }
                        let now_ts = chrono::Utc::now().timestamp();
                        state.settings.dynamic_read_ts.insert(m, now_ts);
                        state.save_settings();
                    }
                    state.dynamic_slide_dir = if next_mid.is_none() { -1.0 } else { 1.0 };
                    state.dynamic_selected_mid = next_mid;
                    state.dynamic_items.clear();
                    state.dynamic_loading = true;
                    spring_reset(ui.ctx(), Id::new("bili-dyn-slide"), 0.0, 0.0);
                    state.send(AppCmd::LoadDynamic {
                        host_mid: next_mid,
                        reset: true,
                    });
                }
            });
    });

    // Right column: Sliding layout tabs + Animated feed area
    ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
        ui.set_clip_rect(right_rect);
        ui.horizontal(|ui| {
            let mut mode = state.settings.follow_card_wall;
            if m3_sliding_tabs(
                ui,
                tokens,
                Id::new("dyn-layout-tabs"),
                &[(false, "动态流"), (true, "视频卡片墙")],
                &mut mode,
            ) {
                state.dynamic_slide_dir = if mode { 1.0 } else { -1.0 };
                spring_reset(ui.ctx(), Id::new("bili-dyn-slide"), 0.0, 0.0);
                state.settings.follow_card_wall = mode;
                state.save_settings();
            }
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.dynamic_filter_kw)
                    .desired_width(220.0)
                    .hint_text("筛选本页动态（标题/正文/UP）"),
            );
        });
        ui.add_space(10.0);

        let feed_rect = ui.available_rect_before_wrap();
        let slide_t = spring(
            ui.ctx(),
            Id::new("bili-dyn-slide"),
            1.0,
            SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
        )
        .clamp(0.0, 1.0);
        let dx = 32.0 * state.dynamic_slide_dir * (1.0 - slide_t);
        let anim_rect = feed_rect.translate(vec2(dx, 0.0));

        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("dyn_feed_stable")
                .max_rect(anim_rect),
            |ui| {
                ui.set_clip_rect(feed_rect);
                ui.set_min_width(feed_rect.width());
                if slide_t < 0.995 {
                    ui.set_opacity(((slide_t - 0.05) / 0.95).clamp(0.0, 1.0));
                }
                if state.dynamic_loading {
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("dyn-loading-poly"),
                        feed_rect.center(),
                        18.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                } else {
                egui::ScrollArea::vertical()
                    .id_salt("dyn_feed_scroll")
                    .show(ui, |ui| {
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

                        ui.add_space(24.0);
                        if state.settings.follow_card_wall {
                            let vids: Vec<_> = items
                                .into_iter()
                                .filter_map(|d| {
                                    let mut v = d.video?;
                                    if v.author_face.is_empty() {
                                        v.author_face = d.author_face;
                                    }
                                    if v.author_name.is_empty() {
                                        v.author_name = d.author_name;
                                    }
                                    if v.author_mid == 0 {
                                        v.author_mid = d.author_mid;
                                    }
                                    Some(v)
                                })
                                .collect();
                            render_video_grid(state, ui, tokens, &vids, false);
                        } else {
                            for d in items {
                                m3_card(ui, tokens, |ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(ui.available_width(), 36.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let tex = state.request_image(&d.author_face, ui.ctx());
                                            if paint_circle_avatar(ui, tokens, tex, 34.0, &d.author_name).clicked() {
                                                state.open_user_space(d.author_mid);
                                            }
                                            ui.add_space(6.0);
                                            if ui
                                                .link(RichText::new(&d.author_name).size(14.0).color(tokens.on_surface))
                                                .clicked()
                                            {
                                                state.open_user_space(d.author_mid);
                                            }
                                            ui.label(
                                                RichText::new(&d.pub_time)
                                                    .size(12.0)
                                                    .color(tokens.on_surface_variant),
                                            );
                                        },
                                    );
                                    if !d.text.is_empty() {
                                        ui.add_space(6.0);
                                        ui.label(&d.text);
                                    }
                                    if let Some(ref v) = d.video {
                                        ui.add_space(8.0);
                                        let card_w = ui.available_width().min(540.0).max(240.0);
                                        let card_h = 98.0_f32;
                                        let (card_rect, card_resp) =
                                            ui.allocate_exact_size(vec2(card_w, card_h), egui::Sense::click());
                                        let bg = if card_resp.hovered() {
                                            tokens.surface_container_high
                                        } else {
                                            tokens.surface_container
                                        };
                                        ui.painter().rect_filled(card_rect, CornerRadius::same(12), bg);

                                        // Left 16:9 rounded video thumbnail with cover_aspect_uv & duration badge
                                        let thumb_rect = egui::Rect::from_min_size(
                                            card_rect.min + vec2(6.0, 6.0),
                                            vec2(154.0, 86.0),
                                        );
                                        if let Some(tid) = state.request_image(&v.cover, ui.ctx()) {
                                            let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, thumb_rect);
                                            ui.painter().add(egui::Shape::Rect(
                                                egui::epaint::RectShape::filled(
                                                    thumb_rect,
                                                    CornerRadius::same(8),
                                                    egui::Color32::WHITE,
                                                )
                                                .with_texture(tid, uv),
                                            ));
                                        } else {
                                            ui.painter().rect_filled(
                                                thumb_rect,
                                                CornerRadius::same(8),
                                                tokens.surface_container_highest,
                                            );
                                            draw_m3_icon(
                                                ui.painter(),
                                                thumb_rect.center(),
                                                M3Icon::Play,
                                                tokens.on_surface_variant,
                                                20.0,
                                            );
                                        }
                                        if v.duration_sec > 0 {
                                            let ds = bili_core::format_duration(v.duration_sec);
                                            let dg = ui.painter().layout_no_wrap(
                                                ds,
                                                egui::FontId::proportional(10.5),
                                                egui::Color32::WHITE,
                                            );
                                            let pill = egui::Rect::from_min_size(
                                                egui::pos2(
                                                    thumb_rect.right() - dg.size().x - 10.0,
                                                    thumb_rect.bottom() - dg.size().y - 6.0,
                                                ),
                                                dg.size() + vec2(6.0, 2.0),
                                            );
                                            ui.painter().rect_filled(
                                                pill,
                                                CornerRadius::same(4),
                                                egui::Color32::from_black_alpha(175),
                                            );
                                            ui.painter().galley(
                                                pill.min + vec2(3.0, 1.0),
                                                dg,
                                                egui::Color32::WHITE,
                                            );
                                        }

                                        // Right title + view/danmaku stats
                                        let tx = thumb_rect.right() + 12.0;
                                        let tw = (card_rect.right() - tx - 10.0).max(80.0);
                                        let title_clip = egui::Rect::from_min_size(
                                            egui::pos2(tx, card_rect.top() + 10.0),
                                            vec2(tw, 44.0),
                                        );
                                        let tg = ui.painter().layout(
                                            v.title.clone(),
                                            egui::FontId::new(13.5, crate::theme::font_medium()),
                                            tokens.on_surface,
                                            tw,
                                        );
                                        ui.painter()
                                            .with_clip_rect(title_clip)
                                            .galley(title_clip.min, tg, tokens.on_surface);

                                        let stat_y = card_rect.bottom() - 18.0;
                                        let icon_y = stat_y + 1.0;
                                        crate::theme::draw_mini_play_icon(
                                            ui.painter(),
                                            egui::pos2(tx + 6.0, icon_y),
                                            tokens.on_surface_variant,
                                        );
                                        let vg = ui.painter().layout_no_wrap(
                                            bili_core::format_count(v.view_count),
                                            egui::FontId::proportional(11.5),
                                            tokens.on_surface_variant,
                                        );
                                        let vw = vg.size().x;
                                        ui.painter().galley(
                                            egui::pos2(tx + 16.0, stat_y - vg.size().y * 0.5 - 0.3),
                                            vg,
                                            tokens.on_surface_variant,
                                        );
                                        let dm_x = tx + 16.0 + vw + 14.0;
                                        crate::theme::draw_mini_danmaku_icon(
                                            ui.painter(),
                                            egui::pos2(dm_x, icon_y),
                                            tokens.on_surface_variant,
                                        );
                                        let dmg = ui.painter().layout_no_wrap(
                                            bili_core::format_count(v.danmaku_count),
                                            egui::FontId::proportional(11.5),
                                            tokens.on_surface_variant,
                                        );
                                        ui.painter().galley(
                                            egui::pos2(dm_x + 10.0, stat_y - dmg.size().y * 0.5 - 0.3),
                                            dmg,
                                            tokens.on_surface_variant,
                                        );

                                        if card_resp.on_hover_text("点击播放视频").clicked() {
                                            state.open_video(v.bvid.clone(), v.cid);
                                        }
                                    }
                                    if let Some(rid) = d.live_room_id {
                                        ui.add_space(6.0);
                                        let t = d.live_title.as_deref().unwrap_or("正在直播");
                                        if m3_icon_text_button(
                                            ui,
                                            tokens,
                                            M3Icon::Play,
                                            &format!("直播 · {}", t),
                                            true,
                                            "进入直播间",
                                        )
                                        .clicked()
                                        {
                                            state.open_live(rid);
                                        }
                                    }
                                    if !d.images.is_empty() {
                                        ui.add_space(6.0);
                                        ui.horizontal_wrapped(|ui| {
                                            for img_url in d.images.iter().take(4) {
                                                if let Some(tid) = state.request_image(img_url, ui.ctx()) {
                                                    ui.add(
                                                        egui::Image::new((tid, vec2(128.0, 96.0)))
                                                            .corner_radius(CornerRadius::same(8)),
                                                    );
                                                }
                                            }
                                        });
                                    }
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        let like_txt = if d.is_liked {
                                            format!("已赞 {}", d.like_count)
                                        } else {
                                            format!("{}", d.like_count)
                                        };
                                        if m3_icon_text_button(
                                            ui,
                                            tokens,
                                            M3Icon::ThumbUp,
                                            &like_txt,
                                            d.is_liked,
                                            "点赞动态",
                                        )
                                        .clicked()
                                        {
                                            state.send(AppCmd::ThumbDynamic {
                                                id: d.id_str.clone(),
                                                like: !d.is_liked,
                                            });
                                        }
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(format!("评论 {}", d.comment_count))
                                                .size(12.0)
                                                .color(tokens.on_surface_variant),
                                        );
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(format!("转发 {}", d.forward_count))
                                                .size(12.0)
                                                .color(tokens.on_surface_variant),
                                        );
                                    });
                                });
                                ui.add_space(10.0);
                            }
                        }
                    });
                }
                paint_top_scroll_fade(ui.painter(), feed_rect, tokens.surface);
            },
        );
    });
}

pub fn render_search_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    if state.search_submitted.is_empty() {
        ui.label(RichText::new("热搜榜单").size(16.0).color(tokens.on_surface));
        ui.add_space(8.0);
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
        ui.add_space(16.0);
        if !state.settings.search_history.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new("搜索历史").size(16.0).color(tokens.on_surface));
                if m3_button(ui, tokens, "清空", M3BtnVariant::Text).clicked() {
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

    // M3 Sliding Tabs for Search Kind & Video Sort
    ui.horizontal_wrapped(|ui| {
        let tabs = [
            (SearchTab::Video, "视频"),
            (SearchTab::Live, "直播"),
            (SearchTab::Bangumi, "番剧"),
            (SearchTab::User, "用户"),
        ];
        if m3_sliding_tabs(ui, tokens, Id::new("search-kind-tabs"), &tabs, &mut state.search_tab) {
            state.send(AppCmd::Search {
                keyword: state.search_submitted.clone(),
                tab: state.search_tab,
                order: state.search_video_order,
                reset: true,
            });
        }

        if state.search_tab == SearchTab::Video {
            ui.add_space(10.0);
            let orders = [
                (SearchVideoOrder::TotalRank, "综合"),
                (SearchVideoOrder::PubDate, "最新"),
                (SearchVideoOrder::Click, "最多播放"),
            ];
            if m3_sliding_tabs(ui, tokens, Id::new("search-order-tabs"), &orders, &mut state.search_video_order) {
                state.send(AppCmd::Search {
                    keyword: state.search_submitted.clone(),
                    tab: SearchTab::Video,
                    order: state.search_video_order,
                    reset: true,
                });
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if m3_button(ui, tokens, "网页版搜索 ↗", M3BtnVariant::Text).clicked() {
                let url = format!(
                    "https://search.bilibili.com/all?keyword={}",
                    urlencoding::encode(&state.search_submitted)
                );
                state.link_handler.open_external(&url);
            }
        });
    });
    ui.add_space(12.0);

    egui::ScrollArea::vertical().show(ui, |ui| match state.search_tab {
        SearchTab::Video => {
            let items = state.search_videos.clone();
            render_video_grid(state, ui, tokens, &items, false);
            ui.vertical_centered(|ui| {
                if m3_button(ui, tokens, "加载更多视频", M3BtnVariant::Tonal).clicked() {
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
                m3_card(ui, tokens, |ui| {
                    ui.horizontal(|ui| {
                        if ui.link(RichText::new(&u.uname).size(16.0).color(tokens.on_surface)).clicked() {
                            state.open_user_space(u.mid);
                        }
                        ui.label(format!("Lv.{} · 粉丝 {} · 投稿 {}", u.level, format_count(u.fans), u.videos));
                    });
                    if !u.sign.is_empty() {
                        ui.label(RichText::new(&u.sign).color(tokens.on_surface_variant));
                    }
                });
                ui.add_space(8.0);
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
        m3_card(ui, tokens, |ui| {
            ui.horizontal(|ui| {
                if let Some(tid) = state.request_image(&detail.cover, ui.ctx()) {
                    ui.image((tid, egui::vec2(160.0, 214.0)));
                }
                ui.add_space(12.0);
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
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if let Some(latest) = detail.episodes.last() {
                            if m3_button(ui, tokens, "▶ 播放最新一集", M3BtnVariant::Filled).clicked() {
                                state.open_video(latest.bvid.clone(), latest.cid);
                            }
                        }
                        if m3_button(ui, tokens, "❤ 追番", M3BtnVariant::Tonal).clicked() {
                            state.send(AppCmd::ToggleBangumiFollow {
                                season_id: detail.season_id,
                                follow: true,
                            });
                        }
                        if m3_button(ui, tokens, "取消追番", M3BtnVariant::Text).clicked() {
                            state.send(AppCmd::ToggleBangumiFollow {
                                season_id: detail.season_id,
                                follow: false,
                            });
                        }
                    });
                });
            });
        });

        ui.add_space(14.0);
        ui.label(RichText::new(format!("选集 ({})", detail.episodes.len())).size(16.0).color(tokens.on_surface));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for ep in &detail.episodes {
                let label = if ep.long_title.is_empty() {
                    format!("第 {} 话", ep.title)
                } else {
                    format!("{} {}", ep.title, ep.long_title)
                };
                if ui
                    .add(egui::Button::new(label).corner_radius(CornerRadius::same(10)))
                    .clicked()
                {
                    state.open_video(ep.bvid.clone(), ep.cid);
                }
            }
        });
    });
}
