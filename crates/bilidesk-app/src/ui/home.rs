use egui::{Id, RichText};

use crate::state::{AppCmd, AppState, HomeTab};
use crate::theme::{m3_button, m3_filter_chip, m3_sliding_tabs, M3BtnVariant, Md3Tokens};
use crate::ui::{render_bangumi_grid, render_live_grid, render_video_grid};

pub fn render_home_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    // M3 Sliding Pill Tabs: 推荐 / 热门 / 直播 / 影视 / 追番
    let tabs = [
        (HomeTab::Recommend, "推荐"),
        (HomeTab::Popular, "热门"),
        (HomeTab::Live, "直播"),
        (HomeTab::Cinema, "影视"),
        (HomeTab::Bangumi, "追番"),
    ];
    if m3_sliding_tabs(ui, tokens, Id::new("home-tabs"), &tabs, &mut state.home_tab) {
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

    egui::ScrollArea::vertical().show(ui, |ui| match state.home_tab {
        HomeTab::Recommend => {
            let items = state.recommend_items.clone();
            render_video_grid(state, ui, tokens, &items, true);
            ui.vertical_centered(|ui| {
                if m3_button(ui, tokens, "加载更多推荐", M3BtnVariant::Tonal).clicked() {
                    state.send(AppCmd::LoadRecommend { reset: false });
                }
            });
            ui.add_space(24.0);
        }
        HomeTab::Popular => {
            let items = state.popular_items.clone();
            render_video_grid(state, ui, tokens, &items, true);
            ui.vertical_centered(|ui| {
                if m3_button(ui, tokens, "加载更多热门", M3BtnVariant::Tonal).clicked() {
                    state.send(AppCmd::LoadPopular { reset: false });
                }
            });
            ui.add_space(24.0);
        }
        HomeTab::Live => {
            if !state.live_areas.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if m3_filter_chip(ui, tokens, "推荐", state.live_parent_area == 0).clicked() {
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
                        if m3_filter_chip(ui, tokens, &area.name, state.live_parent_area == area.id).clicked() {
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
