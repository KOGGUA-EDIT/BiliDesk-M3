use egui::RichText;

use crate::state::{AppCmd, AppState, HomeTab};
use crate::theme::Md3Tokens;
use crate::ui::{render_bangumi_grid, render_live_grid, render_video_grid};

pub fn render_home_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    // Home 5 Tabs: 推荐 / 热门 / 直播 / 影视 / 追番
    ui.horizontal(|ui| {
        let tabs = [
            (HomeTab::Recommend, "推荐"),
            (HomeTab::Popular, "热门"),
            (HomeTab::Live, "直播"),
            (HomeTab::Cinema, "影视"),
            (HomeTab::Bangumi, "追番"),
        ];
        for (tab, label) in tabs {
            let selected = state.home_tab == tab;
            if ui.selectable_label(selected, RichText::new(label).size(15.0).strong()).clicked() {
                state.home_tab = tab;
                match tab {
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
        }
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| match state.home_tab {
        HomeTab::Recommend => {
            let items = state.recommend_items.clone();
            render_video_grid(state, ui, tokens, &items, true);
            ui.vertical_centered(|ui| {
                if ui.button("加载更多推荐").clicked() {
                    state.send(AppCmd::LoadRecommend { reset: false });
                }
            });
        }
        HomeTab::Popular => {
            let items = state.popular_items.clone();
            render_video_grid(state, ui, tokens, &items, true);
            ui.vertical_centered(|ui| {
                if ui.button("加载更多热门").clicked() {
                    state.send(AppCmd::LoadPopular { reset: false });
                }
            });
        }
        HomeTab::Live => {
            if !state.live_areas.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(state.live_parent_area == 0, "全部")
                        .clicked()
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
                        if ui
                            .selectable_label(state.live_parent_area == area.id, &area.name)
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
                ui.add_space(6.0);
            }

            if !state.live_following_rooms.is_empty() {
                ui.label(RichText::new("正在直播的关注主播").strong().size(14.0));
                ui.add_space(4.0);
                let following = state.live_following_rooms.clone();
                render_live_grid(state, ui, tokens, &following);
                ui.separator();
            }

            ui.label(RichText::new("热门直播").strong().size(14.0));
            ui.add_space(4.0);
            let rooms = state.live_rooms.clone();
            render_live_grid(state, ui, tokens, &rooms);
            ui.vertical_centered(|ui| {
                if ui.button("加载更多直播间").clicked() {
                    state.send(AppCmd::LoadLiveHome {
                        parent_area: state.live_parent_area,
                        area: state.live_sub_area,
                        reset: false,
                    });
                }
            });
        }
        HomeTab::Cinema => {
            ui.label(RichText::new("热播电影").strong().size(15.0));
            let movies = state.cinema_movies.clone();
            render_bangumi_grid(state, ui, tokens, &movies);
            ui.separator();
            ui.label(RichText::new("热播电视剧").strong().size(15.0));
            let tv = state.cinema_tv.clone();
            render_bangumi_grid(state, ui, tokens, &tv);
            ui.separator();
            ui.label(RichText::new("纪录片").strong().size(15.0));
            let doc = state.cinema_doc.clone();
            render_bangumi_grid(state, ui, tokens, &doc);
            ui.separator();
            ui.label(RichText::new("综艺").strong().size(15.0));
            let var = state.cinema_variety.clone();
            render_bangumi_grid(state, ui, tokens, &var);
        }
        HomeTab::Bangumi => {
            if !state.bangumi_followed.is_empty() {
                ui.label(RichText::new("我的追番").strong().size(15.0));
                let followed = state.bangumi_followed.clone();
                render_bangumi_grid(state, ui, tokens, &followed);
                ui.separator();
            }
            ui.label(RichText::new("番剧推荐").strong().size(15.0));
            let index = state.bangumi_index.clone();
            render_bangumi_grid(state, ui, tokens, &index);
        }
    });
}

pub fn render_region_page(state: &mut AppState, ui: &mut egui::Ui, tokens: &Md3Tokens) {
    ui.heading(format!("分区 · {}", state.region_name));
    ui.separator();
    egui::ScrollArea::vertical().show(ui, |ui| {
        let items = state.region_items.clone();
        render_video_grid(state, ui, tokens, &items, true);
        ui.vertical_centered(|ui| {
            if ui.button("加载更多分区视频").clicked() {
                state.send(AppCmd::LoadRegion {
                    tid: state.region_tid,
                    name: state.region_name.clone(),
                    reset: false,
                });
            }
        });
    });
}
