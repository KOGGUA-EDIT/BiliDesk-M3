use serde_json::Value;

use crate::client::{norm_url, val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::feed::parse_video_item;
use crate::models::{
    CommentItem, CommentPage, CommentPicture, EmoteItem, EmotePackage, FavFolder, LiveRoomItem,
    VideoItem,
};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UploadedCommentImage {
    pub img_src: String,
    pub img_width: u32,
    pub img_height: u32,
    pub img_size: f64,
}

pub(crate) fn parse_comment_item(v: &Value, up_mid: i64, is_top: bool) -> CommentItem {
    let member = v.get("member").cloned().unwrap_or(Value::Null);
    let content = v.get("content").cloned().unwrap_or(Value::Null);
    let mid = val_i64(&member, "mid").max(val_i64(v, "mid"));
    let action = val_i64(v, "action");
    let up_liked = v
        .get("up_action")
        .and_then(|u| u.get("like"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let location = v
        .get("reply_control")
        .map(|r| val_str(r, "location"))
        .unwrap_or_default();

    let pictures = content
        .get("pictures")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .map(|p| CommentPicture {
                    url: norm_url(&val_str(p, "img_src")),
                    width: val_i64(p, "img_width") as i32,
                    height: val_i64(p, "img_height") as i32,
                })
                .collect()
        })
        .unwrap_or_default();

    let mut emotes = std::collections::HashMap::new();
    if let Some(em_obj) = content.get("emote").and_then(|x| x.as_object()) {
        for (k, ev) in em_obj {
            let url = norm_url(&val_str(ev, "url"));
            if url.is_empty() {
                continue;
            }
            let text = {
                let t = val_str(ev, "text");
                if t.is_empty() { k.clone() } else { t }
            };
            let size = ev
                .get("meta")
                .map(|m| val_i64(m, "size") as i32)
                .filter(|&s| s > 0)
                .or_else(|| {
                    let s = val_i64(ev, "size") as i32;
                    if s > 0 { Some(s) } else { None }
                })
                .unwrap_or(1);
            emotes.insert(
                k.clone(),
                EmoteItem {
                    text: text.clone(),
                    url: url.clone(),
                    size,
                },
            );
            if text != *k {
                emotes.entry(text.clone()).or_insert(EmoteItem { text, url, size });
            }
        }
    }

    let sub_replies = v
        .get("replies")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .map(|r| parse_comment_item(r, up_mid, false))
                .collect()
        })
        .unwrap_or_default();

    CommentItem {
        rpid: val_i64(v, "rpid"),
        root: val_i64(v, "root"),
        parent: val_i64(v, "parent"),
        mid,
        uname: val_str(&member, "uname"),
        avatar: norm_url(&val_str(&member, "avatar")),
        level: member
            .get("level_info")
            .map(|l| val_i64(l, "current_level") as i32)
            .unwrap_or(0),
        message: val_str(&content, "message"),
        like_count: val_i64(v, "like"),
        is_liked: action == 1,
        is_disliked: action == 2,
        up_liked,
        is_top,
        is_up: up_mid > 0 && mid == up_mid,
        location,
        ctime: val_i64(v, "ctime"),
        rcount: val_i64(v, "rcount"),
        pictures,
        emotes,
        sub_replies,
    }
}

impl BiliClient {
    // --- Like / Coin / Triple / Follow ---
    pub async fn has_liked_video(&self, aid: i64) -> Result<bool> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/archive/has/like",
                &[("aid".into(), aid.to_string())],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        Ok(data.as_i64().unwrap_or(0) == 1)
    }

    pub async fn get_video_user_coins(&self, aid: i64) -> Result<i32> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/archive/coins",
                &[("aid".into(), aid.to_string())],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        Ok(val_i64(&data, "multiply") as i32)
    }

    pub async fn set_video_like(&self, bvid: &str, like: bool) -> Result<()> {
        let referer = format!("https://www.bilibili.com/video/{}", bvid);
        self.post_form(
            "https://api.bilibili.com/x/web-interface/archive/like",
            &[
                ("bvid".into(), bvid.to_string()),
                ("like".into(), if like { "1" } else { "2" }.into()),
                ("csrf".into(), self.csrf()),
            ],
            &referer,
        )
        .await?;
        Ok(())
    }

    pub async fn add_video_coin(&self, bvid: &str, aid: i64, multiply: i32, also_like: bool) -> Result<()> {
        let referer = format!("https://www.bilibili.com/video/{}", bvid);
        self.post_form(
            "https://api.bilibili.com/x/web-interface/coin/add",
            &[
                ("aid".into(), aid.to_string()),
                ("multiply".into(), multiply.clamp(1, 2).to_string()),
                ("select_like".into(), if also_like { "1" } else { "0" }.into()),
                ("csrf".into(), self.csrf()),
            ],
            &referer,
        )
        .await?;
        Ok(())
    }

    /// One-click Triple (Like + 2 Coins + Fav default folder).
    pub async fn triple_video(&self, bvid: &str, aid: i64) -> Result<()> {
        let _ = self.set_video_like(bvid, true).await;
        let _ = self.add_video_coin(bvid, aid, 2, true).await;
        if let Ok(folders) = self.get_created_fav_folders(self.uid(), Some(aid)).await {
            if let Some(default_folder) = folders.first() {
                let _ = self
                    .deal_fav_resource(aid, &[default_folder.id], &[])
                    .await;
            }
        }
        Ok(())
    }

    pub async fn is_following_user(&self, mid: i64) -> Result<bool> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/relation",
                &[("fid".into(), mid.to_string())],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let attr = val_i64(&data, "attribute");
        Ok(matches!(attr, 2 | 3 | 6))
    }

    pub async fn set_follow_user(&self, mid: i64, follow: bool) -> Result<()> {
        let referer = format!("https://space.bilibili.com/{}", mid);
        self.post_form(
            "https://api.bilibili.com/x/relation/modify",
            &[
                ("fid".into(), mid.to_string()),
                ("act".into(), if follow { "1" } else { "2" }.into()),
                ("re_src".into(), "11".into()),
                ("csrf".into(), self.csrf()),
            ],
            &referer,
        )
        .await?;
        Ok(())
    }

    /// Subscribe (`fav == true`) or unsubscribe (`fav == false`) a UGC video collection (合集).
    pub async fn toggle_ugc_season_fav(&self, season_id: i64, fav: bool) -> Result<()> {
        let url = if fav {
            "https://api.bilibili.com/x/v3/fav/season/fav"
        } else {
            "https://api.bilibili.com/x/v3/fav/season/unfav"
        };
        let res = self
            .post_form(
                url,
                &[
                    ("season_id".into(), season_id.to_string()),
                    ("csrf".into(), self.csrf()),
                ],
                "https://www.bilibili.com/",
            )
            .await;
        match res {
            Ok(_) => Ok(()),
            // 11201 = already subscribed, 11202 = already unsubscribed
            Err(crate::error::BiliError::Api { code, .. })
                if (fav && code == 11201) || (!fav && code == 11202) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    // --- Favorites ---
    pub async fn get_created_fav_folders(&self, up_mid: i64, rid: Option<i64>) -> Result<Vec<FavFolder>> {
        let mut params = vec![
            ("up_mid".into(), up_mid.to_string()),
            ("web_location".into(), "333.1387".into()),
        ];
        let endpoint = if let Some(aid) = rid {
            params.push(("type".into(), "2".into()));
            params.push(("rid".into(), aid.to_string()));
            "https://api.bilibili.com/x/v3/fav/folder/created/list-all"
        } else {
            params.push(("pn".into(), "1".into()));
            params.push(("ps".into(), "50".into()));
            "https://api.bilibili.com/x/v3/fav/folder/created/list"
        };
        let data = self
            .get_json(endpoint, &params, true, true, "https://www.bilibili.com/", "data")
            .await?;
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .map(|f| {
                let attr = val_i64(f, "attr");
                FavFolder {
                    id: val_i64(f, "id"),
                    mid: val_i64(f, "mid"),
                    title: val_str(f, "title"),
                    cover: norm_url(&val_str(f, "cover")),
                    media_count: val_i64(f, "media_count"),
                    is_private: (attr & 2) != 0,
                    is_favored: val_i64(f, "fav_state") == 1,
                    folder_type: 11,
                }
            })
            .collect())
    }

    pub async fn get_collected_folders(&self, up_mid: i64, page: i32) -> Result<(Vec<FavFolder>, bool)> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/v3/fav/folder/collected/list",
                &[
                    ("up_mid".into(), up_mid.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "20".into()),
                    ("platform".into(), "web".into()),
                ],
                true,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let has_more = data.get("has_more").and_then(|x| x.as_bool()).unwrap_or(false);
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|f| FavFolder {
                id: val_i64(f, "id"),
                mid: val_i64(f, "mid"),
                title: val_str(f, "title"),
                cover: norm_url(&val_str(f, "cover")),
                media_count: val_i64(f, "media_count"),
                is_private: false,
                is_favored: true,
                folder_type: val_i64(f, "type") as i32,
            })
            .collect();
        Ok((items, has_more))
    }

    pub async fn get_fav_folder_videos(
        &self,
        media_id: i64,
        page: i32,
        keyword: &str,
    ) -> Result<(Vec<VideoItem>, i64, bool)> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/v3/fav/resource/list",
                &[
                    ("media_id".into(), media_id.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "20".into()),
                    ("keyword".into(), keyword.to_string()),
                    ("order".into(), "mtime".into()),
                    ("type".into(), "0".into()),
                    ("tid".into(), "0".into()),
                    ("platform".into(), "web".into()),
                    ("web_location".into(), "333.1387".into()),
                ],
                true,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let has_more = data.get("has_more").and_then(|x| x.as_bool()).unwrap_or(false);
        let total = data
            .get("info")
            .map(|i| val_i64(i, "media_count"))
            .unwrap_or(0);
        let medias = data
            .get("medias")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = medias
            .iter()
            .map(|m| {
                let upper = m.get("upper").cloned().unwrap_or(Value::Null);
                let cnt = m.get("cnt_info").cloned().unwrap_or(Value::Null);
                VideoItem {
                    bvid: val_str(m, "bvid"),
                    aid: val_i64(m, "id"),
                    title: val_str(m, "title"),
                    cover: norm_url(&val_str(m, "cover")),
                    author_name: val_str(&upper, "name"),
                    author_mid: val_i64(&upper, "mid"),
                    duration_sec: val_i64(m, "duration"),
                    view_count: val_i64(&cnt, "play"),
                    danmaku_count: val_i64(&cnt, "danmaku"),
                    pubdate: val_i64(m, "pubtime"),
                    ..Default::default()
                }
            })
            .collect();
        Ok((items, total, has_more))
    }

    pub async fn create_fav_folder(&self, title: &str, is_private: bool) -> Result<FavFolder> {
        let data = self
            .post_form(
                "https://api.bilibili.com/x/v3/fav/folder/add",
                &[
                    ("title".into(), title.to_string()),
                    ("intro".into(), String::new()),
                    ("privacy".into(), if is_private { "1" } else { "0" }.into()),
                    ("platform".into(), "web".into()),
                    ("web_location".into(), "333.1387".into()),
                    ("csrf".into(), self.csrf()),
                ],
                "https://www.bilibili.com/",
            )
            .await?;
        Ok(FavFolder {
            id: val_i64(&data, "id"),
            title: val_str(&data, "title"),
            media_count: val_i64(&data, "media_count"),
            cover: norm_url(&val_str(&data, "cover")),
            is_private,
            ..Default::default()
        })
    }

    pub async fn delete_fav_folder(&self, media_id: i64) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v3/fav/folder/del",
            &[
                ("media_ids".into(), media_id.to_string()),
                ("platform".into(), "web".into()),
                ("csrf".into(), self.csrf()),
            ],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn deal_fav_resource(&self, aid: i64, add_ids: &[i64], del_ids: &[i64]) -> Result<()> {
        let add_s = add_ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let del_s = del_ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let _ = self
            .post_form(
                "https://api.bilibili.com/x/v3/fav/resource/deal",
                &[
                    ("rid".into(), aid.to_string()),
                    ("type".into(), "2".into()),
                    ("platform".into(), "web".into()),
                    ("add_media_ids".into(), add_s),
                    ("del_media_ids".into(), del_s),
                    ("csrf".into(), self.csrf()),
                ],
                "https://www.bilibili.com/",
            )
            .await;
        Ok(())
    }

    pub async fn batch_del_fav_resources(&self, media_id: i64, aids: &[i64]) -> Result<()> {
        let res = aids
            .iter()
            .map(|a| format!("{}:2", a))
            .collect::<Vec<_>>()
            .join(",");
        self.post_form(
            "https://api.bilibili.com/x/v3/fav/resource/batch-del",
            &[
                ("resources".into(), res),
                ("media_id".into(), media_id.to_string()),
                ("platform".into(), "web".into()),
                ("csrf".into(), self.csrf()),
            ],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    // --- Watch Later ---
    pub async fn get_watch_later(&self) -> Result<Vec<VideoItem>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/v2/history/toview",
                &[],
                false,
                true,
                "https://www.bilibili.com/watchlater/list",
                "data",
            )
            .await?;
        let arr = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .or_else(|| data.as_array().cloned())
            .unwrap_or_default();
        Ok(arr.iter().map(parse_video_item).collect())
    }

    pub async fn add_watch_later(&self, aid: i64) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/history/toview/add",
            &[("aid".into(), aid.to_string()), ("csrf".into(), self.csrf())],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn remove_watch_later(&self, aid: i64) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/history/toview/del",
            &[("aid".into(), aid.to_string()), ("csrf".into(), self.csrf())],
            "https://www.bilibili.com/watchlater/list",
        )
        .await?;
        Ok(())
    }

    pub async fn clear_watch_later(&self) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/history/toview/clear",
            &[("csrf".into(), self.csrf())],
            "https://www.bilibili.com/watchlater/list",
        )
        .await?;
        Ok(())
    }

    // --- History ---
    pub async fn get_video_history(&self, page: i32) -> Result<Vec<VideoItem>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/v2/history",
                &[
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "30".into()),
                    ("platform".into(), "web".into()),
                ],
                true,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let arr = data.as_array().cloned().unwrap_or_default();
        Ok(arr.iter().map(parse_video_item).collect())
    }

    pub async fn get_live_history(
        &self,
        view_at: i64,
        max_id: i64,
    ) -> Result<(Vec<LiveRoomItem>, i64, i64)> {
        let mut params = vec![("type".into(), "live".into()), ("ps".into(), "20".into())];
        if view_at > 0 {
            params.push(("view_at".into(), view_at.to_string()));
        }
        if max_id > 0 {
            params.push(("max".into(), max_id.to_string()));
        }
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/history/cursor",
                &params,
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let cursor = data.get("cursor").cloned().unwrap_or(Value::Null);
        let next_view_at = val_i64(&cursor, "view_at");
        let next_max = val_i64(&cursor, "max");
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|h| {
                let hist = h.get("history").cloned().unwrap_or(Value::Null);
                LiveRoomItem {
                    room_id: val_i64(&hist, "oid"),
                    uid: val_i64(h, "author_mid"),
                    uname: val_str(h, "author_name"),
                    face: norm_url(&val_str(h, "author_face")),
                    title: val_str(h, "title"),
                    cover: norm_url(&val_str(h, "cover")),
                    live_status: val_i64(h, "live_status") as i32,
                    ..Default::default()
                }
            })
            .collect();
        Ok((items, next_view_at, next_max))
    }

    pub async fn report_history(&self, aid: i64, cid: i64, progress_sec: i64) -> Result<()> {
        if !self.is_logged_in() || aid <= 0 || cid <= 0 {
            return Ok(());
        }
        let _ = self
            .post_form(
                "https://api.bilibili.com/x/v2/history/report",
                &[
                    ("aid".into(), aid.to_string()),
                    ("cid".into(), cid.to_string()),
                    ("progress".into(), progress_sec.max(0).to_string()),
                    ("type".into(), "3".into()),
                    ("csrf".into(), self.csrf()),
                ],
                "https://www.bilibili.com/",
            )
            .await;
        Ok(())
    }

    pub async fn delete_history_item(&self, kid: &str) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/history/delete",
            &[("kid".into(), kid.to_string()), ("csrf".into(), self.csrf())],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn clear_history(&self) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/history/clear",
            &[("csrf".into(), self.csrf())],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    // --- Comments & Emotes ---
    pub async fn get_comments(
        &self,
        oid: i64,
        comment_type: i32,
        mode: i32,
        next_cursor: Option<i64>,
    ) -> Result<CommentPage> {
        let mut params = vec![
            ("oid".into(), oid.to_string()),
            ("type".into(), comment_type.to_string()),
            ("mode".into(), mode.to_string()),
            ("ps".into(), "30".into()),
        ];
        if let Some(n) = next_cursor {
            if n > 0 {
                params.push(("next".into(), n.to_string()));
            }
        }
        let fp = self.is_logged_in();
        let data = self
            .get_json(
                "https://api.bilibili.com/x/v2/reply/main",
                &params,
                false,
                fp,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;

        let cursor = data.get("cursor").cloned().unwrap_or(Value::Null);
        let up_mid = data
            .get("upper")
            .map(|u| val_i64(u, "mid"))
            .unwrap_or(0);

        let mut top_comments = Vec::new();
        if let Some(top) = data.get("top") {
            if let Some(upper) = top.get("upper") {
                if upper.is_object() {
                    top_comments.push(parse_comment_item(upper, up_mid, true));
                }
            }
            if let Some(admin) = top.get("admin") {
                if admin.is_object() {
                    top_comments.push(parse_comment_item(admin, up_mid, true));
                }
            }
        }

        let replies = data
            .get("replies")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|r| parse_comment_item(r, up_mid, false))
                    .collect()
            })
            .unwrap_or_default();

        Ok(CommentPage {
            total_count: val_i64(&cursor, "all_count"),
            next_cursor: val_i64(&cursor, "next"),
            is_end: cursor
                .get("is_end")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            up_mid,
            top_comments,
            replies,
        })
    }

    pub async fn get_comment_replies(
        &self,
        oid: i64,
        comment_type: i32,
        root_rpid: i64,
        page: i32,
    ) -> Result<Vec<CommentItem>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/v2/reply/reply",
                &[
                    ("oid".into(), oid.to_string()),
                    ("type".into(), comment_type.to_string()),
                    ("root".into(), root_rpid.to_string()),
                    ("ps".into(), "20".into()),
                    ("pn".into(), page.max(1).to_string()),
                ],
                false,
                self.is_logged_in(),
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let up_mid = data
            .get("upper")
            .map(|u| val_i64(u, "mid"))
            .unwrap_or(0);
        Ok(data
            .get("replies")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|r| parse_comment_item(r, up_mid, false))
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn like_comment(&self, oid: i64, comment_type: i32, rpid: i64, like: bool) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/reply/action",
            &[
                ("oid".into(), oid.to_string()),
                ("type".into(), comment_type.to_string()),
                ("rpid".into(), rpid.to_string()),
                ("action".into(), if like { "1" } else { "0" }.into()),
                ("csrf".into(), self.csrf()),
            ],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn dislike_comment(&self, oid: i64, comment_type: i32, rpid: i64, dislike: bool) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/reply/hate",
            &[
                ("oid".into(), oid.to_string()),
                ("type".into(), comment_type.to_string()),
                ("rpid".into(), rpid.to_string()),
                ("action".into(), if dislike { "1" } else { "0" }.into()),
                ("csrf".into(), self.csrf()),
            ],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn upload_comment_image(&self, path: &std::path::Path) -> Result<UploadedCommentImage> {
        let bytes = tokio::fs::read(path).await?;
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image.png")
            .to_string();
        let img_size = (bytes.len() as f64) / 1024.0;
        let part = reqwest::multipart::Part::bytes(bytes).file_name(fname);
        let form = reqwest::multipart::Form::new()
            .part("file_up", part)
            .text("biz", "new_dyn")
            .text("category", "daily")
            .text("csrf", self.csrf());
        let resp = self
            .http
            .post("https://api.bilibili.com/x/dynamic/feed/draw/upload_bfs")
            .header(reqwest::header::REFERER, "https://www.bilibili.com/")
            .header(reqwest::header::ORIGIN, "https://www.bilibili.com")
            .multipart(form)
            .send()
            .await?;
        let v: Value = resp.json().await?;
        let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
        if code != 0 {
            let msg = v.get("message").and_then(|x| x.as_str()).unwrap_or("图片上传失败");
            return Err(crate::error::BiliError::Api {
                code,
                message: msg.to_string(),
            });
        }
        let d = v.get("data").cloned().unwrap_or(Value::Null);
        let img_src = val_str(&d, "image_url");
        if img_src.is_empty() {
            return Err(crate::error::BiliError::Other("上传成功但未返回 image_url".into()));
        }
        Ok(UploadedCommentImage {
            img_src,
            img_width: val_i64(&d, "image_width").max(1) as u32,
            img_height: val_i64(&d, "image_height").max(1) as u32,
            img_size,
        })
    }

    pub async fn post_comment(
        &self,
        oid: i64,
        comment_type: i32,
        message: &str,
        root: Option<i64>,
        parent: Option<i64>,
        pictures: &[UploadedCommentImage],
    ) -> Result<()> {
        let mut form = vec![
            ("oid".into(), oid.to_string()),
            ("type".into(), comment_type.to_string()),
            ("message".into(), message.chars().take(1000).collect()),
            ("plat".into(), "1".into()),
            ("ordering".into(), "heat".into()),
            ("csrf".into(), self.csrf()),
        ];
        if let Some(r) = root {
            form.push(("root".into(), r.to_string()));
        }
        if let Some(p) = parent {
            form.push(("parent".into(), p.to_string()));
        }
        if !pictures.is_empty() {
            if let Ok(json) = serde_json::to_string(pictures) {
                form.push(("pictures".into(), json));
            }
        }
        self.post_form(
            "https://api.bilibili.com/x/v2/reply/add",
            &form,
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn delete_comment(&self, oid: i64, comment_type: i32, rpid: i64) -> Result<()> {
        self.post_form(
            "https://api.bilibili.com/x/v2/reply/del",
            &[
                ("oid".into(), oid.to_string()),
                ("type".into(), comment_type.to_string()),
                ("rpid".into(), rpid.to_string()),
                ("csrf".into(), self.csrf()),
            ],
            "https://www.bilibili.com/",
        )
        .await?;
        Ok(())
    }

    pub async fn get_emote_packages(&self) -> Result<Vec<EmotePackage>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/emote/user/panel/web",
                &[("business".into(), "reply".into())],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let pkgs = data
            .get("packages")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(pkgs
            .iter()
            .filter_map(|p| {
                let emotes: Vec<EmoteItem> = p
                    .get("emote")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter(|e| val_i64(e, "type") != 4)
                            .map(|e| EmoteItem {
                                text: val_str(e, "text"),
                                url: norm_url(&val_str(e, "url")),
                                size: e.get("meta").map(|m| val_i64(m, "size") as i32).unwrap_or(1),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if emotes.is_empty() {
                    return None;
                }
                Some(EmotePackage {
                    id: val_i64(p, "id"),
                    text: val_str(p, "text"),
                    emotes,
                })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_comment_item_extracts_emotes_stickers_pictures_and_flags() {
        let fixture = json!({
            "rpid": 99001,
            "root": 0,
            "parent": 0,
            "mid": 12345,
            "like": 369,
            "action": 1,
            "ctime": 1730000000,
            "rcount": 3,
            "up_action": { "like": true },
            "reply_control": { "location": "IP属地：山东" },
            "member": {
                "mid": "12345",
                "uname": "牢波萝",
                "avatar": "//i0.hdslb.com/bfs/face/test.jpg",
                "level_info": { "current_level": 6 }
            },
            "content": {
                "message": "[打call]太强了[热词系列_高能]",
                "emote": {
                    "[打call]": {
                        "text": "[打call]",
                        "url": "//i0.hdslb.com/bfs/emote/dacall.png",
                        "meta": { "size": 1 }
                    },
                    "[热词系列_高能]": {
                        "text": "[热词系列_高能]",
                        "url": "https://i0.hdslb.com/bfs/emote/big.png",
                        "meta": { "size": 2 }
                    }
                },
                "pictures": [
                    { "img_src": "//i0.hdslb.com/bfs/new_dyn/pic.jpg", "img_width": 800, "img_height": 600 }
                ]
            },
            "replies": [
                {
                    "rpid": 99002,
                    "root": 99001,
                    "parent": 99001,
                    "mid": 67890,
                    "like": 15,
                    "action": 2,
                    "member": { "mid": "67890", "uname": "老大哥都说甜", "avatar": "" },
                    "content": { "message": "测试子回复" }
                }
            ]
        });

        let item = parse_comment_item(&fixture, 12345, true);
        assert_eq!(item.rpid, 99001);
        assert!(item.is_liked);
        assert!(item.up_liked);
        assert!(item.is_up);
        assert!(item.is_top);
        assert_eq!(item.location, "IP属地：山东");
        assert_eq!(item.pictures.len(), 1);
        assert!(item.pictures[0].url.starts_with("https://"));
        assert_eq!(item.emotes.get("[打call]").unwrap().size, 1);
        assert_eq!(item.emotes.get("[热词系列_高能]").unwrap().size, 2);
        assert_eq!(item.sub_replies.len(), 1);
        assert!(item.sub_replies[0].is_disliked);
    }
}
