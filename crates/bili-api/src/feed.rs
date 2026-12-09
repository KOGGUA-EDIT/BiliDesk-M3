use serde_json::Value;

use crate::client::{norm_url, parse_duration_str, strip_html_tags, val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::models::{
    BangumiEpisode, BangumiItem, BangumiSeasonDetail, UgcSeason, UgcSeasonEpisode, VideoDetail,
    VideoItem, VideoPage,
};
use crate::wbi::sign_app_params;

/// Standard Bilibili AV -> BV encoder (2023 spec).
pub fn av_to_bv(aid: i64) -> String {
    if aid <= 0 {
        return String::new();
    }
    const XOR_CODE: u64 = 23442827791579;
    const MAX_AID: u64 = 1u64 << 51;
    const BASE: u64 = 58;
    const ALPHABET: &[u8] = b"FcwAPNKTMug3GV5Lj7EJnHpWsx4tb8haYeviqBz6rkCy12mUSDQX9RdoZf";

    let mut bytes = [b'B', b'V', b'1', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0'];
    let mut tmp = (MAX_AID | (aid as u64)) ^ XOR_CODE;
    let mut idx = 11usize;
    while tmp != 0 && idx >= 3 {
        bytes[idx] = ALPHABET[(tmp % BASE) as usize];
        tmp /= BASE;
        if idx == 3 {
            break;
        }
        idx -= 1;
    }
    bytes.swap(3, 9);
    bytes.swap(4, 7);
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn parse_video_item(v: &Value) -> VideoItem {
    let owner = v
        .get("owner")
        .or_else(|| v.get("author"))
        .cloned()
        .unwrap_or(Value::Null);
    let stat = v.get("stat").cloned().unwrap_or(Value::Null);

    let aid = val_i64(v, "aid");
    let id = val_i64(v, "id");
    let actual_aid = if aid > 0 { aid } else { id };

    let cover = {
        let p = val_str(v, "pic");
        if !p.is_empty() {
            p
        } else {
            let c = val_str(v, "cover");
            if !c.is_empty() {
                c
            } else {
                v.get("covers")
                    .and_then(|a| a.as_array())
                    .and_then(|a| a.first())
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string()
            }
        }
    };

    let author_name = {
        let n = val_str(&owner, "name");
        if !n.is_empty() {
            n
        } else {
            let a = val_str(v, "author");
            if !a.is_empty() {
                a
            } else {
                val_str(v, "author_name")
            }
        }
    };

    let author_mid = {
        let m = val_i64(&owner, "mid");
        if m > 0 {
            m
        } else {
            let m2 = val_i64(v, "mid");
            if m2 > 0 {
                m2
            } else {
                val_i64(v, "author_mid")
            }
        }
    };

    let duration_sec = match v.get("duration") {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => parse_duration_str(s),
        _ => match v.get("length") {
            Some(Value::String(s)) => parse_duration_str(s),
            _ => 0,
        },
    };

    let view_count = {
        let s = val_i64(&stat, "view");
        if s > 0 {
            s
        } else {
            val_i64(v, "play")
        }
    };

    let danmaku_count = {
        let s = val_i64(&stat, "danmaku");
        if s > 0 {
            s
        } else {
            val_i64(v, "video_review")
        }
    };

    let rcmd_reason = v
        .get("rcmd_reason")
        .and_then(|r| r.get("content"))
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();

    VideoItem {
        bvid: val_str(v, "bvid"),
        aid: actual_aid,
        cid: val_i64(v, "cid"),
        title: strip_html_tags(&val_str(v, "title")),
        cover: norm_url(&cover),
        author_name,
        author_mid,
        author_face: {
            let f = val_str(&owner, "face");
            if !f.is_empty() {
                norm_url(&f)
            } else {
                let f2 = val_str(v, "face");
                if !f2.is_empty() {
                    norm_url(&f2)
                } else {
                    norm_url(&val_str(v, "upic"))
                }
            }
        },
        duration_sec,
        view_count,
        danmaku_count,
        like_count: val_i64(&stat, "like"),
        pubdate: val_i64(v, "pubdate").max(val_i64(v, "created")),
        rcmd_reason,
        is_followed: v.get("is_followed").and_then(|x| x.as_i64()).unwrap_or(0) == 1,
        progress_sec: val_i64(v, "progress"),
        view_at: val_i64(v, "view_at"),
    }
}

impl BiliClient {
    pub async fn get_recommend_web(&self, fresh_idx: i32, last_aids: &[i64]) -> Result<Vec<VideoItem>> {
        let mut params = vec![
            ("fresh_type".into(), "4".into()),
            ("ps".into(), "30".into()),
            ("fresh_idx".into(), fresh_idx.to_string()),
            ("fresh_idx_1h".into(), fresh_idx.to_string()),
            ("brush".into(), fresh_idx.to_string()),
            ("fetch_row".into(), (fresh_idx * 4).to_string()),
            ("feed_version".into(), "V8".into()),
            ("homepage_ver".into(), "1".into()),
            ("y_num".into(), "4".into()),
            ("last_y_num".into(), "5".into()),
            ("web_location".into(), "1430650".into()),
        ];
        if !last_aids.is_empty() {
            let showlist = last_aids
                .iter()
                .take(12)
                .map(|a| format!("av_{}", a))
                .collect::<Vec<_>>()
                .join(",");
            params.push(("last_showlist".into(), showlist));
        }

        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/wbi/index/top/feed/rcmd",
                &params,
                true,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;

        let items = data
            .get("item")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();

        Ok(items
            .iter()
            .filter(|v| val_str(v, "goto") == "av" && !val_str(v, "bvid").is_empty())
            .map(parse_video_item)
            .collect())
    }

    pub async fn get_recommend_app(&self, pull: bool, idx: i64) -> Result<(Vec<VideoItem>, i64)> {
        let mut params = vec![
            ("build".into(), "8130300".into()),
            ("mobi_app".into(), "android".into()),
            ("platform".into(), "android".into()),
            ("device".into(), "phone".into()),
            ("c_locale".into(), "zh_CN".into()),
            ("s_locale".into(), "zh_CN".into()),
            ("fnval".into(), "272".into()),
            ("fnver".into(), "1".into()),
            ("fourk".into(), "1".into()),
            ("video_mode".into(), "1".into()),
            ("network".into(), "wifi".into()),
            ("qn".into(), "32".into()),
            ("recsys_mode".into(), "0".into()),
            ("guidance".into(), "0".into()),
            ("https_url_req".into(), "0".into()),
            ("inline_danmu".into(), "2".into()),
            ("inline_sound".into(), "1".into()),
            ("interest_id".into(), "0".into()),
            ("login_event".into(), if self.is_logged_in() { "0" } else { "1" }.into()),
            ("pull".into(), if pull { "true" } else { "false" }.into()),
        ];
        if !pull && idx > 0 {
            params.push(("idx".into(), idx.to_string()));
        }

        let qs = sign_app_params(&params);
        let url = format!("https://app.bilibili.com/x/v2/feed/index?{}", qs);
        let cookie_hdr = self.cookies.read().to_cookie_header(true);
        let mut req = self.http.get(&url);
        if !cookie_hdr.is_empty() {
            req = req.header(reqwest::header::COOKIE, cookie_hdr);
        }
        let root: Value = req.send().await?.json().await?;
        let arr = root
            .get("data")
            .and_then(|d| d.get("items").or(Some(d)))
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();

        let mut min_idx = idx;
        let mut out = Vec::new();
        for item in &arr {
            let cur_idx = val_i64(item, "idx");
            if cur_idx > 0 && (min_idx == 0 || cur_idx < min_idx) {
                min_idx = cur_idx;
            }
            let goto = val_str(item, "card_goto");
            let goto2 = val_str(item, "goto");
            if goto != "av" && goto2 != "av" {
                continue;
            }
            let aid = item
                .get("player_args")
                .map(|p| val_i64(p, "aid"))
                .unwrap_or(0)
                .max(val_i64(item, "param"));
            if aid <= 0 {
                continue;
            }
            let duration = item
                .get("player_args")
                .map(|p| val_i64(p, "duration"))
                .unwrap_or(0)
                .max(parse_duration_str(&val_str(item, "cover_right_text")));
            let parse_cn_num = |s: &str| -> i64 {
                let t = s.trim();
                if let Some(w) = t.strip_suffix('万') {
                    (w.parse::<f64>().unwrap_or(0.0) * 10_000.0) as i64
                } else if let Some(y) = t.strip_suffix('亿') {
                    (y.parse::<f64>().unwrap_or(0.0) * 100_000_000.0) as i64
                } else {
                    t.parse::<i64>().unwrap_or(0)
                }
            };
            let view_count = parse_cn_num(&val_str(item, "cover_left_text_1"));
            let danmaku_count = parse_cn_num(&val_str(item, "cover_left_text_2"));
            let author = item
                .get("args")
                .map(|a| val_str(a, "up_name"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    item.get("desc_button")
                        .map(|d| val_str(d, "text"))
                        .unwrap_or_default()
                });
            let author_mid = item.get("args").map(|a| val_i64(a, "up_id")).unwrap_or(0);
            let author_face = item
                .get("avatar")
                .map(|a| norm_url(&val_str(a, "cover")))
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    item.get("up")
                        .map(|u| norm_url(&val_str(u, "face")))
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_default();
            out.push(VideoItem {
                bvid: av_to_bv(aid),
                aid,
                cid: item.get("player_args").map(|p| val_i64(p, "cid")).unwrap_or(0),
                title: strip_html_tags(&val_str(item, "title")),
                cover: norm_url(&val_str(item, "cover")),
                author_name: author,
                author_mid,
                author_face,
                duration_sec: duration,
                view_count,
                danmaku_count,
                ..Default::default()
            });
        }
        Ok((out, min_idx))
    }

    pub async fn get_popular(&self, page: i32) -> Result<Vec<VideoItem>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/popular",
                &[("ps".into(), "20".into()), ("pn".into(), page.to_string())],
                false,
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
        Ok(list.iter().map(parse_video_item).collect())
    }

    pub async fn get_region_feed(&self, tid_v2: i32, display_id: i32) -> Result<Vec<VideoItem>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/region/feed/rcmd",
                &[
                    ("display_id".into(), display_id.max(1).to_string()),
                    ("request_cnt".into(), "20".into()),
                    ("from_region".into(), tid_v2.to_string()),
                    ("device".into(), "web".into()),
                    ("plat".into(), "30".into()),
                ],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let archives = data
            .get("archives")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(archives.iter().map(parse_video_item).collect())
    }

    pub async fn get_video_detail(&self, bvid_or_aid: &str) -> Result<VideoDetail> {
        let param = if bvid_or_aid.starts_with("BV") || bvid_or_aid.starts_with("bv") {
            ("bvid".into(), bvid_or_aid.to_string())
        } else {
            let aid = bvid_or_aid.trim_start_matches("av").trim_start_matches("AV");
            ("aid".into(), aid.to_string())
        };
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/view",
                &[param],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;

        let bvid = val_str(&data, "bvid");
        let aid = val_i64(&data, "aid");
        let cid = val_i64(&data, "cid");
        let owner = data.get("owner").cloned().unwrap_or(Value::Null);
        let stat = data.get("stat").cloned().unwrap_or(Value::Null);

        let pages = data
            .get("pages")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|p| VideoPage {
                        cid: val_i64(p, "cid"),
                        page: val_i64(p, "page") as i32,
                        part: val_str(p, "part"),
                        duration_sec: val_i64(p, "duration"),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let ugc_season = data.get("ugc_season").and_then(|s| {
            let mut eps = Vec::new();
            if let Some(sections) = s.get("sections").and_then(|x| x.as_array()) {
                for sec in sections {
                    if let Some(ep_arr) = sec.get("episodes").and_then(|x| x.as_array()) {
                        for ep in ep_arr {
                            eps.push(UgcSeasonEpisode {
                                aid: val_i64(ep, "aid"),
                                cid: val_i64(ep, "cid"),
                                bvid: val_str(ep, "bvid"),
                                title: val_str(ep, "title"),
                                duration_sec: ep
                                    .get("arc")
                                    .map(|a| val_i64(a, "duration"))
                                    .unwrap_or(0),
                            });
                        }
                    }
                }
            }
            if eps.is_empty() {
                None
            } else {
                Some(UgcSeason {
                    id: val_i64(s, "id"),
                    title: val_str(s, "title"),
                    episodes: eps,
                    is_subscribed: val_i64(s, "is_fav") == 1,
                })
            }
        });

        let tags = self.get_video_tags(&bvid).await.unwrap_or_default();

        let mut detail = VideoDetail {
            bvid,
            aid,
            cid,
            title: val_str(&data, "title"),
            cover: norm_url(&val_str(&data, "pic")),
            desc: val_str(&data, "desc"),
            duration_sec: val_i64(&data, "duration"),
            pubdate: val_i64(&data, "pubdate"),
            author_mid: val_i64(&owner, "mid"),
            author_name: val_str(&owner, "name"),
            author_face: norm_url(&val_str(&owner, "face")),
            view: val_i64(&stat, "view"),
            danmaku: val_i64(&stat, "danmaku"),
            reply: val_i64(&stat, "reply"),
            favorite: val_i64(&stat, "favorite"),
            coin: val_i64(&stat, "coin"),
            share: val_i64(&stat, "share"),
            like: val_i64(&stat, "like"),
            pages,
            tags,
            ugc_season,
            ..Default::default()
        };

        if self.is_logged_in() && aid > 0 {
            detail.is_liked = self.has_liked_video(aid).await.unwrap_or(false);
            detail.user_coins = self.get_video_user_coins(aid).await.unwrap_or(0);
            detail.is_following_up = self.is_following_user(detail.author_mid).await.unwrap_or(false);
        }

        Ok(detail)
    }

    pub async fn get_video_tags(&self, bvid: &str) -> Result<Vec<String>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/tag/archive/tags",
                &[("bvid".into(), bvid.to_string())],
                false,
                false,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        Ok(data
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|t| val_str(t, "tag_name"))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default())
    }

    pub async fn get_related_videos(&self, bvid: &str) -> Result<Vec<VideoItem>> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/web-interface/archive/related",
                &[
                    ("bvid".into(), bvid.to_string()),
                    ("pn".into(), "1".into()),
                    ("ps".into(), "40".into()),
                ],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let arr = data
            .as_array()
            .cloned()
            .or_else(|| data.get("list").and_then(|x| x.as_array()).cloned())
            .unwrap_or_default();
        Ok(arr.iter().map(parse_video_item).collect())
    }

    pub async fn get_bangumi_index(
        &self,
        season_type: i32,
        order: i32,
        page: i32,
    ) -> Result<(Vec<BangumiItem>, bool)> {
        let data = self
            .get_json(
                "https://api.bilibili.com/pgc/season/index/result",
                &[
                    ("season_type".into(), season_type.to_string()),
                    ("type".into(), "0".into()),
                    ("order".into(), order.to_string()),
                    ("sort".into(), "0".into()),
                    ("page".into(), page.to_string()),
                    ("ps".into(), "20".into()),
                ],
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;
        let has_next = val_i64(&data, "has_next") == 1;
        let list = data
            .get("list")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        let items = list
            .iter()
            .map(|v| BangumiItem {
                season_id: val_i64(v, "season_id"),
                media_id: val_i64(v, "media_id"),
                title: val_str(v, "title"),
                cover: norm_url(&val_str(v, "cover")),
                subtitle: val_str(v, "subTitle"),
                season_type,
                season_type_name: val_str(v, "season_type_name"),
                badge: val_str(v, "badge"),
                is_finish: val_i64(v, "is_finish") == 1,
                progress: String::new(),
                index_show: val_str(v, "index_show"),
                score: val_str(v, "score"),
            })
            .collect();
        Ok((items, has_next))
    }

    pub async fn get_bangumi_follow_list(
        &self,
        vmid: i64,
        follow_type: i32,
        page: i32,
    ) -> Result<(Vec<BangumiItem>, i64)> {
        let data = self
            .get_json(
                "https://api.bilibili.com/x/space/bangumi/follow/list",
                &[
                    ("vmid".into(), vmid.to_string()),
                    ("type".into(), follow_type.to_string()),
                    ("pn".into(), page.to_string()),
                    ("ps".into(), "20".into()),
                ],
                false,
                true,
                "https://www.bilibili.com/",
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
            .map(|v| BangumiItem {
                season_id: val_i64(v, "season_id"),
                media_id: val_i64(v, "media_id"),
                title: val_str(v, "title"),
                cover: norm_url(&val_str(v, "cover")),
                subtitle: val_str(v, "subtitle"),
                season_type: val_i64(v, "season_type") as i32,
                season_type_name: val_str(v, "season_type_name"),
                badge: val_str(v, "badge"),
                is_finish: val_i64(v, "is_finish") == 1,
                progress: val_str(v, "progress"),
                index_show: v
                    .get("new_ep")
                    .map(|e| val_str(e, "index_show"))
                    .unwrap_or_default(),
                score: String::new(),
            })
            .collect();
        Ok((items, total))
    }

    pub async fn get_bangumi_season_detail(&self, season_id: i64) -> Result<BangumiSeasonDetail> {
        let res = self
            .get_json(
                "https://api.bilibili.com/pgc/view/web/season",
                &[("season_id".into(), season_id.to_string())],
                false,
                true,
                "https://www.bilibili.com/",
                "result",
            )
            .await?;

        let episodes = res
            .get("episodes")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|e| BangumiEpisode {
                        ep_id: val_i64(e, "ep_id").max(val_i64(e, "id")),
                        aid: val_i64(e, "aid"),
                        cid: val_i64(e, "cid"),
                        bvid: val_str(e, "bvid"),
                        title: val_str(e, "title"),
                        long_title: val_str(e, "long_title"),
                        cover: norm_url(&val_str(e, "cover")),
                        duration_sec: val_i64(e, "duration") / 1000,
                        badge: val_str(e, "badge"),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let rating = res.get("rating").cloned().unwrap_or(Value::Null);
        let stat = res.get("stat").cloned().unwrap_or(Value::Null);

        Ok(BangumiSeasonDetail {
            season_id,
            title: val_str(&res, "title"),
            cover: norm_url(&val_str(&res, "cover")),
            subtitle: val_str(&res, "subtitle"),
            evaluate: val_str(&res, "evaluate"),
            renewal_time: val_str(&res, "renewal_time"),
            season_type_name: val_str(&res, "season_type_name"),
            score: rating
                .get("score")
                .map(|s| s.to_string())
                .unwrap_or_default(),
            score_count: val_i64(&rating, "count"),
            follow_count: val_i64(&stat, "follow"),
            styles: res
                .get("styles")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|s| s.as_str().map(|t| t.to_string())).collect())
                .unwrap_or_default(),
            areas: res
                .get("areas")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|s| s.get("name").and_then(|n| n.as_str()).map(|t| t.to_string())).collect())
                .unwrap_or_default(),
            episodes,
        })
    }

    pub async fn set_bangumi_follow(&self, season_id: i64, follow: bool) -> Result<()> {
        let url = if follow {
            "https://api.bilibili.com/pgc/web/follow/add"
        } else {
            "https://api.bilibili.com/pgc/web/follow/del"
        };
        let referer = format!("https://www.bilibili.com/bangumi/play/ss{}", season_id);
        self.post_form(
            url,
            &[
                ("season_id".into(), season_id.to_string()),
                ("csrf".into(), self.csrf()),
            ],
            &referer,
        )
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::av_to_bv;

    #[test]
    fn test_av_to_bv_standard_vectors() {
        assert_eq!(av_to_bv(170001), "BV17x411w7KC");
        assert_eq!(av_to_bv(2), "BV1xx411c7mD");
        assert_eq!(av_to_bv(0), "");
    }
}
