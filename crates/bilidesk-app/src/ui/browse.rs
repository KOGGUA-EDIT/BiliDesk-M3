use bili_api::{DynamicItem, SearchVideoOrder, VideoItem};
use bili_core::format_count;
use egui::{Area, Color32, CornerRadius, FontId, Id, Order, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::state::{AppCmd, AppState, CommentTarget, SearchTab};
use crate::theme::{
    M3BtnVariant, M3Icon, Md3Tokens, SpringSpec, build_highlighted_layout_job, draw_m3_icon,
    draw_m3_polygon_loader, font_medium, lerp_color, m3_button, m3_card,
    m3_expandable_search_bar_with_hint, m3_expressive_toggle_group, m3_icon_button,
    m3_icon_text_button, m3_sliding_tabs, render_extracted_highlights, spring, spring_reset,
    spring_with_velocity, STATE_HOVER,
};
use crate::ui::{
    paint_circle_avatar, paint_top_scroll_fade, render_bangumi_grid_hl, render_live_grid_hl,
    render_video_grid, render_video_grid_hl, search_highlight_color, submit_global_search,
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
                    spring_reset(ui.ctx(), Id::new("bili-dyn-slide"), 0.0, 0.0);
                    state.load_dynamic(next_mid, true);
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
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(("dyn_feed_scroll", state.settings.follow_card_wall))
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
                                    || d.orig.as_ref().is_some_and(|o| {
                                        o.text.to_lowercase().contains(&kw)
                                            || o.video
                                                .as_ref()
                                                .is_some_and(|v| v.title.to_lowercase().contains(&kw))
                                    })
                            })
                            .cloned()
                            .collect();

                        ui.add_space(24.0);
                        if state.settings.follow_card_wall {
                            let vids: Vec<_> = items
                                .into_iter()
                                .filter_map(|d| {
                                    let mut v = d.video.or_else(|| d.orig.and_then(|o| o.video))?;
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
                            let max_card_w = ui.available_width().min(820.0).max(320.0);
                            for d in &items {
                                ui.allocate_ui_with_layout(
                                    vec2(max_card_w, 0.0),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.set_width(max_card_w);
                                        render_dynamic_card(state, ui, tokens, d);
                                    },
                                );
                                ui.add_space(12.0);
                            }
                        }

                        if state.loading_more_dynamic {
                            ui.vertical_centered(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), Sense::hover());
                                draw_m3_polygon_loader(
                                    ui.ctx(),
                                    ui.painter(),
                                    Id::new("dyn-more-poly"),
                                    r.center(),
                                    13.0,
                                    ui.ctx().input(|i| i.time as f32),
                                    tokens.primary,
                                );
                                ui.ctx().request_repaint();
                            });
                        }
                        ui.add_space(28.0);
                    });

                    // Auto-refresh next page when reaching bottom in BOTH dynamic feed AND card wall!
                    let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
                    if max_scroll > 40.0
                        && scroll_out.state.offset.y >= max_scroll - 260.0
                        && state.dynamic_has_more
                        && !state.loading_more_dynamic
                        && !state.dynamic_items.is_empty()
                    {
                        let sel_mid = state.dynamic_selected_mid;
                        state.load_dynamic(sel_mid, false);
                    }
                }
                paint_top_scroll_fade(ui.painter(), feed_rect, tokens.surface);
            },
        );
    });
}

/// Large-format video embed used inside Dynamic cards, forwarded dynamics, and User Center dynamics
/// (matching original BiliDesk's full-width 16:9 cover + centered play button + duration pill + title).
pub fn render_dynamic_video_embed(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    v: &VideoItem,
) {
    let cover_w = ui.available_width().max(220.0);
    let cover_h = (cover_w * 9.0 / 16.0).round().clamp(140.0, 440.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(cover_w, cover_h), Sense::click());
    let cr = CornerRadius::same(12);

    if let Some(tid) = state.request_image_hd(&v.cover, ui.ctx()) {
        let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, rect);
        ui.painter().add(egui::Shape::Rect(
            egui::epaint::RectShape::filled(rect, cr, Color32::WHITE).with_texture(tid, uv),
        ));
    } else {
        ui.painter().rect_filled(rect, cr, tokens.surface_container_highest);
    }

    // Subtle dark scrim on hover
    if resp.hovered() {
        ui.painter().rect_filled(rect, cr, Color32::from_black_alpha(38));
    }

    // Centered circular play button overlay (matching screenshot 1!)
    let btn_r = if resp.hovered() { 28.0 } else { 25.0 };
    ui.painter().circle_filled(
        rect.center(),
        btn_r,
        Color32::from_black_alpha(if resp.hovered() { 185 } else { 150 }),
    );
    ui.painter().circle_stroke(
        rect.center(),
        btn_r,
        Stroke::new(1.5, Color32::from_white_alpha(200)),
    );
    draw_m3_icon(
        ui.painter(),
        rect.center() + vec2(1.5, 0.0),
        M3Icon::Play,
        Color32::WHITE,
        18.0,
    );

    // Bottom-right duration pill
    if v.duration_sec > 0 {
        let ds = bili_core::format_duration(v.duration_sec);
        let dg = ui
            .painter()
            .layout_no_wrap(ds, FontId::proportional(11.5), Color32::WHITE);
        let pill = Rect::from_min_size(
            pos2(
                rect.right() - dg.size().x - 16.0,
                rect.bottom() - dg.size().y - 12.0,
            ),
            dg.size() + vec2(10.0, 4.0),
        );
        ui.painter()
            .rect_filled(pill, CornerRadius::same(6), Color32::from_black_alpha(180));
        ui.painter().galley(pill.min + vec2(5.0, 2.0), dg, Color32::WHITE);
    }

    // Bottom-left view/danmaku pill if present
    if v.view_count > 0 || v.danmaku_count > 0 {
        let stat_txt = format!(
            "播放 {}  弹幕 {}",
            format_count(v.view_count),
            format_count(v.danmaku_count)
        );
        let sg = ui
            .painter()
            .layout_no_wrap(stat_txt, FontId::proportional(11.0), Color32::WHITE);
        let pill = Rect::from_min_size(
            pos2(rect.left() + 10.0, rect.bottom() - sg.size().y - 12.0),
            sg.size() + vec2(10.0, 4.0),
        );
        ui.painter()
            .rect_filled(pill, CornerRadius::same(6), Color32::from_black_alpha(165));
        ui.painter().galley(pill.min + vec2(5.0, 2.0), sg, Color32::WHITE);
    }

    let resolved_bvid = if !v.bvid.is_empty() {
        v.bvid.clone()
    } else if v.aid > 0 {
        bili_api::av_to_bv(v.aid)
    } else {
        String::new()
    };

    if resp.on_hover_text("点击播放视频").clicked() && !resolved_bvid.is_empty() {
        state.open_video(resolved_bvid.clone(), v.cid);
    }

    if !v.title.is_empty() {
        ui.add_space(8.0);
        let t_resp = ui.add(
            egui::Label::new(
                RichText::new(&v.title)
                    .font(FontId::new(15.0, font_medium()))
                    .color(tokens.on_surface),
            )
            .sense(Sense::click()),
        );
        if t_resp.clicked() && !resolved_bvid.is_empty() {
            state.open_video(resolved_bvid, v.cid);
        }
    }
}

/// Shared large-format Dynamic Card (used by Dynamic Feed, UP Space Dynamics, and User Center Dynamics).
pub fn render_dynamic_card(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    d: &DynamicItem,
) {
    let card_alpha = state.card_fade_alpha(&format!("dyn:{}", d.id_str), ui.ctx());
    ui.scope(|ui| {
        if card_alpha < 0.999 {
            ui.set_opacity(card_alpha);
        }
        m3_card(ui, tokens, |ui| {
            ui.set_min_width(ui.available_width());
            // Header: Avatar + Author + pub_time · pub_action
            ui.horizontal(|ui| {
                let tex = state.request_image(&d.author_face, ui.ctx());
                if paint_circle_avatar(ui, tokens, tex, 40.0, &d.author_name).clicked()
                    && d.author_mid > 0
                {
                    state.open_user_space(d.author_mid);
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(&d.author_name)
                                    .font(FontId::new(14.5, font_medium()))
                                    .color(tokens.on_surface),
                            )
                            .sense(Sense::click()),
                        )
                        .clicked()
                        && d.author_mid > 0
                    {
                        state.open_user_space(d.author_mid);
                    }
                    let meta = if !d.pub_action.is_empty() && !d.pub_time.is_empty() {
                        format!("{} · {}", d.pub_time, d.pub_action)
                    } else if !d.pub_time.is_empty() {
                        d.pub_time.clone()
                    } else {
                        d.pub_action.clone()
                    };
                    if !meta.is_empty() {
                        ui.label(
                            RichText::new(meta)
                                .size(12.0)
                                .color(tokens.on_surface_variant),
                        );
                    }
                });
            });

            // Main body text + extracted link/phone/keypoint box
            if !d.text.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(&d.text)
                        .size(tokens.fs(14.0))
                        .line_height(Some(tokens.line_h(14.0)))
                        .color(tokens.on_surface),
                );
                let mut open_bv = None;
                let mut toast_msg = None;
                render_extracted_highlights(ui, tokens, &d.text, &mut open_bv, &mut toast_msg);
                if let Some(bv) = open_bv {
                    state.open_video(bv, 0);
                }
                if let Some(t) = toast_msg {
                    state.show_toast(t);
                }
            }

            // Video embed (large 16:9 full-width card matching screenshot 1!)
            if let Some(ref v) = d.video {
                ui.add_space(10.0);
                render_dynamic_video_embed(state, ui, tokens, v);
            }

            // Live embed
            if let Some(rid) = d.live_room_id {
                ui.add_space(10.0);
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

            // Image gallery (single wide hero image or responsive 2/3-col grid -> native Lightbox preview!)
            if !d.images.is_empty() {
                ui.add_space(10.0);
                let avail = ui.available_width().max(220.0);
                if d.images.len() == 1 {
                    let img_url = &d.images[0];
                    let img_w = avail.min(580.0);
                    let img_h = (img_w * 0.62).clamp(180.0, 380.0);
                    let (ir, iresp) = ui.allocate_exact_size(vec2(img_w, img_h), Sense::click());
                    if let Some(tid) = state.request_image_hd(img_url, ui.ctx()) {
                        let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, ir);
                        ui.painter().add(egui::Shape::Rect(
                            egui::epaint::RectShape::filled(ir, CornerRadius::same(12), Color32::WHITE)
                                .with_texture(tid, uv),
                        ));
                    } else {
                        ui.painter().rect_filled(ir, CornerRadius::same(12), tokens.surface_container_high);
                    }
                    if iresp.on_hover_text("点击查看大图").clicked() {
                        state.open_image_viewer(d.images.clone(), 0);
                    }
                } else {
                    let cols = if d.images.len() == 2 || d.images.len() == 4 { 2 } else { 3 };
                    let gap = 8.0;
                    let cell = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).clamp(100.0, 240.0);
                    let indexed: Vec<(usize, &String)> = d.images.iter().enumerate().take(9).collect();
                    for row in indexed.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for &(idx, img_url) in row {
                                let (ir, iresp) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                                if let Some(tid) = state.request_image(img_url, ui.ctx()) {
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
                                }
                                if iresp.on_hover_text("点击查看大图").clicked() {
                                    state.open_image_viewer(d.images.clone(), idx);
                                }
                            }
                        });
                        ui.add_space(gap);
                    }
                }
            }

            // Extra card (article / vote / bangumi / common share)
            if !d.extra_title.is_empty() && d.video.is_none() {
                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(tokens.surface_container)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let t_resp = ui.add(
                            egui::Label::new(
                                RichText::new(&d.extra_title)
                                    .font(FontId::new(13.5, font_medium()))
                                    .color(tokens.on_surface),
                            )
                            .sense(Sense::click()),
                        );
                        if !d.extra_desc.is_empty() {
                            ui.label(
                                RichText::new(&d.extra_desc)
                                    .size(12.0)
                                    .color(tokens.on_surface_variant),
                            );
                        }
                        if t_resp.clicked() && !d.extra_url.is_empty() {
                            let _ = open::that(&d.extra_url);
                        }
                    });
            }

            // Forwarded original dynamic (`d.orig`) — full nested card with video/images/text!
            if let Some(ref orig) = d.orig {
                ui.add_space(10.0);
                egui::Frame::NONE
                    .fill(tokens.surface_container)
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if !orig.author_name.is_empty() {
                            ui.horizontal(|ui| {
                                let otex = state.request_image(&orig.author_face, ui.ctx());
                                if paint_circle_avatar(ui, tokens, otex, 24.0, &orig.author_name).clicked()
                                    && orig.author_mid > 0
                                {
                                    state.open_user_space(orig.author_mid);
                                }
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(format!("@{}", orig.author_name))
                                                .font(FontId::new(13.0, font_medium()))
                                                .color(tokens.primary),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .clicked()
                                    && orig.author_mid > 0
                                {
                                    state.open_user_space(orig.author_mid);
                                }
                                if !orig.pub_time.is_empty() {
                                    ui.label(
                                        RichText::new(&orig.pub_time)
                                            .size(11.5)
                                            .color(tokens.on_surface_variant),
                                    );
                                }
                            });
                            ui.add_space(6.0);
                        }
                        if !orig.text.is_empty() {
                            ui.label(
                                RichText::new(&orig.text)
                                    .size(tokens.fs(13.0))
                                    .line_height(Some(tokens.line_h(13.0)))
                                    .color(tokens.on_surface),
                            );
                            ui.add_space(6.0);
                        }
                        if let Some(ref ov) = orig.video {
                            render_dynamic_video_embed(state, ui, tokens, ov);
                        }
                        if !orig.images.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for (idx, img_url) in orig.images.iter().enumerate().take(6) {
                                    let (ir, iresp) =
                                        ui.allocate_exact_size(vec2(140.0, 105.0), Sense::click());
                                    if let Some(tid) = state.request_image(img_url, ui.ctx()) {
                                        let uv = crate::ui::cover_aspect_uv(ui.ctx(), tid, ir);
                                        ui.painter().add(egui::Shape::Rect(
                                            egui::epaint::RectShape::filled(
                                                ir,
                                                CornerRadius::same(8),
                                                Color32::WHITE,
                                            )
                                            .with_texture(tid, uv),
                                        ));
                                    } else {
                                        ui.painter().rect_filled(
                                            ir,
                                            CornerRadius::same(8),
                                            tokens.surface_container_high,
                                        );
                                    }
                                    if iresp.on_hover_text("点击查看大图").clicked() {
                                        state.open_image_viewer(orig.images.clone(), idx);
                                    }
                                }
                            });
                        }
                        if let Some(rid) = orig.live_room_id {
                            let t = orig.live_title.as_deref().unwrap_or("正在直播");
                            if m3_icon_text_button(ui, tokens, M3Icon::Play, &format!("直播 · {}", t), true, "进入直播间")
                                .clicked()
                            {
                                state.open_live(rid);
                            }
                        }
                        if !orig.extra_title.is_empty() && orig.video.is_none() {
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&orig.extra_title)
                                            .font(FontId::new(13.0, font_medium()))
                                            .color(tokens.on_surface),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                                && !orig.extra_url.is_empty()
                            {
                                let _ = open::that(&orig.extra_url);
                            }
                        }
                    });
            }

            // Bottom 3-column symmetric action bar (Forward / Comment / Like — matching screenshot 1!)
            ui.add_space(12.0);
            let bar_w = ui.available_width().max(240.0);
            let col_w = (bar_w / 3.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // 1. Forward
                ui.allocate_ui_with_layout(
                    vec2(col_w, 30.0),
                    egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        let fwd_txt = if d.forward_count > 0 {
                            format!("{}", d.forward_count)
                        } else {
                            "转发".to_string()
                        };
                        if m3_icon_text_button(ui, tokens, M3Icon::Share, &fwd_txt, false, "复制动态链接").clicked() {
                            ui.ctx().copy_text(format!("https://t.bilibili.com/{}", d.id_str));
                            state.show_toast("已复制动态链接");
                        }
                    },
                );
                // 2. Comments (native in-app Dynamic Comments Drawer!)
                ui.allocate_ui_with_layout(
                    vec2(col_w, 30.0),
                    egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        let cmt_txt = if d.comment_count > 0 {
                            format!("{}", d.comment_count)
                        } else {
                            "评论".to_string()
                        };
                        if m3_icon_text_button(ui, tokens, M3Icon::ChatBubble, &cmt_txt, false, "查看动态评论")
                            .clicked()
                        {
                            state.open_dynamic_comments(d.clone());
                        }
                    },
                );
                // 3. Like (optimistic toggle!)
                ui.allocate_ui_with_layout(
                    vec2(col_w, 30.0),
                    egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        let like_txt = if d.like_count > 0 {
                            format!("{}", d.like_count)
                        } else {
                            "点赞".to_string()
                        };
                        if m3_icon_text_button(ui, tokens, M3Icon::ThumbUp, &like_txt, d.is_liked, "点赞动态")
                            .clicked()
                        {
                            state.toggle_dynamic_like(&d.id_str);
                        }
                    },
                );
            });
        });
    });
}

pub fn render_search_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    // Persistent search bar inside Search page (supports Enter to confirm!)
    ui.horizontal(|ui| {
        let input_w = (ui.available_width() - 108.0).clamp(180.0, 560.0);
        let r = ui.add_sized(
            [input_w, 36.0],
            egui::TextEdit::singleline(&mut state.search_input)
                .vertical_align(egui::Align::Center)
                .hint_text("输入关键词、UP 主或 BV 号，按回车搜索..."),
        );
        let enter_pressed = (r.lost_focus() || r.has_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter_pressed || m3_button(ui, tokens, "搜索", M3BtnVariant::Filled).clicked() {
            let kw = state.search_input.trim().to_string();
            if !kw.is_empty() {
                submit_global_search(state, kw);
            }
        }
    });

    // Always-accessible Search History pills right below the search bar
    if !state.settings.search_history.is_empty() {
        ui.add_space(8.0);
        let mut pick_kw: Option<String> = None;
        let mut del_idx: Option<usize> = None;
        let mut clear_all = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.label(
                RichText::new("搜索历史:")
                    .size(12.5)
                    .color(tokens.on_surface_variant),
            );
            let hist = state.settings.search_history.clone();
            for (idx, kw) in hist.iter().take(12).enumerate() {
                egui::Frame::NONE
                    .fill(if state.search_submitted == *kw {
                        tokens.primary_container
                    } else {
                        tokens.surface_container
                    })
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(kw).size(12.0).color(
                                            if state.search_submitted == *kw {
                                                tokens.on_primary_container
                                            } else {
                                                tokens.on_surface
                                            },
                                        ),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                pick_kw = Some(kw.clone());
                            }
                            if m3_icon_button(ui, tokens, M3Icon::Close, false, 16.0, "删除该条记录")
                                .clicked()
                            {
                                del_idx = Some(idx);
                            }
                        });
                    });
            }
            if m3_button(ui, tokens, "清空", M3BtnVariant::Text).clicked() {
                clear_all = true;
            }
        });
        if clear_all {
            state.settings.search_history.clear();
            state.save_settings();
        } else if let Some(idx) = del_idx {
            if idx < state.settings.search_history.len() {
                state.settings.search_history.remove(idx);
                state.save_settings();
            }
        }
        if let Some(kw) = pick_kw {
            submit_global_search(state, kw);
        }
    }

    ui.add_space(10.0);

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
                    submit_global_search(state, t.keyword.clone());
                }
            }
        });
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
            let kw = state.search_submitted.clone();
            let tab = state.search_tab;
            let ord = state.search_video_order;
            state.load_search(kw, tab, ord, true);
        }

        if state.search_tab == SearchTab::Video {
            ui.add_space(10.0);
            let orders = [
                (SearchVideoOrder::TotalRank, "综合"),
                (SearchVideoOrder::PubDate, "最新"),
                (SearchVideoOrder::Click, "最多播放"),
            ];
            if m3_sliding_tabs(ui, tokens, Id::new("search-order-tabs"), &orders, &mut state.search_video_order) {
                let kw = state.search_submitted.clone();
                let ord = state.search_video_order;
                state.load_search(kw, SearchTab::Video, ord, true);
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

    let kw_hl = state.search_submitted.clone();
    let hl_col = search_highlight_color(tokens);

    let scroll_out = egui::ScrollArea::vertical()
        .id_salt(("search_scroll", state.search_tab as usize))
        .show(ui, |ui| {
            match state.search_tab {
                SearchTab::Video => {
                    let items = state.search_videos.clone();
                    render_video_grid_hl(state, ui, tokens, &items, false, Some(&kw_hl));
                }
                SearchTab::Live => {
                    let items = state.search_lives.clone();
                    render_live_grid_hl(state, ui, tokens, &items, Some(&kw_hl));
                }
                SearchTab::Bangumi => {
                    let items = state.search_bangumis.clone();
                    render_bangumi_grid_hl(state, ui, tokens, &items, Some(&kw_hl));
                }
                SearchTab::User => {
                    let users = state.search_users.clone();
                    for u in users {
                        let card_alpha = state.card_fade_alpha(&format!("su:{}", u.mid), ui.ctx());
                        let tex = state.request_image(&u.face, ui.ctx());
                        ui.scope(|ui| {
                            if card_alpha < 0.999 {
                                ui.set_opacity(card_alpha);
                            }
                            m3_card(ui, tokens, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    if paint_circle_avatar(ui, tokens, tex, 52.0, &u.uname).clicked() {
                                        state.open_user_space(u.mid);
                                    }
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        let info_w = (ui.available_width() - 96.0).max(160.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let name_job = build_highlighted_layout_job(
                                                &u.uname,
                                                &kw_hl,
                                                FontId::new(16.0, font_medium()),
                                                tokens.on_surface,
                                                hl_col,
                                                info_w,
                                            );
                                            if ui.add(egui::Label::new(name_job).sense(Sense::click())).clicked() {
                                                state.open_user_space(u.mid);
                                            }
                                            egui::Frame::NONE
                                                .fill(tokens.primary_container)
                                                .corner_radius(CornerRadius::same(8))
                                                .inner_margin(egui::Margin::symmetric(6, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(format!("Lv.{}", u.level))
                                                            .size(11.0)
                                                            .color(tokens.primary),
                                                    );
                                                });
                                            ui.label(
                                                RichText::new(format!(
                                                    "粉丝 {} · 投稿 {}",
                                                    format_count(u.fans),
                                                    u.videos
                                                ))
                                                .size(12.5)
                                                .color(tokens.on_surface_variant),
                                            );
                                        });
                                        if !u.official_desc.is_empty() {
                                            ui.add_space(2.0);
                                            ui.label(
                                                RichText::new(format!("认证: {}", u.official_desc))
                                                    .size(12.0)
                                                    .color(tokens.primary),
                                            );
                                        }
                                        if !u.sign.is_empty() {
                                            ui.add_space(3.0);
                                            let sign_job = build_highlighted_layout_job(
                                                &u.sign,
                                                &kw_hl,
                                                FontId::proportional(12.5),
                                                tokens.on_surface_variant,
                                                hl_col,
                                                info_w,
                                            );
                                            ui.label(sign_job);
                                        }
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if m3_button(ui, tokens, "进主页", M3BtnVariant::Tonal).clicked() {
                                            state.open_user_space(u.mid);
                                        }
                                    });
                                });
                            });
                        });
                        ui.add_space(8.0);
                    }
                }
            }

            if state.loading_more_search {
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), Sense::hover());
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        Id::new("search-more-poly"),
                        r.center(),
                        13.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                });
            }
            ui.add_space(24.0);
        });

    // Auto-load next search page on scroll bottom
    let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
    let has_items = match state.search_tab {
        SearchTab::Video => !state.search_videos.is_empty(),
        SearchTab::Live => !state.search_lives.is_empty(),
        SearchTab::Bangumi => !state.search_bangumis.is_empty(),
        SearchTab::User => !state.search_users.is_empty(),
    };
    if max_scroll > 40.0
        && scroll_out.state.offset.y >= max_scroll - 240.0
        && has_items
        && !state.loading_more_search
    {
        let kw = state.search_submitted.clone();
        let tab = state.search_tab;
        let ord = state.search_video_order;
        state.load_search(kw, tab, ord, false);
    }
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

/// Native in-app M3E Slide-In Dynamic Comments Drawer (replaces opening web browser for dynamic comments).
pub fn render_dynamic_comments_drawer(
    state: &mut AppState,
    ctx: &egui::Context,
    tokens: &Md3Tokens,
) {
    let slide_t = spring(
        ctx,
        Id::new("bili-dyn-comments-slide"),
        if state.dyn_comments.open { 1.0 } else { 0.0 },
        SpringSpec::EMPHASIZED_DECELERATE,
    )
    .clamp(0.0, 1.0);

    if !state.dyn_comments.open && slide_t < 0.01 {
        return;
    }

    let screen = ctx.screen_rect();
    let drawer_w = (screen.width() * 0.42).clamp(390.0, 560.0);
    let drawer_x = screen.right() - drawer_w * slide_t;
    let drawer_rect = Rect::from_min_max(
        pos2(drawer_x, screen.top()),
        pos2(drawer_x + drawer_w, screen.bottom()),
    );

    let mut close_req = false;

    // 1. Dim clickable backdrop covering the area to the left of the drawer
    if drawer_x > screen.left() + 4.0 {
        let scrim_rect = Rect::from_min_max(screen.min, pos2(drawer_x, screen.bottom()));
        Area::new(Id::new("bili_dyn_comments_scrim"))
            .order(Order::Foreground)
            .fixed_pos(scrim_rect.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(scrim_rect.size(), Sense::click());
                ui.painter().rect_filled(
                    scrim_rect,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha((slide_t * 130.0).round() as u8),
                );
                if resp.clicked() {
                    close_req = true;
                }
            });
    }

    // 2. Right-hand M3E Comment Sheet
    let oid = state.dyn_comments.oid;
    let comment_type = state.dyn_comments.comment_type;
    let up_mid = state.dyn_comments.up_mid;
    let dyn_id_str = state
        .dyn_comments
        .dyn_item
        .as_ref()
        .map(|d| d.id_str.clone())
        .unwrap_or_default();
    let dyn_author = state
        .dyn_comments
        .dyn_item
        .as_ref()
        .map(|d| d.author_name.clone())
        .unwrap_or_default();
    let dyn_snippet: String = state
        .dyn_comments
        .dyn_item
        .as_ref()
        .map(|d| {
            let s = if !d.text.is_empty() {
                d.text.as_str()
            } else if let Some(ref v) = d.video {
                v.title.as_str()
            } else {
                d.extra_title.as_str()
            };
            let line = s.lines().next().unwrap_or("");
            if line.chars().count() > 38 {
                format!("{}…", line.chars().take(37).collect::<String>())
            } else {
                line.to_string()
            }
        })
        .unwrap_or_default();

    let mut toggle_like_rpid: Option<i64> = None;
    let mut toggle_dislike_rpid: Option<i64> = None;
    let mut delete_rpid: Option<i64> = None;
    let mut open_bv: Option<String> = None;
    let mut open_up: Option<i64> = None;
    let mut open_lightbox: Option<(Vec<String>, usize)> = None;
    let mut toast_msg: Option<String> = None;
    let mut load_more = false;

    Area::new(Id::new("bili_dyn_comments_drawer"))
        .order(Order::Foreground)
        .fixed_pos(drawer_rect.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            egui::Frame::NONE
                .fill(tokens.surface)
                .stroke(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(
                        tokens.outline_variant.r(),
                        tokens.outline_variant.g(),
                        tokens.outline_variant.b(),
                        110,
                    ),
                ))
                .corner_radius(CornerRadius { nw: 18, sw: 18, ne: 0, se: 0 })
                .inner_margin(egui::Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.set_min_size(vec2(drawer_w - 32.0, (screen.height() - 28.0).max(200.0)));
                    ui.set_max_size(vec2(drawer_w - 32.0, (screen.height() - 28.0).max(200.0)));

                    // Header bar
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("动态评论 ({})", state.dyn_comments.total))
                                .font(FontId::new(tokens.fs(17.0), font_medium()))
                                .color(tokens.on_surface),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if m3_icon_button(ui, tokens, M3Icon::Close, false, 30.0, "关闭 (Esc)").clicked() {
                                close_req = true;
                            }
                            if !dyn_id_str.is_empty()
                                && m3_icon_button(ui, tokens, M3Icon::ExternalLink, false, 30.0, "在浏览器查看原动态")
                                    .clicked()
                            {
                                let _ = open::that(format!("https://t.bilibili.com/{}", dyn_id_str));
                            }
                        });
                    });

                    if !dyn_author.is_empty() || !dyn_snippet.is_empty() {
                        ui.label(
                            RichText::new(format!("@{}  {}", dyn_author, dyn_snippet))
                                .size(tokens.fs(12.0))
                                .color(tokens.on_surface_variant),
                        );
                    }
                    ui.add_space(8.0);

                    // Sort toggle
                    if m3_expressive_toggle_group(
                        ui,
                        tokens,
                        Id::new("dyn-comment-sort"),
                        &[(3i32, "按热度"), (2, "按时间")],
                        &mut state.dyn_comments.mode,
                    ) {
                        state.load_dynamic_comments(true);
                    }
                    ui.add_space(8.0);

                    // Top-level pseudo-comment composer card
                    let my_face = state.nav_user.face.clone();
                    let my_uname = if state.nav_user.uname.is_empty() {
                        "我".to_string()
                    } else {
                        state.nav_user.uname.clone()
                    };
                    egui::Frame::NONE
                        .fill(tokens.surface_container_low)
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let my_tex = state.request_image(&my_face, ui.ctx());
                                let _ = paint_circle_avatar(ui, tokens, my_tex, 28.0, &my_uname);
                                ui.add_space(4.0);
                                let edit_resp = ui.add_sized(
                                    [(ui.available_width() - 74.0).max(110.0), 30.0],
                                    egui::TextEdit::singleline(&mut state.dyn_comments.input)
                                        .hint_text("发一条友善的评论..."),
                                );
                                if m3_icon_button(
                                    ui,
                                    tokens,
                                    M3Icon::Emote,
                                    state.dyn_comments.show_emote,
                                    30.0,
                                    "选择表情",
                                )
                                .clicked()
                                {
                                    state.dyn_comments.show_emote = !state.dyn_comments.show_emote;
                                    if state.dyn_comments.show_emote && state.player.emotes.is_empty() {
                                        state.send(AppCmd::LoadEmotes);
                                    }
                                }
                                let enter_send = (edit_resp.lost_focus() || edit_resp.has_focus())
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if (enter_send
                                    || m3_icon_button(ui, tokens, M3Icon::Send, false, 30.0, "发送评论").clicked())
                                    && !state.dyn_comments.input.trim().is_empty()
                                    && oid > 0
                                {
                                    let msg = state.dyn_comments.input.trim().to_string();
                                    state.dyn_comments.input.clear();
                                    state.send(AppCmd::PostComment {
                                        target: CommentTarget::Dynamic,
                                        oid,
                                        comment_type,
                                        message: msg,
                                        root: None,
                                        parent: None,
                                    });
                                }
                            });
                        });

                    if state.dyn_comments.show_emote {
                        ui.add_space(6.0);
                        egui::Frame::NONE
                            .fill(tokens.surface_container_low)
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                                    for em in [
                                        "[doge]", "[笑哭]", "[点赞]", "[妙啊]", "[吃瓜]", "[打call]",
                                        "[支持]", "[星星眼]", "[滑稽]", "[思考]", "[鼓掌]", "[大哭]",
                                    ] {
                                        if ui.small_button(em).clicked() {
                                            state.dyn_comments.input.push_str(em);
                                        }
                                    }
                                });
                            });
                    }

                    ui.add_space(8.0);

                    // Scrollable comments list
                    let scroll_out = egui::ScrollArea::vertical()
                        .id_salt(("dyn_comments_scroll", oid))
                        .show(ui, |ui| {
                            if state.dyn_comments.loading && state.dyn_comments.comments.is_empty() {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());
                                draw_m3_polygon_loader(
                                    ui.ctx(),
                                    ui.painter(),
                                    Id::new("dyn-cmt-init-poly"),
                                    r.center(),
                                    14.0,
                                    ui.ctx().input(|i| i.time as f32),
                                    tokens.primary,
                                );
                                ui.ctx().request_repaint();
                                return;
                            }
                            if state.dyn_comments.comments.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(40.0);
                                    ui.label(
                                        RichText::new("暂无评论，快来抢沙发吧~")
                                            .size(tokens.fs(13.5))
                                            .color(tokens.on_surface_variant),
                                    );
                                });
                                return;
                            }

                            let comments = state.dyn_comments.comments.clone();
                            let my_mid = state.nav_user.mid;
                            let thread_col = Md3Tokens::state_layer(
                                tokens.surface_container_low,
                                tokens.on_surface_variant,
                                0.28,
                            );
                            let thread_stroke = Stroke::new(1.35_f32, thread_col);

                            for c in comments {
                                let av_tex = state.request_image(&c.avatar, ui.ctx());
                                let is_expanded = state.dyn_comments.expanded_replies.contains_key(&c.rpid);
                                let is_loading_rep = state.dyn_comments.loading_replies.contains(&c.rpid);
                                let reply_count = c.rcount.max(c.sub_replies.len() as i64);
                                let sub_list: Vec<bili_api::CommentItem> =
                                    if let Some(exp) = state.dyn_comments.expanded_replies.get(&c.rpid) {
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
                                let inline_here = state
                                    .dyn_comments
                                    .inline_reply_target
                                    .as_ref()
                                    .is_some_and(|(r, _, _)| *r == c.rpid);
                                let has_thread = is_expanded || !sub_list.is_empty() || reply_count > 0 || is_loading_rep || inline_here;
                                let can_delete_root = my_mid > 0 && (c.mid == my_mid || (up_mid > 0 && my_mid == up_mid));

                                egui::Frame::NONE
                                    .fill(tokens.surface_container_low)
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(10.0)
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        let mut root_av_rect = Rect::NOTHING;
                                        ui.horizontal_top(|ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            let av_resp = paint_circle_avatar(ui, tokens, av_tex, 30.0, &c.uname);
                                            root_av_rect = av_resp.rect;
                                            if av_resp.clicked() && c.mid > 0 {
                                                open_up = Some(c.mid);
                                            }
                                            ui.vertical(|ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(&c.uname)
                                                                    .font(FontId::new(tokens.fs(13.0), font_medium()))
                                                                    .color(tokens.on_surface),
                                                            )
                                                            .sense(Sense::click()),
                                                        )
                                                        .clicked()
                                                        && c.mid > 0
                                                    {
                                                        open_up = Some(c.mid);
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
                                                    if !c.location.is_empty() {
                                                        ui.label(
                                                            RichText::new(&c.location)
                                                                .size(tokens.fs(11.0))
                                                                .color(tokens.on_surface_variant),
                                                        );
                                                    }
                                                });
                                                ui.add_space(2.0);
                                                let clen = c.message.chars().count();
                                                let t_exp = state.dyn_comments.expanded_comment_texts.contains(&c.rpid);
                                                if clen > 40 && !t_exp {
                                                    let prev = format!("{}…", c.message.chars().take(40).collect::<String>());
                                                    ui.label(
                                                        RichText::new(prev)
                                                            .size(tokens.fs(13.0))
                                                            .line_height(Some(tokens.line_h(13.0)))
                                                            .color(tokens.on_surface),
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
                                                        state.dyn_comments.expanded_comment_texts.insert(c.rpid);
                                                    }
                                                } else {
                                                    ui.label(
                                                        RichText::new(&c.message)
                                                            .size(tokens.fs(13.0))
                                                            .line_height(Some(tokens.line_h(13.0)))
                                                            .color(tokens.on_surface),
                                                    );
                                                    if clen > 40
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
                                                        state.dyn_comments.expanded_comment_texts.remove(&c.rpid);
                                                    }
                                                }

                                                // Comment pictures -> native Lightbox!
                                                if !c.pictures.is_empty() {
                                                    ui.add_space(4.0);
                                                    let urls: Vec<String> =
                                                        c.pictures.iter().map(|p| p.url.clone()).collect();
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                                        for (pi, u) in urls.iter().enumerate() {
                                                            let (pr, presp) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::click());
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
                                                                ui.painter().rect_filled(pr, CornerRadius::same(8), tokens.surface_container_high);
                                                            }
                                                            if presp.on_hover_text("点击查看大图").clicked() {
                                                                open_lightbox = Some((urls.clone(), pi));
                                                            }
                                                        }
                                                    });
                                                }

                                                render_extracted_highlights(
                                                    ui,
                                                    tokens,
                                                    &c.message,
                                                    &mut open_bv,
                                                    &mut toast_msg,
                                                );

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
                                                        toggle_like_rpid = Some(c.rpid);
                                                    }
                                                    if m3_icon_button(
                                                        ui,
                                                        tokens,
                                                        M3Icon::ThumbDown,
                                                        c.is_disliked,
                                                        26.0,
                                                        "点踩",
                                                    )
                                                    .clicked()
                                                    {
                                                        toggle_dislike_rpid = Some(c.rpid);
                                                    }
                                                    let rep_active = state
                                                        .dyn_comments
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
                                                            state.dyn_comments.inline_reply_target = None;
                                                            state.dyn_comments.inline_reply_input.clear();
                                                        } else {
                                                            state.dyn_comments.inline_reply_target =
                                                                Some((c.rpid, c.rpid, c.uname.clone()));
                                                            state.dyn_comments.inline_reply_input.clear();
                                                            state.dyn_comments.show_inline_emote = false;
                                                        }
                                                    }
                                                    if can_delete_root
                                                        && m3_icon_button(ui, tokens, M3Icon::Trash, false, 26.0, "删除评论")
                                                            .clicked()
                                                    {
                                                        delete_rpid = Some(c.rpid);
                                                    }
                                                });
                                            });
                                        });

                                        if has_thread {
                                            let trunk_x = root_av_rect.center().x.round() + 0.5;
                                            let trunk_top_y = root_av_rect.bottom() + 4.0;
                                            let mut branches: Vec<(f32, f32)> = Vec::new();
                                            if !sub_list.is_empty() {
                                                ui.add_space(6.0);
                                            }
                                            for sub in &sub_list {
                                                let sub_tex = state.request_image(&sub.avatar, ui.ctx());
                                                let mut sub_av_rect = Rect::NOTHING;
                                                let can_del_sub = my_mid > 0 && (sub.mid == my_mid || (up_mid > 0 && my_mid == up_mid));
                                                ui.horizontal_top(|ui| {
                                                    ui.add_space(30.0);
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    let av_r = paint_circle_avatar(ui, tokens, sub_tex, 22.0, &sub.uname);
                                                    sub_av_rect = av_r.rect;
                                                    if av_r.clicked() && sub.mid > 0 {
                                                        open_up = Some(sub.mid);
                                                    }
                                                    ui.vertical(|ui| {
                                                        ui.horizontal_wrapped(|ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Label::new(
                                                                        RichText::new(&sub.uname)
                                                                            .font(FontId::new(tokens.fs(12.0), font_medium()))
                                                                            .color(tokens.on_surface),
                                                                    )
                                                                    .sense(Sense::click()),
                                                                )
                                                                .clicked()
                                                                && sub.mid > 0
                                                            {
                                                                open_up = Some(sub.mid);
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
                                                        let sclen = sub.message.chars().count();
                                                        let st_exp = state.dyn_comments.expanded_comment_texts.contains(&sub.rpid);
                                                        if sclen > 40 && !st_exp {
                                                            let prev = format!("{}…", sub.message.chars().take(40).collect::<String>());
                                                            ui.label(
                                                                RichText::new(prev)
                                                                    .size(tokens.fs(12.5))
                                                                    .line_height(Some(tokens.line_h(12.5)))
                                                                    .color(tokens.on_surface),
                                                            );
                                                            if ui
                                                                .add(egui::Label::new(RichText::new("展开").size(tokens.fs(11.5)).color(tokens.primary)).sense(Sense::click()))
                                                                .clicked()
                                                            {
                                                                state.dyn_comments.expanded_comment_texts.insert(sub.rpid);
                                                            }
                                                        } else {
                                                            ui.label(
                                                                RichText::new(&sub.message)
                                                                    .size(tokens.fs(12.5))
                                                                    .line_height(Some(tokens.line_h(12.5)))
                                                                    .color(tokens.on_surface),
                                                            );
                                                            if sclen > 40
                                                                && ui
                                                                    .add(egui::Label::new(RichText::new("收起").size(tokens.fs(11.5)).color(tokens.primary)).sense(Sense::click()))
                                                                    .clicked()
                                                            {
                                                                state.dyn_comments.expanded_comment_texts.remove(&sub.rpid);
                                                            }
                                                        }
                                                        render_extracted_highlights(ui, tokens, &sub.message, &mut open_bv, &mut toast_msg);
                                                        ui.add_space(2.0);
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing.x = 3.0;
                                                            if m3_icon_text_button(ui, tokens, M3Icon::ThumbUp, &format!("{}", sub.like_count), sub.is_liked, "点赞回复").clicked() {
                                                                toggle_like_rpid = Some(sub.rpid);
                                                            }
                                                            if m3_icon_button(ui, tokens, M3Icon::ThumbDown, sub.is_disliked, 24.0, "点踩").clicked() {
                                                                toggle_dislike_rpid = Some(sub.rpid);
                                                            }
                                                            let sub_rep_active = state
                                                                .dyn_comments
                                                                .inline_reply_target
                                                                .as_ref()
                                                                .is_some_and(|(r, p, _)| *r == c.rpid && *p == sub.rpid);
                                                            if m3_icon_button(ui, tokens, M3Icon::ChatBubble, sub_rep_active, 24.0, "回复").clicked() {
                                                                if sub_rep_active {
                                                                    state.dyn_comments.inline_reply_target = None;
                                                                    state.dyn_comments.inline_reply_input.clear();
                                                                } else {
                                                                    state.dyn_comments.inline_reply_target =
                                                                        Some((c.rpid, sub.rpid, sub.uname.clone()));
                                                                    state.dyn_comments.inline_reply_input.clear();
                                                                    state.dyn_comments.show_inline_emote = false;
                                                                }
                                                            }
                                                            if can_del_sub
                                                                && m3_icon_button(ui, tokens, M3Icon::Trash, false, 24.0, "删除").clicked()
                                                            {
                                                                delete_rpid = Some(sub.rpid);
                                                            }
                                                        });
                                                    });
                                                });
                                                if sub_av_rect.is_positive() {
                                                    branches.push((sub_av_rect.center().y, sub_av_rect.left() - 3.0));
                                                }
                                                ui.add_space(4.0);
                                            }

                                            // Clean vertical inline reply composer inside dynamic comment thread!
                                            if let Some((root_id, parent_id, target_name)) =
                                                state.dyn_comments.inline_reply_target.clone()
                                            {
                                                if root_id == c.rpid {
                                                    let mut comp_av_rect = Rect::NOTHING;
                                                    ui.add_space(4.0);
                                                    ui.horizontal_top(|ui| {
                                                        ui.add_space(30.0);
                                                        ui.spacing_mut().item_spacing.x = 6.0;
                                                        let my_tex = state.request_image(&my_face, ui.ctx());
                                                        let av_r = paint_circle_avatar(ui, tokens, my_tex, 22.0, &my_uname);
                                                        comp_av_rect = av_r.rect;
                                                        let box_w = ui.available_width().max(150.0);
                                                        egui::Frame::NONE
                                                            .fill(tokens.surface_container)
                                                            .stroke(Stroke::new(
                                                                1.0,
                                                                Color32::from_rgba_unmultiplied(
                                                                    tokens.primary.r(),
                                                                    tokens.primary.g(),
                                                                    tokens.primary.b(),
                                                                    95,
                                                                ),
                                                            ))
                                                            .corner_radius(CornerRadius::same(12))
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
                                                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                            if m3_icon_button(ui, tokens, M3Icon::Close, false, 20.0, "关闭").clicked() {
                                                                                state.dyn_comments.inline_reply_target = None;
                                                                                state.dyn_comments.inline_reply_input.clear();
                                                                            }
                                                                        });
                                                                    });
                                                                    let ed = ui.add(
                                                                        egui::TextEdit::multiline(&mut state.dyn_comments.inline_reply_input)
                                                                            .desired_rows(2)
                                                                            .desired_width(inner_w)
                                                                            .hint_text(format!("回复 @{}... (Ctrl+Enter 发送)", target_name)),
                                                                    );
                                                                    ui.horizontal(|ui| {
                                                                        if m3_icon_button(ui, tokens, M3Icon::Emote, state.dyn_comments.show_inline_emote, 26.0, "插入表情").clicked() {
                                                                            state.dyn_comments.show_inline_emote = !state.dyn_comments.show_inline_emote;
                                                                        }
                                                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                            let ctrl_enter = ed.has_focus()
                                                                                && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
                                                                            if (ctrl_enter || m3_button(ui, tokens, "发送", M3BtnVariant::Filled).clicked())
                                                                                && !state.dyn_comments.inline_reply_input.trim().is_empty()
                                                                                && oid > 0
                                                                            {
                                                                                let raw = state.dyn_comments.inline_reply_input.trim().to_string();
                                                                                let msg = if parent_id != root_id && !raw.starts_with("回复 @") {
                                                                                    format!("回复 @{} : {}", target_name, raw)
                                                                                } else {
                                                                                    raw
                                                                                };
                                                                                state.dyn_comments.inline_reply_input.clear();
                                                                                state.dyn_comments.inline_reply_target = None;
                                                                                state.dyn_comments.show_inline_emote = false;
                                                                                state.send(AppCmd::PostComment {
                                                                                    target: CommentTarget::Dynamic,
                                                                                    oid,
                                                                                    comment_type,
                                                                                    message: msg,
                                                                                    root: Some(root_id),
                                                                                    parent: Some(parent_id),
                                                                                });
                                                                            }
                                                                            if m3_button(ui, tokens, "取消", M3BtnVariant::Text).clicked() {
                                                                                state.dyn_comments.inline_reply_target = None;
                                                                                state.dyn_comments.inline_reply_input.clear();
                                                                            }
                                                                        });
                                                                    });
                                                                    if state.dyn_comments.show_inline_emote {
                                                                        ui.horizontal_wrapped(|ui| {
                                                                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                                                            for em in ["[doge]", "[笑哭]", "[点赞]", "[妙啊]", "[吃瓜]", "[滑稽]"] {
                                                                                if ui.small_button(em).clicked() {
                                                                                    state.dyn_comments.inline_reply_input.push_str(em);
                                                                                }
                                                                            }
                                                                        });
                                                                    }
                                                                });
                                                            });
                                                    });
                                                    if comp_av_rect.is_positive() {
                                                        branches.push((comp_av_rect.center().y, comp_av_rect.left() - 3.0));
                                                    }
                                                }
                                            }

                                            // Expand more / Collapse sub-replies
                                            let rem = reply_count.saturating_sub(sub_list.len() as i64);
                                            if is_loading_rep || (!is_expanded && rem > 0) || is_expanded {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(30.0);
                                                    if is_loading_rep {
                                                        ui.label(RichText::new("正在加载回复...").size(tokens.fs(12.0)).color(tokens.on_surface_variant));
                                                    } else if !is_expanded && rem > 0 {
                                                        if m3_button(ui, tokens, &format!("展开更多 {} 条回复", rem), M3BtnVariant::Text).clicked() {
                                                            state.dyn_comments.loading_replies.insert(c.rpid);
                                                            state.send(AppCmd::LoadSubReplies {
                                                                target: CommentTarget::Dynamic,
                                                                oid,
                                                                comment_type,
                                                                root_rpid: c.rpid,
                                                                page: 1,
                                                            });
                                                        }
                                                    } else if is_expanded {
                                                        let has_more = state.dyn_comments.reply_has_more.get(&c.rpid).copied().unwrap_or(false);
                                                        if has_more && m3_button(ui, tokens, "加载更多回复", M3BtnVariant::Text).clicked() {
                                                            let next_pg = state.dyn_comments.reply_pages.get(&c.rpid).copied().unwrap_or(1) + 1;
                                                            state.dyn_comments.loading_replies.insert(c.rpid);
                                                            state.send(AppCmd::LoadSubReplies {
                                                                target: CommentTarget::Dynamic,
                                                                oid,
                                                                comment_type,
                                                                root_rpid: c.rpid,
                                                                page: next_pg,
                                                            });
                                                        }
                                                        if m3_button(ui, tokens, "收起回复", M3BtnVariant::Text).clicked() {
                                                            state.dyn_comments.expanded_replies.remove(&c.rpid);
                                                        }
                                                    }
                                                });
                                            }

                                            // Draw continuous YouTube-style thread curve
                                            if !branches.is_empty() {
                                                let last_idx = branches.len() - 1;
                                                for (i, &(cy, target_x)) in branches.iter().enumerate() {
                                                    let r = 8.0_f32.min((target_x - trunk_x).max(2.0) * 0.6);
                                                    let mut pts = Vec::with_capacity(12);
                                                    if i == last_idx && trunk_top_y < cy - r {
                                                        pts.push(pos2(trunk_x, trunk_top_y));
                                                    }
                                                    pts.push(pos2(trunk_x, cy - r));
                                                    for k in 1..=8 {
                                                        let a = std::f32::consts::PI
                                                            - (k as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                                                        pts.push(pos2(trunk_x + r + a.cos() * r, (cy - r) + a.sin() * r));
                                                    }
                                                    pts.push(pos2(target_x, cy));
                                                    ui.painter().add(egui::Shape::line(pts, thread_stroke));
                                                }
                                            }
                                        }
                                    });
                                ui.add_space(6.0);
                            }

                            if state.dyn_comments.loading_more {
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new("正在加载更多评论...").size(tokens.fs(12.0)).color(tokens.on_surface_variant));
                                });
                            } else if !state.dyn_comments.is_end {
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new("继续下滑自动加载更多评论").size(tokens.fs(12.0)).color(tokens.on_surface_variant));
                                });
                            }
                            ui.add_space(16.0);
                        });

                    let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
                    if max_scroll > 40.0
                        && scroll_out.state.offset.y >= max_scroll - 160.0
                        && !state.dyn_comments.is_end
                        && !state.dyn_comments.loading_more
                        && !state.dyn_comments.comments.is_empty()
                    {
                        load_more = true;
                    }
                });
        });

    if let Some(rpid) = toggle_like_rpid {
        state.toggle_dynamic_comment_like(rpid);
    }
    if let Some(rpid) = toggle_dislike_rpid {
        state.toggle_dynamic_comment_dislike(rpid);
    }
    if let Some(rpid) = delete_rpid {
        state.delete_dynamic_comment(rpid);
    }
    if let Some(bv) = open_bv {
        state.open_video(bv, 0);
    }
    if let Some(mid) = open_up {
        state.dyn_comments.open = false;
        state.open_user_space(mid);
    }
    if let Some((urls, idx)) = open_lightbox {
        state.open_image_viewer(urls, idx);
    }
    if let Some(t) = toast_msg {
        state.show_toast(t);
    }
    if load_more {
        state.load_dynamic_comments(false);
    }
    if close_req {
        state.dyn_comments.open = false;
    }
}
