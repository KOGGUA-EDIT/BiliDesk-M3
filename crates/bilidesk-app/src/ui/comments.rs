//! Single-source-of-truth Comment Thread, Sub-Reply Tree & Inline Reply Composer.
//!
//! Shared identically between the Player VOD Comment Tab (`CommentTarget::Player`)
//! and the Dynamic Comments Drawer (`CommentTarget::Dynamic`) so every visual or
//! interaction update applies everywhere simultaneously.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{Align2, Color32, CornerRadius, FontId, Id, Rect, RichText, Sense, Stroke, pos2, vec2};

use crate::state::{AppCmd, AppState, CommentTarget};
use crate::theme::{
    M3BtnVariant, M3Icon, Md3Tokens, SPACE_2, SpringSpec, draw_m3_icon, draw_m3_polygon_loader,
    font_medium, lerp_color, m3_button, m3_icon_button, m3_icon_text_button,
    render_extracted_highlights, spring,
};
use crate::ui::{
    dimmed_hint_text, format_relative_time, paint_circle_avatar, paint_top_scroll_fade_alpha,
    render_comment_rich_body, render_emote_picker_grid,
};

fn format_exact_local_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

pub struct CommentThreadConfig {
    pub target: CommentTarget,
    pub oid: i64,
    pub comment_type: i32,
    pub up_mid: i64,
    pub scroll_id: Id,
    pub top_spacer: f32,
    pub fade_alpha: Option<f32>,
    pub close_drawer_on_open_up: bool,
}

fn comment_expand_toggle(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    id: Id,
    label: &str,
    fs: f32,
) -> bool {
    let font = FontId::new(tokens.fs(fs), font_medium());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tokens.primary);
    let size = galley.size() + vec2(10.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hov = spring(
        ui.ctx(),
        id,
        if resp.hovered() { 1.0 } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    )
    .clamp(0.0, 1.0);
    if hov > 0.01 {
        let bg = Color32::from_rgba_unmultiplied(
            tokens.primary.r(),
            tokens.primary.g(),
            tokens.primary.b(),
            (hov * 32.0).round() as u8,
        );
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    }
    let fg = lerp_color(tokens.primary, tokens.on_primary_container, hov * 0.35);
    ui.painter()
        .galley(pos2(rect.left() + 5.0, rect.center().y - galley.size().y * 0.5), galley, fg);
    resp.clicked()
}

pub(crate) fn render_composer_emote_preview(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    text: &str,
) {
    if !text.contains('[') || !text.contains(']') {
        return;
    }
    egui::Frame::NONE
        .fill(tokens.surface_container)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            render_comment_rich_body(state, ui, tokens, text, &HashMap::new(), 12.5);
        });
}

pub(crate) fn render_pending_images_strip(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    paths: &mut Vec<PathBuf>,
    id_scope: &str,
) {
    if paths.is_empty() {
        return;
    }
    let mut remove_idx: Option<usize> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (idx, p) in paths.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            let tex = state.request_local_image(p, ui.ctx());
            crate::ui::paint_cover_image(
                state,
                ui,
                rect,
                CornerRadius::same(8),
                tex,
                tokens.surface_container_highest,
            );
            let del_rect = Rect::from_min_size(pos2(rect.right() - 18.0, rect.top() + 2.0), vec2(16.0, 16.0));
            let del_resp = ui.interact(del_rect, Id::new((id_scope, "rm_img", idx)), Sense::click());
            let bg_a = if del_resp.hovered() { 225 } else { 170 };
            ui.painter()
                .circle_filled(del_rect.center(), 8.0, Color32::from_black_alpha(bg_a));
            draw_m3_icon(ui.painter(), del_rect.center(), M3Icon::Close, Color32::WHITE, 10.0);
            if del_resp.on_hover_text("移除图片").clicked() {
                remove_idx = Some(idx);
            } else {
                let _ = resp.on_hover_text(p.file_name().and_then(|n| n.to_str()).unwrap_or("图片"));
            }
        }
    });
    if let Some(idx) = remove_idx {
        paths.remove(idx);
    }
}

pub(crate) fn pick_comment_images(paths: &mut Vec<PathBuf>) {
    if paths.len() >= 3 {
        return;
    }
    if let Some(picked) = rfd::FileDialog::new()
        .add_filter("图片", &["png", "jpg", "jpeg", "webp", "gif"])
        .pick_files()
    {
        for p in picked {
            if paths.len() >= 3 {
                break;
            }
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
}

fn draw_thread_trunk_and_branches(
    painter: &egui::Painter,
    stroke: Stroke,
    x: f32,
    top_y: f32,
    branches: &[(f32, f32)],
) {
    if branches.is_empty() {
        return;
    }
    let last_idx = branches.len() - 1;
    let last_y = branches[last_idx].0;
    let last_tx = branches[last_idx].1;
    let r_last = 8.0_f32.min((last_tx - x).max(2.0) * 0.6);

    // 1) Continuous vertical trunk from avatar bottom to the last branch curve start
    let mut main_pts = Vec::with_capacity(14);
    if top_y < last_y - r_last {
        main_pts.push(pos2(x, top_y));
    }
    main_pts.push(pos2(x, last_y - r_last));
    for k in 1..=8 {
        let a = std::f32::consts::PI - (k as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
        main_pts.push(pos2(x + r_last + a.cos() * r_last, (last_y - r_last) + a.sin() * r_last));
    }
    main_pts.push(pos2(last_tx, last_y));
    painter.add(egui::Shape::line(main_pts, stroke));

    // 2) Intermediate branch curves (only the curved L-arm, zero overlap on trunk!)
    for &(cy, tx) in &branches[..last_idx] {
        let r = 8.0_f32.min((tx - x).max(2.0) * 0.6);
        let mut pts = Vec::with_capacity(11);
        pts.push(pos2(x, cy - r));
        for k in 1..=8 {
            let a = std::f32::consts::PI - (k as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
            pts.push(pos2(x + r + a.cos() * r, (cy - r) + a.sin() * r));
        }
        pts.push(pos2(tx, cy));
        painter.add(egui::Shape::line(pts, stroke));
    }
}

/// Render the complete unified comment list (root comments, default top sub-reply,
/// nested L1/L2 YouTube-style thread lines, emotes & stickers, picture lightbox,
/// highlights, actions, borderless inline reply composer, and infinite auto-load).
pub fn render_comment_thread_list(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    cfg: CommentThreadConfig,
) {
    let target = cfg.target;
    let oid = cfg.oid;
    let comment_type = cfg.comment_type;
    let up_mid = cfg.up_mid;

    let mut comment_clip = Rect::NOTHING;
    let mut toggle_like_rpid: Option<i64> = None;
    let mut toggle_dislike_rpid: Option<i64> = None;
    let mut delete_rpid: Option<i64> = None;
    let mut open_bv: Option<String> = None;
    let mut open_up: Option<i64> = None;
    let mut toast_msg: Option<String> = None;

    let scroll_out = egui::ScrollArea::vertical()
        .id_salt(cfg.scroll_id)
        .show(ui, |ui| {
            comment_clip = ui.clip_rect();
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: 0,
                    right: 12,
                    top: 0,
                    bottom: 0,
                })
                .show(ui, |ui| {
            if cfg.top_spacer > 0.0 {
                ui.add_space(cfg.top_spacer);
            }

            let (comments, is_loading_init, is_loading_more, is_end) = match target {
                CommentTarget::Player => (
                    state.player.comments.clone(),
                    false,
                    state.player.loading_more_comments,
                    state.player.comment_is_end,
                ),
                CommentTarget::Dynamic => (
                    state.dyn_comments.comments.clone(),
                    state.dyn_comments.loading,
                    state.dyn_comments.loading_more,
                    state.dyn_comments.is_end,
                ),
            };

            if is_loading_init && comments.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());
                draw_m3_polygon_loader(
                    ui.ctx(),
                    ui.painter(),
                    cfg.scroll_id.with("init-poly"),
                    r.center(),
                    14.0,
                    ui.ctx().input(|i| i.time as f32),
                    tokens.primary,
                );
                ui.ctx().request_repaint();
                return;
            }

            if comments.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(
                        RichText::new("暂无评论，快来抢沙发吧~")
                            .size(tokens.fs(13.5))
                            .color(tokens.on_surface_variant),
                    );
                });
                return;
            }

            let my_mid = state.nav_user.mid;
            let my_face = state.nav_user.face.clone();
            let my_uname = if state.nav_user.uname.is_empty() {
                "我".to_string()
            } else {
                state.nav_user.uname.clone()
            };

            // Token-calibrated opaque thread color & indents (balanced contrast in dark & light themes!)
            let thread_col = Md3Tokens::state_layer(
                tokens.surface_container_low,
                tokens.outline_variant,
                if tokens.is_dark { 0.85 } else { 0.92 },
            );
            let thread_stroke = Stroke::new(1.35_f32, thread_col);
            let sub_av_sz = 22.0_f32;
            let l1_indent_px = sub_av_sz + SPACE_2; // avatar + 8dp token = 30dp
            let l2_indent_px = l1_indent_px + sub_av_sz; // nested avatar indent = 52dp

            for c in comments {
                let avatar_tex = state.request_image(&c.avatar, ui.ctx());
                let (is_expanded, is_loading_rep, exp_opt, inline_here) = match target {
                    CommentTarget::Player => (
                        state.player.expanded_replies.contains_key(&c.rpid),
                        state.player.loading_replies.contains(&c.rpid),
                        state.player.expanded_replies.get(&c.rpid).cloned(),
                        state
                            .player
                            .inline_reply_target
                            .as_ref()
                            .is_some_and(|(root, _, _)| *root == c.rpid),
                    ),
                    CommentTarget::Dynamic => (
                        state.dyn_comments.expanded_replies.contains_key(&c.rpid),
                        state.dyn_comments.loading_replies.contains(&c.rpid),
                        state.dyn_comments.expanded_replies.get(&c.rpid).cloned(),
                        state
                            .dyn_comments
                            .inline_reply_target
                            .as_ref()
                            .is_some_and(|(root, _, _)| *root == c.rpid),
                    ),
                };

                let reply_count = c.rcount.max(c.sub_replies.len() as i64);
                let sub_list: Vec<bili_api::CommentItem> = if let Some(exp) = exp_opt {
                    exp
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

                let has_thread = is_expanded
                    || !sub_list.is_empty()
                    || reply_count > 0
                    || is_loading_rep
                    || inline_here;
                let can_delete_root =
                    my_mid > 0 && (c.mid == my_mid || (up_mid > 0 && my_mid == up_mid));

                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(crate::theme::SHAPE_MD as u8))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let mut root_av_rect = Rect::NOTHING;
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = SPACE_2;
                            let av_resp = paint_circle_avatar(ui, tokens, avatar_tex, 30.0, &c.uname);
                            root_av_rect = av_resp.rect;
                            if av_resp.clicked() && c.mid > 0 {
                                open_up = Some(c.mid);
                            }
                            ui.vertical(|ui| {
                                ui.set_max_width((ui.available_width() - 4.0).max(80.0));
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
                                    let time_txt = format_relative_time(c.ctime);
                                    let meta_txt = match (time_txt.is_empty(), c.location.is_empty()) {
                                        (false, false) => format!("{} · {}", time_txt, c.location),
                                        (false, true) => time_txt,
                                        (true, false) => c.location.clone(),
                                        (true, true) => String::new(),
                                    };
                                    if !meta_txt.is_empty() {
                                        let resp = ui.label(
                                            RichText::new(meta_txt)
                                                .size(tokens.fs(11.0))
                                                .color(tokens.on_surface_variant),
                                        );
                                        let exact = format_exact_local_time(c.ctime);
                                        if !exact.is_empty() {
                                            resp.on_hover_text(exact);
                                        }
                                    }
                                });
                                ui.add_space(2.0);

                                // Collapse comments > 40 chars until expanded, with real Bilibili emotes & stickers!
                                let char_len = c.message.chars().count();
                                let text_expanded = match target {
                                    CommentTarget::Player => {
                                        state.player.expanded_comment_texts.contains(&c.rpid)
                                    }
                                    CommentTarget::Dynamic => {
                                        state.dyn_comments.expanded_comment_texts.contains(&c.rpid)
                                    }
                                };
                                if char_len > 40 && !text_expanded {
                                    let preview = format!(
                                        "{}…",
                                        c.message.chars().take(40).collect::<String>()
                                    );
                                    render_comment_rich_body(
                                        state, ui, tokens, &preview, &c.emotes, 13.0,
                                    );
                                    if comment_expand_toggle(
                                        ui,
                                        tokens,
                                        Id::new(("cmt-exp", c.rpid)),
                                        "展开",
                                        12.0,
                                    ) {
                                        match target {
                                            CommentTarget::Player => {
                                                state.player.expanded_comment_texts.insert(c.rpid);
                                            }
                                            CommentTarget::Dynamic => {
                                                state.dyn_comments.expanded_comment_texts.insert(c.rpid);
                                            }
                                        }
                                    }
                                } else {
                                    render_comment_rich_body(
                                        state, ui, tokens, &c.message, &c.emotes, 13.0,
                                    );
                                    if char_len > 40
                                        && comment_expand_toggle(
                                            ui,
                                            tokens,
                                            Id::new(("cmt-col", c.rpid)),
                                            "收起",
                                            12.0,
                                        )
                                    {
                                        match target {
                                            CommentTarget::Player => {
                                                state.player.expanded_comment_texts.remove(&c.rpid);
                                            }
                                            CommentTarget::Dynamic => {
                                                state.dyn_comments.expanded_comment_texts.remove(&c.rpid);
                                            }
                                        }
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
                                                ui.allocate_exact_size(vec2(78.0, 78.0), Sense::click());
                                            let pic_tex = state.request_image(u, ui.ctx());
                                            crate::ui::paint_cover_image(
                                                state,
                                                ui,
                                                pr,
                                                CornerRadius::same(8),
                                                pic_tex,
                                                tokens.surface_container_high,
                                            );
                                            let presp = presp.on_hover_text("左键查看大图 · 右键复制/另存为/下载");
                                            if presp.clicked() {
                                                state.open_image_viewer_in(
                                                    urls.clone(),
                                                    pi,
                                                    target == CommentTarget::Player,
                                                );
                                            }
                                            let u_ctx = u.clone();
                                            presp.context_menu(|ui| {
                                                if ui.button("复制图片").clicked() {
                                                    state.send(AppCmd::CopyImageToClipboard {
                                                        url: u_ctx.clone(),
                                                    });
                                                    ui.close_menu();
                                                }
                                                if ui.button("另存为...").clicked() {
                                                    let default_name = u_ctx
                                                        .split('?')
                                                        .next()
                                                        .and_then(|s| s.rsplit('/').next())
                                                        .filter(|s| !s.is_empty())
                                                        .unwrap_or("comment_image.jpg")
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
                                                    state.send(AppCmd::DownloadImageToDefault {
                                                        url: u_ctx.clone(),
                                                    });
                                                    ui.close_menu();
                                                }
                                            });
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
                                ui.allocate_ui_with_layout(
                                    vec2(ui.available_width(), 32.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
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
                                        if m3_icon_button(
                                            ui,
                                            tokens,
                                            M3Icon::ThumbDown,
                                            c.is_disliked,
                                            30.0,
                                            if c.is_disliked { "取消点踩" } else { "点踩" },
                                        )
                                        .clicked()
                                        {
                                            toggle_dislike_rpid = Some(c.rpid);
                                        }
                                        let rep_active = match target {
                                            CommentTarget::Player => state
                                                .player
                                                .inline_reply_target
                                                .as_ref()
                                                .is_some_and(|(r, p, _)| *r == c.rpid && *p == c.rpid),
                                            CommentTarget::Dynamic => state
                                                .dyn_comments
                                                .inline_reply_target
                                                .as_ref()
                                                .is_some_and(|(r, p, _)| *r == c.rpid && *p == c.rpid),
                                        };
                                        if m3_icon_button(
                                            ui,
                                            tokens,
                                            M3Icon::ChatBubble,
                                            rep_active,
                                            30.0,
                                            "回复这条评论",
                                        )
                                        .clicked()
                                        {
                                            toggle_inline_reply(
                                                state,
                                                target,
                                                rep_active,
                                                (c.rpid, c.rpid, c.uname.clone()),
                                            );
                                        }
                                        if can_delete_root
                                            && m3_icon_button(
                                                ui,
                                                tokens,
                                                M3Icon::Trash,
                                                false,
                                                30.0,
                                                "删除评论",
                                            )
                                            .clicked()
                                        {
                                            delete_rpid = Some(c.rpid);
                                        }
                                    },
                                );
                            });
                        });

                        // Sub-replies tree + inline reply composer + expand/collapse controls
                        if has_thread {
                            ui.add_space(6.0);
                            let trunk_x = root_av_rect.center().x.round() + 0.5;
                            let trunk_top_y = root_av_rect.bottom() + 2.0;

                            let mut l1_branches: Vec<(f32, f32)> = Vec::new();
                            let mut prev_l1_av: Option<(i64, Rect)> = None;
                            let mut l2_group: Option<(f32, f32, Vec<(f32, f32)>)> = None;

                            for sub in &sub_list {
                                let is_nested = sub.parent != 0
                                    && sub.parent != c.rpid
                                    && (sub.message.starts_with("回复 @")
                                        || prev_l1_av.is_some_and(|(pid, _)| pid == sub.parent));
                                let indent_px = if is_nested { l2_indent_px } else { l1_indent_px };
                                let sub_tex = state.request_image(&sub.avatar, ui.ctx());
                                let mut sub_av_rect = Rect::NOTHING;
                                let can_delete_sub = my_mid > 0
                                    && (sub.mid == my_mid || (up_mid > 0 && my_mid == up_mid));

                                ui.horizontal_top(|ui| {
                                    ui.add_space(indent_px);
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let av_r =
                                        paint_circle_avatar(ui, tokens, sub_tex, sub_av_sz, &sub.uname);
                                    sub_av_rect = av_r.rect;
                                    if av_r.clicked() && sub.mid > 0 {
                                        open_up = Some(sub.mid);
                                    }
                                    ui.vertical(|ui| {
                                        ui.set_max_width((ui.available_width() - 4.0).max(80.0));
                                        ui.horizontal_wrapped(|ui| {
                                            if ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(&sub.uname)
                                                            .font(FontId::new(
                                                                tokens.fs(12.0),
                                                                font_medium(),
                                                            ))
                                                            .color(tokens.on_surface),
                                                    )
                                                    .sense(Sense::click()),
                                                )
                                                .clicked()
                                                && sub.mid > 0
                                            {
                                                open_up = Some(sub.mid);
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
                                            let sub_time = format_relative_time(sub.ctime);
                                            let sub_meta =
                                                match (sub_time.is_empty(), sub.location.is_empty()) {
                                                    (false, false) => {
                                                        format!("{} · {}", sub_time, sub.location)
                                                    }
                                                    (false, true) => sub_time,
                                                    (true, false) => sub.location.clone(),
                                                    (true, true) => String::new(),
                                                };
                                            if !sub_meta.is_empty() {
                                                let resp = ui.label(
                                                    RichText::new(sub_meta)
                                                        .size(tokens.fs(10.5))
                                                        .color(tokens.on_surface_variant),
                                                );
                                                let exact = format_exact_local_time(sub.ctime);
                                                if !exact.is_empty() {
                                                    resp.on_hover_text(exact);
                                                }
                                            }
                                        });

                                        let sub_chars = sub.message.chars().count();
                                        let sub_exp = match target {
                                            CommentTarget::Player => {
                                                state.player.expanded_comment_texts.contains(&sub.rpid)
                                            }
                                            CommentTarget::Dynamic => state
                                                .dyn_comments
                                                .expanded_comment_texts
                                                .contains(&sub.rpid),
                                        };
                                        if sub_chars > 40 && !sub_exp {
                                            let prev = format!(
                                                "{}…",
                                                sub.message.chars().take(40).collect::<String>()
                                            );
                                            render_comment_rich_body(
                                                state, ui, tokens, &prev, &sub.emotes, 12.5,
                                            );
                                            if comment_expand_toggle(
                                                ui,
                                                tokens,
                                                Id::new(("sub-exp", sub.rpid)),
                                                "展开",
                                                11.5,
                                            ) {
                                                match target {
                                                    CommentTarget::Player => {
                                                        state
                                                            .player
                                                            .expanded_comment_texts
                                                            .insert(sub.rpid);
                                                    }
                                                    CommentTarget::Dynamic => {
                                                        state
                                                            .dyn_comments
                                                            .expanded_comment_texts
                                                            .insert(sub.rpid);
                                                    }
                                                }
                                            }
                                        } else {
                                            render_comment_rich_body(
                                                state,
                                                ui,
                                                tokens,
                                                &sub.message,
                                                &sub.emotes,
                                                12.5,
                                            );
                                            if sub_chars > 40
                                                && comment_expand_toggle(
                                                    ui,
                                                    tokens,
                                                    Id::new(("sub-col", sub.rpid)),
                                                    "收起",
                                                    11.5,
                                                )
                                            {
                                                match target {
                                                    CommentTarget::Player => {
                                                        state
                                                            .player
                                                            .expanded_comment_texts
                                                            .remove(&sub.rpid);
                                                    }
                                                    CommentTarget::Dynamic => {
                                                        state
                                                            .dyn_comments
                                                            .expanded_comment_texts
                                                            .remove(&sub.rpid);
                                                    }
                                                }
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
                                        ui.allocate_ui_with_layout(
                                            vec2(ui.available_width(), 32.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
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
                                                    28.0,
                                                    "点踩",
                                                )
                                                .clicked()
                                                {
                                                    toggle_dislike_rpid = Some(sub.rpid);
                                                }
                                                let sub_rep_active = match target {
                                                    CommentTarget::Player => state
                                                        .player
                                                        .inline_reply_target
                                                        .as_ref()
                                                        .is_some_and(|(r, p, _)| {
                                                            *r == c.rpid && *p == sub.rpid
                                                        }),
                                                    CommentTarget::Dynamic => state
                                                        .dyn_comments
                                                        .inline_reply_target
                                                        .as_ref()
                                                        .is_some_and(|(r, p, _)| {
                                                            *r == c.rpid && *p == sub.rpid
                                                        }),
                                                };
                                                if m3_icon_button(
                                                    ui,
                                                    tokens,
                                                    M3Icon::ChatBubble,
                                                    sub_rep_active,
                                                    28.0,
                                                    "回复这条评论",
                                                )
                                                .clicked()
                                                {
                                                    toggle_inline_reply(
                                                        state,
                                                        target,
                                                        sub_rep_active,
                                                        (c.rpid, sub.rpid, sub.uname.clone()),
                                                    );
                                                }
                                                if can_delete_sub
                                                    && m3_icon_button(
                                                        ui,
                                                        tokens,
                                                        M3Icon::Trash,
                                                        false,
                                                        28.0,
                                                        "删除评论",
                                                    )
                                                    .clicked()
                                                {
                                                    delete_rpid = Some(sub.rpid);
                                                }
                                            },
                                        );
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
                                                    draw_thread_trunk_and_branches(
                                                        ui.painter(),
                                                        thread_stroke,
                                                        ox,
                                                        ot,
                                                        &list,
                                                    );
                                                }
                                                l2_group = Some((sub_x, sub_top, vec![(cy, target_x)]));
                                            }
                                        }
                                    } else {
                                        l1_branches.push((cy, target_x));
                                    }
                                } else {
                                    if let Some((ox, ot, list)) = l2_group.take() {
                                        draw_thread_trunk_and_branches(
                                            ui.painter(),
                                            thread_stroke,
                                            ox,
                                            ot,
                                            &list,
                                        );
                                    }
                                    l1_branches.push((cy, target_x));
                                    prev_l1_av = Some((sub.rpid, sub_av_rect));
                                }
                                ui.add_space(4.0);
                            }

                            if let Some((ox, ot, list)) = l2_group.take() {
                                draw_thread_trunk_and_branches(
                                    ui.painter(),
                                    thread_stroke,
                                    ox,
                                    ot,
                                    &list,
                                );
                            }

                            // Unified borderless inline pseudo-comment reply composer!
                            let active_reply = match target {
                                CommentTarget::Player => state.player.inline_reply_target.clone(),
                                CommentTarget::Dynamic => state.dyn_comments.inline_reply_target.clone(),
                            };
                            if let Some((root_id, parent_id, target_name)) = active_reply {
                                if root_id == c.rpid {
                                    let mut composer_av_rect = Rect::NOTHING;
                                    ui.add_space(6.0);
                                    ui.horizontal_top(|ui| {
                                        ui.add_space(l1_indent_px);
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let my_tex = state.request_image(&my_face, ui.ctx());
                                        let av_r = paint_circle_avatar(
                                            ui, tokens, my_tex, sub_av_sz, &my_uname,
                                        );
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
                                                            RichText::new(format!(
                                                                "回复 @{}",
                                                                target_name
                                                            ))
                                                            .size(tokens.fs(11.5))
                                                            .color(tokens.primary),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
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
                                                                    clear_inline_reply(state, target);
                                                                }
                                                            },
                                                        );
                                                    });

                                                    let ed = {
                                                        let buf = match target {
                                                            CommentTarget::Player => {
                                                                &mut state.player.inline_reply_input
                                                            }
                                                            CommentTarget::Dynamic => {
                                                                &mut state
                                                                    .dyn_comments
                                                                    .inline_reply_input
                                                            }
                                                        };
                                                        ui.add(
                                                            egui::TextEdit::multiline(buf)
                                                                .desired_rows(1)
                                                                .min_size(vec2(inner_w, 38.0))
                                                                .desired_width(inner_w)
                                                                .margin(egui::Margin::symmetric(10, 9))
                                                                .vertical_align(egui::Align::Center)
                                                                .hint_text(dimmed_hint_text(
                                                                    tokens,
                                                                    "输入回复内容... (Ctrl+Enter 发送)",
                                                                )),
                                                        )
                                                    };

                                                    let preview_text = match target {
                                                        CommentTarget::Player => {
                                                            state.player.inline_reply_input.clone()
                                                        }
                                                        CommentTarget::Dynamic => {
                                                            state.dyn_comments.inline_reply_input.clone()
                                                        }
                                                    };
                                                    render_composer_emote_preview(
                                                        state,
                                                        ui,
                                                        tokens,
                                                        &preview_text,
                                                    );

                                                    let mut pending_imgs = match target {
                                                        CommentTarget::Player => std::mem::take(
                                                            &mut state.player.inline_pending_images,
                                                        ),
                                                        CommentTarget::Dynamic => std::mem::take(
                                                            &mut state
                                                                .dyn_comments
                                                                .inline_pending_images,
                                                        ),
                                                    };
                                                    render_pending_images_strip(
                                                        state,
                                                        ui,
                                                        tokens,
                                                        &mut pending_imgs,
                                                        "inline_rep",
                                                    );
                                                    match target {
                                                        CommentTarget::Player => {
                                                            state.player.inline_pending_images =
                                                                pending_imgs;
                                                        }
                                                        CommentTarget::Dynamic => {
                                                            state.dyn_comments.inline_pending_images =
                                                                pending_imgs;
                                                        }
                                                    }

                                                    let action_row_h =
                                                        (36.0 * tokens.font_scale.max(1.0)).round();
                                                    let show_em = match target {
                                                        CommentTarget::Player => {
                                                            state.player.show_inline_emote
                                                        }
                                                        CommentTarget::Dynamic => {
                                                            state.dyn_comments.show_inline_emote
                                                        }
                                                    };
                                                    ui.allocate_ui_with_layout(
                                                        vec2(inner_w, action_row_h),
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if m3_icon_button(
                                                                ui,
                                                                tokens,
                                                                M3Icon::Emote,
                                                                show_em,
                                                                action_row_h,
                                                                "插入表情",
                                                            )
                                                            .clicked()
                                                            {
                                                                let next = !show_em;
                                                                match target {
                                                                    CommentTarget::Player => {
                                                                        state
                                                                            .player
                                                                            .show_inline_emote =
                                                                            next;
                                                                    }
                                                                    CommentTarget::Dynamic => {
                                                                        state
                                                                            .dyn_comments
                                                                            .show_inline_emote =
                                                                            next;
                                                                    }
                                                                }
                                                                if next
                                                                    && state.player.emotes.is_empty()
                                                                {
                                                                    state.send(AppCmd::LoadEmotes);
                                                                }
                                                            }
                                                            let img_cnt = match target {
                                                                CommentTarget::Player => state
                                                                    .player
                                                                    .inline_pending_images
                                                                    .len(),
                                                                CommentTarget::Dynamic => state
                                                                    .dyn_comments
                                                                    .inline_pending_images
                                                                    .len(),
                                                            };
                                                            if m3_icon_button(
                                                                ui,
                                                                tokens,
                                                                M3Icon::Image,
                                                                img_cnt > 0,
                                                                action_row_h,
                                                                "添加图片 (最多3张)",
                                                            )
                                                            .clicked()
                                                            {
                                                                match target {
                                                                    CommentTarget::Player => {
                                                                        pick_comment_images(&mut state.player.inline_pending_images);
                                                                    }
                                                                    CommentTarget::Dynamic => {
                                                                        pick_comment_images(&mut state.dyn_comments.inline_pending_images);
                                                                    }
                                                                }
                                                            }
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    let ctrl_enter = ed.has_focus()
                                                                        && ui.input(|i| {
                                                                            i.modifiers.ctrl
                                                                                && i.key_pressed(
                                                                                    egui::Key::Enter,
                                                                                )
                                                                        });
                                                                    let can_send = match target {
                                                                        CommentTarget::Player => {
                                                                            !state
                                                                                .player
                                                                                .inline_reply_input
                                                                                .trim()
                                                                                .is_empty()
                                                                                || !state
                                                                                    .player
                                                                                    .inline_pending_images
                                                                                    .is_empty()
                                                                        }
                                                                        CommentTarget::Dynamic => {
                                                                            !state
                                                                                .dyn_comments
                                                                                .inline_reply_input
                                                                                .trim()
                                                                                .is_empty()
                                                                                || !state
                                                                                    .dyn_comments
                                                                                    .inline_pending_images
                                                                                    .is_empty()
                                                                        }
                                                                    };
                                                                    if (ctrl_enter
                                                                        || m3_button(
                                                                            ui,
                                                                            tokens,
                                                                            "发送",
                                                                            M3BtnVariant::Filled,
                                                                        )
                                                                        .clicked())
                                                                        && can_send
                                                                        && oid > 0
                                                                    {
                                                                        let (raw, pictures) = match target {
                                                                            CommentTarget::Player => (
                                                                                state
                                                                                    .player
                                                                                    .inline_reply_input
                                                                                    .trim()
                                                                                    .to_string(),
                                                                                state
                                                                                    .player
                                                                                    .inline_pending_images
                                                                                    .clone(),
                                                                            ),
                                                                            CommentTarget::Dynamic => (
                                                                                state
                                                                                    .dyn_comments
                                                                                    .inline_reply_input
                                                                                    .trim()
                                                                                    .to_string(),
                                                                                state
                                                                                    .dyn_comments
                                                                                    .inline_pending_images
                                                                                    .clone(),
                                                                            ),
                                                                        };
                                                                        let msg = if parent_id
                                                                            != root_id
                                                                            && !raw.starts_with(
                                                                                "回复 @",
                                                                            )
                                                                        {
                                                                            format!(
                                                                                "回复 @{} : {}",
                                                                                target_name, raw
                                                                            )
                                                                        } else {
                                                                            raw
                                                                        };
                                                                        clear_inline_reply(
                                                                            state, target,
                                                                        );
                                                                        state.send(
                                                                            AppCmd::PostComment {
                                                                                target,
                                                                                oid,
                                                                                comment_type,
                                                                                message: msg,
                                                                                root: Some(root_id),
                                                                                parent: Some(
                                                                                    parent_id,
                                                                                ),
                                                                                pictures,
                                                                            },
                                                                        );
                                                                    }
                                                                    if m3_button(
                                                                        ui,
                                                                        tokens,
                                                                        "取消",
                                                                        M3BtnVariant::Text,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        clear_inline_reply(
                                                                            state, target,
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        },
                                                    );

                                                    let show_em_now = match target {
                                                        CommentTarget::Player => {
                                                            state.player.show_inline_emote
                                                        }
                                                        CommentTarget::Dynamic => {
                                                            state.dyn_comments.show_inline_emote
                                                        }
                                                    };
                                                    if show_em_now {
                                                        let salt = match target {
                                                            CommentTarget::Player => {
                                                                "player_inline_emote"
                                                            }
                                                            CommentTarget::Dynamic => {
                                                                "dyn_inline_emote"
                                                            }
                                                        };
                                                        if let Some(em) = render_emote_picker_grid(
                                                            state, ui, tokens, salt,
                                                        ) {
                                                            match target {
                                                                CommentTarget::Player => state
                                                                    .player
                                                                    .inline_reply_input
                                                                    .push_str(&em),
                                                                CommentTarget::Dynamic => state
                                                                    .dyn_comments
                                                                    .inline_reply_input
                                                                    .push_str(&em),
                                                            }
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
                            if is_loading_rep
                                || (!is_expanded && remaining_when_collapsed > 0)
                                || is_expanded
                            {
                                ui.horizontal(|ui| {
                                    ui.add_space(l1_indent_px);
                                    if is_loading_rep {
                                        let (lr, _) = ui
                                            .allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                                        draw_m3_polygon_loader(
                                            ui.ctx(),
                                            ui.painter(),
                                            cfg.scroll_id.with(("sub-rep-poly", c.rpid)),
                                            lr.center(),
                                            7.5,
                                            ui.ctx().input(|i| i.time as f32),
                                            tokens.primary,
                                        );
                                        ui.label(
                                            RichText::new("正在加载回复...")
                                                .size(tokens.fs(12.0))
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
                                            match target {
                                                CommentTarget::Player => {
                                                    state.player.loading_replies.insert(c.rpid);
                                                }
                                                CommentTarget::Dynamic => {
                                                    state.dyn_comments.loading_replies.insert(c.rpid);
                                                }
                                            }
                                            state.send(AppCmd::LoadSubReplies {
                                                target,
                                                oid,
                                                comment_type,
                                                root_rpid: c.rpid,
                                                page: 1,
                                            });
                                        }
                                    } else if is_expanded {
                                        let has_more = match target {
                                            CommentTarget::Player => state
                                                .player
                                                .reply_has_more
                                                .get(&c.rpid)
                                                .copied()
                                                .unwrap_or(false),
                                            CommentTarget::Dynamic => state
                                                .dyn_comments
                                                .reply_has_more
                                                .get(&c.rpid)
                                                .copied()
                                                .unwrap_or(false),
                                        };
                                        if has_more
                                            && m3_button(
                                                ui,
                                                tokens,
                                                "加载更多回复",
                                                M3BtnVariant::Text,
                                            )
                                            .clicked()
                                        {
                                            let next_pg = match target {
                                                CommentTarget::Player => {
                                                    let p = state
                                                        .player
                                                        .reply_pages
                                                        .get(&c.rpid)
                                                        .copied()
                                                        .unwrap_or(1)
                                                        + 1;
                                                    state.player.loading_replies.insert(c.rpid);
                                                    p
                                                }
                                                CommentTarget::Dynamic => {
                                                    let p = state
                                                        .dyn_comments
                                                        .reply_pages
                                                        .get(&c.rpid)
                                                        .copied()
                                                        .unwrap_or(1)
                                                        + 1;
                                                    state
                                                        .dyn_comments
                                                        .loading_replies
                                                        .insert(c.rpid);
                                                    p
                                                }
                                            };
                                            state.send(AppCmd::LoadSubReplies {
                                                target,
                                                oid,
                                                comment_type,
                                                root_rpid: c.rpid,
                                                page: next_pg,
                                            });
                                        }
                                        if m3_button(ui, tokens, "收起回复", M3BtnVariant::Text)
                                            .clicked()
                                        {
                                            match target {
                                                CommentTarget::Player => {
                                                    state.player.expanded_replies.remove(&c.rpid);
                                                }
                                                CommentTarget::Dynamic => {
                                                    state
                                                        .dyn_comments
                                                        .expanded_replies
                                                        .remove(&c.rpid);
                                                }
                                            }
                                        }
                                    }
                                });
                            }

                            draw_thread_trunk_and_branches(
                                ui.painter(),
                                thread_stroke,
                                trunk_x,
                                trunk_top_y,
                                &l1_branches,
                            );
                        }
                    });
                ui.add_space(6.0);
            }

            if is_loading_more {
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(120.0, 34.0), Sense::hover());
                    draw_m3_polygon_loader(
                        ui.ctx(),
                        ui.painter(),
                        cfg.scroll_id.with("more-poly"),
                        r.center(),
                        11.0,
                        ui.ctx().input(|i| i.time as f32),
                        tokens.primary,
                    );
                    ui.ctx().request_repaint();
                });
            } else if !is_end {
                ui.add_space(16.0);
            }
                });
        });

    // Dispatch deferred actions cleanly outside scroll borrow
    if let Some(rpid) = toggle_like_rpid {
        match target {
            CommentTarget::Player => state.toggle_comment_like(oid, comment_type, rpid),
            CommentTarget::Dynamic => state.toggle_dynamic_comment_like(rpid),
        }
    }
    if let Some(rpid) = toggle_dislike_rpid {
        match target {
            CommentTarget::Player => state.toggle_comment_dislike(oid, comment_type, rpid),
            CommentTarget::Dynamic => state.toggle_dynamic_comment_dislike(rpid),
        }
    }
    if let Some(rpid) = delete_rpid {
        match target {
            CommentTarget::Player => state.delete_comment_item(oid, comment_type, rpid),
            CommentTarget::Dynamic => state.delete_dynamic_comment(rpid),
        }
    }
    if let Some(bv) = open_bv {
        state.open_video(bv, 0);
    }
    if let Some(mid) = open_up {
        if cfg.close_drawer_on_open_up {
            state.dyn_comments.open = false;
        }
        state.open_user_space(mid);
    }
    if let Some(t) = toast_msg {
        state.show_toast(t);
    }

    // Bottom infinite auto-load
    let (is_end_now, is_loading_more_now, has_items) = match target {
        CommentTarget::Player => (
            state.player.comment_is_end,
            state.player.loading_more_comments,
            !state.player.comments.is_empty(),
        ),
        CommentTarget::Dynamic => (
            state.dyn_comments.is_end,
            state.dyn_comments.loading_more,
            !state.dyn_comments.comments.is_empty(),
        ),
    };
    let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
    if max_scroll > 40.0
        && scroll_out.state.offset.y >= max_scroll - 160.0
        && !is_end_now
        && !is_loading_more_now
        && has_items
    {
        match target {
            CommentTarget::Player => state.load_comments(oid, comment_type, state.player.comment_mode, false),
            CommentTarget::Dynamic => state.load_dynamic_comments(false),
        }
    }

    if let (Some(fa), true) = (cfg.fade_alpha, comment_clip.is_positive()) {
        paint_top_scroll_fade_alpha(ui.painter(), comment_clip, tokens.surface, fa);
    }
}

fn toggle_inline_reply(
    state: &mut AppState,
    target: CommentTarget,
    currently_active: bool,
    new_target: (i64, i64, String),
) {
    if currently_active {
        clear_inline_reply(state, target);
    } else {
        match target {
            CommentTarget::Player => {
                state.player.inline_reply_target = Some(new_target);
                state.player.inline_reply_input.clear();
                state.player.show_inline_emote = false;
                state.player.inline_pending_images.clear();
            }
            CommentTarget::Dynamic => {
                state.dyn_comments.inline_reply_target = Some(new_target);
                state.dyn_comments.inline_reply_input.clear();
                state.dyn_comments.show_inline_emote = false;
                state.dyn_comments.inline_pending_images.clear();
            }
        }
    }
}

fn clear_inline_reply(state: &mut AppState, target: CommentTarget) {
    match target {
        CommentTarget::Player => {
            state.player.inline_reply_target = None;
            state.player.inline_reply_input.clear();
            state.player.show_inline_emote = false;
            state.player.inline_pending_images.clear();
        }
        CommentTarget::Dynamic => {
            state.dyn_comments.inline_reply_target = None;
            state.dyn_comments.inline_reply_input.clear();
            state.dyn_comments.show_inline_emote = false;
            state.dyn_comments.inline_pending_images.clear();
        }
    }
}
