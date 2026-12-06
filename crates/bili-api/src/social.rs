use serde_json::Value;

use crate::client::{norm_url, val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::feed::parse_video_item;
use crate::models::{
    DynamicItem, DynamicPage, DynamicPortalUp, ImMessage, ImSession, MsgFeedItem,
    SpaceCollectionItem, UnreadSummary, UserCard, VideoItem,
};

fn parse_dynamic_item(v: &Value) -> DynamicItem {
    let basic = v.get("basic").cloned().unwrap_or(Value::Null);
    let modules = v.get("modules").cloned().unwrap_or(Value::Null);
    let author = modules.get("module_author").cloned().unwrap_or(Value::Null);
    let dyn_mod = modules.get("module_dynamic").cloned().unwrap_or(Value::Null);
    let stat = modules.get("module_stat").cloned().unwrap_or(Value::Null);

    let mut text = dyn_mod
        .get("desc")
        .map(|d| val_str(d, "text"))
        .unwrap_or_default();
    let mut images = Vec::new();
    let mut video = None;
    let mut live_room_id = None;
    let mut live_title = None;
    let mut extra_title = String::new();
    let mut extra_desc = String::new();
    let mut extra_url = String::new();

    if let Some(major) = dyn_mod.get("major") {
        if let Some(opus) = major.get("opus") {
            let title = val_str(opus, "title");
            let summary = opus
                .get("summary")
                .map(|s| val_str(s, "text"))
                .unwrap_or_default();
            if !title.is_empty() && extra_title.is_empty() {
                extra_title = title.clone();
            }
            if text.is_empty() {
                text = if !title.is_empty() && !summary.is_empty() && !summary.starts_with(&title) {
                    format!("{}\n{}", title, summary)
                } else if !summary.is_empty() {
                    summary
                } else {
                    title
                };
            }
            if extra_url.is_empty() {
                let jump = norm_url(&val_str(opus, "jump_url"));
                if !jump.is_empty() {
                    extra_url = jump;
                }
            }
            if let Some(pics) = opus.get("pics").and_then(|x| x.as_array()) {
                for p in pics {
                    let u = norm_url(&val_str(p, "url"));
                    if !u.is_empty() {
                        images.push(u);
                    }
                }
            }
        }
        if let Some(draw) = major.get("draw") {
            if let Some(items) = draw.get("items").and_then(|x| x.as_array()) {
                for p in items {
                    let u = norm_url(&val_str(p, "src"));
                    if !u.is_empty() {
                        images.push(u);
                    }
                }
            }
        }
        if let Some(arc) = major.get("archive").or_else(|| major.get("ugc_season")) {
            let bvid = val_str(arc, "bvid");
            let aid = val_i64(arc, "aid");
            let resolved_bvid = if !bvid.is_empty() {
                bvid
            } else if aid > 0 {
                crate::feed::av_to_bv(aid)
            } else {
                String::new()
            };
            let stat_obj = arc.get("stat").cloned().unwrap_or(Value::Null);
            let parse_stat_num = |s: &str| -> i64 {
                let t = s.trim();
                if let Some(w) = t.strip_suffix('万') {
                    (w.parse::<f64>().unwrap_or(0.0) * 10000.0) as i64
                } else if let Some(y) = t.strip_suffix('亿') {
                    (y.parse::<f64>().unwrap_or(0.0) * 100_000_000.0) as i64
                } else {
                    t.parse::<i64>().unwrap_or(0)
                }
            };
            let view_count = val_i64(&stat_obj, "play")
                .max(parse_stat_num(&val_str(&stat_obj, "play")));
            let danmaku_count = val_i64(&stat_obj, "danmaku")
                .max(parse_stat_num(&val_str(&stat_obj, "danmaku")));
            video = Some(VideoItem {
                bvid: resolved_bvid,
                aid,
                title: val_str(arc, "title"),
                cover: norm_url(&val_str(arc, "cover")),
                author_name: val_str(&author, "name"),
                author_mid: val_i64(&author, "mid"),
                author_face: norm_url(&val_str(&author, "face")),
                duration_sec: crate::client::parse_duration_str(&val_str(arc, "duration_text")),
                view_count,
                danmaku_count,
                ..Default::default()
            });
            if extra_desc.is_empty() {
                extra_desc = val_str(arc, "desc");
            }
        }
        if let Some(pgc) = major.get("pgc") {
            let t = val_str(pgc, "title");
            let cov = norm_url(&val_str(pgc, "cover"));
            if !cov.is_empty() && images.is_empty() {
                images.push(cov);
            }
            if !t.is_empty() && extra_title.is_empty() {
                extra_title = t;
            }
            let u = norm_url(&val_str(pgc, "jump_url"));
            if !u.is_empty() && extra_url.is_empty() {
                extra_url = u;
            }
        }
        if let Some(art) = major.get("article") {
            let t = val_str(art, "title");
            let d = val_str(art, "desc");
            let u = norm_url(&val_str(art, "jump_url"));
            if !t.is_empty() && extra_title.is_empty() {
                extra_title = format!("专栏 · {}", t);
            }
            if !d.is_empty() && extra_desc.is_empty() {
                extra_desc = d;
            }
            if !u.is_empty() && extra_url.is_empty() {
                extra_url = u;
            }
            if let Some(covs) = art.get("covers").and_then(|x| x.as_array()) {
                for c in covs {
                    if let Some(s) = c.as_str() {
                        let nu = norm_url(s);
                        if !nu.is_empty() {
                            images.push(nu);
                        }
                    }
                }
            }
        }
        if let Some(common) = major.get("common").or_else(|| major.get("medialist")) {
            let t = val_str(common, "title");
            let d = val_str(common, "desc");
            let u = norm_url(&val_str(common, "jump_url"));
            let cov = norm_url(&val_str(common, "cover"));
            if !t.is_empty() && extra_title.is_empty() {
                extra_title = t;
            }
            if !d.is_empty() && extra_desc.is_empty() {
                extra_desc = d;
            }
            if !u.is_empty() && extra_url.is_empty() {
                extra_url = u;
            }
            if !cov.is_empty() && images.is_empty() {
                images.push(cov);
            }
        }
        if let Some(live) = major.get("live_rcmd") {
            let content = val_str(live, "content");
            if let Ok(lv) = serde_json::from_str::<Value>(&content) {
                if let Some(info) = lv.get("live_play_info") {
                    live_room_id = Some(val_i64(info, "room_id"));
                    live_title = Some(val_str(info, "title"));
                    let cov = norm_url(&val_str(info, "cover"));
                    if !cov.is_empty() && images.is_empty() {
                        images.push(cov);
                    }
                }
            }
        } else if let Some(live) = major.get("live") {
            let rid = val_i64(live, "id");
            if rid > 0 {
                live_room_id = Some(rid);
                live_title = Some(val_str(live, "title"));
            }
            let cov = norm_url(&val_str(live, "cover"));
            if !cov.is_empty() && images.is_empty() {
                images.push(cov);
            }
        }
    }

    if let Some(additional) = dyn_mod.get("additional") {
        if let Some(vote) = additional.get("vote") {
            let desc = val_str(vote, "desc");
            if !desc.is_empty() && extra_title.is_empty() {
                extra_title = format!("投票 · {}", desc);
            }
        } else if let Some(common) = additional.get("common") {
            let t = val_str(common, "title");
            let d = val_str(common, "desc1");
            let u = norm_url(&val_str(common, "jump_url"));
            if !t.is_empty() && extra_title.is_empty() {
                extra_title = t;
            }
            if !d.is_empty() && extra_desc.is_empty() {
                extra_desc = d;
            }
            if !u.is_empty() && extra_url.is_empty() {
                extra_url = u;
            }
        }
    }

    let orig = v
        .get("orig")
        .filter(|o| o.is_object())
        .map(|o| Box::new(parse_dynamic_item(o)));

    DynamicItem {
        id_str: val_str(v, "id_str"),
        dyn_type: val_str(v, "type"),
        comment_id_str: val_str(&basic, "comment_id_str"),
        comment_type: val_i64(&basic, "comment_type") as i32,
        author_mid: val_i64(&author, "mid"),
        author_name: val_str(&author, "name"),
        author_face: norm_url(&val_str(&author, "face")),
        pub_time: val_str(&author, "pub_time"),
        pub_action: val_str(&author, "pub_action"),
        pub_ts: val_i64(&author, "pub_ts"),
        text,
        images,
        video,
        live_room_id,
        live_title,
        extra_title,
        extra_desc,
        extra_url,
        like_count: stat.get("like").map(|x| val_i64(x, "count")).unwrap_or(0),
        comment_count: stat.get("comment").map(|x| val_i64(x, "count")).unwrap_or(0),
        forward_count: stat.get("forward").map(|x| val_i64(x, "count")).unwrap_or(0),
        is_liked: stat
            .get("like")
            .and_then(|x| x.get("status"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false),
        orig,
    }
}

impl BiliClient {
    // --- Dynamic ---
    pub async fn get_dynamic_feed(&self, offset: Option<&str>, host_mid: Option<i64>) -> Result<DynamicPage> {
        let mut params = vec![
            ("platform".into(), "web".into()),
            ("features".into(), "itemOpusStyle,listOnlyfans,opusBigCover,onlyfansVote".into()),
        ];
        let endpoint = if let Some(mid) = host_mid {
            params.push(("host_mid".into(), mid.to_string()));
            params.push(("web_location".into(), "333.1387".into()));
            "https://api.bilibili.com/x/polymer/web-dynamic/v1/feed/space"
        } else {
            params.push(("type".into(), "all".into()));
            params.push(("web_location".into(), "333.1365".into()));
            "https://api.bilibili.com/x/polymer/web-dynamic/v1/feed/all"
        };
        if let Some(off) = offset.filter(|s| !s.is_empty()) {
            params.push(("offset".into(), off.to_string()));
        }

        let data = self
            .get_json(endpoint, &params, true, true, "https://t.bilibili.com/", "data")
            .await?;

        let has_more = data.get("has_more").and_then(|x| x.as_bool()).unwrap_or(false);
        let next_offset = val_str(&data, "offset");
        let items = data
            .get("items")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|item| {
                        // Filter unfollowed recommendations on main feed
                        if host_mid.is_some() {
                            return true;
                        }
                        item.get("modules")
                            .and_then(|m| m.get("module_author"))
                            .and_then(|a| a.get("following"))
                            .and_then(|f| f.as_bool())
                            .unwrap_or(true)
                    })
                    .map(parse_dynamic_item)
                    .collect()
            })
            .unwrap_or_default();

        Ok(DynamicPage {
            has_more,
            offset: next_offset,
            items,
        })
    }

    pub async fn get_dynamic_portal(&self) -> Result<Vec<DynamicPortalUp>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/polymer/web-dynamic/v1/portal",
                &[],
                false,
                true,
                "https://t.bilibili.com/",
                "data",
            )
            .await?;
        let list = data
            .get("up_list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .map(|u| DynamicPortalUp {
                mid: val_i64(u, "mid"),
                uname: val_str(u, "uname"),
                face: norm_url(&val_str(u, "face")),
                has_update: u.get("has_update").and_then(|x| x.as_bool()).unwrap_or(false),
            })
            .collect())
    }

    pub async fn thumb_dynamic(&self, dyn_id: &str, like: bool) -> Result<()> {
        let url = format!(
            "https://api.bilibili.com/x/dynamic/feed/dyn/thumb?csrf={}",
            urlencoding::encode(&self.csrf())
        );
        self.post_json(
            &url,
            &serde_json::json!({ "dyn_id_str": dyn_id, "up": if like { 1 } else { 2 } }),
            "https://t.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    // --- User Space & Relations ---
    /// Lightweight UP avatar resolver for feeds (such as App recommend) that omit `owner.face`.
    pub async fn get_user_face(&self, mid: i64) -> Result<String> {
        if mid <= 0 {
            return Ok(String::new());
        }
        let referer = format!("https://space.bilibili.com/{}/", mid);
        let d = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/card",
                &[("mid".into(), mid.to_string())],
                false,
                true,
                &referer,
                "data",
            )
            .await?;
        let face = d
            .get("card")
            .map(|c| norm_url(&val_str(c, "face")))
            .unwrap_or_default();
        Ok(face)
    }

    pub async fn get_user_space_info(&self, mid: i64) -> Result<UserCard> {
        let referer = format!("https://space.bilibili.com/{}/", mid);
        let info = self
            .get_json(
                "https://api.bilibili.com/x/space/wbi/acc/info",
                &[("mid".into(), mid.to_string())],
                true,
                true,
                &referer,
                "data",
            )
            .await;

        let mut card = match info {
            Ok(d) => UserCard {
                mid,
                uname: val_str(&d, "name"),
                face: norm_url(&val_str(&d, "face")),
                sign: val_str(&d, "sign"),
                level: val_i64(&d, "level") as i32,
                vip_label: d
                    .get("vip")
                    .and_then(|v| v.get("label"))
                    .map(|l| val_str(l, "text"))
                    .unwrap_or_default(),
                is_followed: d.get("is_followed").and_then(|x| x.as_bool()).unwrap_or(false),
                top_photo: norm_url(&val_str(&d, "top_photo")),
                ..Default::default()
            },
            Err(_) => {
                let d = self
                    .get_json(
                        "https://api.bilibili.com/x/web-interface/card",
                        &[("mid".into(), mid.to_string())],
                        false,
                        true,
                        &referer,
                        "data",
                    )
                    .await?;
                let c = d.get("card").cloned().unwrap_or(Value::Null);
                UserCard {
                    mid,
                    uname: val_str(&c, "name"),
                    face: norm_url(&val_str(&c, "face")),
                    sign: val_str(&c, "sign"),
                    level: c
                        .get("level_info")
                        .map(|l| val_i64(l, "current_level") as i32)
                        .unwrap_or(0),
                    fans: val_i64(&c, "fans"),
                    following: val_i64(&c, "attention"),
                    videos: val_i64(&d, "archive_count"),
                    is_followed: d.get("following").and_then(|x| x.as_bool()).unwrap_or(false),
                    top_photo: d
                        .get("space")
                        .and_then(|s| s.get("l_img").or_else(|| s.get("s_img")))
                        .and_then(|v| v.as_str())
                        .map(norm_url)
                        .unwrap_or_default(),
                    ..Default::default()
                }
            }
        };

        if let Ok(stat) = self
            .get_json(
                "https://api.bilibili.com/x/relation/stat",
                &[("vmid".into(), mid.to_string())],
                false,
                true,
                &referer,
                "data",
            )
            .await
        {
            card.following = val_i64(&stat, "following");
            card.fans = val_i64(&stat, "follower");
        }
        Ok(card)
    }

    pub async fn get_space_videos(
        &self,
        mid: i64,
        page: i32,
        keyword: &str,
        order: &str,
    ) -> Result<(Vec<VideoItem>, i64)> {
        let referer = format!("https://space.bilibili.com/{}/video", mid);
        let data = self
            .get_json(
                "https://api.bilibili.com/x/space/wbi/arc/search",
                &[
                    ("mid".into(), mid.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "30".into()),
                    ("keyword".into(), keyword.to_string()),
                    ("order".into(), order.to_string()),
                    ("platform".into(), "web".into()),
                    ("web_location".into(), "1550101".into()),
                ],
                true,
                true,
                &referer,
                "data",
            )
            .await?;

        let total = data.get("page").map(|p| val_i64(p, "count")).unwrap_or(0);
        let vlist = data
            .get("list")
            .and_then(|l| l.get("vlist"))
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok((vlist.iter().map(parse_video_item).collect(), total))
    }

    pub async fn get_space_collections(&self, mid: i64, page: i32) -> Result<Vec<SpaceCollectionItem>> {
        let referer = format!("https://space.bilibili.com/{}/channel/collectiondetail", mid);
        let data = self
            .get_json(
                "https://api.bilibili.com/x/polymer/web-space/seasons_series_list",
                &[
                    ("mid".into(), mid.to_string()),
                    ("page_num".into(), page.max(1).to_string()),
                    ("page_size".into(), "20".into()),
                    ("web_location".into(), "333.1387".into()),
                ],
                false,
                true,
                &referer,
                "data",
            )
            .await?;
        let lists = data.get("items_lists").cloned().unwrap_or(Value::Null);
        let mut out = Vec::new();
        if let Some(seasons) = lists.get("seasons_list").and_then(|x| x.as_array()) {
            for s in seasons {
                if let Some(m) = s.get("meta") {
                    out.push(SpaceCollectionItem {
                        id: val_i64(m, "season_id"),
                        mid,
                        is_season: true,
                        title: val_str(m, "name"),
                        cover: norm_url(&val_str(m, "cover")),
                        intro: val_str(m, "description"),
                        total: val_i64(m, "total"),
                    });
                }
            }
        }
        if let Some(series) = lists.get("series_list").and_then(|x| x.as_array()) {
            for s in series {
                if let Some(m) = s.get("meta") {
                    out.push(SpaceCollectionItem {
                        id: val_i64(m, "series_id"),
                        mid,
                        is_season: false,
                        title: val_str(m, "name"),
                        cover: norm_url(&val_str(m, "cover")),
                        intro: val_str(m, "description"),
                        total: val_i64(m, "total"),
                    });
                }
            }
        }
        Ok(out)
    }

    pub async fn get_collection_archives(
        &self,
        mid: i64,
        collection_id: i64,
        is_season: bool,
        page: i32,
    ) -> Result<(Vec<VideoItem>, i64)> {
        let referer = format!("https://space.bilibili.com/{}/", mid);
        let (url, params) = if is_season {
            (
                "https://api.bilibili.com/x/polymer/web-space/seasons_archives_list",
                vec![
                    ("mid".into(), mid.to_string()),
                    ("season_id".into(), collection_id.to_string()),
                    ("sort_reverse".into(), "false".into()),
                    ("page_num".into(), page.max(1).to_string()),
                    ("page_size".into(), "30".into()),
                ],
            )
        } else {
            (
                "https://api.bilibili.com/x/series/archives",
                vec![
                    ("mid".into(), mid.to_string()),
                    ("series_id".into(), collection_id.to_string()),
                    ("only_unum".into(), "1".into()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "30".into()),
                ],
            )
        };
        let data = self
            .get_json(url, &params, false, true, &referer, "data")
            .await?;
        let total = data.get("page").map(|p| val_i64(p, "total")).unwrap_or(0);
        let archives = data
            .get("archives")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok((archives.iter().map(parse_video_item).collect(), total))
    }

    pub async fn get_followings(&self, vmid: i64, page: i32, keyword: &str) -> Result<(Vec<UserCard>, i64)> {
        let (url, mut params) = if keyword.is_empty() {
            (
                "https://api.bilibili.com/x/relation/followings",
                vec![
                    ("vmid".into(), vmid.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "50".into()),
                    ("order".into(), "desc".into()),
                ],
            )
        } else {
            (
                "https://api.bilibili.com/x/relation/followings/search",
                vec![
                    ("vmid".into(), vmid.to_string()),
                    ("name".into(), keyword.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "50".into()),
                ],
            )
        };
        let data = self
            .get_json(url, &params, false, true, "https://www.bilibili.com/", "data")
            .await?;
        let _ = &mut params;
        let total = val_i64(&data, "total");
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|u| UserCard {
                mid: val_i64(u, "mid"),
                uname: val_str(u, "uname"),
                face: norm_url(&val_str(u, "face")),
                sign: val_str(u, "sign"),
                is_followed: true,
                ..Default::default()
            })
            .collect();
        Ok((items, total))
    }

    pub async fn get_followers(&self, vmid: i64, page: i32) -> Result<(Vec<UserCard>, i64)> {
        let referer = format!("https://space.bilibili.com/{}/fans", vmid);
        let data = self
            .get_json(
                "https://api.bilibili.com/x/relation/followers",
                &[
                    ("vmid".into(), vmid.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "20".into()),
                    ("order".into(), "desc".into()),
                ],
                false,
                true,
                &referer,
                "data",
            )
            .await?;
        let total = val_i64(&data, "total");
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|u| UserCard {
                mid: val_i64(u, "mid"),
                uname: val_str(u, "uname"),
                face: norm_url(&val_str(u, "face")),
                sign: val_str(u, "sign"),
                ..Default::default()
            })
            .collect();
        Ok((items, total))
    }

    pub async fn get_blacklist(&self) -> Result<Vec<(i64, String)>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/relation/blacks",
                &[("pn".into(), "1".into()), ("ps".into(), "50".into())],
                true,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .map(|u| {
                let name = {
                    let n = val_str(u, "uname");
                    if !n.is_empty() { n } else { val_str(u, "name") }
                };
                (val_i64(u, "mid"), name)
            })
            .collect())
    }

    // --- Messages & MsgFeed ---
    pub async fn get_unread_summary(&self) -> Result<UnreadSummary> {
        let mut s = UnreadSummary::default();
        if !self.is_logged_in() {
            return Ok(s);
        }
        if let Ok(d) = self
            .get_json(
                "https://api.bilibili.com/x/msgfeed/unread",
                &[("build".into(), "0".into()), ("mobi_app".into(), "web".into())],
                false,
                true,
                "https://message.bilibili.com/",
                "data",
            )
            .await
        {
            s.reply = val_i64(&d, "reply");
            s.at = val_i64(&d, "at");
            s.like = val_i64(&d, "recv_like").max(val_i64(&d, "like"));
        }
        if let Ok(d) = self
            .get_json(
                "https://api.vc.bilibili.com/session_svr/v1/session_svr/single_unread",
                &[
                    ("unread_type".into(), "0".into()),
                    ("show_unfollow_list".into(), "0".into()),
                    ("show_dustbin".into(), "0".into()),
                    ("build".into(), "0".into()),
                    ("mobi_app".into(), "web".into()),
                ],
                false,
                true,
                "https://message.bilibili.com/",
                "data",
            )
            .await
        {
            s.im_follow = val_i64(&d, "follow_unread");
            s.im_unfollow = val_i64(&d, "unfollow_unread");
        }
        Ok(s)
    }

    pub async fn get_im_sessions(&self) -> Result<Vec<ImSession>> {
        let data = self
            .get_json(
                "https://api.vc.bilibili.com/session_svr/v1/session_svr/get_sessions",
                &[
                    ("session_type".into(), "1".into()),
                    ("sort_rule".into(), "2".into()),
                    ("size".into(), "50".into()),
                    ("build".into(), "0".into()),
                    ("mobi_app".into(), "web".into()),
                ],
                false,
                true,
                "https://message.bilibili.com/",
                "data",
            )
            .await?;
        let list = data
            .get("session_list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();

        let mut sessions: Vec<ImSession> = list
            .iter()
            .map(|s| {
                let last_preview = s
                    .get("last_msg")
                    .map(|m| {
                        let raw = val_str(m, "content");
                        serde_json::from_str::<Value>(&raw)
                            .ok()
                            .map(|v| val_str(&v, "content"))
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(|| "[消息]".to_string())
                    })
                    .unwrap_or_default();
                ImSession {
                    talker_id: val_i64(s, "talker_id"),
                    talker_name: format!("UID {}", val_i64(s, "talker_id")),
                    talker_face: String::new(),
                    unread_count: val_i64(s, "unread_count"),
                    ack_seqno: val_i64(s, "ack_seqno"),
                    max_seqno: val_i64(s, "max_seqno"),
                    at_time: val_i64(s, "at_time"),
                    last_msg_preview: last_preview,
                }
            })
            .collect();

        // Hydrate user names/avatars via user/cards
        let uids: Vec<String> = sessions.iter().take(50).map(|s| s.talker_id.to_string()).collect();
        if !uids.is_empty() {
            if let Ok(cards) = self
                .get_json(
                    "https://api.vc.bilibili.com/account/v1/user/cards",
                    &[("uids".into(), uids.join(","))],
                    false,
                    true,
                    "https://message.bilibili.com/",
                    "data",
                )
                .await
            {
                if let Some(arr) = cards.as_array() {
                    let mut map = std::collections::HashMap::new();
                    for u in arr {
                        map.insert(
                            val_i64(u, "mid"),
                            (val_str(u, "name"), norm_url(&val_str(u, "face"))),
                        );
                    }
                    for s in &mut sessions {
                        if let Some((n, f)) = map.get(&s.talker_id) {
                            s.talker_name = n.clone();
                            s.talker_face = f.clone();
                        }
                    }
                }
            }
        }
        Ok(sessions)
    }

    pub async fn fetch_im_messages(&self, talker_id: i64, end_seqno: Option<i64>) -> Result<Vec<ImMessage>> {
        let mut params = vec![
            ("sender_device_id".into(), "1".into()),
            ("talker_id".into(), talker_id.to_string()),
            ("session_type".into(), "1".into()),
            ("size".into(), "30".into()),
            ("build".into(), "0".into()),
            ("mobi_app".into(), "web".into()),
        ];
        if let Some(seq) = end_seqno {
            params.push(("end_seqno".into(), seq.to_string()));
        }
        let data = self
            .get_json(
                "https://api.vc.bilibili.com/svr_sync/v1/svr_sync/fetch_session_msgs",
                &params,
                false,
                true,
                "https://message.bilibili.com/",
                "data",
            )
            .await?;
        let msgs = data
            .get("messages")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let mut out: Vec<ImMessage> = msgs
            .iter()
            .map(|m| {
                let msg_type = val_i64(m, "msg_type") as i32;
                let status = val_i64(m, "msg_status");
                let raw = val_str(m, "content");
                let parsed = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
                let content_text = {
                    let c = val_str(&parsed, "content");
                    if !c.is_empty() {
                        c
                    } else {
                        let t = val_str(&parsed, "text");
                        if !t.is_empty() { t } else { val_str(&parsed, "summary") }
                    }
                };
                let image_url = if msg_type == 2 {
                    let u = norm_url(&val_str(&parsed, "url"));
                    if u.is_empty() { None } else { Some(u) }
                } else {
                    None
                };
                let share_title = val_str(&parsed, "title");
                let share_thumb = ["thumb", "cover", "pic", "image_url"]
                    .iter()
                    .map(|k| norm_url(&val_str(&parsed, k)))
                    .find(|s| !s.is_empty());
                let share_bvid = {
                    let b = val_str(&parsed, "bvid");
                    if !b.is_empty() {
                        Some(b)
                    } else {
                        let aid = val_i64(&parsed, "id");
                        let src = val_i64(&parsed, "source");
                        // msg_type == 7 is video/archive share where `id` is aid
                        if (msg_type == 7 || src == 5) && aid > 0 {
                            Some(crate::feed::av_to_bv(aid))
                        } else {
                            None
                        }
                    }
                };
                let share_url = ["url", "jump_uri", "uri"]
                    .iter()
                    .map(|k| val_str(&parsed, k))
                    .find(|s| !s.is_empty() && msg_type != 2);
                ImMessage {
                    sender_uid: val_i64(m, "sender_uid"),
                    msg_type,
                    timestamp: val_i64(m, "timestamp"),
                    content_text,
                    image_url,
                    share_title,
                    share_thumb,
                    share_bvid,
                    share_url,
                    msg_seqno: val_i64(m, "msg_seqno"),
                    is_recalled: status == 1 || status == 2,
                }
            })
            .collect();
        out.reverse();
        Ok(out)
    }

    pub async fn send_im_text(&self, receiver_id: i64, text: &str) -> Result<()> {
        let content = serde_json::json!({ "content": text }).to_string();
        let dev_id = uuid::Uuid::new_v4().to_string().to_uppercase();
        let ts = chrono::Utc::now().timestamp().to_string();
        let csrf = self.csrf();
        self.post_form(
            "https://api.vc.bilibili.com/web_im/v1/web_im/send_msg",
            &[
                ("msg[sender_uid]".into(), self.uid().to_string()),
                ("msg[receiver_id]".into(), receiver_id.to_string()),
                ("msg[receiver_type]".into(), "1".into()),
                ("msg[msg_type]".into(), "1".into()),
                ("msg[msg_status]".into(), "0".into()),
                ("msg[content]".into(), content),
                ("msg[timestamp]".into(), ts),
                ("msg[dev_id]".into(), dev_id),
                ("msg[new_face_version]".into(), "1".into()),
                ("csrf_token".into(), csrf.clone()),
                ("csrf".into(), csrf),
                ("build".into(), "0".into()),
                ("mobi_app".into(), "web".into()),
            ],
            "https://message.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn ack_im_session(&self, talker_id: i64, ack_seqno: i64) -> Result<()> {
        let _ = self
            .post_form(
                "https://api.vc.bilibili.com/session_svr/v1/session_svr/update_ack",
                &[
                    ("talker_id".into(), talker_id.to_string()),
                    ("session_type".into(), "1".into()),
                    ("ack_seqno".into(), ack_seqno.to_string()),
                    ("build".into(), "0".into()),
                    ("mobi_app".into(), "web".into()),
                    ("csrf".into(), self.csrf()),
                ],
                "https://message.bilibili.com/",
            )
            .await;
        Ok(())
    }

    pub async fn get_msg_feed(&self, kind: &str) -> Result<Vec<MsgFeedItem>> {
        let url = format!("https://api.bilibili.com/x/msgfeed/{}", kind);
        let data = self
            .get_json(
                &url,
                &[
                    ("build".into(), "0".into()),
                    ("mobi_app".into(), "web".into()),
                    ("platform".into(), "web".into()),
                    ("web_location".into(), "333.999".into()),
                ],
                false,
                true,
                "https://message.bilibili.com/",
                "data",
            )
            .await?;

        let mut raw_items = Vec::new();
        if kind == "like" {
            if let Some(latest) = data
                .get("latest")
                .and_then(|l| l.get("items"))
                .and_then(|x| x.as_array())
            {
                raw_items.extend(latest.iter().cloned());
            }
            if let Some(total) = data
                .get("total")
                .and_then(|l| l.get("items"))
                .and_then(|x| x.as_array())
            {
                raw_items.extend(total.iter().cloned());
            }
        } else if let Some(arr) = data.get("items").and_then(|x| x.as_array()) {
            raw_items.extend(arr.iter().cloned());
        }

        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for it in &raw_items {
            let id = val_i64(it, "id");
            if id > 0 && !seen.insert(id) {
                continue;
            }
            let user = it
                .get("user")
                .or_else(|| it.get("users").and_then(|u| u.as_array()).and_then(|a| a.first()))
                .cloned()
                .unwrap_or(Value::Null);
            let item_obj = it.get("item").cloned().unwrap_or(Value::Null);
            let counts = it
                .get("users")
                .and_then(|u| u.as_array())
                .map(|a| a.len() as i64)
                .unwrap_or(1);
            let img_raw = norm_url(&val_str(&item_obj, "image"));
            let image_url = if img_raw.is_empty() { None } else { Some(img_raw) };
            out.push(MsgFeedItem {
                id,
                user_mid: val_i64(&user, "mid"),
                user_name: val_str(&user, "nickname"),
                user_face: norm_url(&val_str(&user, "avatar")),
                title: val_str(&item_obj, "title"),
                content: val_str(&item_obj, "source_content"),
                target_uri: val_str(&item_obj, "uri"),
                image_url,
                subject_id: val_i64(&item_obj, "subject_id"),
                source_id: val_i64(&item_obj, "source_id"),
                root_id: val_i64(&item_obj, "root_id"),
                business_id: val_i64(&item_obj, "business_id") as i32,
                is_liked: val_i64(it, "like_state") == 1,
                time: val_i64(it, "reply_time")
                    .max(val_i64(it, "at_time"))
                    .max(val_i64(it, "like_time")),
                counts,
            });
        }
        Ok(out)
    }
}
