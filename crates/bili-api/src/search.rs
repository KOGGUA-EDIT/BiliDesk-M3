use std::collections::HashSet;

use serde_json::Value;

use crate::client::{norm_url, strip_html_tags, val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::feed::parse_video_item;
use crate::models::{BangumiItem, LiveRoomItem, TrendingKeyword, UserCard, VideoItem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchVideoOrder {
    TotalRank,
    PubDate,
    Click,
    Dm,
    Stow,
}

impl SearchVideoOrder {
    pub fn as_param(&self) -> Option<&'static str> {
        match self {
            Self::TotalRank => None,
            Self::PubDate => Some("pubdate"),
            Self::Click => Some("click"),
            Self::Dm => Some("dm"),
            Self::Stow => Some("stow"),
        }
    }
}

impl BiliClient {
    async fn search_type_raw(
        &self,
        search_type: &str,
        keyword: &str,
        page: i32,
        order: Option<&str>,
    ) -> Result<Value> {
        let mut params = vec![
            ("search_type".into(), search_type.to_string()),
            ("keyword".into(), keyword.to_string()),
            ("page".into(), page.max(1).to_string()),
        ];
        if let Some(o) = order {
            params.push(("order".into(), o.to_string()));
        }

        match self
            .get_json(
                "https://api.bilibili.com/x/web-interface/wbi/search/type",
                &params,
                true,
                true,
                "https://search.bilibili.com/",
                "data",
            )
            .await
        {
            Ok(v) => Ok(v),
            Err(_) => {
                // Fallback 1: bare /search/type
                if let Ok(v) = self
                    .get_json(
                        "https://api.bilibili.com/x/web-interface/search/type",
                        &params,
                        false,
                        true,
                        "https://search.bilibili.com/",
                        "data",
                    )
                    .await
                {
                    return Ok(v);
                }
                // Fallback 2: rotate buvid and retry WBI
                let _ = self.rotate_buvid().await;
                self.get_json(
                    "https://api.bilibili.com/x/web-interface/wbi/search/type",
                    &params,
                    true,
                    true,
                    "https://search.bilibili.com/",
                    "data",
                )
                .await
            }
        }
    }

    pub async fn search_videos(
        &self,
        keyword: &str,
        page: i32,
        order: SearchVideoOrder,
    ) -> Result<(Vec<VideoItem>, i64)> {
        let data = self
            .search_type_raw("video", keyword, page, order.as_param())
            .await?;
        let total = val_i64(&data, "numResults");
        let list = data
            .get("result")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok((list.iter().map(parse_video_item).collect(), total))
    }

    pub async fn search_live(&self, keyword: &str, page: i32) -> Result<(Vec<LiveRoomItem>, i64)> {
        let data = self.search_type_raw("live_room", keyword, page, None).await?;
        let total = val_i64(&data, "numResults");
        let list = data
            .get("result")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|v| LiveRoomItem {
                room_id: val_i64(v, "roomid"),
                uid: val_i64(v, "uid"),
                uname: strip_html_tags(&val_str(v, "uname")),
                face: norm_url(&val_str(v, "uface")),
                title: strip_html_tags(&val_str(v, "title")),
                cover: norm_url(&val_str(v, "cover").if_empty_or(|| val_str(v, "user_cover"))),
                area_name: val_str(v, "cate_name"),
                online: val_i64(v, "online"),
                live_status: val_i64(v, "live_status") as i32,
                ..Default::default()
            })
            .collect();
        Ok((items, total))
    }

    pub async fn search_users(&self, keyword: &str, page: i32) -> Result<(Vec<UserCard>, i64)> {
        let data = self.search_type_raw("bili_user", keyword, page, None).await?;
        let total = val_i64(&data, "numResults");
        let list = data
            .get("result")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|v| UserCard {
                mid: val_i64(v, "mid"),
                uname: strip_html_tags(&val_str(v, "uname")),
                face: norm_url(&val_str(v, "upic")),
                sign: val_str(v, "usign"),
                level: val_i64(v, "level") as i32,
                fans: val_i64(v, "fans"),
                videos: val_i64(v, "videos"),
                official_desc: v
                    .get("official_verify")
                    .map(|o| val_str(o, "desc"))
                    .unwrap_or_default(),
                ..Default::default()
            })
            .collect();
        Ok((items, total))
    }

    pub async fn search_bangumi(&self, keyword: &str, page: i32) -> Result<Vec<BangumiItem>> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for stype in ["media_bangumi", "media_ft"] {
            let res = self
                .get_json(
                    "https://api.bilibili.com/x/web-interface/search/type",
                    &[
                        ("search_type".into(), stype.into()),
                        ("keyword".into(), keyword.to_string()),
                        ("page".into(), page.max(1).to_string()),
                    ],
                    false,
                    true,
                    "https://search.bilibili.com/",
                    "data",
                )
                .await;
            if let Ok(data) = res {
                if let Some(arr) = data.get("result").and_then(|x| x.as_array()) {
                    for v in arr {
                        let sid = val_i64(v, "season_id");
                        if sid <= 0 || !seen.insert(sid) {
                            continue;
                        }
                        out.push(BangumiItem {
                            season_id: sid,
                            media_id: val_i64(v, "media_id"),
                            title: strip_html_tags(&val_str(v, "title")),
                            cover: norm_url(&val_str(v, "cover")),
                            subtitle: strip_html_tags(&val_str(v, "desc")),
                            season_type: val_i64(v, "season_type") as i32,
                            season_type_name: val_str(v, "season_type_name"),
                            index_show: val_str(v, "index_show"),
                            score: v
                                .get("media_score")
                                .and_then(|m| m.get("score"))
                                .map(|s| s.to_string())
                                .unwrap_or_default(),
                            ..Default::default()
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn get_search_trending(&self) -> Result<Vec<TrendingKeyword>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/search/square",
                &[("limit".into(), "10".into()), ("platform".into(), "web".into())],
                false,
                false,
                "https://search.bilibili.com/",
                "data",
            )
            .await?;
        let list = data
            .get("trending")
            .and_then(|t| t.get("list"))
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .map(|v| {
                let icon = val_str(v, "icon");
                let badge = if icon.contains("UF7B1wVKT2") {
                    "新"
                } else if icon.contains("lrx9rnKo24") {
                    "热"
                } else if icon.contains("OBQYPHMTcv") {
                    "独家"
                } else {
                    ""
                };
                TrendingKeyword {
                    keyword: val_str(v, "keyword"),
                    show_name: val_str(v, "show_name"),
                    badge: badge.to_string(),
                }
            })
            .collect())
    }
}

trait StrExt {
    fn if_empty_or<F: FnOnce() -> String>(self, f: F) -> String;
}
impl StrExt for String {
    fn if_empty_or<F: FnOnce() -> String>(self, f: F) -> String {
        if self.is_empty() {
            f()
        } else {
            self
        }
    }
}
