use serde_json::Value;

use crate::client::{val_i64, val_str, BiliClient};
use crate::error::Result;
use crate::models::{DashMediaStream, LivePlayInfo, LiveQualityOption, PlayUrlResult};

fn parse_dash_stream(v: &Value) -> DashMediaStream {
    let base_url = {
        let b = val_str(v, "baseUrl");
        if !b.is_empty() {
            b
        } else {
            val_str(v, "base_url")
        }
    };
    let backup_urls = v
        .get("backupUrl")
        .or_else(|| v.get("backup_url"))
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(|t| t.to_string()))
                .collect()
        })
        .unwrap_or_default();

    DashMediaStream {
        id: val_i64(v, "id") as i32,
        base_url,
        backup_urls,
        bandwidth: val_i64(v, "bandwidth"),
        codecs: val_str(v, "codecs"),
        width: val_i64(v, "width") as i32,
        height: val_i64(v, "height") as i32,
        frame_rate: val_str(v, "frameRate"),
    }
}

/// Filter out PCDN URLs (`mcdn.` / `pcdn.` or `os=mcdn`) unless all URLs would be removed,
/// and demote Akamai overseas CDN URLs (`akamaized.net` / `mirrorakam`) behind `bilivideo` mirrors
/// because Akamai frequently rejects libmpv/FFmpeg with HTTP 403 Forbidden.
pub fn filter_cdn_urls(urls: &[String], preferred_host: Option<&str>) -> Vec<String> {
    let is_pcdn = |u: &str| {
        let lower = u.to_ascii_lowercase();
        lower.contains(".mcdn.") || lower.contains(".pcdn.") || lower.contains("os=mcdn")
    };
    let is_akamai = |u: &str| {
        let lower = u.to_ascii_lowercase();
        lower.contains("akamaized.net") || lower.contains("mirrorakam")
    };
    let mut non_pcdn: Vec<String> = urls.iter().filter(|u| !is_pcdn(u)).cloned().collect();
    if non_pcdn.is_empty() {
        non_pcdn = urls.to_vec();
    }
    // Place non-Akamai mirrors (e.g. bilivideo.com / cosov / aliov) before Akamai URLs so libmpv
    // connects cleanly on the first attempt while keeping Akamai as a final fallback.
    let (mut preferred_mirrors, mut akamai_mirrors): (Vec<String>, Vec<String>) =
        non_pcdn.into_iter().partition(|u| !is_akamai(u));
    preferred_mirrors.append(&mut akamai_mirrors);
    let mut ordered = preferred_mirrors;

    if let Some(host) = preferred_host.filter(|h| !h.is_empty()) {
        if let Some(first) = ordered.first().cloned() {
            if !first.to_ascii_lowercase().contains(".mcdn.bilivideo.cn") {
                if let Ok(mut parsed) = url::Url::parse(&first) {
                    if parsed.set_host(Some(host)).is_ok() {
                        let swapped = parsed.to_string();
                        if !ordered.contains(&swapped) {
                            ordered.insert(0, swapped);
                        }
                    }
                }
            }
        }
    }
    ordered
}

/// Select best matching video stream by preferred quality (with automatic downgrade) and HEVC priority.
pub fn select_best_video_stream<'a>(
    streams: &'a [DashMediaStream],
    preferred_qn: i32,
    prefer_hevc: bool,
) -> Option<&'a DashMediaStream> {
    if streams.is_empty() {
        return None;
    }
    let mut available_qns: Vec<i32> = streams.iter().map(|s| s.id).collect();
    available_qns.sort_unstable();
    available_qns.dedup();

    // Pick highest qn <= preferred_qn, or lowest available if all exceed preferred_qn
    let target_qn = available_qns
        .iter()
        .copied()
        .rev()
        .find(|&q| q <= preferred_qn)
        .unwrap_or_else(|| *available_qns.first().unwrap());

    let candidates: Vec<&DashMediaStream> = streams.iter().filter(|s| s.id == target_qn).collect();
    if prefer_hevc {
        if let Some(hevc) = candidates
            .iter()
            .find(|s| s.codecs.starts_with("hev1") || s.codecs.starts_with("hvc1"))
        {
            return Some(hevc);
        }
    }
    if let Some(avc) = candidates.iter().find(|s| s.codecs.starts_with("avc1")) {
        return Some(avc);
    }
    candidates.into_iter().next()
}

/// Select best audio stream (30280=192k, 30232=132k, 30216=64k, 30250=Dolby, 30251=Hi-Res).
pub fn select_best_audio_stream<'a>(
    streams: &'a [DashMediaStream],
    preferred_id: Option<i32>,
) -> Option<&'a DashMediaStream> {
    if streams.is_empty() {
        return None;
    }
    if let Some(pid) = preferred_id {
        if let Some(exact) = streams.iter().find(|s| s.id == pid) {
            return Some(exact);
        }
    }
    streams.iter().max_by_key(|s| s.bandwidth)
}

pub fn quality_label(qn: i32) -> &'static str {
    match qn {
        127 => "8K 超高清",
        126 => "杜比视界",
        125 => "HDR 真彩",
        120 => "4K 超清",
        116 => "1080P 60帧",
        112 => "1080P+ 高码率",
        80 => "1080P 高清",
        64 => "720P 高清",
        32 => "480P 清晰",
        16 => "360P 流畅",
        _ => "默认画质",
    }
}

impl BiliClient {
    pub async fn get_playurl(&self, bvid: &str, cid: i64, qn: i32) -> Result<PlayUrlResult> {
        let mut params = vec![
            ("bvid".into(), bvid.to_string()),
            ("cid".into(), cid.to_string()),
            ("qn".into(), qn.to_string()),
            ("fnval".into(), "4048".into()),
            ("fnver".into(), "0".into()),
            ("fourk".into(), "1".into()),
        ];

        // Guest 1080P try_look parameters (stable per process)
        if !self.is_logged_in() {
            params.push(("try_look".into(), "1".into()));
            params.push(("dm_img_list".into(), "[]".into()));
            params.push(("dm_img_str".into(), "V2ViR0wgMS4wIChPcGVuR0wgRVMgMi4wIENocm9taXVtKQ".into()));
            params.push(("dm_cover_img_str".into(), "QU5HTEUgKE5WSURJQSwgTlZJRElBIEdlRm9yY2UgUlRYKQ".into()));
            params.push(("dm_img_inter".into(), r#"{"ds":[],"wh":[0,0,0],"of":[0,0,0]}"#.into()));
        }

        let referer = format!("https://www.bilibili.com/video/{}", bvid);
        let data = self
            .get_json(
                "https://api.bilibili.com/x/player/wbi/playurl",
                &params,
                true,
                true,
                &referer,
                "data",
            )
            .await?;

        let accept_quality = data
            .get("accept_quality")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_i64().map(|n| n as i32)).collect())
            .unwrap_or_default();

        let accept_description = data
            .get("accept_description")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();

        let mut video_streams = Vec::new();
        let mut audio_streams = Vec::new();

        if let Some(dash) = data.get("dash") {
            if let Some(vids) = dash.get("video").and_then(|x| x.as_array()) {
                for v in vids {
                    video_streams.push(parse_dash_stream(v));
                }
            }
            if let Some(auds) = dash.get("audio").and_then(|x| x.as_array()) {
                for a in auds {
                    audio_streams.push(parse_dash_stream(a));
                }
            }
            if let Some(dolby_auds) = dash
                .get("dolby")
                .and_then(|d| d.get("audio"))
                .and_then(|x| x.as_array())
            {
                for a in dolby_auds {
                    audio_streams.push(parse_dash_stream(a));
                }
            }
            if let Some(flac_aud) = dash.get("flac").and_then(|f| f.get("audio")) {
                if flac_aud.is_object() {
                    audio_streams.push(parse_dash_stream(flac_aud));
                }
            }
        }

        let durl_url = data
            .get("durl")
            .and_then(|x| x.as_array())
            .filter(|arr| arr.len() == 1)
            .and_then(|arr| arr.first())
            .map(|d| val_str(d, "url"))
            .filter(|s| !s.is_empty());

        Ok(PlayUrlResult {
            quality: val_i64(&data, "quality") as i32,
            accept_quality,
            accept_description,
            timelength_ms: val_i64(&data, "timelength"),
            last_play_time_ms: val_i64(&data, "last_play_time"),
            last_play_cid: val_i64(&data, "last_play_cid"),
            video_streams,
            audio_streams,
            durl_url,
        })
    }

    pub async fn get_live_play_info(&self, room_id: i64, qn: i32) -> Result<LivePlayInfo> {
        let referer = format!("https://live.bilibili.com/{}", room_id);
        let data = self
            .get_json(
                "https://api.live.bilibili.com/xlive/web-room/v2/index/getRoomPlayInfo",
                &[
                    ("room_id".into(), room_id.to_string()),
                    ("no_playurl".into(), "0".into()),
                    ("mask".into(), "1".into()),
                    ("qn".into(), qn.to_string()),
                    ("platform".into(), "web".into()),
                    ("protocol".into(), "0,1".into()),
                    ("format".into(), "0,1,2".into()),
                    ("codec".into(), "0,1".into()),
                    ("dolby".into(), "5".into()),
                    ("panorama".into(), "1".into()),
                ],
                false,
                true,
                &referer,
                "data",
            )
            .await?;

        let live_status = val_i64(&data, "live_status") as i32;
        let playurl = data
            .get("playurl_info")
            .and_then(|p| p.get("playurl"))
            .cloned()
            .unwrap_or(Value::Null);

        let mut qn_desc_map = std::collections::HashMap::new();
        if let Some(descs) = playurl.get("g_qn_desc").and_then(|x| x.as_array()) {
            for d in descs {
                qn_desc_map.insert(val_i64(d, "qn") as i32, val_str(d, "desc"));
            }
        }

        let mut current_qn = qn;
        let mut accept_qn = Vec::new();
        let mut stream_urls = Vec::new();

        if let Some(streams) = playurl.get("stream").and_then(|x| x.as_array()) {
            for s in streams {
                if let Some(formats) = s.get("format").and_then(|x| x.as_array()) {
                    for f in formats {
                        if let Some(codecs) = f.get("codec").and_then(|x| x.as_array()) {
                            for c in codecs {
                                let cqn = val_i64(c, "current_qn") as i32;
                                if cqn > 0 {
                                    current_qn = cqn;
                                }
                                if accept_qn.is_empty() {
                                    if let Some(aqn) = c.get("accept_qn").and_then(|x| x.as_array()) {
                                        for q in aqn {
                                            if let Some(qn_val) = q.as_i64() {
                                                let q32 = qn_val as i32;
                                                let desc = qn_desc_map
                                                    .get(&q32)
                                                    .cloned()
                                                    .unwrap_or_else(|| format!("画质 {}", q32));
                                                accept_qn.push(LiveQualityOption { qn: q32, desc });
                                            }
                                        }
                                    }
                                }
                                let raw_base = val_str(c, "base_url");
                                let base_no_q = raw_base.split('?').next().unwrap_or(&raw_base);
                                if let Some(uinfos) = c.get("url_info").and_then(|x| x.as_array()) {
                                    for ui in uinfos {
                                        let host = val_str(ui, "host");
                                        let extra = val_str(ui, "extra");
                                        let q = if extra.is_empty() {
                                            String::new()
                                        } else if extra.starts_with('?') {
                                            extra
                                        } else {
                                            format!("?{}", extra)
                                        };
                                        if !host.is_empty() && !base_no_q.is_empty() {
                                            stream_urls.push(format!("{}{}{}", host, base_no_q, q));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(LivePlayInfo {
            room_id,
            live_status,
            current_qn,
            accept_qn,
            stream_urls,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_cdn_urls_demotes_akamai_and_drops_pcdn() {
        let urls = vec![
            "https://xy123.mcdn.bilivideo.cn:4483/v.m4s".to_string(),
            "https://upos-hz-mirrorakam.akamaized.net/upgcxcode/v.m4s?os=akam".to_string(),
            "https://upos-sz-mirrorcosov.bilivideo.com/upgcxcode/v.m4s?os=cosov".to_string(),
        ];
        let ordered = filter_cdn_urls(&urls, None);
        assert_eq!(ordered.len(), 2);
        assert!(ordered[0].contains("upos-sz-mirrorcosov.bilivideo.com"));
        assert!(ordered[1].contains("akamaized.net"));
    }

    #[test]
    fn select_best_video_stream_prefers_hevc_and_downgrades_cleanly() {
        let streams = vec![
            DashMediaStream {
                id: 80,
                codecs: "avc1.640028".into(),
                base_url: "https://a/80-avc".into(),
                ..Default::default()
            },
            DashMediaStream {
                id: 80,
                codecs: "hev1.1.6.L120.90".into(),
                base_url: "https://a/80-hevc".into(),
                ..Default::default()
            },
            DashMediaStream {
                id: 32,
                codecs: "avc1.64001E".into(),
                base_url: "https://a/32-avc".into(),
                ..Default::default()
            },
        ];
        let picked = select_best_video_stream(&streams, 116, true).unwrap();
        assert_eq!(picked.id, 80);
        assert!(picked.codecs.starts_with("hev1"));

        let picked_avc = select_best_video_stream(&streams, 80, false).unwrap();
        assert_eq!(picked_avc.id, 80);
        assert!(picked_avc.codecs.starts_with("avc1"));
    }
}
