use bili_core::{
    effective_binding, CdnSelectMode, RecommendSource, ThemeMode, AUDIO_TIER_OPTIONS, CDN_PRESETS,
    QUALITY_OPTIONS, SHORTCUT_CATALOG, SPONSOR_CATEGORIES,
};
use egui::{Id, RichText};

use crate::state::{AppCmd, AppState};
use crate::theme::{
    configure_fonts, m3_button, m3_card, m3_filter_chip, m3_reveal_dropdown, m3_slider_u32,
    m3_sliding_tabs, m3_switch_row, M3BtnVariant, Md3Tokens,
};

pub fn render_settings_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.horizontal(|ui| {
        let tabs = [
            (0usize, "通用"),
            (1, "播放与弹幕"),
            (2, "快捷键"),
            (3, "数据管理"),
            (4, "关于"),
        ];
        m3_sliding_tabs(ui, tokens, Id::new("settings-tabs"), &tabs, &mut state.settings_tab);
    });
    ui.add_space(14.0);

    let mut changed = false;

    egui::ScrollArea::vertical().show(ui, |ui| match state.settings_tab {
        0 => {
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("外观与莫奈取色").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("主题模式");
                    ui.add_space(8.0);
                    if m3_sliding_tabs(
                        ui,
                        tokens,
                        Id::new("set-theme-mode"),
                        &[
                            (ThemeMode::System, "跟随系统"),
                            (ThemeMode::Light, "浅色"),
                            (ThemeMode::Dark, "深色"),
                        ],
                        &mut state.settings.theme_mode,
                    ) {
                        changed = true;
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("莫奈主题主色:");
                    let presets = [
                        ("#FB7299", "B站粉"),
                        ("#6750A4", "莫奈紫"),
                        ("#006A6A", "青碧"),
                        ("#2B6CB0", "海蓝"),
                        ("#D97706", "琥珀"),
                        ("#059669", "森绿"),
                    ];
                    for (hex, name) in presets {
                        let active = state.settings.accent_color.eq_ignore_ascii_case(hex);
                        if m3_filter_chip(ui, tokens, name, active).clicked() {
                            state.settings.accent_color = hex.to_string();
                            changed = true;
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut state.settings.accent_color)
                            .desired_width(84.0),
                    );
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("自定义字体文件:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.settings.ui_font_family)
                            .desired_width(220.0),
                    );
                    if m3_button(ui, tokens, "选择字体...", M3BtnVariant::Tonal).clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Font", &["ttf", "otf", "ttc"])
                            .pick_file()
                        {
                            state.settings.ui_font_family = p.to_string_lossy().into_owned();
                            configure_fonts(ui.ctx(), &state.settings.ui_font_family);
                            changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
                if m3_slider_u32(
                    ui,
                    tokens,
                    "视频卡片列数 (0 为自动适配)",
                    &mut state.settings.card_columns,
                    0..=8,
                    " 列",
                ) {
                    changed = true;
                }
                if m3_switch_row(
                    ui,
                    tokens,
                    "关闭主窗口时最小化到系统托盘",
                    &mut state.settings.close_to_tray,
                ) {
                    changed = true;
                }
            });

            ui.add_space(12.0);
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("首页推荐源").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                if m3_sliding_tabs(
                    ui,
                    tokens,
                    Id::new("set-rcmd-src"),
                    &[
                        (RecommendSource::Web, "网页版推荐 (30/批)"),
                        (RecommendSource::App, "App 端推荐 (10/批)"),
                    ],
                    &mut state.settings.recommend_source,
                ) {
                    changed = true;
                }
            });

            ui.add_space(12.0);
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("SponsorBlock 跳过赞助片段").size(16.0).color(tokens.on_surface));
                ui.add_space(6.0);
                if m3_switch_row(
                    ui,
                    tokens,
                    "启用 SponsorBlock 自动跳过",
                    &mut state.settings.sponsor_block_enabled,
                ) {
                    changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for &(cat_id, cat_label) in SPONSOR_CATEGORIES {
                        let enabled = state.settings.sponsor_block_categories.iter().any(|c| c == cat_id);
                        if m3_filter_chip(ui, tokens, cat_label, enabled).clicked() {
                            if enabled {
                                state.settings.sponsor_block_categories.retain(|c| c != cat_id);
                            } else {
                                state.settings.sponsor_block_categories.push(cat_id.to_string());
                            }
                            changed = true;
                        }
                    }
                });
            });
        }
        1 => {
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("画质、音质与 libmpv 内核").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);

                let q_labels: Vec<&str> = QUALITY_OPTIONS.iter().map(|(_, l)| *l).collect();
                let q_sel = QUALITY_OPTIONS
                    .iter()
                    .position(|(q, _)| *q == state.settings.preferred_quality_qn)
                    .unwrap_or(4);
                ui.horizontal(|ui| {
                    ui.label("默认画质偏好");
                    if let Some(idx) = m3_reveal_dropdown(ui, tokens, Id::new("dd-qn"), &q_labels, q_sel) {
                        state.settings.preferred_quality_qn = QUALITY_OPTIONS[idx].0;
                        changed = true;
                    }
                });
                ui.add_space(6.0);

                let a_labels: Vec<&str> = AUDIO_TIER_OPTIONS.iter().map(|(_, l)| *l).collect();
                let a_sel = AUDIO_TIER_OPTIONS
                    .iter()
                    .position(|(id, _)| *id == state.settings.preferred_audio_tier)
                    .unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.label("默认音质偏好");
                    if let Some(idx) = m3_reveal_dropdown(ui, tokens, Id::new("dd-audio"), &a_labels, a_sel) {
                        state.settings.preferred_audio_tier = AUDIO_TIER_OPTIONS[idx].0;
                        changed = true;
                    }
                });
                ui.add_space(6.0);

                changed |= m3_switch_row(ui, tokens, "优先选择 HEVC (H.265) 编码", &mut state.settings.prefer_hevc);
                changed |= m3_switch_row(ui, tokens, "免登录 1080P (try_look)", &mut state.settings.no_login_1080p);
                if m3_switch_row(
                    ui,
                    tokens,
                    "启用 libmpv 硬件解码 (auto-safe)",
                    &mut state.settings.hardware_decoding_enabled,
                ) {
                    if let Some(mpv) = &state.mpv {
                        let _ = mpv.set_hwdec(if state.settings.hardware_decoding_enabled {
                            "auto-safe"
                        } else {
                            "no"
                        });
                    }
                    changed = true;
                }
                changed |= m3_switch_row(ui, tokens, "自动续播上次观看进度", &mut state.settings.auto_resume);
                changed |= m3_switch_row(ui, tokens, "播完自动连播下一集/推荐视频", &mut state.settings.auto_play_next);
                changed |= m3_switch_row(ui, tokens, "播放器右侧显示相关推荐", &mut state.settings.show_related_videos);
            });

            ui.add_space(12.0);
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("网络线路 (CDN)").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                if m3_sliding_tabs(
                    ui,
                    tokens,
                    Id::new("set-cdn-mode"),
                    &[
                        (CdnSelectMode::ServerDefault, "跟随服务端"),
                        (CdnSelectMode::Manual, "手动指定线路"),
                    ],
                    &mut state.settings.cdn_mode,
                ) {
                    changed = true;
                }
                if state.settings.cdn_mode == CdnSelectMode::Manual {
                    ui.add_space(8.0);
                    let c_labels: Vec<&str> = CDN_PRESETS.iter().map(|c| c.label).collect();
                    let c_sel = CDN_PRESETS
                        .iter()
                        .position(|c| c.id == state.settings.cdn_manual_id)
                        .unwrap_or(0);
                    if let Some(idx) = m3_reveal_dropdown(ui, tokens, Id::new("dd-cdn"), &c_labels, c_sel) {
                        state.settings.cdn_manual_id = CDN_PRESETS[idx].id.to_string();
                        changed = true;
                    }
                }
                ui.add_space(6.0);
                changed |= m3_switch_row(ui, tokens, "屏蔽 PCDN / MCDN 节点", &mut state.settings.block_pcdn);
            });

            ui.add_space(12.0);
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("弹幕外观与过滤").size(16.0).color(tokens.on_surface));
                ui.add_space(6.0);
                changed |= m3_switch_row(ui, tokens, "开启弹幕", &mut state.settings.danmaku_enabled);
                changed |= m3_switch_row(ui, tokens, "半透明圆角胶囊底衬", &mut state.settings.danmaku_pill_background);
                changed |= m3_switch_row(ui, tokens, "智能屏蔽刷屏与超长弹幕", &mut state.settings.danmaku_smart_filter);
                changed |= m3_switch_row(ui, tokens, "显示彩色弹幕", &mut state.settings.danmaku_colorful);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if m3_filter_chip(ui, tokens, "滚动", state.settings.danmaku_filter_scroll).clicked() {
                        state.settings.danmaku_filter_scroll = !state.settings.danmaku_filter_scroll;
                        changed = true;
                    }
                    if m3_filter_chip(ui, tokens, "顶/底部", state.settings.danmaku_filter_fixed).clicked() {
                        state.settings.danmaku_filter_fixed = !state.settings.danmaku_filter_fixed;
                        changed = true;
                    }
                    if m3_filter_chip(ui, tokens, "彩色", state.settings.danmaku_filter_colorful).clicked() {
                        state.settings.danmaku_filter_colorful = !state.settings.danmaku_filter_colorful;
                        changed = true;
                    }
                    if m3_filter_chip(ui, tokens, "高级", state.settings.danmaku_filter_advanced).clicked() {
                        state.settings.danmaku_filter_advanced = !state.settings.danmaku_filter_advanced;
                        changed = true;
                    }
                });
                ui.add_space(8.0);
                changed |= m3_slider_u32(ui, tokens, "显示区域", &mut state.settings.danmaku_area_percent, 25..=100, "%");
                changed |= m3_slider_u32(ui, tokens, "不透明度", &mut state.settings.danmaku_opacity_percent, 20..=100, "%");
                changed |= m3_slider_u32(ui, tokens, "字号缩放", &mut state.settings.danmaku_font_scale_percent, 50..=300, "%");
                changed |= m3_slider_u32(ui, tokens, "弹幕速度档 (0慢..4极快)", &mut state.settings.danmaku_speed_level, 0..=4, "");
            });
        }
        2 => {
            m3_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("自定义快捷键").size(16.0).color(tokens.on_surface));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if m3_button(ui, tokens, "全部恢复默认", M3BtnVariant::Tonal).clicked() {
                            state.settings.shortcuts.clear();
                            changed = true;
                        }
                    });
                });
                ui.add_space(8.0);
                egui::Grid::new("shortcuts_grid").spacing([12.0, 8.0]).show(ui, |ui| {
                    for spec in SHORTCUT_CATALOG {
                        ui.label(RichText::new(spec.group).color(tokens.on_surface_variant));
                        ui.label(spec.label);
                        let mut val = effective_binding(&state.settings.shortcuts, spec.action);
                        if ui.text_edit_singleline(&mut val).changed() {
                            state.settings.shortcuts.insert(spec.id.to_string(), val);
                            changed = true;
                        }
                        if ui.small_button("清空").clicked() {
                            state.settings.shortcuts.insert(spec.id.to_string(), String::new());
                            changed = true;
                        }
                        ui.end_row();
                    }
                });
            });
        }
        3 => {
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("账号与存储管理").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if state.nav_user.is_login {
                        ui.label(format!("当前已登录：{} (UID {})", state.nav_user.uname, state.nav_user.mid));
                        if m3_button(ui, tokens, "退出登录", M3BtnVariant::Tonal).clicked() {
                            state.send(AppCmd::Logout);
                        }
                    } else if m3_button(ui, tokens, "扫码登录", M3BtnVariant::Filled).clicked() {
                        state.show_login_modal = true;
                        state.send(AppCmd::StartQrLogin);
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let dir = state.settings.effective_download_dir(&state.paths);
                    ui.label(format!("下载目录: {}", dir.display()));
                    if m3_button(ui, tokens, "更改目录...", M3BtnVariant::Tonal).clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() {
                            state.settings.download_dir = p.to_string_lossy().into_owned();
                            changed = true;
                        }
                    }
                    if m3_button(ui, tokens, "打开目录", M3BtnVariant::Text).clicked() {
                        let _ = open::that(&dir);
                    }
                });
                ui.add_space(10.0);
                if m3_button(ui, tokens, "清理内存图片缓存", M3BtnVariant::Tonal).clicked() {
                    state.textures.clear();
                    state.pending_images.clear();
                    state.show_toast("已清理图片缓存");
                }
            });
        }
        _ => {
            m3_card(ui, tokens, |ui| {
                ui.label(RichText::new("BiliDesk-Q (Rust + egui + libmpv)").size(16.0).color(tokens.on_surface));
                ui.add_space(6.0);
                ui.label("基于 ABING1111/BiliDesk 重写的 Material Design 3 风格纯 Rust 桌面客户端。");
                ui.label("四层解耦架构：bili-api / bili-core / bili-mpv / bilidesk-app。");
                ui.add_space(6.0);
                if let Some(ref err) = state.mpv_init_error {
                    ui.colored_label(tokens.error, format!("libmpv 初始化异常: {}", err));
                } else {
                    ui.colored_label(tokens.primary, "libmpv-2.dll 运行正常");
                }
                ui.add_space(10.0);
                if m3_button(ui, tokens, "打开原项目 GitHub ↗", M3BtnVariant::Tonal).clicked() {
                    state
                        .link_handler
                        .open_external("https://github.com/ABING1111/BiliDesk");
                }
            });
        }
    });

    if changed {
        state.settings.sanitize();
        state.save_settings();
    }
}
