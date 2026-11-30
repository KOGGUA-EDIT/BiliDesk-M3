use bili_core::{
    effective_binding, CdnSelectMode, RecommendSource, ThemeMode, AUDIO_TIER_OPTIONS, CDN_PRESETS,
    QUALITY_OPTIONS, SHORTCUT_CATALOG, SPONSOR_CATEGORIES,
};
use egui::RichText;

use crate::state::{AppCmd, AppState};
use crate::theme::{configure_fonts, Md3Tokens};

pub fn render_settings_page(state: &mut AppState, ui: &mut egui::Ui, _tokens: &Md3Tokens) {
    ui.horizontal(|ui| {
        for (idx, label) in [
            (0, "通用"),
            (1, "播放与弹幕"),
            (2, "快捷键"),
            (3, "数据管理"),
            (4, "关于"),
        ] {
            if ui
                .selectable_label(state.settings_tab == idx, RichText::new(label).size(15.0).strong())
                .clicked()
            {
                state.settings_tab = idx;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.settings_search)
                    .desired_width(180.0)
                    .hint_text("搜索设置项..."),
            );
        });
    });
    ui.separator();

    let mut changed = false;

    egui::ScrollArea::vertical().show(ui, |ui| match state.settings_tab {
        0 => {
            ui.heading("首页推荐源");
            ui.horizontal(|ui| {
                if ui
                    .radio_value(&mut state.settings.recommend_source, RecommendSource::Web, "网页版推荐 (30/批)")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .radio_value(&mut state.settings.recommend_source, RecommendSource::App, "App 端推荐 (10/批)")
                    .changed()
                {
                    changed = true;
                }
            });

            ui.separator();
            ui.heading("外观与 MD3 主题变量");
            ui.horizontal(|ui| {
                ui.label("主题模式:");
                if ui.radio_value(&mut state.settings.theme_mode, ThemeMode::System, "跟随系统").changed() {
                    changed = true;
                }
                if ui.radio_value(&mut state.settings.theme_mode, ThemeMode::Light, "浅色").changed() {
                    changed = true;
                }
                if ui.radio_value(&mut state.settings.theme_mode, ThemeMode::Dark, "深色").changed() {
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("主题主色 (Hex):");
                if ui.text_edit_singleline(&mut state.settings.accent_color).changed() {
                    changed = true;
                }
                if ui.button("恢复 B 站粉").clicked() {
                    state.settings.accent_color = "#FB7299".into();
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("自定义字体文件 (.ttf/.otf/.ttc):");
                if ui.text_edit_singleline(&mut state.settings.ui_font_family).changed() {
                    changed = true;
                }
                if ui.button("选择字体...").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Font", &["ttf", "otf", "ttc"])
                        .pick_file()
                    {
                        state.settings.ui_font_family = p.to_string_lossy().into_owned();
                        configure_fonts(ui.ctx(), &state.settings.ui_font_family);
                        changed = true;
                    }
                }
                if ui.button("应用字体").clicked() {
                    configure_fonts(ui.ctx(), &state.settings.ui_font_family);
                }
            });
            if ui
                .add(egui::Slider::new(&mut state.settings.card_columns, 0..=8).text("卡片列数 (0=自动)"))
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut state.settings.close_to_tray, "关闭主窗口时最小化到系统托盘")
                .changed()
            {
                changed = true;
            }

            ui.separator();
            ui.heading("SponsorBlock 跳过赞助片段");
            if ui
                .checkbox(&mut state.settings.sponsor_block_enabled, "启用 SponsorBlock 自动跳过")
                .changed()
            {
                changed = true;
            }
            ui.horizontal_wrapped(|ui| {
                for &(cat_id, cat_label) in SPONSOR_CATEGORIES {
                    let mut enabled = state.settings.sponsor_block_categories.iter().any(|c| c == cat_id);
                    if ui.checkbox(&mut enabled, cat_label).changed() {
                        if enabled {
                            state.settings.sponsor_block_categories.push(cat_id.to_string());
                        } else {
                            state.settings.sponsor_block_categories.retain(|c| c != cat_id);
                        }
                        changed = true;
                    }
                }
            });
        }
        1 => {
            ui.heading("画质、音质与 libmpv 内核");
            egui::ComboBox::from_label("默认画质偏好")
                .selected_text(
                    QUALITY_OPTIONS
                        .iter()
                        .find(|(q, _)| *q == state.settings.preferred_quality_qn)
                        .map(|(_, l)| *l)
                        .unwrap_or("1080P 高清"),
                )
                .show_ui(ui, |ui| {
                    for &(qn, label) in QUALITY_OPTIONS {
                        if ui
                            .selectable_value(&mut state.settings.preferred_quality_qn, qn, label)
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });

            egui::ComboBox::from_label("默认音质偏好")
                .selected_text(
                    AUDIO_TIER_OPTIONS
                        .iter()
                        .find(|(id, _)| *id == state.settings.preferred_audio_tier)
                        .map(|(_, l)| *l)
                        .unwrap_or("自动"),
                )
                .show_ui(ui, |ui| {
                    for &(id, label) in AUDIO_TIER_OPTIONS {
                        if ui
                            .selectable_value(&mut state.settings.preferred_audio_tier, id, label)
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });

            if ui.checkbox(&mut state.settings.prefer_hevc, "优先选择 HEVC (H.265) 编码").changed() {
                changed = true;
            }
            if ui.checkbox(&mut state.settings.no_login_1080p, "免登录 1080P (try_look)").changed() {
                changed = true;
            }
            if ui
                .checkbox(&mut state.settings.hardware_decoding_enabled, "启用 libmpv 硬件解码 (auto-safe)")
                .changed()
            {
                if let Some(mpv) = &state.mpv {
                    let _ = mpv.set_hwdec(if state.settings.hardware_decoding_enabled {
                        "auto-safe"
                    } else {
                        "no"
                    });
                }
                changed = true;
            }
            if ui.checkbox(&mut state.settings.auto_resume, "自动续播上次观看进度").changed() {
                changed = true;
            }
            if ui.checkbox(&mut state.settings.auto_play_next, "播完自动连播下一集/推荐视频").changed() {
                changed = true;
            }
            if ui.checkbox(&mut state.settings.show_related_videos, "播放器右侧显示相关推荐").changed() {
                changed = true;
            }

            ui.separator();
            ui.heading("网络线路 (CDN)");
            ui.horizontal(|ui| {
                if ui.radio_value(&mut state.settings.cdn_mode, CdnSelectMode::ServerDefault, "跟随服务端").changed() {
                    changed = true;
                }
                if ui.radio_value(&mut state.settings.cdn_mode, CdnSelectMode::Manual, "手动指定线路").changed() {
                    changed = true;
                }
            });
            if state.settings.cdn_mode == CdnSelectMode::Manual {
                egui::ComboBox::from_label("指定 CDN 节点")
                    .selected_text(
                        CDN_PRESETS
                            .iter()
                            .find(|c| c.id == state.settings.cdn_manual_id)
                            .map(|c| c.label)
                            .unwrap_or("阿里云 CDN"),
                    )
                    .show_ui(ui, |ui| {
                        for preset in CDN_PRESETS {
                            if ui
                                .selectable_value(&mut state.settings.cdn_manual_id, preset.id.to_string(), preset.label)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            }
            if ui.checkbox(&mut state.settings.block_pcdn, "屏蔽 PCDN / MCDN 节点").changed() {
                changed = true;
            }

            ui.separator();
            ui.heading("弹幕外观与过滤");
            if ui.checkbox(&mut state.settings.danmaku_enabled, "开启弹幕").changed() {
                changed = true;
            }
            if ui.checkbox(&mut state.settings.danmaku_pill_background, "半透明圆角胶囊底衬").changed() {
                changed = true;
            }
            if ui.checkbox(&mut state.settings.danmaku_smart_filter, "智能屏蔽刷屏与超长弹幕").changed() {
                changed = true;
            }
            if ui.checkbox(&mut state.settings.danmaku_colorful, "显示彩色弹幕").changed() {
                changed = true;
            }
            ui.horizontal(|ui| {
                if ui.checkbox(&mut state.settings.danmaku_filter_scroll, "滚动").changed() { changed = true; }
                if ui.checkbox(&mut state.settings.danmaku_filter_fixed, "顶/底部").changed() { changed = true; }
                if ui.checkbox(&mut state.settings.danmaku_filter_colorful, "彩色").changed() { changed = true; }
                if ui.checkbox(&mut state.settings.danmaku_filter_advanced, "高级").changed() { changed = true; }
            });
            if ui.add(egui::Slider::new(&mut state.settings.danmaku_area_percent, 25..=100).text("显示区域 (%)")).changed() {
                changed = true;
            }
            if ui.add(egui::Slider::new(&mut state.settings.danmaku_opacity_percent, 20..=100).text("不透明度 (%)")).changed() {
                changed = true;
            }
            if ui.add(egui::Slider::new(&mut state.settings.danmaku_font_scale_percent, 50..=300).text("字号缩放 (%)")).changed() {
                changed = true;
            }
            if ui.add(egui::Slider::new(&mut state.settings.danmaku_speed_level, 0..=4).text("弹幕速度档 (0慢..4极快)")).changed() {
                changed = true;
            }
        }
        2 => {
            ui.horizontal(|ui| {
                ui.heading("自定义快捷键");
                if ui.button("全部恢复默认").clicked() {
                    state.settings.shortcuts.clear();
                    changed = true;
                }
            });
            ui.add_space(6.0);
            egui::Grid::new("shortcuts_grid").striped(true).show(ui, |ui| {
                for spec in SHORTCUT_CATALOG {
                    ui.label(spec.group);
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
        }
        3 => {
            ui.heading("账号与下载目录");
            ui.horizontal(|ui| {
                if state.nav_user.is_login {
                    ui.label(format!("当前已登录：{} (UID {})", state.nav_user.uname, state.nav_user.mid));
                    if ui.button("退出登录").clicked() {
                        state.send(AppCmd::Logout);
                    }
                } else if ui.button("扫码登录").clicked() {
                    state.show_login_modal = true;
                    state.send(AppCmd::StartQrLogin);
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let dir = state.settings.effective_download_dir(&state.paths);
                ui.label(format!("下载目录: {}", dir.display()));
                if ui.button("更改目录...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        state.settings.download_dir = p.to_string_lossy().into_owned();
                        changed = true;
                    }
                }
                if ui.button("打开目录").clicked() {
                    let _ = open::that(&dir);
                }
            });
            ui.add_space(8.0);
            if ui.button("清理内存图片缓存").clicked() {
                state.textures.clear();
                state.pending_images.clear();
                state.show_toast("已清理图片缓存");
            }
        }
        _ => {
            ui.heading("BiliDesk-Q (Rust + egui + libmpv)");
            ui.label("基于 ABING1111/BiliDesk 功能完整重写的纯 Rust 桌面客户端。");
            ui.label("四层完全解耦架构：bili-api / bili-core / bili-mpv / bilidesk-app (egui + MD3 Token)。");
            if let Some(ref err) = state.mpv_init_error {
                ui.colored_label(egui::Color32::RED, format!("libmpv 初始化异常: {}", err));
            } else {
                ui.colored_label(egui::Color32::from_rgb(0x10, 0xB9, 0x81), "libmpv-2.dll 运行正常");
            }
            ui.add_space(8.0);
            if ui.button("打开原项目 GitHub ↗").clicked() {
                state
                    .link_handler
                    .open_external("https://github.com/ABING1111/BiliDesk");
            }
        }
    });

    if changed {
        state.settings.sanitize();
        state.save_settings();
    }
}
