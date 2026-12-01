use serde_json::Value;

use crate::client::{norm_url, val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::models::{ChapterPoint, DanmakuItem, SponsorSegment, SubtitleCue, SubtitleTrack, VideoshotData};

/// Lightweight protobuf wire decoder for Bilibili `DmSegMobileReply` (no protoc needed).
pub fn decode_danmaku_seg(bytes: &[u8]) -> Vec<DanmakuItem> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let Some((tag, next)) = read_varint(bytes, pos) else { break };
        pos = next;
        let field = tag >> 3;
        let wire = tag & 0x7;
        match wire {
            2 => {
                let Some((len, n2)) = read_varint(bytes, pos) else { break };
                let end = n2.saturating_add(len as usize).min(bytes.len());
                if field == 1 {
                    if let Some(dm) = decode_danmaku_elem(&bytes[n2..end]) {
                        out.push(dm);
                    }
                }
                pos = end;
            }
            0 => {
                let Some((_, n2)) = read_varint(bytes, pos) else { break };
                pos = n2;
            }
            1 => pos = pos.saturating_add(8),
            5 => pos = pos.saturating_add(4),
            _ => break,
        }
    }
    out.sort_by_key(|d| d.progress_ms);
    out
}

fn decode_danmaku_elem(bytes: &[u8]) -> Option<DanmakuItem> {
    let mut dm = DanmakuItem {
        mode: 1,
        font_size: 25,
        color: 0xFFFFFF,
        ..Default::default()
    };
    let mut pos = 0;
    while pos < bytes.len() {
        let (tag, next) = read_varint(bytes, pos)?;
        pos = next;
        let field = tag >> 3;
        let wire = tag & 0x7;
        match wire {
            0 => {
                let (v, n2) = read_varint(bytes, pos)?;
                pos = n2;
                match field {
                    1 => dm.id = v as i64,
                    2 => dm.progress_ms = v as i64,
                    3 => dm.mode = v as i32,
                    4 => dm.font_size = v as i32,
                    5 => dm.color = (v as u32) & 0xFFFFFF,
                    11 => dm.weight = v as i32,
                    _ => {}
                }
            }
            2 => {
                let (len, n2) = read_varint(bytes, pos)?;
                let end = n2.saturating_add(len as usize).min(bytes.len());
                if field == 7 {
                    dm.content = String::from_utf8_lossy(&bytes[n2..end]).into_owned();
                }
                pos = end;
            }
            1 => pos = pos.saturating_add(8),
            5 => pos = pos.saturating_add(4),
            _ => break,
        }
    }
    if dm.content.trim().is_empty() {
        None
    } else {
        Some(dm)
    }
}

fn read_varint(bytes: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut result = 0u64;
    let mut shift = 0u32;
    while pos < bytes.len() && shift < 64 {
        let b = bytes[pos];
        pos += 1;
        result |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some((result, pos));
        }
        shift += 7;
    }
    None
}

impl BiliClient {
    /// Fetch all 6-minute protobuf danmaku segments for a video (capped at 6000 items).
    pub async fn get_video_danmaku(&self, cid: i64, duration_sec: i64) -> Result<Vec<DanmakuItem>> {
        let seg_count = ((duration_sec.max(1) + 359) / 360).clamp(1, 30);
        let mut all = Vec::new();
        for seg_idx in 1..=seg_count {
            let url = format!(
                "https://api.bilibili.com/x/v2/dm/web/seg.so?type=1&oid={}&segment_index={}",
                cid, seg_idx
            );
            if let Ok(bytes) = self.get_bytes(&url, "https://www.bilibili.com/", true).await {
                if !bytes.is_empty() {
                    all.extend(decode_danmaku_seg(&bytes));
                    if all.len() >= 6000 {
                        all.truncate(6000);
                        break;
                    }
                }
            }
        }
        all.sort_by_key(|d| d.progress_ms);
        Ok(all)
    }

    /// Fetch subtitles + chapters (`view_points`) via `/x/player/wbi/v2`.
    pub async fn get_player_v2_meta(
        &self,
        bvid: &str,
        cid: i64,
    ) -> Result<(Vec<SubtitleTrack>, Vec<ChapterPoint>, bool)> {
        let referer = format!("https://www.bilibili.com/video/{}", bvid);
        let data = self
            .get_json(
                "https://api.bilibili.com/x/player/wbi/v2",
                &[("bvid".into(), bvid.to_string()), ("cid".into(), cid.to_string())],
                true,
                true,
                &referer,
                "data",
            )
            .await?;

        let need_login_sub = data
            .get("need_login_subtitle")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);

        let subtitles = data
            .get("subtitle")
            .and_then(|s| s.get("subtitles"))
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let url = {
                            let u1 = val_str(t, "subtitle_url");
                            if !u1.is_empty() {
                                u1
                            } else {
                                val_str(t, "subtitle_url_v2")
                            }
                        };
                        if url.is_empty() {
                            return None;
                        }
                        Some(SubtitleTrack {
                            id: val_str(t, "id_str"),
                            lan: val_str(t, "lan"),
                            lan_doc: val_str(t, "lan_doc"),
                            url: norm_url(&url),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let chapters = data
            .get("view_points")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|vp| ChapterPoint {
                        title: val_str(vp, "content"),
                        from_sec: vp.get("from").and_then(|x| x.as_f64()).unwrap_or(0.0),
                        to_sec: vp.get("to").and_then(|x| x.as_f64()).unwrap_or(0.0),
                        img_url: norm_url(&val_str(vp, "imgUrl")),
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok((subtitles, chapters, need_login_sub))
    }

    pub async fn fetch_subtitle_cues(&self, subtitle_url: &str) -> Result<Vec<SubtitleCue>> {
        let bytes = match self
            .get_bytes(subtitle_url, "https://www.bilibili.com/", false)
            .await
        {
            Ok(b) if !b.is_empty() => b,
            _ => {
                let fallback = subtitle_url.replace("subtitle.bilibili.com", "aisubtitle.hdslb.com");
                self.get_bytes(&fallback, "https://www.bilibili.com/", false)
                    .await?
            }
        };
        let v: Value = serde_json::from_slice(&bytes)?;
        let body = v
            .get("body")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(body
            .iter()
            .map(|c| SubtitleCue {
                from_sec: c.get("from").and_then(|x| x.as_f64()).unwrap_or(0.0),
                to_sec: c.get("to").and_then(|x| x.as_f64()).unwrap_or(0.0),
                content: val_str(c, "content"),
            })
            .collect())
    }

    pub async fn get_videoshot(&self, aid: i64, cid: i64) -> Result<VideoshotData> {
        let mut params = vec![
            ("aid".into(), aid.to_string()),
            ("index".into(), "1".into()),
        ];
        if cid > 0 {
            params.push(("cid".into(), cid.to_string()));
        }
        let data = self
            .get_json(
                "https://api.bilibili.com/x/player/videoshot",
                &params,
                false,
                true,
                "https://www.bilibili.com/",
                "data",
            )
            .await?;

        let images = data
            .get("image")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| s.as_str().map(norm_url))
                    .collect()
            })
            .unwrap_or_default();

        // Drop sentinel index[0] = 0
        let mut index_sec: Vec<i64> = data
            .get("index")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
            .unwrap_or_default();
        if !index_sec.is_empty() && index_sec[0] == 0 {
            index_sec.remove(0);
        }

        Ok(VideoshotData {
            img_x_len: val_i64(&data, "img_x_len") as i32,
            img_y_len: val_i64(&data, "img_y_len") as i32,
            img_x_size: val_i64(&data, "img_x_size") as i32,
            img_y_size: val_i64(&data, "img_y_size") as i32,
            images,
            index_sec,
        })
    }

    /// SponsorBlock segments from `bsbsb.top` (3s timeout, bare JSON array).
    pub async fn get_sponsor_segments(
        &self,
        bvid: &str,
        cid: i64,
        enabled_categories: &[String],
    ) -> Result<Vec<SponsorSegment>> {
        if enabled_categories.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!(
            "https://www.bsbsb.top/api/skipSegments?videoID={}",
            urlencoding::encode(bvid)
        );
        let resp = self
            .http
            .get(&url)
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let arr: Vec<Value> = resp.json().await.unwrap_or_default();
        let cid_str = cid.to_string();
        let mut out = Vec::new();
        for v in arr {
            let seg_cid = val_str(&v, "cid");
            if !seg_cid.is_empty() && seg_cid != cid_str {
                continue;
            }
            let action = val_str(&v, "actionType");
            if action != "skip" {
                continue;
            }
            let votes = val_i64(&v, "votes") as i32;
            if votes < 0 {
                continue;
            }
            let cat = val_str(&v, "category");
            if !enabled_categories.iter().any(|c| c == &cat) {
                continue;
            }
            let seg = v.get("segment").and_then(|x| x.as_array());
            let (start, end) = match seg {
                Some(a) if a.len() >= 2 => (
                    a[0].as_f64().unwrap_or(0.0),
                    a[1].as_f64().unwrap_or(0.0),
                ),
                _ => continue,
            };
            if end > start {
                out.push(SponsorSegment {
                    uuid: val_str(&v, "UUID"),
                    cid: seg_cid,
                    category: cat,
                    action_type: action,
                    start_sec: start,
                    end_sec: end,
                    votes,
                });
            }
        }
        out.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
        Ok(out)
    }
}
