//! 设置页 (Material 3 Expressive 版式)
//!
//! 版式: 左栏分类导航 + 右侧限宽内容区; 同组条目用 Surface Container 卡片拼成整体
//! (组内首项上大圆角 / 中间项微圆角 / 末项下大圆角, 条目间留 2dp 细缝)。
//! 所有颜色取自 `Md3Tokens` 语义色, 动画沿用 `theme/motion.rs` 的弹簧。

use std::path::PathBuf;
use std::sync::Arc;

use bili_core::plugins::{PluginKind, PluginManifest, PluginStore};
use bili_core::{
    effective_binding, CdnSelectMode, RecommendSource, ThemeMode, AUDIO_TIER_OPTIONS, CDN_PRESETS,
    QUALITY_OPTIONS, SHORTCUT_CATALOG, SPONSOR_CATEGORIES,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Pos2, RichText, Sense, Shape,
    Stroke, StrokeKind, pos2, vec2,
};
use parking_lot::Mutex;

use crate::state::{AppCmd, AppState};
use crate::theme::{
    apply_font_scale, build_cjk_fonts_scaled, draw_m3_icon, font_medium, lerp_color, m3_button,
    m3_expressive_toggle_group, m3_filter_chip, m3_icon_button,
    m3_reveal_dropdown, m3_slider_u32, m3_switch,
    paint_m3_ripple_corners, paint_m3_ripple_rounded, spring, spring_reset, trigger_m3_ripple,
    M3BtnVariant, M3Icon,
    Md3Tokens, SpringSpec, STATE_HOVER, STATE_PRESS, TYPE_BODY_MEDIUM, TYPE_BODY_SMALL,
    TYPE_LABEL_LARGE,
    TYPE_LABEL_SMALL, TYPE_TITLE_LARGE,
};
use crate::video::super_res::{ai_mode_available, invalidate_ai_plugin_cache};

// ---------------------------------------------------------------- 分类定义

const CAT_APPEARANCE: usize = 0;
const CAT_PLAYBACK: usize = 1;
const CAT_DANMAKU: usize = 2;
const CAT_SUBTITLE: usize = 3;
const CAT_NETWORK: usize = 4;
const CAT_SHORTCUTS: usize = 5;
const CAT_PLUGINS: usize = 6;
const CAT_GENERAL: usize = 7;
const CAT_ABOUT: usize = 8;

/// 左栏导航宽度 / 右侧内容区最大宽度 (dp)
/// NAV_W 与下面的 SetIcon / draw_set_icon / render_category_nav 仅在「左栏竖排分类」版式下使用;
/// 当前改回顶部横向 tab, 先保留备用 (带图标的 tab 版式可以直接复用这套手绘图标)。
#[allow(dead_code)]
const NAV_W: f32 = 212.0;
const CONTENT_MAX_W: f32 = 820.0;
/// 条目右侧控件的预留宽度, 左侧标题 + 副标题在此宽度内换行
const CTRL_RESERVE_W: f32 = 260.0;
/// 组内首/末项大圆角与中间项微圆角
const GROUP_R_BIG: u8 = 20;
const GROUP_R_SMALL: u8 = 4;
/// 条目之间细缝 / 组与组之间间距
const ITEM_GAP: f32 = 2.0;
const GROUP_GAP: f32 = 18.0;

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum SetIcon {
    Appearance,
    Play,
    Danmaku,
    Subtitle,
    Network,
    Keyboard,
    Plugin,
    General,
    Info,
}

#[allow(dead_code)]
struct CategorySpec {
    idx: usize,
    name: &'static str,
    icon: SetIcon,
}

const CATEGORIES: &[CategorySpec] = &[
    CategorySpec { idx: CAT_APPEARANCE, name: "外观", icon: SetIcon::Appearance },
    CategorySpec { idx: CAT_PLAYBACK, name: "播放", icon: SetIcon::Play },
    CategorySpec { idx: CAT_DANMAKU, name: "弹幕", icon: SetIcon::Danmaku },
    CategorySpec { idx: CAT_SUBTITLE, name: "字幕", icon: SetIcon::Subtitle },
    CategorySpec { idx: CAT_NETWORK, name: "网络", icon: SetIcon::Network },
    CategorySpec { idx: CAT_SHORTCUTS, name: "快捷键", icon: SetIcon::Keyboard },
    CategorySpec { idx: CAT_PLUGINS, name: "插件", icon: SetIcon::Plugin },
    CategorySpec { idx: CAT_GENERAL, name: "通用", icon: SetIcon::General },
    CategorySpec { idx: CAT_ABOUT, name: "关于", icon: SetIcon::Info },
];

#[allow(dead_code)]
fn ellipse_pts(c: Pos2, rx: f32, ry: f32, n: usize) -> Vec<Pos2> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            pos2(c.x + a.cos() * rx, c.y + a.sin() * ry)
        })
        .collect()
}

/// 设置页分类图标 (复用 components 里的矢量图标集, 缺的几个在本地画)
#[allow(dead_code)]
fn draw_set_icon(painter: &egui::Painter, c: Pos2, icon: SetIcon, color: Color32) {
    let s = Stroke::new(1.6_f32, color);
    match icon {
        SetIcon::Appearance => draw_m3_icon(painter, c, M3Icon::Sun, color, 16.0),
        SetIcon::Play => draw_m3_icon(painter, c, M3Icon::Play, color, 16.0),
        SetIcon::Danmaku => draw_m3_icon(painter, c, M3Icon::Danmaku, color, 16.0),
        SetIcon::Subtitle => draw_m3_icon(painter, c, M3Icon::Subtitle, color, 16.0),
        SetIcon::General => draw_m3_icon(painter, c, M3Icon::Folder, color, 16.0),
        SetIcon::Network => {
            // 经纬线地球
            painter.circle_stroke(c, 6.4, s);
            painter.add(Shape::closed_line(ellipse_pts(c, 2.8, 6.4, 20), s));
            painter.line_segment([pos2(c.x - 6.4, c.y), pos2(c.x + 6.4, c.y)], s);
        }
        SetIcon::Keyboard => {
            let r = egui::Rect::from_center_size(c, vec2(14.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Middle);
            for dx in [-4.2_f32, -1.4, 1.4, 4.2] {
                painter.circle_filled(pos2(c.x + dx, c.y - 1.6), 0.95, color);
            }
            painter.line_segment([pos2(c.x - 3.6, c.y + 2.2), pos2(c.x + 3.6, c.y + 2.2)], s);
        }
        SetIcon::Plugin => {
            // 拼图块
            let r = egui::Rect::from_center_size(c, vec2(10.6, 10.6));
            painter.rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Middle);
            painter.circle_filled(pos2(c.x, c.y - 5.3), 1.9, color);
            painter.circle_filled(pos2(c.x + 5.3, c.y), 1.9, color);
        }
        SetIcon::Info => {
            painter.circle_stroke(c, 6.4, s);
            painter.line_segment([pos2(c.x, c.y - 0.8), pos2(c.x, c.y + 3.6)], s);
            painter.circle_filled(pos2(c.x, c.y - 3.2), 1.0, color);
        }
    }
}

// ---------------------------------------------------------------- 页面入口

pub fn render_settings_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    let prev_idx = state.settings_tab;

    // 顶部 9 分类 M3 Expressive 连体胶囊组（单行居中，外圆角随高度、内圆角 6dp 按下抬到 12dp，无滑动轨道）
    let mut picked_tab: Option<usize> = None;
    {
        let avail_w = ui.available_width();
        let content_w = avail_w.clamp(300.0, CONTENT_MAX_W);
        let pill_h = (36.0 * tokens.font_scale.max(1.0)).round();
        let outer_r = (pill_h * 0.5).round();
        let gap = 3.0_f32;
        let font = FontId::new(tokens.fs(TYPE_LABEL_LARGE), font_medium());

        let n = CATEGORIES.len();
        let mut widths: Vec<f32> = CATEGORIES
            .iter()
            .map(|spec| {
                let galley = ui.painter().layout_no_wrap(
                    spec.name.to_string(),
                    font.clone(),
                    Color32::WHITE,
                );
                (galley.size().x + 28.0).max(56.0)
            })
            .collect();
        let gaps_w = gap * (n.saturating_sub(1) as f32);
        let nat_sum: f32 = widths.iter().sum::<f32>();
        let group_w = if nat_sum + gaps_w > content_w && nat_sum > 0.0 {
            let scale = (content_w - gaps_w).max(120.0) / nat_sum;
            for w in &mut widths {
                *w *= scale;
            }
            content_w
        } else {
            nat_sum + gaps_w
        };
        let side_pad = ((avail_w - group_w) * 0.5).max(0.0);

        ui.horizontal(|ui| {
            ui.add_space(side_pad);
            ui.spacing_mut().item_spacing.x = gap;
            for (i, (spec, &pill_w)) in CATEGORIES.iter().zip(widths.iter()).enumerate() {
                let selected = state.settings_tab == spec.idx;
                let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::click());
                let id = Id::new(("settings-cat-pill", spec.idx));
                if resp.clicked() {
                    trigger_m3_ripple(
                        ui.ctx(),
                        id,
                        resp.interact_pointer_pos().unwrap_or(rect.center()),
                    );
                    if !selected {
                        picked_tab = Some(spec.idx);
                    }
                }
                let sel_t = spring(
                    ui.ctx(),
                    id.with("sel"),
                    if selected { 1.0 } else { 0.0 },
                    SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                )
                .clamp(0.0, 1.0);
                let press_t = spring(
                    ui.ctx(),
                    id.with("press"),
                    if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
                    SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                )
                .clamp(0.0, 1.0);
                let hov = spring(
                    ui.ctx(),
                    id.with("hov"),
                    if resp.is_pointer_button_down_on() {
                        STATE_PRESS
                    } else if resp.hovered() && !selected {
                        STATE_HOVER
                    } else {
                        0.0
                    },
                    SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                );

                let base_inner = 6.0 + 6.0 * press_t;
                let cur_inner_r = (base_inner + (outer_r - base_inner) * sel_t).round() as u8;
                let outer_r_u8 = outer_r as u8;
                let cr = if n == 1 {
                    CornerRadius::same(outer_r_u8)
                } else if i == 0 {
                    CornerRadius { nw: outer_r_u8, sw: outer_r_u8, ne: cur_inner_r, se: cur_inner_r }
                } else if i + 1 == n {
                    CornerRadius { nw: cur_inner_r, sw: cur_inner_r, ne: outer_r_u8, se: outer_r_u8 }
                } else {
                    CornerRadius::same(cur_inner_r)
                };

                let base_bg = lerp_color(tokens.surface_container, tokens.primary_container, sel_t);
                let fg = lerp_color(tokens.on_surface_variant, tokens.on_primary_container, sel_t);
                let bg = if hov > 0.002 {
                    Md3Tokens::state_layer(base_bg, fg, hov)
                } else {
                    base_bg
                };
                ui.painter().rect_filled(rect, cr, bg);
                paint_m3_ripple_corners(ui.ctx(), ui.painter(), id, rect, cr, fg);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, spec.name, font.clone(), fg);
            }
        });
    }
    if let Some(new_tab) = picked_tab {
        state.prev_settings_tab = Some(prev_idx);
        state.settings_trans_dir = if new_tab >= prev_idx { 1.0 } else { -1.0 };
        state.settings_tab = new_tab;
        let now = ui.ctx().input(|i| i.time);
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("settings-tab-trans-t0"), now));
    }
    ui.add_space(14.0);

    // 内容区: 交给 render_category_body 内部的 ScrollArea 全宽滚动 + 内容限宽居中,
    // 这样鼠标停在两侧空白处时滚轮依然生效。
    let avail_w = ui.available_width();
    let avail_h = ui.available_height();
    ui.allocate_ui_with_layout(vec2(avail_w, avail_h), Layout::top_down(Align::Min), |ui| {
        render_content_with_transition(state, ui, tokens);
    });
}

#[allow(dead_code)]
fn render_category_nav(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.add_space(2.0);
    ui.label(RichText::new("设置").size(tokens.fs(TYPE_TITLE_LARGE)).color(tokens.on_surface));
    ui.add_space(14.0);

    for spec in CATEGORIES {
        let selected = state.settings_tab == spec.idx;
        let id = Id::new(("set-nav", spec.idx));
        let w = (ui.available_width() - 6.0).max(120.0);
        let h = 44.0_f32;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        if resp.clicked() {
            trigger_m3_ripple(ui.ctx(), resp.id, resp.interact_pointer_pos().unwrap_or(rect.center()));
            if !selected {
                let prev = state.settings_tab;
                state.settings_tab = spec.idx;
                state.prev_settings_tab = Some(prev);
                state.settings_trans_dir = if spec.idx >= prev { 1.0 } else { -1.0 };
                let now = ui.ctx().input(|i| i.time);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("settings-tab-trans-t0"), now));
            }
        }

        let ctx = ui.ctx();
        let sel_t = spring(
            ctx,
            id.with("sel"),
            if selected { 1.0 } else { 0.0 },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        )
        .clamp(0.0, 1.0);
        let hov = spring(
            ctx,
            id.with("hov"),
            if resp.hovered() && !selected { STATE_HOVER } else { 0.0 },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );

        let base_bg = lerp_color(Color32::TRANSPARENT, tokens.secondary_container, sel_t);
        let bg = if hov > 0.002 {
            Md3Tokens::state_layer(tokens.surface_container_high, tokens.on_surface, hov)
        } else {
            base_bg
        };
        let fg = lerp_color(tokens.on_surface_variant, tokens.on_secondary_container, sel_t);
        let radius = h * 0.5;
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::same(radius.round() as u8), bg);
        }
        paint_m3_ripple_rounded(ctx, ui.painter(), resp.id, rect, radius, fg);
        draw_set_icon(ui.painter(), pos2(rect.left() + 24.0, rect.center().y), spec.icon, fg);
        ui.painter().text(
            pos2(rect.left() + 46.0, rect.center().y),
            Align2::LEFT_CENTER,
            spec.name,
            FontId::new(tokens.fs(TYPE_LABEL_LARGE), font_medium()),
            fg,
        );
        ui.add_space(4.0);
    }
}

/// 分类切换过渡: Material 3 Shared Axis X 短距离缓动 + 不透明度交叉淡入淡出
fn render_content_with_transition(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    const DUR: f64 = 0.22;
    const SHIFT_PX: f32 = 28.0;

    let p = if state.prev_settings_tab.is_some() {
        let now = ui.ctx().input(|i| i.time);
        let t0 = ui
            .ctx()
            .data(|d| d.get_temp::<f64>(Id::new("settings-tab-trans-t0")))
            .unwrap_or(now);
        let prog = ((now - t0) / DUR).clamp(0.0, 1.0) as f32;
        if prog >= 1.0 {
            state.prev_settings_tab = None;
            1.0
        } else {
            ui.ctx().request_repaint();
            prog
        }
    } else {
        1.0
    };

    let dir = state.settings_trans_dir;
    let area_rect = ui.available_rect_before_wrap();
    let mut changed = false;
    let cur_tab = state.settings_tab;

    if p < 1.0 {
        if let Some(old_tab) = state.prev_settings_tab {
            if old_tab != cur_tab {
                let out_p = (p / 0.40).clamp(0.0, 1.0);
                let out_ease = 1.0 - (1.0 - out_p).powi(3);
                let out_alpha = (1.0 - out_ease).clamp(0.0, 1.0);
                if out_alpha > 0.01 {
                    let out_rect = area_rect.translate(vec2(-dir * (SHIFT_PX * 0.5) * out_ease, 0.0));
                    ui.scope_builder(
                        egui::UiBuilder::new().id_salt(("set-stable", old_tab)).max_rect(out_rect),
                        |ui| {
                            ui.set_clip_rect(area_rect);
                            ui.set_opacity(out_alpha);
                            ui.disable();
                            render_category_body(state, ui, tokens, old_tab, &mut false);
                        },
                    );
                }
            }
        }

        let in_p = ((p - 0.15) / 0.85).clamp(0.0, 1.0);
        let in_ease = 1.0 - (1.0 - in_p).powi(3);
        let in_rect = area_rect.translate(vec2(dir * SHIFT_PX * (1.0 - in_ease), 0.0));
        ui.scope_builder(
            egui::UiBuilder::new().id_salt(("set-stable", cur_tab)).max_rect(in_rect),
            |ui| {
                ui.set_clip_rect(area_rect);
                ui.set_opacity(in_ease);
                render_category_body(state, ui, tokens, cur_tab, &mut changed);
            },
        );
    } else {
        // 静止态也必须包在同一个 ("set-stable", tab) 作用域里: 否则动画期间与动画结束后
        // ScrollArea 的 egui::Id 不一致, 动画中读不到已保存的滚动偏移 (从顶部开始),
        // 动画一结束 Id 变回原样就会瞬间跳回上次位置 -> 剧烈抖动一下。
        ui.scope_builder(egui::UiBuilder::new().id_salt(("set-stable", cur_tab)).max_rect(area_rect), |ui| {
            render_category_body(state, ui, tokens, cur_tab, &mut changed);
        });
    }

    if changed {
        state.settings.sanitize();
        state.save_settings();
    }
}

// ---------------------------------------------------------------- 组 / 条目版式工具

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemPos {
    Only,
    First,
    Middle,
    Last,
}

fn pos_of(i: usize, total: usize) -> ItemPos {
    if total <= 1 {
        ItemPos::Only
    } else if i == 0 {
        ItemPos::First
    } else if i + 1 == total {
        ItemPos::Last
    } else {
        ItemPos::Middle
    }
}

/// 分组小标题 (M3 设置页: 主色小标题 + 组卡片)
fn group_title(ui: &mut egui::Ui, tokens: &Md3Tokens, title: &str) {
    ui.add_space(GROUP_GAP);
    ui.label(RichText::new(title).size(tokens.fs(TYPE_LABEL_LARGE)).color(tokens.primary));
    ui.add_space(8.0);
}

/// 组内单个条目: Surface Container 卡片, 按位置取首/中/末圆角, 底部留 2dp 细缝
fn group_item(ui: &mut egui::Ui, tokens: &Md3Tokens, pos: ItemPos, add: impl FnOnce(&mut egui::Ui)) {
    let cr = match pos {
        ItemPos::Only => CornerRadius::same(GROUP_R_BIG),
        ItemPos::First => CornerRadius {
            nw: GROUP_R_BIG,
            ne: GROUP_R_BIG,
            sw: GROUP_R_SMALL,
            se: GROUP_R_SMALL,
        },
        ItemPos::Middle => CornerRadius::same(GROUP_R_SMALL),
        ItemPos::Last => CornerRadius {
            nw: GROUP_R_SMALL,
            ne: GROUP_R_SMALL,
            sw: GROUP_R_BIG,
            se: GROUP_R_BIG,
        },
    };
    egui::Frame::NONE
        .fill(tokens.surface_container)
        .corner_radius(cr)
        .inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 12 })
        .outer_margin(Margin { left: 0, right: 0, top: 0, bottom: ITEM_GAP as i8 })
        .show(ui, |ui| {
            let w = ui.available_width();
            ui.set_min_width(w);
            ui.set_width(w);
            add(ui);
        });
}

/// 条目: 左侧自定义文本区 + 右侧右对齐控件
fn item_row_custom(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    text: impl FnOnce(&mut egui::Ui),
    control: impl FnOnce(&mut egui::Ui),
) {
    let total = ui.available_width();
    let text_w = (total - CTRL_RESERVE_W).max(140.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width(text_w);
            text(ui);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| control(ui));
    });
    let _ = tokens;
}

/// 条目: 左「标题 + 副标题」, 右控件
fn item_row(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
    subtitle: &str,
    control: impl FnOnce(&mut egui::Ui),
) {
    item_row_custom(
        ui,
        tokens,
        |ui| {
            ui.label(RichText::new(title).size(tokens.fs(TYPE_BODY_MEDIUM)).color(tokens.on_surface));
            if !subtitle.is_empty() {
                ui.label(
                    RichText::new(subtitle).size(tokens.fs(TYPE_BODY_SMALL)).color(tokens.on_surface_variant),
                );
            }
        },
        control,
    );
}

/// 条目: 标题 + 副标题在上, 控件整行在下 (分段控件 / 滑块 / 芯片组)
fn item_stack(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
    subtitle: &str,
    control: impl FnOnce(&mut egui::Ui),
) {
    ui.vertical(|ui| {
        ui.label(RichText::new(title).size(tokens.fs(TYPE_BODY_MEDIUM)).color(tokens.on_surface));
        if !subtitle.is_empty() {
            ui.label(
                RichText::new(subtitle).size(tokens.fs(TYPE_BODY_SMALL)).color(tokens.on_surface_variant),
            );
        }
        ui.add_space(8.0);
        control(ui);
    });
}

fn item_switch(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
    subtitle: &str,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    item_row(ui, tokens, title, subtitle, |ui| {
        if m3_switch(ui, tokens, value).clicked() {
            changed = true;
        }
    });
    changed
}

fn item_dropdown(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
    subtitle: &str,
    id: Id,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let mut picked = None;
    item_row(ui, tokens, title, subtitle, |ui| {
        picked = m3_reveal_dropdown(ui, tokens, id, options, selected);
    });
    picked
}

fn item_tabs<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
    subtitle: &str,
    id: Id,
    items: &[(T, &str)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    item_stack(ui, tokens, title, subtitle, |ui| {
        if m3_expressive_toggle_group(ui, tokens, id, items, current) {
            changed = true;
        }
    });
    changed
}

fn item_slider(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    title: &str,
    subtitle: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
) -> bool {
    let mut changed = false;
    item_stack(ui, tokens, title, subtitle, |ui| {
        if m3_slider_u32(ui, tokens, "", value, range, suffix) {
            changed = true;
        }
    });
    changed
}

// ---------------------------------------------------------------- 分类内容

fn render_category_body(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    tab: usize,
    out_changed: &mut bool,
) {
    let mut changed = false;
    // ScrollArea 必须覆盖整个可用宽度: 否则鼠标停在内容区两侧空白处时滚轮不生效。
    // 内容仍在内部限宽居中。
    egui::ScrollArea::vertical()
        .id_salt(("set-scroll", tab))
        .show(ui, |ui| {
            ui.add_space(2.0);
            let avail_w = ui.available_width();
            let content_w = avail_w.clamp(300.0, CONTENT_MAX_W);
            let side_pad = ((avail_w - content_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(side_pad);
                ui.vertical(|ui| {
                    ui.set_width(content_w);
                    match tab {
                        CAT_APPEARANCE => render_appearance(state, ui, tokens, &mut changed),
                        CAT_PLAYBACK => render_playback(state, ui, tokens, &mut changed),
                        CAT_DANMAKU => render_danmaku(state, ui, tokens, &mut changed),
                        CAT_SUBTITLE => render_subtitle(state, ui, tokens, &mut changed),
                        CAT_NETWORK => render_network(state, ui, tokens, &mut changed),
                        CAT_SHORTCUTS => render_shortcuts(state, ui, tokens, &mut changed),
                        CAT_PLUGINS => render_plugins(state, ui, tokens),
                        CAT_GENERAL => render_general(state, ui, tokens, &mut changed),
                        _ => render_about(state, ui, tokens),
                    }
                    ui.add_space(GROUP_GAP);
                });
            });
        });

    if changed {
        *out_changed = true;
    }
}

fn render_appearance(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    // ---- 主题与配色
    group_title(ui, tokens, "主题与配色");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_tabs(
            ui,
            tokens,
            "主题模式",
            "跟随系统，或强制使用浅色 / 深色外观",
            Id::new("set-theme-mode"),
            &[
                (ThemeMode::System, "跟随系统"),
                (ThemeMode::Light, "浅色"),
                (ThemeMode::Dark, "深色"),
            ],
            &mut state.settings.theme_mode,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        item_stack(ui, tokens, "莫奈主题主色", "由种子色动态生成整套 Material 3 配色", |ui| {
            let accents = [
                ("#FB7299", "B站粉"),
                ("#6750A4", "莫奈紫"),
                ("#006A6A", "青碧"),
                ("#2B6CB0", "海蓝"),
                ("#D97706", "琥珀"),
                ("#059669", "森绿"),
            ];
            let mut picked_idx: Option<usize> = accents
                .iter()
                .position(|(hex, _)| state.settings.accent_color.eq_ignore_ascii_case(hex));
            let accent_opts: Vec<(Option<usize>, &str)> = accents
                .iter()
                .enumerate()
                .map(|(i, (_, name))| (Some(i), *name))
                .collect();
            if m3_expressive_toggle_group(
                ui,
                tokens,
                Id::new("set-accent-color"),
                &accent_opts,
                &mut picked_idx,
            ) {
                if let Some(i) = picked_idx {
                    state.settings.accent_color = accents[i].0.to_string();
                    *changed = true;
                }
            }
            ui.add_space(8.0);
            let row_h = (30.0 * tokens.font_scale.max(1.0)).round();
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), row_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new("自定义色值")
                            .size(tokens.fs(TYPE_BODY_SMALL))
                            .color(tokens.on_surface_variant),
                    );
                    if ui
                        .add_sized(
                            [104.0, row_h],
                            egui::TextEdit::singleline(&mut state.settings.accent_color)
                                .vertical_align(egui::Align::Center),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                },
            );
        });
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        item_stack(ui, tokens, "自定义字体文件", "留空则自动选用系统中文界面字体", |ui| {
            let btn_h = (36.0 * tokens.font_scale.max(1.0)).round();
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), btn_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if ui
                        .add_sized(
                            [300.0, btn_h],
                            egui::TextEdit::singleline(&mut state.settings.ui_font_family)
                                .vertical_align(egui::Align::Center),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                    if m3_button(ui, tokens, "选择字体...", M3BtnVariant::Tonal).clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Font", &["ttf", "otf", "ttc"])
                        .pick_file()
                    {
                        state.settings.ui_font_family = p.to_string_lossy().into_owned();
                        let defs = build_cjk_fonts_scaled(
                            &state.settings.ui_font_family,
                            state.settings.ui_font_size_percent,
                        );
                        ui.ctx().set_fonts(defs);
                        *changed = true;
                    }
                }
            });
        });
    });

    // ---- 界面与窗口
    group_title(ui, tokens, "界面与窗口");
    group_item(ui, tokens, ItemPos::First, |ui| {
        item_stack(ui, tokens, "界面字体大小", "同时缩放界面文字与行高", |ui| {
            if m3_slider_u32(ui, tokens, "", &mut state.settings.ui_font_size_percent, 80..=140, "%") {
                apply_font_scale(ui.ctx(), state.settings.ui_font_size_percent);
                *changed = true;
            }
            ui.add_space(6.0);
            if m3_expressive_toggle_group(
                ui,
                tokens,
                Id::new("set-font-scale-preset"),
                &[(90u32, "小 90%"), (100, "标准 100%"), (115, "大 115%"), (130, "特大 130%")],
                &mut state.settings.ui_font_size_percent,
            ) {
                apply_font_scale(ui.ctx(), state.settings.ui_font_size_percent);
                *changed = true;
            }
        });
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        item_stack(ui, tokens, "滚轮强度", "页面与评论区滚轮滑动速度", |ui| {
            if m3_slider_u32(ui, tokens, "", &mut state.settings.wheel_speed_percent, 50..=500, "%") {
                *changed = true;
            }
            ui.add_space(6.0);
            if m3_expressive_toggle_group(
                ui,
                tokens,
                Id::new("set-wheel-speed-preset"),
                &[
                    (80u32, "轻柔 80%"),
                    (100, "标准 100%"),
                    (150, "流畅 150%"),
                    (250, "快速 250%"),
                    (400, "极速 400%"),
                ],
                &mut state.settings.wheel_speed_percent,
            ) {
                *changed = true;
            }
        });
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_slider(
            ui,
            tokens,
            "视频卡片列数",
            "0 为自动适配窗口宽度",
            &mut state.settings.card_columns,
            0..=8,
            " 列",
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        if item_switch(
            ui,
            tokens,
            "关闭主窗口时最小化到系统托盘",
            "关闭窗口不退出程序，改为收入系统托盘",
            &mut state.settings.close_to_tray,
        ) {
            *changed = true;
        }
    });
}

fn render_playback(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    // ---- 画质与音质
    group_title(ui, tokens, "画质与音质");
    group_item(ui, tokens, ItemPos::First, |ui| {
        let q_labels: Vec<&str> = QUALITY_OPTIONS.iter().map(|(_, l)| *l).collect();
        let q_sel = QUALITY_OPTIONS
            .iter()
            .position(|(q, _)| *q == state.settings.preferred_quality_qn)
            .unwrap_or(4);
        if let Some(idx) = item_dropdown(
            ui,
            tokens,
            "默认画质偏好",
            "播放时优先请求的清晰度",
            Id::new("dd-qn"),
            &q_labels,
            q_sel,
        ) {
            state.settings.preferred_quality_qn = QUALITY_OPTIONS[idx].0;
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        let a_labels: Vec<&str> = AUDIO_TIER_OPTIONS.iter().map(|(_, l)| *l).collect();
        let a_sel = AUDIO_TIER_OPTIONS
            .iter()
            .position(|(id, _)| *id == state.settings.preferred_audio_tier)
            .unwrap_or(0);
        if let Some(idx) = item_dropdown(
            ui,
            tokens,
            "默认音质偏好",
            "播放时优先请求的音频码率档位",
            Id::new("dd-audio"),
            &a_labels,
            a_sel,
        ) {
            state.settings.preferred_audio_tier = AUDIO_TIER_OPTIONS[idx].0;
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_switch(
            ui,
            tokens,
            "优先选择 HEVC (H.265) 编码",
            "同等清晰度下体积更小，部分设备硬解更省电",
            &mut state.settings.prefer_hevc,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        if item_switch(
            ui,
            tokens,
            "免登录 1080P (try_look)",
            "未登录时尝试获取 1080P 清晰度",
            &mut state.settings.no_login_1080p,
        ) {
            *changed = true;
        }
    });

    // ---- 播放行为
    group_title(ui, tokens, "播放行为");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_switch(
            ui,
            tokens,
            "自动续播上次观看进度",
            "重新打开视频时从上次位置继续",
            &mut state.settings.auto_resume,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_switch(
            ui,
            tokens,
            "播完自动连播下一集/推荐视频",
            "当前视频播放结束后自动开始下一个",
            &mut state.settings.auto_play_next,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_switch(
            ui,
            tokens,
            "播放器右侧显示相关推荐",
            "播放页侧栏展示相关视频列表",
            &mut state.settings.show_related_videos,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        if item_switch(
            ui,
            tokens,
            "启用 libmpv 硬件解码 (auto-safe)",
            "使用显卡解码以降低 CPU 占用",
            &mut state.settings.hardware_decoding_enabled,
        ) {
            if let Some(mpv) = &state.mpv {
                let _ = mpv.set_hwdec(if state.settings.hardware_decoding_enabled {
                    "auto-safe"
                } else {
                    "no"
                });
            }
            *changed = true;
        }
    });

    // ---- 交互
    group_title(ui, tokens, "画面交互");
    group_item(ui, tokens, ItemPos::Only, |ui| {
        let mut ppf_u32 = state.settings.scrub_ppf.round().clamp(1.0, 50.0) as u32;
        if item_slider(
            ui,
            tokens,
            "画面拖拽擦洗灵敏度",
            "按住左键拖动画面逐帧擦洗，Shift 为精细模式",
            &mut ppf_u32,
            1..=50,
            " px/帧",
        ) {
            state.settings.scrub_ppf = ppf_u32 as f64;
            *changed = true;
        }
    });

    // ---- 实时 GPU 超分
    let sr_off = state.settings.super_resolution_mode == bili_core::SuperResolutionMode::Off;
    let sr_items = if sr_off { 1 } else { 2 };
    group_title(ui, tokens, "实时 GPU 超分");
    group_item(ui, tokens, pos_of(0, sr_items), |ui| {
        item_stack(
            ui,
            tokens,
            "超分算法",
            "内置两套真实训练的开源 AI 2x CNN 神经网络（FSRCNNX 通用实拍、Anime4K CNN 动漫）与轻量传统算法（FSR 1.0 / CAS / Anime4K），全部在 GPU 端实时推理，无需额外运行库。",
            |ui| {
                let mut missing: Vec<&str> = Vec::new();
                let mut avail_opts: Vec<(bili_core::SuperResolutionMode, &str)> = Vec::new();
                for (mode, label) in [
                    (bili_core::SuperResolutionMode::Off, "关闭"),
                    (bili_core::SuperResolutionMode::AiFsrcnnx, "AI · FSRCNNX x2 (通用)"),
                    (bili_core::SuperResolutionMode::AiAnime4KCnn, "AI · Anime4K CNN x2 (动漫)"),
                    (bili_core::SuperResolutionMode::Fsr1, "FSR 1.0 (算法)"),
                    (bili_core::SuperResolutionMode::Cas, "CAS 锐化 (算法)"),
                    (bili_core::SuperResolutionMode::Anime4K, "Anime4K 梯度 (算法)"),
                ] {
                    // AI 档位依赖插件: 未安装 / 已禁用的不提供选择
                    if mode.is_ai() && !ai_mode_available(mode) {
                        missing.push(label);
                        continue;
                    }
                    avail_opts.push((mode, label));
                }
                if m3_expressive_toggle_group(
                    ui,
                    tokens,
                    Id::new("set-sr-mode"),
                    &avail_opts,
                    &mut state.settings.super_resolution_mode,
                ) {
                    *changed = true;
                }
                if !missing.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "未安装或已禁用：{} · 可在「设置 → 插件」中添加或恢复默认 AI 模型",
                            missing.join("、")
                        ))
                        .size(tokens.fs(TYPE_BODY_SMALL))
                        .color(tokens.on_surface_variant),
                    );
                }
            },
        );
    });
    if !sr_off {
        group_item(ui, tokens, pos_of(1, sr_items), |ui| {
            let lbl = if state.settings.super_resolution_mode.is_ai() {
                "AI 重建增益 (60% = 原版训练权重 1.0x)"
            } else {
                "算法锐化 / 重建强度"
            };
            if item_slider(
                ui,
                tokens,
                lbl,
                "60% 为原版标准权重，100%–500% 为高强度超分/锐化增益",
                &mut state.settings.super_resolution_sharpness,
                0..=500,
                "%",
            ) {
                *changed = true;
            }
        });
    }

    // ---- 实时 GPU 降噪
    let dn_off = state.settings.denoise_mode == bili_core::DenoiseMode::Off;
    let dn_items = if dn_off { 1 } else { 2 };
    group_title(ui, tokens, "实时 GPU 降噪");
    group_item(ui, tokens, pos_of(0, dn_items), |ui| {
        item_stack(
            ui,
            tokens,
            "降噪算法 (开源 WGSL 着色器)",
            "内置 4 套实时 GPU 降噪算法（双边滤波 Bilateral / 非局部均值 NLMeans / À-Trous 小波 / 3×3 中值），可与超分管线串联，先降噪再放大。",
            |ui| {
                let opts = [
                    (bili_core::DenoiseMode::Off, "关闭"),
                    (bili_core::DenoiseMode::Bilateral, "双边滤波 Bilateral"),
                    (bili_core::DenoiseMode::NlMeans, "非局部均值 NLMeans"),
                    (bili_core::DenoiseMode::ATrous, "À-Trous 小波"),
                    (bili_core::DenoiseMode::Median, "3×3 中值滤波"),
                ];
                if m3_expressive_toggle_group(
                    ui,
                    tokens,
                    Id::new("set-dn-mode"),
                    &opts,
                    &mut state.settings.denoise_mode,
                ) {
                    *changed = true;
                }
            },
        );
    });
    if !dn_off {
        group_item(ui, tokens, pos_of(1, dn_items), |ui| {
            if item_slider(
                ui,
                tokens,
                "降噪强度",
                "调节滤波平滑度与细节保留之间的平衡",
                &mut state.settings.denoise_strength,
                0..=100,
                "%",
            ) {
                *changed = true;
            }
        });
    }

    // ---- SponsorBlock
    group_title(ui, tokens, "SponsorBlock 跳过赞助片段");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_switch(
            ui,
            tokens,
            "启用 SponsorBlock 自动跳过",
            "播放时自动跳过社区标记的片段",
            &mut state.settings.sponsor_block_enabled,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        item_stack(ui, tokens, "跳过的片段类型", "可多选，关闭的类型不会被自动跳过", |ui| {
            ui.horizontal_wrapped(|ui| {
                for &(cat_id, cat_label) in SPONSOR_CATEGORIES {
                    let enabled = state.settings.sponsor_block_categories.iter().any(|c| c == cat_id);
                    if m3_filter_chip(ui, tokens, cat_label, enabled).clicked() {
                        if enabled {
                            state.settings.sponsor_block_categories.retain(|c| c != cat_id);
                        } else {
                            state.settings.sponsor_block_categories.push(cat_id.to_string());
                        }
                        *changed = true;
                    }
                }
            });
        });
    });
}

fn render_danmaku(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    group_title(ui, tokens, "弹幕显示");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_switch(ui, tokens, "开启弹幕", "加载并渲染视频弹幕", &mut state.settings.danmaku_enabled) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_switch(
            ui,
            tokens,
            "半透明圆角胶囊底衬",
            "为弹幕文字加一层半透明底衬，提升可读性",
            &mut state.settings.danmaku_pill_background,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        if item_switch(
            ui,
            tokens,
            "显示彩色弹幕",
            "保留弹幕原始颜色，否则统一为白色",
            &mut state.settings.danmaku_colorful,
        ) {
            *changed = true;
        }
    });

    group_title(ui, tokens, "弹幕过滤");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_switch(
            ui,
            tokens,
            "智能屏蔽刷屏与超长弹幕",
            "自动丢弃重复刷屏与异常长度的弹幕",
            &mut state.settings.danmaku_smart_filter,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        item_stack(ui, tokens, "按类型过滤", "点选后对应类型的弹幕将不再显示", |ui| {
            ui.horizontal_wrapped(|ui| {
                if m3_filter_chip(ui, tokens, "滚动", state.settings.danmaku_filter_scroll).clicked() {
                    state.settings.danmaku_filter_scroll = !state.settings.danmaku_filter_scroll;
                    *changed = true;
                }
                if m3_filter_chip(ui, tokens, "顶/底部", state.settings.danmaku_filter_fixed).clicked() {
                    state.settings.danmaku_filter_fixed = !state.settings.danmaku_filter_fixed;
                    *changed = true;
                }
                if m3_filter_chip(ui, tokens, "彩色", state.settings.danmaku_filter_colorful).clicked() {
                    state.settings.danmaku_filter_colorful = !state.settings.danmaku_filter_colorful;
                    *changed = true;
                }
                if m3_filter_chip(ui, tokens, "高级", state.settings.danmaku_filter_advanced).clicked() {
                    state.settings.danmaku_filter_advanced = !state.settings.danmaku_filter_advanced;
                    *changed = true;
                }
            });
        });
    });

    group_title(ui, tokens, "弹幕样式");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_slider(
            ui,
            tokens,
            "显示区域",
            "弹幕占画面高度的比例",
            &mut state.settings.danmaku_area_percent,
            25..=100,
            "%",
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_slider(
            ui,
            tokens,
            "不透明度",
            "弹幕文字的透明度",
            &mut state.settings.danmaku_opacity_percent,
            20..=100,
            "%",
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        if item_slider(
            ui,
            tokens,
            "字号缩放",
            "相对默认弹幕字号的缩放比例",
            &mut state.settings.danmaku_font_scale_percent,
            50..=300,
            "%",
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        if item_slider(
            ui,
            tokens,
            "弹幕速度档",
            "0 最慢，4 极快",
            &mut state.settings.danmaku_speed_level,
            0..=4,
            "",
        ) {
            *changed = true;
        }
    });
}

fn render_subtitle(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    group_title(ui, tokens, "字幕");
    group_item(ui, tokens, ItemPos::First, |ui| {
        if item_switch(
            ui,
            tokens,
            "开启字幕",
            "视频载入后自动加载其自带的字幕轨",
            &mut state.settings.subtitle_enabled,
        ) {
            *changed = true;
        }
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        item_row(ui, tokens, "字幕语言", "语言代码，例如 zh-CN / en-US；留空则自动选用第一条字幕轨", |ui| {
            if ui
                .add(egui::TextEdit::singleline(&mut state.settings.subtitle_lan).desired_width(150.0))
                .changed()
            {
                *changed = true;
            }
        });
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        if item_slider(
            ui,
            tokens,
            "字幕字号缩放",
            "相对默认字幕字号的缩放比例",
            &mut state.settings.subtitle_font_percent,
            80..=160,
            "%",
        ) {
            *changed = true;
        }
    });
}

fn render_network(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    let manual = state.settings.cdn_mode == CdnSelectMode::Manual;
    let total = if manual { 3 } else { 2 };
    group_title(ui, tokens, "网络线路 (CDN)");
    group_item(ui, tokens, pos_of(0, total), |ui| {
        if item_tabs(
            ui,
            tokens,
            "线路选择",
            "跟随服务端下发的线路，或手动指定一条 CDN",
            Id::new("set-cdn-mode"),
            &[
                (CdnSelectMode::ServerDefault, "跟随服务端"),
                (CdnSelectMode::Manual, "手动指定线路"),
            ],
            &mut state.settings.cdn_mode,
        ) {
            *changed = true;
        }
    });
    if manual {
        group_item(ui, tokens, pos_of(1, total), |ui| {
            let c_labels: Vec<&str> = CDN_PRESETS.iter().map(|c| c.label).collect();
            let c_sel = CDN_PRESETS
                .iter()
                .position(|c| c.id == state.settings.cdn_manual_id)
                .unwrap_or(0);
            if let Some(idx) = item_dropdown(
                ui,
                tokens,
                "手动线路",
                "指定用于下载视频流的 CDN 节点",
                Id::new("dd-cdn"),
                &c_labels,
                c_sel,
            ) {
                state.settings.cdn_manual_id = CDN_PRESETS[idx].id.to_string();
                *changed = true;
            }
        });
    }
    group_item(ui, tokens, pos_of(total - 1, total), |ui| {
        if item_switch(
            ui,
            tokens,
            "屏蔽 PCDN / MCDN 节点",
            "过滤上传者贡献的节点，避免异常带宽占用",
            &mut state.settings.block_pcdn,
        ) {
            *changed = true;
        }
    });
}

fn render_shortcuts(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    let total = SHORTCUT_CATALOG.len() + 1;
    group_title(ui, tokens, "自定义快捷键");
    group_item(ui, tokens, pos_of(0, total), |ui| {
        item_row(ui, tokens, "全部恢复默认", "清空所有自定义绑定，回到内置默认按键", |ui| {
            if m3_button(ui, tokens, "全部恢复默认", M3BtnVariant::Tonal).clicked() {
                state.settings.shortcuts.clear();
                *changed = true;
            }
        });
    });
    for (i, spec) in SHORTCUT_CATALOG.iter().enumerate() {
        group_item(ui, tokens, pos_of(i + 1, total), |ui| {
            let mut val = effective_binding(&state.settings.shortcuts, spec.action);
            item_row_custom(
                ui,
                tokens,
                |ui| {
                    ui.label(
                        RichText::new(spec.label)
                            .size(tokens.fs(TYPE_BODY_MEDIUM))
                            .color(tokens.on_surface),
                    );
                    ui.label(
                        RichText::new(format!("{} · 默认 {}", spec.group, spec.default_key))
                            .size(tokens.fs(TYPE_BODY_SMALL))
                            .color(tokens.on_surface_variant),
                    );
                },
                |ui| {
                    // right_to_left: 先加最右侧的「清空」，再放文本框
                    if m3_button(ui, tokens, "清空", M3BtnVariant::Text).clicked() {
                        state.settings.shortcuts.insert(spec.id.to_string(), String::new());
                        *changed = true;
                    }
                    ui.add_space(4.0);
                    if ui
                        .add(egui::TextEdit::singleline(&mut val).desired_width(150.0))
                        .changed()
                    {
                        state.settings.shortcuts.insert(spec.id.to_string(), val.clone());
                        *changed = true;
                    }
                },
            );
        });
    }
}

// ---------------------------------------------------------------- 插件管理

struct PluginUiCache {
    store: PluginStore,
    manifests: Vec<PluginManifest>,
    pending_delete: Option<String>,
}

/// 页面内缓存一份插件列表, 避免每帧 scan() 读盘; 只有「重新扫描」/增删后才重扫
fn plugin_cache(ctx: &egui::Context) -> Arc<Mutex<PluginUiCache>> {
    let id = Id::new("settings-plugin-cache");
    ctx.data_mut(|d| {
        if let Some(c) = d.get_temp::<Arc<Mutex<PluginUiCache>>>(id) {
            return c;
        }
        let mut store = PluginStore::load();
        let _ = store.seed_builtin_if_needed();
        let manifests = store.scan();
        let c = Arc::new(Mutex::new(PluginUiCache { store, manifests, pending_delete: None }));
        d.insert_temp(id, c.clone());
        c
    })
}

fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{} B", bytes)
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.2} GB", b / (KB * KB * KB))
    }
}

fn plugin_kind_label(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Shader => "着色器",
        #[allow(unreachable_patterns)]
        _ => "其他",
    }
}

fn render_plugins(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    let ctx = ui.ctx().clone();
    let cache = plugin_cache(&ctx);
    let mut guard = cache.lock();

    let mut add_dir: Option<PathBuf> = None;
    let mut remove_dir: Option<usize> = None;
    let mut open_dir = false;
    let mut rescan = false;
    let mut restore_builtin = false;
    let mut toggles: Vec<(String, bool)> = Vec::new();
    let mut ask_delete: Option<String> = None;

    // ---- 插件目录
    let dirs: Vec<PathBuf> = guard.store.dirs().to_vec();
    let default_dir = guard.store.default_dir().to_path_buf();
    let dir_items = dirs.len() + 1;
    group_title(ui, tokens, "插件目录");
    group_item(ui, tokens, pos_of(0, dir_items), |ui| {
        item_row(ui, tokens, "插件管理", "添加或移除插件目录，扫描其中的插件", |ui| {
            // right_to_left: 最右侧先加
            if m3_button(ui, tokens, "打开插件目录", M3BtnVariant::Text).clicked() {
                open_dir = true;
            }
            if m3_button(ui, tokens, "重新扫描", M3BtnVariant::Tonal).clicked() {
                rescan = true;
            }
            if m3_button(ui, tokens, "添加插件目录", M3BtnVariant::Filled).clicked() {
                add_dir = Some(PathBuf::new());
            }
        });
    });
    for (i, dir) in dirs.iter().enumerate() {
        let is_default = *dir == default_dir;
        group_item(ui, tokens, pos_of(i + 1, dir_items), |ui| {
            item_row(
                ui,
                tokens,
                &format!("目录 {}{}", i + 1, if is_default { " (默认)" } else { "" }),
                &dir.display().to_string(),
                |ui| {
                    if is_default {
                        ui.label(
                            RichText::new("默认插件目录不能移除")
                                .size(tokens.fs(TYPE_LABEL_SMALL))
                                .color(tokens.on_surface_variant),
                        );
                    } else if m3_button(ui, tokens, "移除", M3BtnVariant::Text).clicked() {
                        remove_dir = Some(i);
                    }
                },
            );
        });
    }

    // ---- 已安装插件
    let count = guard.manifests.len();
    group_title(ui, tokens, "已安装插件");
    if count == 0 {
        group_item(ui, tokens, ItemPos::Only, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("暂无插件").size(tokens.fs(TYPE_BODY_MEDIUM)).color(tokens.on_surface),
                );
                ui.label(
                    RichText::new("点击上方「添加插件目录」选择存放插件的文件夹后重新扫描；也可以用下方「恢复默认 AI 模型」重新释放内置着色器。")
                        .size(tokens.fs(TYPE_BODY_SMALL))
                        .color(tokens.on_surface_variant),
                );
            });
        });
    }
    for i in 0..count {
        let (id, name, meta, desc, dir_txt, enabled, builtin) = {
            let m = &guard.manifests[i];
            (
                m.id.clone(),
                m.name.clone(),
                format!(
                    "{} · {} · {} v{} · {}",
                    plugin_kind_label(m.kind),
                    human_size(m.size_bytes),
                    m.author,
                    m.version,
                    m.license
                ),
                m.description.clone(),
                m.dir.display().to_string(),
                m.enabled,
                m.builtin,
            )
        };
        group_item(ui, tokens, pos_of(i, count), |ui| {
            item_row_custom(
                ui,
                tokens,
                |ui| {
                    ui.label(
                        RichText::new(&name).size(tokens.fs(TYPE_BODY_MEDIUM)).color(tokens.on_surface),
                    );
                    ui.label(
                        RichText::new(&meta)
                            .size(tokens.fs(TYPE_BODY_SMALL))
                            .color(tokens.on_surface_variant),
                    );
                    if !desc.is_empty() {
                        ui.label(
                            RichText::new(&desc)
                                .size(tokens.fs(TYPE_BODY_SMALL))
                                .color(tokens.on_surface_variant),
                        );
                    }
                    ui.label(
                        RichText::new(format!("来源: {}", dir_txt))
                            .size(tokens.fs(TYPE_LABEL_SMALL))
                            .color(tokens.on_surface_variant),
                    );
                },
                |ui| {
                    if builtin {
                        ui.label(
                            RichText::new("内置")
                                .size(tokens.fs(TYPE_LABEL_SMALL))
                                .color(tokens.on_surface_variant),
                        );
                        ui.add_space(8.0);
                    }
                    if m3_icon_button(ui, tokens, M3Icon::Trash, false, 34.0, "删除插件").clicked() {
                        ask_delete = Some(id.clone());
                    }
                    ui.add_space(8.0);
                    let mut on = enabled;
                    if m3_switch(ui, tokens, &mut on).clicked() {
                        toggles.push((id.clone(), on));
                    }
                },
            );
        });
    }

    // ---- 内置 AI 模型
    group_title(ui, tokens, "内置 AI 模型");
    group_item(ui, tokens, ItemPos::Only, |ui| {
        item_row(
            ui,
            tokens,
            "恢复默认 AI 模型",
            "把缺失或被禁用的内置 FSRCNNX / Anime4K CNN 着色器恢复回默认插件目录并启用",
            |ui| {
                if m3_button(ui, tokens, "恢复默认", M3BtnVariant::Tonal).clicked() {
                    restore_builtin = true;
                }
            },
        );
    });

    // ---- 目录增删 / 打开
    if add_dir.is_some() {
        if let Some(p) = rfd::FileDialog::new().pick_folder() {
            match guard.store.add_dir(p) {
                Ok(()) => {
                    if let Err(e) = guard.store.save() {
                        state.show_toast(format!("保存插件目录失败: {}", e));
                    }
                    rescan = true;
                }
                Err(e) => state.show_toast(format!("添加插件目录失败: {}", e)),
            }
        }
    }
    if let Some(i) = remove_dir {
        match guard.store.remove_dir(i) {
            Ok(()) => {
                if let Err(e) = guard.store.save() {
                    state.show_toast(format!("保存插件目录失败: {}", e));
                }
                rescan = true;
            }
            Err(e) => state.show_toast(format!("移除插件目录失败: {}", e)),
        }
    }
    if open_dir {
        let dir = guard.store.default_dir().to_path_buf();
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = open::that(&dir) {
            state.show_toast(format!("打开插件目录失败: {}", e));
        }
    }

    // ---- 恢复默认 AI 模型 (统一走 PluginStore::restore_all_builtins, 避免两份种子实现漂移)
    if restore_builtin {
        match guard.store.restore_all_builtins() {
            Ok(ids) => {
                rescan = true;
                state.show_toast(if ids.is_empty() {
                    "内置 AI 超分插件已存在，已重新启用".to_string()
                } else {
                    format!("已恢复 {} 个内置 AI 超分插件", ids.len())
                });
            }
            Err(e) => state.show_toast(format!("恢复默认 AI 模型失败: {}", e)),
        }
    }

    // ---- 启用 / 禁用 (只更新缓存里的条目, 不重扫磁盘)
    let mut state_changed = false;
    for (id, on) in toggles {
        match guard.store.set_enabled(&id, on) {
            Ok(()) => {
                if let Some(m) = guard.manifests.iter_mut().find(|m| m.id == id) {
                    m.enabled = on;
                }
                if let Err(e) = guard.store.save() {
                    state.show_toast(format!("保存插件状态失败: {}", e));
                }
                state_changed = true;
            }
            Err(e) => state.show_toast(format!("设置插件状态失败: {}", e)),
        }
    }

    if rescan {
        guard.manifests = guard.store.scan();
        state_changed = true;
    }
    if state_changed {
        // 渲染层的 AI 着色器缓存必须立刻失效, 否则播放器菜单要等低频重扫
        invalidate_ai_plugin_cache();
    }

    // ---- 删除二次确认
    if let Some(pid) = ask_delete {
        guard.pending_delete = Some(pid);
    }
    let mut confirm_delete = false;
    let mut cancel_delete = false;
    if let Some(pid) = guard.pending_delete.clone() {
        let name = guard
            .manifests
            .iter()
            .find(|m| m.id == pid)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| pid.clone());
        egui::Window::new("删除插件")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(&ctx, |ui| {
                ui.set_width(340.0);
                ui.label(
                    RichText::new(format!("确定要删除插件「{}」吗？", name))
                        .size(tokens.fs(TYPE_BODY_MEDIUM))
                        .color(tokens.on_surface),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("插件文件会从磁盘移除（仅支持删除已注册搜索目录下的插件），此操作不可撤销。")
                        .size(tokens.fs(TYPE_BODY_SMALL))
                        .color(tokens.on_surface_variant),
                );
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if m3_button(ui, tokens, "删除", M3BtnVariant::Filled).clicked() {
                        confirm_delete = true;
                    }
                    if m3_button(ui, tokens, "取消", M3BtnVariant::Text).clicked() {
                        cancel_delete = true;
                    }
                });
            });
    }
    if confirm_delete {
        if let Some(pid) = guard.pending_delete.take() {
            match guard.store.remove_plugin(&pid) {
                Ok(()) => {
                    if let Err(e) = guard.store.save() {
                        state.show_toast(format!("保存插件状态失败: {}", e));
                    }
                    guard.manifests = guard.store.scan();
                    invalidate_ai_plugin_cache();
                    state.show_toast("插件已删除");
                }
                Err(e) => state.show_toast(format!("删除插件失败: {}", e)),
            }
        }
    } else if cancel_delete {
        guard.pending_delete = None;
    }
}

// ---------------------------------------------------------------- 通用 / 关于

fn render_general(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    changed: &mut bool,
) {
    group_title(ui, tokens, "首页");
    group_item(ui, tokens, ItemPos::Only, |ui| {
        if item_tabs(
            ui,
            tokens,
            "首页推荐源",
            "网页版每批 30 条，App 端每批 10 条",
            Id::new("set-rcmd-src"),
            &[
                (RecommendSource::Web, "网页版推荐 (30/批)"),
                (RecommendSource::App, "App 端推荐 (10/批)"),
            ],
            &mut state.settings.recommend_source,
        ) {
            *changed = true;
            state.save_settings();
            state.load_recommend(true);
        }
    });

    group_title(ui, tokens, "账号");
    group_item(ui, tokens, ItemPos::Only, |ui| {
        if state.nav_user.is_login {
            item_row(
                ui,
                tokens,
                &format!("已登录：{}", state.nav_user.uname),
                &format!("UID {}", state.nav_user.mid),
                |ui| {
                    if m3_button(ui, tokens, "退出登录", M3BtnVariant::Tonal).clicked() {
                        state.send(AppCmd::Logout);
                    }
                },
            );
        } else {
            item_row(ui, tokens, "未登录", "扫码登录后可用点赞、收藏、关注等功能", |ui| {
                if m3_button(ui, tokens, "扫码登录", M3BtnVariant::Filled).clicked() {
                    state.show_login_modal = true;
                    state.send(AppCmd::StartQrLogin);
                }
            });
        }
    });

    group_title(ui, tokens, "下载与缓存");
    group_item(ui, tokens, ItemPos::First, |ui| {
        let dir = state.settings.effective_download_dir(&state.paths);
        item_row(ui, tokens, "视频下载目录", &dir.display().to_string(), |ui| {
            if !state.settings.download_dir.trim().is_empty()
                && m3_button(ui, tokens, "恢复默认", M3BtnVariant::Text).clicked()
            {
                state.settings.download_dir.clear();
                *changed = true;
            }
            if m3_button(ui, tokens, "打开目录", M3BtnVariant::Text).clicked() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = open::that(&dir);
            }
            if m3_button(ui, tokens, "更改目录...", M3BtnVariant::Tonal).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    state.settings.download_dir = p.to_string_lossy().into_owned();
                    *changed = true;
                }
            }
        });
    });
    group_item(ui, tokens, ItemPos::Middle, |ui| {
        let img_dir = state.settings.effective_image_download_dir(&state.paths);
        item_row(ui, tokens, "图片 / 文件下载目录", &img_dir.display().to_string(), |ui| {
            if !state.settings.image_download_dir.trim().is_empty()
                && m3_button(ui, tokens, "恢复默认", M3BtnVariant::Text).clicked()
            {
                state.settings.image_download_dir.clear();
                *changed = true;
            }
            if m3_button(ui, tokens, "打开目录", M3BtnVariant::Text).clicked() {
                let _ = std::fs::create_dir_all(&img_dir);
                let _ = open::that(&img_dir);
            }
            if m3_button(ui, tokens, "更改目录...", M3BtnVariant::Tonal).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    state.settings.image_download_dir = p.to_string_lossy().into_owned();
                    *changed = true;
                }
            }
        });
    });
    group_item(ui, tokens, ItemPos::Last, |ui| {
        item_row(ui, tokens, "图片缓存", "清理内存与磁盘中的全部图片缓存", |ui| {
            if m3_button(ui, tokens, "清理图片缓存", M3BtnVariant::Tonal).clicked() {
                state.textures.clear();
                state.texture_order.clear();
                state.pending_images.clear();
                state.failed_images.clear();
                state.card_first_seen.clear();
                let _ = std::fs::remove_dir_all(&state.img_cache_dir);
                let _ = std::fs::create_dir_all(&state.img_cache_dir);
                state.show_toast("已清理全部内存与磁盘图片缓存");
            }
        });
    });
}

fn render_about(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    group_title(ui, tokens, "关于");
    group_item(ui, tokens, ItemPos::Only, |ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("BiliDesk-M3 (Rust + egui + libmpv)")
                    .size(tokens.fs(TYPE_BODY_MEDIUM))
                    .color(tokens.on_surface),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("基于 ABING1111/BiliDesk 重写的 Material Design 3 Expressive 风格纯 Rust 桌面客户端。")
                    .size(tokens.fs(TYPE_BODY_SMALL))
                    .color(tokens.on_surface_variant),
            );
            ui.label(
                RichText::new("四层解耦架构：bili-api / bili-core / bili-mpv / bilidesk-app。")
                    .size(tokens.fs(TYPE_BODY_SMALL))
                    .color(tokens.on_surface_variant),
            );
            ui.add_space(10.0);
            if let Some(ref err) = state.mpv_init_error {
                ui.colored_label(tokens.error, format!("libmpv 初始化异常: {}", err));
            } else {
                #[cfg(target_os = "windows")]
                let mpv_name = "libmpv-2.dll";
                #[cfg(target_os = "macos")]
                let mpv_name = "libmpv.dylib";
                #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
                let mpv_name = "libmpv.so.2";
                ui.colored_label(tokens.primary, format!("{mpv_name} 运行正常"));
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if m3_button(ui, tokens, "打开本仓库 GitHub ↗", M3BtnVariant::Tonal).clicked() {
                    state
                        .link_handler
                        .open_external("https://github.com/KOGGUA-EDIT/BiliDesk-M3");
                }
                if m3_button(ui, tokens, "原项目 ABING1111/BiliDesk ↗", M3BtnVariant::Text).clicked() {
                    state
                        .link_handler
                        .open_external("https://github.com/ABING1111/BiliDesk");
                }
            });
        });
    });
}
