pub mod browse;
pub mod home;
pub mod personal;
pub mod player;
pub mod settings;

use std::time::{Duration, Instant};

use bili_api::{BangumiItem, LiveRoomItem, VideoItem, PARTITIONS};
use bili_core::{format_bytes, format_count, format_duration, should_filter_video};
use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Vec2};

use crate::state::{AppCmd, AppState, EmbeddedPage, PageKey, SearchTab};
use crate::theme::Md3Tokens;

pub fn render_main_window(state: &mut AppState, ctx: &egui::Context, tokens: &Md3Tokens) {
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

    // Handle global main-window keyboard shortcuts (F5 refresh, Escape back)
    if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
        refresh_current_page(state);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if state.show_partition_overlay {
            state.show_partition_overlay = false;
        } else if state.show_filter_popup {
            state.show_filter_popup = false;
        } else if !state.embedded_stack.is_empty() {
            state.embedded_stack.pop();
        }
    }

    // Left MD3 Navigation Rail
    egui::SidePanel::left("md3_nav_rail")
        .resizable(false)
        .exact_width(82.0)
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface_container_low)
                .inner_margin(egui::Margin::symmetric(8, 12)),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                // Brand button -> toggles 30-channel Partition overlay
                let brand_btn = ui.add_sized(
                    [60.0, 44.0],
                    egui::Button::new(RichText::new("BiliQ").strong().size(16.0).color(tokens.on_primary))
                        .fill(tokens.primary)
                        .corner_radius(CornerRadius::same(14)),
                );
                if brand_btn.on_hover_text("点击展开/收起全部分区导航").clicked() {
                    state.show_partition_overlay = !state.show_partition_overlay;
                }

                ui.add_space(16.0);

                nav_rail_item(ui, tokens, "首页", state.page == PageKey::Home && state.embedded_stack.is_empty(), || {
                    state.embedded_stack.clear();
                    state.page = PageKey::Home;
                });
                nav_rail_item(ui, tokens, "动态", state.page == PageKey::Dynamic && state.embedded_stack.is_empty(), || {
                    state.embedded_stack.clear();
                    state.page = PageKey::Dynamic;
                    if state.dynamic_items.is_empty() {
                        state.send(AppCmd::LoadDynamicPortal);
                        state.send(AppCmd::LoadDynamic { host_mid: None, reset: true });
                    }
                });
                nav_rail_item(ui, tokens, "搜索", state.page == PageKey::Search && state.embedded_stack.is_empty(), || {
                    state.embedded_stack.clear();
                    state.page = PageKey::Search;
                });
                nav_rail_item(ui, tokens, "我的", state.page == PageKey::Mine && state.embedded_stack.is_empty(), || {
                    state.embedded_stack.clear();
                    state.page = PageKey::Mine;
                    if state.fav_folders.is_empty() && state.nav_user.is_login {
                        state.send(AppCmd::LoadFavFolders);
                    }
                });

                let unread_total = state.unread.reply + state.unread.at + state.unread.like + state.unread.im_follow;
                let msg_label = if unread_total > 0 {
                    format!("消息({})", unread_total.min(99))
                } else {
                    "消息".to_string()
                };
                nav_rail_item(ui, tokens, &msg_label, state.page == PageKey::Messages && state.embedded_stack.is_empty(), || {
                    state.embedded_stack.clear();
                    state.page = PageKey::Messages;
                    state.send(AppCmd::LoadImSessions);
                    state.send(AppCmd::LoadMsgFeed("reply".into()));
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    nav_rail_item(ui, tokens, "设置", state.page == PageKey::Settings && state.embedded_stack.is_empty(), || {
                        state.embedded_stack.clear();
                        state.page = PageKey::Settings;
                    });

                    // Player FAB when a video/live is active
                    if state.player.kind != crate::state::PlayerKind::None {
                        ui.add_space(6.0);
                        if ui
                            .add_sized(
                                [60.0, 34.0],
                                egui::Button::new(RichText::new("▶ 播放").size(12.0))
                                    .fill(tokens.primary_container),
                            )
                            .clicked()
                        {
                            state.player.window_open = true;
                        }
                    }

                    // Theme quick toggle
                    ui.add_space(6.0);
                    let theme_label = if tokens.is_dark { "☀ 浅色" } else { "🌙 深色" };
                    if ui
                        .add_sized([60.0, 30.0], egui::Button::new(RichText::new(theme_label).size(11.0)))
                        .clicked()
                    {
                        state.settings.theme_mode = if tokens.is_dark {
                            bili_core::ThemeMode::Light
                        } else {
                            bili_core::ThemeMode::Dark
                        };
                        state.save_settings();
                    }
                });
            });
        });

    // Top bar: Back button + Search bar + Login/Account pill + Refresh + Filter
    egui::TopBottomPanel::top("md3_top_bar")
        .exact_height(56.0)
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface)
                .inner_margin(egui::Margin::symmetric(16, 10)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if !state.embedded_stack.is_empty()
                    || matches!(
                        state.page,
                        PageKey::Region
                            | PageKey::History
                            | PageKey::Favorites
                            | PageKey::WatchLater
                            | PageKey::Cache
                            | PageKey::Subscription
                    )
                {
                    if ui.button("← 返回").clicked() {
                        if !state.embedded_stack.is_empty() {
                            state.embedded_stack.pop();
                        } else {
                            state.page = PageKey::Home;
                        }
                    }
                    ui.add_space(8.0);
                }

                // Global search box
                let resp = ui.add_sized(
                    [340.0, 34.0],
                    egui::TextEdit::singleline(&mut state.search_input)
                        .hint_text("搜索视频、直播间、番剧、UP 主，或粘贴 BV 号 / 链接..."),
                );
                let submit = (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui.button("🔍 搜索").clicked();
                if submit && !state.search_input.trim().is_empty() {
                    let kw = state.search_input.trim().to_string();
                    match bili_core::parse_bili_link(&kw) {
                        bili_core::ParsedBiliLink::VideoBvid(bvid) => state.open_video(bvid, 0),
                        bili_core::ParsedBiliLink::LiveRoom(rid) => state.open_live(rid),
                        bili_core::ParsedBiliLink::UserSpace(mid) => state.open_user_space(mid),
                        bili_core::ParsedBiliLink::BangumiSeason(sid) => state.open_bangumi(sid),
                        _ => {
                            state.embedded_stack.clear();
                            state.page = PageKey::Search;
                            state.search_submitted = kw.clone();
                            state.settings.push_search_history(&kw);
                            state.save_settings();
                            state.send(AppCmd::Search {
                                keyword: kw,
                                tab: state.search_tab,
                                order: state.search_video_order,
                                reset: true,
                            });
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if state.nav_user.is_login {
                        if ui
                            .button(format!("{} Lv.{}", state.nav_user.uname, state.nav_user.level))
                            .clicked()
                        {
                            let mid = state.nav_user.mid;
                            state.open_user_space(mid);
                        }
                    } else if ui
                        .add(
                            egui::Button::new(RichText::new("扫码登录").color(tokens.on_primary))
                                .fill(tokens.primary),
                        )
                        .clicked()
                    {
                        state.show_login_modal = true;
                        state.send(AppCmd::StartQrLogin);
                    }

                    if ui.button("🔄 刷新").clicked() {
                        refresh_current_page(state);
                    }
                    if ui.button("🛡 屏蔽词").clicked() {
                        state.show_filter_popup = !state.show_filter_popup;
                    }
                });
            });
        });

    // Download Progress Banner if active
    if let Some(ref prog) = state.active_download.clone() {
        egui::TopBottomPanel::bottom("download_banner")
            .exact_height(38.0)
            .frame(
                egui::Frame::NONE
                    .fill(tokens.surface_container_high)
                    .inner_margin(egui::Margin::symmetric(16, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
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
                    if prog.done && ui.button("关闭").clicked() {
                        state.active_download = None;
                    }
                });
            });
    }

    // Main Content Area
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface)
                .inner_margin(egui::Margin::symmetric(16, 8)),
        )
        .show(ctx, |ui| {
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
                match state.page {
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
        });

    // Partition 30-channel Overlay
    if state.show_partition_overlay {
        egui::Window::new("全部分区导航 (30 个频道)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(96.0, 64.0))
            .show(ctx, |ui| {
                egui::Grid::new("partition_grid").spacing([8.0, 8.0]).show(ui, |ui| {
                    for (idx, ch) in PARTITIONS.iter().enumerate() {
                        if ui.add_sized([110.0, 32.0], egui::Button::new(ch.name)).clicked() {
                            state.show_partition_overlay = false;
                            state.embedded_stack.clear();
                            state.page = PageKey::Region;
                            state.region_tid = ch.tid;
                            state.region_name = ch.name.to_string();
                            state.send(AppCmd::LoadRegion {
                                tid: ch.tid,
                                name: ch.name.to_string(),
                                reset: true,
                            });
                        }
                        if (idx + 1) % 5 == 0 {
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(6.0);
                if ui.button("关闭").clicked() {
                    state.show_partition_overlay = false;
                }
            });
    }

    // Filter Popup (Blocked UPs & Title Keywords + Import Bilibili Blacklist)
    if state.show_filter_popup {
        egui::Window::new("内容屏蔽设置")
            .collapsible(false)
            .resizable(true)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("快速标题屏蔽:");
                    if ui.text_edit_singleline(&mut state.settings.filter_title_keyword).changed() {
                        state.save_settings();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("快速 UP 屏蔽:");
                    if ui.text_edit_singleline(&mut state.settings.filter_up_keyword).changed() {
                        state.save_settings();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut state.new_block_title_input);
                    if ui.button("+ 屏蔽标题词").clicked() && !state.new_block_title_input.trim().is_empty() {
                        state.settings.filter_blocked_titles.push(state.new_block_title_input.trim().to_string());
                        state.new_block_title_input.clear();
                        state.save_settings();
                    }
                });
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
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut state.new_block_up_input);
                    if ui.button("+ 屏蔽 UP 主").clicked() && !state.new_block_up_input.trim().is_empty() {
                        state.settings.filter_blocked_ups.push(state.new_block_up_input.trim().to_string());
                        state.new_block_up_input.clear();
                        state.save_settings();
                    }
                    if state.nav_user.is_login && ui.button("导入 B 站黑名单").clicked() {
                        state.send(AppCmd::ImportBlacklist);
                    }
                });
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
                ui.add_space(6.0);
                if ui.button("关闭").clicked() {
                    state.show_filter_popup = false;
                }
            });
    }

    // QR Login Modal
    if state.show_login_modal {
        egui::Window::new("哔哩哔哩扫码登录")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(ref qr) = state.qr_session {
                        draw_qrcode(ui, &qr.url, 200.0);
                    } else {
                        ui.spinner();
                    }
                    ui.add_space(8.0);
                    ui.label(&state.qr_status_text);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("刷新二维码").clicked() {
                            state.send(AppCmd::StartQrLogin);
                        }
                        if ui.button("取消").clicked() {
                            state.show_login_modal = false;
                        }
                    });
                });
            });
    }

    // Toast Notification Overlay
    if let Some(ref toast) = state.toast {
        if Instant::now() < toast.until {
            egui::Area::new(egui::Id::new("md3_toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(tokens.on_surface)
                        .corner_radius(CornerRadius::same(20))
                        .inner_margin(egui::Margin::symmetric(18, 10))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&toast.text).color(tokens.surface).strong());
                        });
                });
        } else {
            state.toast = None;
        }
    }
}

fn nav_rail_item(
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    label: &str,
    active: bool,
    on_click: impl FnOnce(),
) {
    let fill = if active {
        tokens.primary_container
    } else {
        Color32::TRANSPARENT
    };
    let text_col = if active {
        tokens.on_primary_container
    } else {
        tokens.on_surface_variant
    };
    let resp = ui.add_sized(
        [64.0, 38.0],
        egui::Button::new(RichText::new(label).color(text_col).size(13.0))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(16)),
    );
    if resp.clicked() {
        on_click();
    }
    ui.add_space(4.0);
}

pub fn refresh_current_page(state: &mut AppState) {
    match state.page {
        PageKey::Home => match state.home_tab {
            crate::state::HomeTab::Recommend => state.send(AppCmd::LoadRecommend { reset: true }),
            crate::state::HomeTab::Popular => state.send(AppCmd::LoadPopular { reset: true }),
            crate::state::HomeTab::Live => state.send(AppCmd::LoadLiveHome {
                parent_area: state.live_parent_area,
                area: state.live_sub_area,
                reset: true,
            }),
            crate::state::HomeTab::Cinema => state.send(AppCmd::LoadCinema),
            crate::state::HomeTab::Bangumi => state.send(AppCmd::LoadBangumiHome),
        },
        PageKey::Region => state.send(AppCmd::LoadRegion {
            tid: state.region_tid,
            name: state.region_name.clone(),
            reset: true,
        }),
        PageKey::Dynamic => state.send(AppCmd::LoadDynamic {
            host_mid: state.dynamic_selected_mid,
            reset: true,
        }),
        PageKey::History => {
            if state.history_tab == 0 {
                state.send(AppCmd::LoadHistoryVideo { reset: true });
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

pub fn draw_qrcode(ui: &mut egui::Ui, data: &str, size: f32) {
    let Ok(code) = qrcode::QrCode::new(data.as_bytes()) else {
        ui.label("二维码生成失败");
        return;
    };
    let width = code.width();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, Color32::WHITE);
    let margin = 10.0;
    let cell = (size - margin * 2.0) / width as f32;
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == qrcode::Color::Dark {
                let r = egui::Rect::from_min_size(
                    rect.min + egui::vec2(margin + x as f32 * cell, margin + y as f32 * cell),
                    Vec2::splat(cell + 0.3),
                );
                painter.rect_filled(r, 0.0, Color32::BLACK);
            }
        }
    }
}

pub fn render_video_grid(
    state: &mut AppState,
    ui: &mut egui::Ui,
    tokens: &Md3Tokens,
    items: &[VideoItem],
    apply_filter: bool,
) {
    let avail = ui.available_width().max(260.0);
    let cols = if state.settings.card_columns > 0 {
        state.settings.card_columns as usize
    } else {
        ((avail / 250.0).floor() as usize).clamp(2, 6)
    };
    let spacing = 12.0;
    let card_w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(180.0);
    let cover_h = card_w * 9.0 / 16.0;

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

    for row in filtered.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for v in row {
                let tex = state.request_image(&v.cover, ui.ctx());
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(tokens.radius_md as u8))
                    .stroke(Stroke::new(1.0, tokens.outline_variant))
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.set_width(card_w - 14.0);
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(card_w - 14.0, cover_h),
                            Sense::click(),
                        );
                        if let Some(tid) = tex {
                            ui.painter().image(
                                tid,
                                rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            ui.painter().rect_filled(rect, 8.0, tokens.surface_container_high);
                        }
                        // Duration pill
                        if v.duration_sec > 0 {
                            let dur_s = format_duration(v.duration_sec);
                            let pill = egui::Rect::from_min_max(
                                egui::pos2(rect.max.x - 54.0, rect.max.y - 22.0),
                                egui::pos2(rect.max.x - 4.0, rect.max.y - 4.0),
                            );
                            ui.painter().rect_filled(pill, 4.0, Color32::from_black_alpha(180));
                            ui.painter().text(
                                pill.center(),
                                egui::Align2::CENTER_CENTER,
                                dur_s,
                                egui::FontId::proportional(11.0),
                                Color32::WHITE,
                            );
                        }
                        if resp.clicked() {
                            open_vid = Some((v.bvid.clone(), v.cid));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("播放视频").clicked() {
                                open_vid = Some((v.bvid.clone(), v.cid));
                                ui.close_menu();
                            }
                            if v.aid > 0 && ui.button("加入稍后再看").clicked() {
                                add_wl = Some(v.aid);
                                ui.close_menu();
                            }
                            if v.author_mid > 0 && ui.button("打开 UP 主主页").clicked() {
                                open_up = Some(v.author_mid);
                                ui.close_menu();
                            }
                            if !v.author_name.is_empty() && ui.button("屏蔽该 UP 主").clicked() {
                                block_up = Some(v.author_name.clone());
                                ui.close_menu();
                            }
                        });

                        ui.add_space(4.0);
                        let title_short: String = v.title.chars().take(34).collect();
                        if ui
                            .add(
                                egui::Label::new(RichText::new(title_short).strong().size(13.0))
                                    .sense(Sense::click()),
                            )
                            .clicked()
                        {
                            open_vid = Some((v.bvid.clone(), v.cid));
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&v.author_name)
                                            .size(11.5)
                                            .color(tokens.on_surface_variant),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                                && v.author_mid > 0
                            {
                                open_up = Some(v.author_mid);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("▶ {}", format_count(v.view_count)))
                                        .size(11.0)
                                        .color(tokens.on_surface_variant),
                                );
                            });
                        });
                    });
            }
        });
        ui.add_space(spacing);
    }

    if let Some((bvid, cid)) = open_vid {
        state.open_video(bvid, cid);
    }
    if let Some(mid) = open_up {
        state.open_user_space(mid);
    }
    if let Some(aid) = add_wl {
        state.send(AppCmd::AddWatchLater(aid));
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
    let avail = ui.available_width().max(260.0);
    let cols = ((avail / 250.0).floor() as usize).clamp(2, 6);
    let spacing = 12.0;
    let card_w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(180.0);
    let cover_h = card_w * 9.0 / 16.0;
    let mut open_room = None;

    for row in rooms.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for r in row {
                let tex = state.request_image(&r.cover, ui.ctx());
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(tokens.radius_md as u8))
                    .stroke(Stroke::new(1.0, tokens.outline_variant))
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.set_width(card_w - 14.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(card_w - 14.0, cover_h), Sense::click());
                        if let Some(tid) = tex {
                            ui.painter().image(
                                tid,
                                rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            ui.painter().rect_filled(rect, 8.0, tokens.surface_container_high);
                        }
                        if resp.clicked() {
                            open_room = Some(r.room_id);
                        }
                        ui.add_space(4.0);
                        let t: String = r.title.chars().take(30).collect();
                        ui.label(RichText::new(t).strong().size(13.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&r.uname).size(11.5).color(tokens.on_surface_variant));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("🔴 {}", format_count(r.online)))
                                        .size(11.0)
                                        .color(tokens.primary),
                                );
                            });
                        });
                    });
            }
        });
        ui.add_space(spacing);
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
    let avail = ui.available_width().max(260.0);
    let cols = ((avail / 180.0).floor() as usize).clamp(3, 8);
    let spacing = 12.0;
    let card_w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(140.0);
    let cover_h = card_w * 4.0 / 3.0;
    let mut open_sid = None;

    for row in items.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for b in row {
                let tex = state.request_image(&b.cover, ui.ctx());
                egui::Frame::NONE
                    .fill(tokens.surface_container_low)
                    .corner_radius(CornerRadius::same(tokens.radius_md as u8))
                    .stroke(Stroke::new(1.0, tokens.outline_variant))
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        ui.set_width(card_w - 14.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(card_w - 14.0, cover_h), Sense::click());
                        if let Some(tid) = tex {
                            ui.painter().image(
                                tid,
                                rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            ui.painter().rect_filled(rect, 8.0, tokens.surface_container_high);
                        }
                        if resp.clicked() {
                            open_sid = Some(b.season_id);
                        }
                        ui.add_space(4.0);
                        let t: String = b.title.chars().take(20).collect();
                        ui.label(RichText::new(t).strong().size(13.0));
                        let sub = if !b.index_show.is_empty() {
                            &b.index_show
                        } else {
                            &b.progress
                        };
                        ui.label(RichText::new(sub).size(11.0).color(tokens.on_surface_variant));
                    });
            }
        });
        ui.add_space(spacing);
    }

    if let Some(sid) = open_sid {
        state.open_bangumi(sid);
    }
}
