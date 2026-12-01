use std::io::Read;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use crate::client::{norm_url, val_i64, val_str, BiliClient, USER_AGENT_STR};
use crate::error::{BiliError, Result};
use crate::models::{
    LiveArea, LiveDanmakuEndpoint, LiveDanmakuHost, LiveDanmakuMessage, LiveRoomItem,
};

pub const OP_HEARTBEAT: u32 = 2;
pub const OP_HEARTBEAT_REPLY: u32 = 3;
pub const OP_MESSAGE: u32 = 5;
pub const OP_AUTH: u32 = 7;
pub const OP_AUTH_REPLY: u32 = 8;

/// Encode a Bilibili live WebSocket binary packet (16-byte BE header + payload).
pub fn encode_live_packet(proto_ver: u16, op: u32, body: &[u8]) -> Vec<u8> {
    let total_len = (16 + body.len()) as u32;
    let mut buf = Vec::with_capacity(total_len as usize);
    buf.extend_from_slice(&total_len.to_be_bytes());
    buf.extend_from_slice(&16u16.to_be_bytes());
    buf.extend_from_slice(&proto_ver.to_be_bytes());
    buf.extend_from_slice(&op.to_be_bytes());
    buf.extend_from_slice(&1u32.to_be_bytes());
    buf.extend_from_slice(body);
    buf
}

/// Decode one or more nested live WebSocket binary packets (handles plain JSON, Zlib, Brotli).
pub fn decode_live_packets(data: &[u8], depth: u8, out: &mut Vec<LiveDanmakuMessage>) {
    if depth > 4 {
        return;
    }
    let mut pos = 0usize;
    while pos + 16 <= data.len() {
        let total_len = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let header_len = u16::from_be_bytes(data[pos + 4..pos + 6].try_into().unwrap()) as usize;
        let proto_ver = u16::from_be_bytes(data[pos + 6..pos + 8].try_into().unwrap());
        let op = u32::from_be_bytes(data[pos + 8..pos + 12].try_into().unwrap());
        if total_len < 16 || header_len < 16 || pos + total_len > data.len() {
            break;
        }
        let body = &data[pos + header_len..pos + total_len];
        pos += total_len;

        if op == OP_MESSAGE {
            match proto_ver {
                0 | 1 => {
                    if let Ok(v) = serde_json::from_slice::<Value>(body) {
                        if let Some(msg) = parse_live_danmu_json(&v) {
                            out.push(msg);
                        }
                    }
                }
                2 => {
                    // Zlib compressed
                    let decoder = flate2::read::ZlibDecoder::new(body);
                    let mut decompressed = Vec::new();
                    if decoder.take(8 * 1024 * 1024).read_to_end(&mut decompressed).is_ok() {
                        decode_live_packets(&decompressed, depth + 1, out);
                    }
                }
                3 => {
                    // Brotli compressed
                    let decoder = brotli::Decompressor::new(body, 4096);
                    let mut decompressed = Vec::new();
                    if decoder.take(8 * 1024 * 1024).read_to_end(&mut decompressed).is_ok() {
                        decode_live_packets(&decompressed, depth + 1, out);
                    }
                }
                _ => {}
            }
        }
    }
}

fn parse_live_danmu_json(v: &Value) -> Option<LiveDanmakuMessage> {
    let cmd = val_str(v, "cmd");
    if !cmd.starts_with("DANMU_MSG") {
        return None;
    }
    let info = v.get("info")?.as_array()?;
    let text = info.get(1)?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let meta = info.first().and_then(|x| x.as_array());
    let raw_mode = meta
        .and_then(|m| m.get(1))
        .and_then(|x| x.as_i64())
        .unwrap_or(1) as i32;
    let mode = if raw_mode == 4 || raw_mode == 5 { raw_mode } else { 1 };
    let raw_color = meta
        .and_then(|m| m.get(3))
        .and_then(|x| x.as_u64())
        .unwrap_or(0xFFFFFF) as u32;
    let color = if raw_color == 0 || raw_color > 0xFFFFFF {
        0xFFFFFF
    } else {
        raw_color
    };

    let user_arr = info.get(2).and_then(|x| x.as_array());
    let uid = user_arr.and_then(|u| u.first()).and_then(|x| x.as_i64()).unwrap_or(0);
    let uname = user_arr
        .and_then(|u| u.get(1))
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let is_admin = user_arr
        .and_then(|u| u.get(2))
        .and_then(|x| x.as_i64())
        .unwrap_or(0)
        == 1;

    let medal_arr = info.get(3).and_then(|x| x.as_array());
    let medal_level = medal_arr.and_then(|m| m.first()).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    let medal_name = medal_arr
        .and_then(|m| m.get(1))
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let medal_color = medal_arr
        .and_then(|m| m.get(4))
        .and_then(|x| x.as_u64())
        .unwrap_or(0x66CCFF) as u32;

    let user_level = info
        .get(4)
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_i64())
        .unwrap_or(0) as i32;

    // Bilibili live WS proto v3 embeds sender avatar in info[0][15].user.base.face
    let face = meta
        .and_then(|m| m.get(15))
        .and_then(|obj| obj.get("user"))
        .and_then(|u| u.get("base"))
        .map(|b| norm_url(&val_str(b, "face")))
        .filter(|s| !s.is_empty())
        .unwrap_or_default();

    Some(LiveDanmakuMessage {
        text: text.chars().take(100).collect(),
        uname,
        uid,
        face,
        mode,
        color,
        is_admin,
        user_level,
        medal_name,
        medal_level,
        medal_color,
    })
}

impl BiliClient {
    pub async fn get_live_areas(&self) -> Result<Vec<LiveArea>> {
        let data = self
            .get_json(
                "https://api.live.bilibili.com/room/v1/Area/getList",
                &[("show_pinyin".into(), "1".into())],
                false,
                true,
                "https://live.bilibili.com/",
                "data",
            )
            .await?;
        let arr = data.as_array().cloned().unwrap_or_default();
        Ok(arr
            .iter()
            .map(|p| {
                let pid = val_i64(p, "id") as i32;
                let children = p
                    .get("list")
                    .and_then(|x| x.as_array())
                    .map(|ch| {
                        ch.iter()
                            .map(|c| LiveArea {
                                id: val_i64(c, "id") as i32,
                                parent_id: pid,
                                name: val_str(c, "name"),
                                children: Vec::new(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                LiveArea {
                    id: pid,
                    parent_id: 0,
                    name: val_str(p, "name"),
                    children,
                }
            })
            .collect())
    }

    pub async fn get_live_room_list(
        &self,
        parent_area_id: i32,
        area_id: i32,
        page: i32,
    ) -> Result<Vec<LiveRoomItem>> {
        let data = self
            .get_json(
                "https://api.live.bilibili.com/room/v1/Area/getRoomList",
                &[
                    ("platform".into(), "web".into()),
                    ("parent_area_id".into(), parent_area_id.to_string()),
                    ("cate_id".into(), "0".into()),
                    ("area_id".into(), area_id.to_string()),
                    ("sort_type".into(), "online".into()),
                    ("page".into(), page.max(1).to_string()),
                    ("page_size".into(), "20".into()),
                ],
                false,
                true,
                "https://live.bilibili.com/",
                "data",
            )
            .await?;

        let arr = data
            .as_array()
            .cloned()
            .or_else(|| data.get("list").and_then(|x| x.as_array()).cloned())
            .unwrap_or_default();

        Ok(arr
            .iter()
            .map(|r| {
                let cover = ["cover", "system_cover", "user_cover", "show_cover", "keyframe"]
                    .iter()
                    .map(|k| val_str(r, k))
                    .find(|s| !s.is_empty())
                    .unwrap_or_default();
                let area = {
                    let a = val_str(r, "area_v2_name");
                    if !a.is_empty() { a } else { val_str(r, "area_name") }
                };
                LiveRoomItem {
                    room_id: val_i64(r, "roomid").max(val_i64(r, "room_id")),
                    uid: val_i64(r, "uid"),
                    uname: val_str(r, "uname"),
                    face: norm_url(&val_str(r, "face")),
                    title: val_str(r, "title"),
                    cover: norm_url(&cover),
                    area_name: area,
                    online: val_i64(r, "online"),
                    live_status: 1,
                    ..Default::default()
                }
            })
            .collect())
    }

    pub async fn get_following_live_rooms(&self) -> Result<Vec<LiveRoomItem>> {
        if !self.is_logged_in() {
            return Ok(Vec::new());
        }
        let data = self
            .get_json(
                "https://api.live.bilibili.com/xlive/web-ucenter/v1/xfetter/GetWebList",
                &[("hit_ab".into(), "true".into())],
                false,
                true,
                "https://live.bilibili.com/",
                "data",
            )
            .await?;
        let arr = data
            .get("rooms")
            .or_else(|| data.get("list"))
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(arr
            .iter()
            .filter(|r| val_i64(r, "live_status") == 1)
            .map(|r| LiveRoomItem {
                room_id: val_i64(r, "room_id"),
                uid: val_i64(r, "uid"),
                uname: val_str(r, "uname"),
                face: norm_url(&val_str(r, "face")),
                title: val_str(r, "title"),
                cover: norm_url(&val_str(r, "cover_from_user")),
                area_name: val_str(r, "area_name_v2"),
                online: val_i64(r, "online"),
                live_status: 1,
                ..Default::default()
            })
            .collect())
    }

    pub async fn get_live_room_info(&self, room_id: i64) -> Result<LiveRoomItem> {
        let referer = format!("https://live.bilibili.com/{}", room_id);
        let data = self
            .get_json(
                "https://api.live.bilibili.com/xlive/web-room/v1/index/getInfoByRoom",
                &[("room_id".into(), room_id.to_string())],
                false,
                true,
                &referer,
                "data",
            )
            .await?;

        let ri = data.get("room_info").cloned().unwrap_or(Value::Null);
        let base = data
            .get("anchor_info")
            .and_then(|a| a.get("base_info"))
            .cloned()
            .unwrap_or(Value::Null);
        let watched = data.get("watched_show").cloned().unwrap_or(Value::Null);
        let watched_text = {
            let l = val_str(&watched, "text_large");
            if !l.is_empty() { l } else { val_str(&watched, "text_small") }
        };

        Ok(LiveRoomItem {
            room_id: val_i64(&ri, "room_id").max(room_id),
            uid: val_i64(&ri, "uid"),
            uname: val_str(&base, "uname"),
            face: norm_url(&val_str(&base, "face")),
            title: val_str(&ri, "title"),
            cover: norm_url(&val_str(&ri, "cover")),
            area_name: val_str(&ri, "area_name"),
            online: val_i64(&ri, "online"),
            live_status: val_i64(&ri, "live_status") as i32,
            live_start_time: val_i64(&ri, "live_start_time"),
            watched_text,
        })
    }

    pub async fn get_live_danmaku_endpoint(&self, room_id: i64) -> Result<LiveDanmakuEndpoint> {
        let init = self
            .get_json(
                "https://api.live.bilibili.com/room/v1/Room/room_init",
                &[("id".into(), room_id.to_string())],
                false,
                true,
                "https://live.bilibili.com/",
                "data",
            )
            .await
            .unwrap_or(Value::Null);
        let real_room_id = val_i64(&init, "room_id").max(room_id);

        let referer = format!("https://live.bilibili.com/{}", real_room_id);
        let data = self
            .get_json(
                "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo",
                &[
                    ("id".into(), real_room_id.to_string()),
                    ("type".into(), "0".into()),
                    ("web_location".into(), "444.8".into()),
                ],
                true,
                true,
                &referer,
                "data",
            )
            .await?;

        let token = val_str(&data, "token");
        let mut hosts: Vec<LiveDanmakuHost> = data
            .get("host_list")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|h| {
                        let host = val_str(h, "host");
                        if host.is_empty() {
                            return None;
                        }
                        let port = val_i64(h, "wss_port");
                        Some(LiveDanmakuHost {
                            host,
                            wss_port: if port > 0 { port as u16 } else { 2245 },
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        if hosts.is_empty() {
            hosts.push(LiveDanmakuHost {
                host: "broadcastlv.chat.bilibili.com".into(),
                wss_port: 2245,
            });
        }

        Ok(LiveDanmakuEndpoint {
            real_room_id,
            token,
            hosts,
        })
    }

    /// Fetch recent live room chat history (includes user avatars when available).
    pub async fn get_live_danmaku_history(&self, room_id: i64) -> Result<Vec<LiveDanmakuMessage>> {
        let referer = format!("https://live.bilibili.com/{}", room_id);
        let data = self
            .get_json(
                "https://api.live.bilibili.com/xlive/web-room/v1/dM/gethistory",
                &[("roomid".into(), room_id.to_string())],
                false,
                true,
                &referer,
                "data",
            )
            .await?;
        let arr = data
            .get("room")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(arr
            .iter()
            .filter_map(|m| {
                let text = val_str(m, "text");
                if text.trim().is_empty() {
                    return None;
                }
                let uid = val_i64(m, "uid");
                let uname = val_str(m, "nickname");
                let face = m
                    .get("user")
                    .and_then(|u| u.get("base"))
                    .map(|b| norm_url(&val_str(b, "face")))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                let is_admin = val_i64(m, "isadmin") == 1;
                let medal_arr = m.get("medal").and_then(|x| x.as_array());
                let medal_level = medal_arr
                    .and_then(|a| a.first())
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0) as i32;
                let medal_name = medal_arr
                    .and_then(|a| a.get(1))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                let medal_color = medal_arr
                    .and_then(|a| a.get(4))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0x66CCFF) as u32;
                Some(LiveDanmakuMessage {
                    text,
                    uname,
                    uid,
                    face,
                    mode: 1,
                    color: 0xFFFFFF,
                    is_admin,
                    user_level: 0,
                    medal_name,
                    medal_level,
                    medal_color,
                })
            })
            .collect())
    }

    pub async fn send_live_danmaku(&self, real_room_id: i64, msg: &str) -> Result<()> {
        let clean: String = msg
            .replace(['\r', '\n'], " ")
            .trim()
            .chars()
            .take(20)
            .collect();
        if clean.is_empty() {
            return Ok(());
        }
        let referer = format!("https://live.bilibili.com/{}", real_room_id);
        let csrf = self.csrf();
        self.post_form(
            "https://api.live.bilibili.com/msg/send",
            &[
                ("roomid".into(), real_room_id.to_string()),
                ("msg".into(), clean),
                ("color".into(), "16777215".into()),
                ("fontsize".into(), "25".into()),
                ("mode".into(), "1".into()),
                ("rnd".into(), chrono::Utc::now().timestamp().to_string()),
                ("bubble".into(), "0".into()),
                ("reply_mid".into(), "0".into()),
                ("csrf_token".into(), csrf.clone()),
                ("csrf".into(), csrf),
            ],
            &referer,
        )
        .await?;
        Ok(())
    }

    /// Connect to live danmaku WebSocket and stream incoming `LiveDanmakuMessage`s into `tx`.
    pub async fn run_live_danmaku_stream(
        &self,
        room_id: i64,
        tx: mpsc::UnboundedSender<LiveDanmakuMessage>,
        mut cancel_rx: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<()> {
        let ep = self.get_live_danmaku_endpoint(room_id).await?;
        let host = ep
            .hosts
            .first()
            .ok_or_else(|| BiliError::WebSocket("no live host".into()))?;
        let ws_url = format!("wss://{}:{}/sub", host.host, host.wss_port);

        let mut req = ws_url
            .into_client_request()
            .map_err(|e| BiliError::WebSocket(e.to_string()))?;
        req.headers_mut()
            .insert("User-Agent", HeaderValue::from_static(USER_AGENT_STR));
        req.headers_mut()
            .insert("Origin", HeaderValue::from_static("https://live.bilibili.com"));
        let cookie_hdr = self.cookies.read().to_cookie_header(true);
        if !cookie_hdr.is_empty() {
            if let Ok(v) = HeaderValue::from_str(&cookie_hdr) {
                req.headers_mut().insert("Cookie", v);
            }
        }

        let (ws_stream, _) = tokio_tungstenite::connect_async(req)
            .await
            .map_err(|e| BiliError::WebSocket(e.to_string()))?;
        let (mut write, mut read) = ws_stream.split();

        let buvid3 = self.cookies.read().buvid3.clone();
        let auth_json = serde_json::json!({
            "uid": self.uid(),
            "roomid": ep.real_room_id,
            "protover": 3,
            "buvid": buvid3,
            "platform": "web",
            "type": 2,
            "key": ep.token,
        })
        .to_string();
        let auth_pkt = encode_live_packet(1, OP_AUTH, auth_json.as_bytes());
        write
            .send(Message::Binary(auth_pkt.into()))
            .await
            .map_err(|e| BiliError::WebSocket(e.to_string()))?;

        let hb_pkt = encode_live_packet(1, OP_HEARTBEAT, b"[Object object]");
        let _ = write.send(Message::Binary(hb_pkt.clone().into())).await;

        let mut hb_interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    let _ = write.close().await;
                    break;
                }
                _ = hb_interval.tick() => {
                    if write.send(Message::Binary(hb_pkt.clone().into())).await.is_err() {
                        break;
                    }
                }
                msg = read.next() => {
                    match msg {
                        Some(Ok(Message::Binary(bin))) => {
                            let mut decoded = Vec::new();
                            decode_live_packets(&bin, 0, &mut decoded);
                            for dm in decoded {
                                if tx.send(dm).is_err() {
                                    return Ok(());
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Err(_)) => break,
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_packet_roundtrip() {
        let json = br#"{"cmd":"DANMU_MSG","info":[[0,1,25,16777215],"hello live",[123,"alice",1],[5,"fan","up",1,65535],[10]]}"#;
        let pkt = encode_live_packet(0, OP_MESSAGE, json);
        let mut out = Vec::new();
        decode_live_packets(&pkt, 0, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "hello live");
        assert_eq!(out[0].uname, "alice");
        assert!(out[0].is_admin);
        assert_eq!(out[0].medal_name, "fan");
    }
}
