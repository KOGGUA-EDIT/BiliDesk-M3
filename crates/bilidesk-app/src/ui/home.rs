use egui::{Id, RichText, vec2};

use crate::state::{AppCmd, AppState, HomeTab};
use crate::theme::{
    M3BtnVariant, Md3Tokens, SpringSpec, draw_m3_polygon_loader, m3_button, m3_filter_chip,
    m3_sliding_tabs, spring, spring_reset,
};
use crate::ui::{paint_top_scroll_fade, render_bangumi_grid, render_live_grid, render_video_grid};

fn home_tab_index(tab: HomeTab) -> i32 {
    match tab {
        HomeTab::Recommend => 0,
        HomeTab::Popular => 1,
        HomeTab::Live => 2,
        HomeTab::Cinema => 3,
        HomeTab::Bangumi => 4,
    }
}

pub fn render_home_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    // M3 Sliding Pill Tabs: 推荐 / 热门 / 直播 / 影视 / 追番
    let tabs = [
        (HomeTab::Recommend, "推荐"),
        (HomeTab::Popular, "热门"),
        (HomeTab::Live, "直播"),
        (HomeTab::Cinema, "影视"),
        (HomeTab::Bangumi, "追番"),
    ];
    let old_tab = state.home_tab;
    if m3_sliding_tabs(ui, tokens, Id::new("home-tabs"), &tabs, &mut state.home_tab) {
        if state.home_tab != old_tab {
            state.prev_home_tab = Some(old_tab);
            state.home_tab_trans_dir = if home_tab_index(state.home_tab) >= home_tab_index(old_tab) {
                1.0
            } else {
                -1.0
            };
            spring_reset(ui.ctx(), Id::new("bili-home-tab-trans"), 0.0, 0.0);
        }
        match state.home_tab {
            HomeTab::Recommend if state.recommend_items.is_empty() => {
                state.send(AppCmd::LoadRecommend { reset: true });
            }
            HomeTab::Popular if state.popular_items.is_empty() => {
                state.send(AppCmd::LoadPopular { reset: true });
            }
            HomeTab::Live if state.live_rooms.is_empty() => {
                state.send(AppCmd::LoadLiveAreas);
                state.send(AppCmd::LoadLiveHome {
                    parent_area: state.live_parent_area,
                    area: state.live_sub_area,
                    reset: true,
                });
            }
            HomeTab::Cinema if state.cinema_movies.is_empty() => {
                state.send(AppCmd::LoadCinema);
            }
            HomeTab::Bangumi if state.bangumi_index.is_empty() => {
                state.send(AppCmd::LoadBangumiHome);
            }
            _ => {}
        }
    }
    ui.add_space(12.0);

    // Horizontal symmetric transition for Home tab content (outgoing slides out + fades, incoming slides in + fades)
    let content_rect = ui.available_rect_before_wrap();
    let trans_t = if state.prev_home_tab.is_some() {
        let t = spring(
            ui.ctx(),
            Id::new("bili-home-tab-trans"),
            1.0,
            SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
        );
        if t >= 0.992 {
            state.prev_home_tab = None;
            1.0
        } else {
            t
        }
    } else {
        1.0
    };
    let t_clamped = trans_t.clamp(0.0, 1.0);
    let dir = state.home_tab_trans_dir;

    if let Some(prev) = state.prev_home_tab {
        let out_alpha = (1.0 - t_clamped * 1.45).clamp(0.0, 1.0);
        if out_alpha > 0.01 {
            let out_rect = content_rect.translate(vec2(-40.0 * dir * t_clamped, 0.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(("home-tab-stable", prev as usize))
                    .max_rect(out_rect),
                |ui| {
                    ui.set_clip_rect(content_rect);
                    ui.set_opacity(out_alpha);
                    ui.disable();
                    render_home_tab_body(state, ui, tokens, prev);
                },
            );
        }
    }

    let cur = state.home_tab;
    let in_alpha = if t_clamped < 0.999 {
        ((t_clamped - 0.08) / 0.92).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let in_rect = if t_clamped < 0.999 {
        content_rect.translate(vec2(42.0 * dir * (1.0 - t_clamped), 0.0))
    } else {
        content_rect
    };
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(("home-tab-stable", cur as usize))
            .max_rect(in_rect),
        |ui| {
            ui.set_clip_rect(content_rect);
            if in_alpha < 0.999 {
                ui.set_opacity(in_alpha);
            }
            render_home_tab_body(state, ui, tokens, cur);
        },
    );
    // Soft top-edge gradient feather transition above scrolling grid
    paint_top_scroll_fade(ui.painter(), content_rect, tokens.surface);
}

fn render_home_tab_body(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens, tab: HomeTab) {
    egui::ScrollArea::vertical()
        .id_salt(("home_scroll", tab as usize))
        .show(ui, |ui| {
            // Breathing margin so the first row sits completely below the 32px top scroll fade when at rest
            ui.add_space(24.0);
            match tab {
            HomeTab::Recommend => {
                let items = state.recommend_items.clone();
                render_video_grid(state, ui, tokens, &items, true);
                ui.vertical_centered(|ui| {
                    if state.loading_more_recommend {
                        let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), egui::Sense::hover());
                        draw_m3_polygon_loader(
                            ui.ctx(),
                            ui.painter(),
                            Id::new("home-rec-more-poly"),
                            r.center(),
                            13.0,
                            ui.ctx().input(|i| i.time as f32),
                            tokens.primary,
                        );
                        ui.ctx().request_repaint();
                    } else if m3_button(ui, tokens, "加载更多推荐", M3BtnVariant::Tonal).clicked() {
                        state.loading_more_recommend = true;
                        state.send(AppCmd::LoadRecommend { reset: false });
                    }
                });
                ui.add_space(24.0);
            }
            HomeTab::Popular => {
                let items = state.popular_items.clone();
                render_video_grid(state, ui, tokens, &items, true);
                ui.vertical_centered(|ui| {
                    if state.loading_more_popular {
                        let (r, _) = ui.allocate_exact_size(vec2(140.0, 38.0), egui::Sense::hover());
                        draw_m3_polygon_loader(
                            ui.ctx(),
                            ui.painter(),
                            Id::new("home-pop-more-poly"),
                            r.center(),
                            13.0,
                            ui.ctx().input(|i| i.time as f32),
                            tokens.primary,
                        );
                        ui.ctx().request_repaint();
                    } else if m3_button(ui, tokens, "加载更多热门", M3BtnVariant::Tonal).clicked() {
                        state.loading_more_popular = true;
                        state.send(AppCmd::LoadPopular { reset: false });
                    }
                });
                ui.add_space(24.0);
            }
            HomeTab::Live => {
                if !state.live_areas.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        if m3_filter_chip(ui, tokens, "推荐", state.live_parent_area == 0).clicked()
                        {
                            state.live_parent_area = 0;
                            state.live_sub_area = 0;
                            state.send(AppCmd::LoadLiveHome {
                                parent_area: 0,
                                area: 0,
                                reset: true,
                            });
                        }
                        let areas = state.live_areas.clone();
                        for area in areas {
                            if m3_filter_chip(
                                ui,
                                tokens,
                                &area.name,
                                state.live_parent_area == area.id,
                            )
                            .clicked()
                            {
                                state.live_parent_area = area.id;
                                state.live_sub_area = 0;
                                state.send(AppCmd::LoadLiveHome {
                                    parent_area: area.id,
                                    area: 0,
                                    reset: true,
                                });
                            }
                        }
                    });
                    ui.add_space(12.0);
                }

                if !state.live_following_rooms.is_empty() {
                    ui.label(RichText::new("我关注的主播").size(16.0).color(tokens.on_surface));
                    ui.add_space(8.0);
                    let following = state.live_following_rooms.clone();
                    render_live_grid(state, ui, tokens, &following);
                    ui.add_space(12.0);
                }

                ui.label(RichText::new("热门直播").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                let rooms = state.live_rooms.clone();
                render_live_grid(state, ui, tokens, &rooms);
                ui.vertical_centered(|ui| {
                    if m3_button(ui, tokens, "加载更多直播间", M3BtnVariant::Tonal).clicked() {
                        state.send(AppCmd::LoadLiveHome {
                            parent_area: state.live_parent_area,
                            area: state.live_sub_area,
                            reset: false,
                        });
                    }
                });
                ui.add_space(24.0);
            }
            HomeTab::Cinema => {
                ui.label(RichText::new("热播电影").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                let movies = state.cinema_movies.clone();
                render_bangumi_grid(state, ui, tokens, &movies);
                ui.add_space(12.0);
                ui.label(RichText::new("热播电视剧").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                let tv = state.cinema_tv.clone();
                render_bangumi_grid(state, ui, tokens, &tv);
                ui.add_space(12.0);
                ui.label(RichText::new("纪录片").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                let doc = state.cinema_doc.clone();
                render_bangumi_grid(state, ui, tokens, &doc);
                ui.add_space(12.0);
                ui.label(RichText::new("综艺").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                let var = state.cinema_variety.clone();
                render_bangumi_grid(state, ui, tokens, &var);
            }
            HomeTab::Bangumi => {
                if !state.bangumi_followed.is_empty() {
                    ui.label(RichText::new("我的追番").size(16.0).color(tokens.on_surface));
                    ui.add_space(8.0);
                    let followed = state.bangumi_followed.clone();
                    render_bangumi_grid(state, ui, tokens, &followed);
                    ui.add_space(12.0);
                }
                ui.label(RichText::new("番剧推荐").size(16.0).color(tokens.on_surface));
                ui.add_space(8.0);
                let index = state.bangumi_index.clone();
                render_bangumi_grid(state, ui, tokens, &index);
            }
        }
        });
}

pub fn render_region_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.add_space(4.0);
    egui::ScrollArea::vertical().show(ui, |ui| {
        let items = state.region_items.clone();
        render_video_grid(state, ui, tokens, &items, true);
        ui.vertical_centered(|ui| {
            if m3_button(ui, tokens, "加载更多分区视频", M3BtnVariant::Tonal).clicked() {
                state.send(AppCmd::LoadRegion {
                    tid: state.region_tid,
                    name: state.region_name.clone(),
                    reset: false,
                });
            }
        });
        ui.add_space(24.0);
    });
}
