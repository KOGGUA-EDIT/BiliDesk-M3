use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthCookies {
    pub sessdata: String,
    pub bili_jct: String,
    pub dede_user_id: String,
    pub dede_user_id_ck_md5: String,
    pub buvid3: String,
    pub buvid4: String,
    pub b_nut: String,
    pub sid: String,
}

impl AuthCookies {
    pub fn is_logged_in(&self) -> bool {
        !self.sessdata.is_empty() && !self.dede_user_id.is_empty()
    }

    pub fn uid(&self) -> i64 {
        self.dede_user_id.parse().unwrap_or(0)
    }

    pub fn clear_auth_keep_buvid(&mut self) {
        self.sessdata.clear();
        self.bili_jct.clear();
        self.dede_user_id.clear();
        self.dede_user_id_ck_md5.clear();
    }

    pub fn to_cookie_header(&self, include_fingerprint: bool) -> String {
        let mut parts = Vec::new();
        if !self.sessdata.is_empty() {
            parts.push(format!("SESSDATA={}", self.sessdata));
        }
        if !self.bili_jct.is_empty() {
            parts.push(format!("bili_jct={}", self.bili_jct));
        }
        if !self.dede_user_id.is_empty() {
            parts.push(format!("DedeUserID={}", self.dede_user_id));
        }
        if !self.dede_user_id_ck_md5.is_empty() {
            parts.push(format!("DedeUserID__ckMd5={}", self.dede_user_id_ck_md5));
        }
        if include_fingerprint {
            if !self.buvid3.is_empty() {
                parts.push(format!("buvid3={}", self.buvid3));
            }
            if !self.buvid4.is_empty() {
                parts.push(format!("buvid4={}", self.buvid4));
            }
            if !self.b_nut.is_empty() {
                parts.push(format!("b_nut={}", self.b_nut));
            }
            if !self.sid.is_empty() {
                parts.push(format!("sid={}", self.sid));
            }
        }
        parts.join("; ")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NavUserInfo {
    pub is_login: bool,
    pub mid: i64,
    pub uname: String,
    pub face: String,
    pub level: i32,
    pub current_exp: i64,
    pub next_exp: i64,
    pub money: f64,
    pub following: i64,
    pub follower: i64,
    pub dynamic_count: i64,
    pub wbi_img_url: String,
    pub wbi_sub_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrCodeSession {
    pub url: String,
    pub qrcode_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrPollStatus {
    Waiting,
    Scanned,
    Expired,
    Success(AuthCookies),
    Error(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoItem {
    pub bvid: String,
    pub aid: i64,
    pub cid: i64,
    pub title: String,
    pub cover: String,
    pub author_name: String,
    pub author_mid: i64,
    pub author_face: String,
    pub duration_sec: i64,
    pub view_count: i64,
    pub danmaku_count: i64,
    pub like_count: i64,
    pub pubdate: i64,
    pub rcmd_reason: String,
    pub is_followed: bool,
    pub progress_sec: i64,
    pub view_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoPage {
    pub cid: i64,
    pub page: i32,
    pub part: String,
    pub duration_sec: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UgcSeasonEpisode {
    pub aid: i64,
    pub cid: i64,
    pub bvid: String,
    pub title: String,
    pub duration_sec: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UgcSeason {
    pub id: i64,
    pub title: String,
    pub episodes: Vec<UgcSeasonEpisode>,
    #[serde(default)]
    pub is_subscribed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoDetail {
    pub bvid: String,
    pub aid: i64,
    pub cid: i64,
    pub title: String,
    pub cover: String,
    pub desc: String,
    pub duration_sec: i64,
    pub pubdate: i64,
    pub author_mid: i64,
    pub author_name: String,
    pub author_face: String,
    pub view: i64,
    pub danmaku: i64,
    pub reply: i64,
    pub favorite: i64,
    pub coin: i64,
    pub share: i64,
    pub like: i64,
    pub pages: Vec<VideoPage>,
    pub tags: Vec<String>,
    pub ugc_season: Option<UgcSeason>,
    pub is_liked: bool,
    pub user_coins: i32,
    pub is_favored: bool,
    pub is_following_up: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashMediaStream {
    pub id: i32,
    pub base_url: String,
    pub backup_urls: Vec<String>,
    pub bandwidth: i64,
    pub codecs: String,
    pub width: i32,
    pub height: i32,
    pub frame_rate: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayUrlResult {
    pub quality: i32,
    pub accept_quality: Vec<i32>,
    pub accept_description: Vec<String>,
    pub timelength_ms: i64,
    pub last_play_time_ms: i64,
    pub last_play_cid: i64,
    pub video_streams: Vec<DashMediaStream>,
    pub audio_streams: Vec<DashMediaStream>,
    pub durl_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveRoomItem {
    pub room_id: i64,
    pub uid: i64,
    pub uname: String,
    pub face: String,
    pub title: String,
    pub cover: String,
    pub area_name: String,
    pub online: i64,
    pub live_status: i32,
    pub live_start_time: i64,
    pub watched_text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveQualityOption {
    pub qn: i32,
    pub desc: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LivePlayInfo {
    pub room_id: i64,
    pub live_status: i32,
    pub current_qn: i32,
    pub accept_qn: Vec<LiveQualityOption>,
    pub stream_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveArea {
    pub id: i32,
    pub parent_id: i32,
    pub name: String,
    pub children: Vec<LiveArea>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveDanmakuHost {
    pub host: String,
    pub wss_port: u16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveDanmakuEndpoint {
    pub real_room_id: i64,
    pub token: String,
    pub hosts: Vec<LiveDanmakuHost>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveDanmakuMessage {
    pub text: String,
    pub uname: String,
    pub uid: i64,
    pub face: String,
    pub mode: i32,
    pub color: u32,
    pub is_admin: bool,
    pub user_level: i32,
    pub medal_name: String,
    pub medal_level: i32,
    pub medal_color: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DanmakuItem {
    pub id: i64,
    pub progress_ms: i64,
    pub mode: i32, // 1..3 scroll, 4 bottom, 5 top
    pub font_size: i32,
    pub color: u32,
    pub content: String,
    pub weight: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub id: String,
    pub lan: String,
    pub lan_doc: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub from_sec: f64,
    pub to_sec: f64,
    pub content: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChapterPoint {
    pub title: String,
    pub from_sec: f64,
    pub to_sec: f64,
    pub img_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoshotData {
    pub img_x_len: i32,
    pub img_y_len: i32,
    pub img_x_size: i32,
    pub img_y_size: i32,
    pub images: Vec<String>,
    pub index_sec: Vec<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SponsorSegment {
    pub uuid: String,
    pub cid: String,
    pub category: String,
    pub action_type: String,
    pub start_sec: f64,
    pub end_sec: f64,
    pub votes: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommentPicture {
    pub url: String,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommentItem {
    pub rpid: i64,
    pub root: i64,
    pub parent: i64,
    pub mid: i64,
    pub uname: String,
    pub avatar: String,
    pub level: i32,
    pub message: String,
    pub like_count: i64,
    pub is_liked: bool,
    pub is_disliked: bool,
    pub up_liked: bool,
    pub is_top: bool,
    pub is_up: bool,
    pub location: String,
    pub ctime: i64,
    pub rcount: i64,
    pub pictures: Vec<CommentPicture>,
    #[serde(default)]
    pub emotes: std::collections::HashMap<String, EmoteItem>,
    pub sub_replies: Vec<CommentItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommentPage {
    pub total_count: i64,
    pub next_cursor: i64,
    pub is_end: bool,
    pub up_mid: i64,
    pub top_comments: Vec<CommentItem>,
    pub replies: Vec<CommentItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmoteItem {
    pub text: String,
    pub url: String,
    pub size: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmotePackage {
    pub id: i64,
    pub text: String,
    pub emotes: Vec<EmoteItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BangumiItem {
    pub season_id: i64,
    pub media_id: i64,
    pub title: String,
    pub cover: String,
    pub subtitle: String,
    pub season_type: i32,
    pub season_type_name: String,
    pub badge: String,
    pub is_finish: bool,
    pub progress: String,
    pub index_show: String,
    pub score: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BangumiEpisode {
    pub ep_id: i64,
    pub aid: i64,
    pub cid: i64,
    pub bvid: String,
    pub title: String,
    pub long_title: String,
    pub cover: String,
    pub duration_sec: i64,
    pub badge: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BangumiSeasonDetail {
    pub season_id: i64,
    pub title: String,
    pub cover: String,
    pub subtitle: String,
    pub evaluate: String,
    pub renewal_time: String,
    pub season_type_name: String,
    pub score: String,
    pub score_count: i64,
    pub follow_count: i64,
    pub styles: Vec<String>,
    pub areas: Vec<String>,
    pub episodes: Vec<BangumiEpisode>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DynamicItem {
    pub id_str: String,
    pub dyn_type: String,
    pub comment_id_str: String,
    pub comment_type: i32,
    pub author_mid: i64,
    pub author_name: String,
    pub author_face: String,
    pub pub_time: String,
    pub pub_action: String,
    pub pub_ts: i64,
    pub text: String,
    pub images: Vec<String>,
    pub video: Option<VideoItem>,
    pub live_room_id: Option<i64>,
    pub live_title: Option<String>,
    pub extra_title: String,
    pub extra_desc: String,
    pub extra_url: String,
    pub like_count: i64,
    pub comment_count: i64,
    pub forward_count: i64,
    pub is_liked: bool,
    pub orig: Option<Box<DynamicItem>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DynamicPage {
    pub has_more: bool,
    pub offset: String,
    pub items: Vec<DynamicItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DynamicPortalUp {
    pub mid: i64,
    pub uname: String,
    pub face: String,
    pub has_update: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserCard {
    pub mid: i64,
    pub uname: String,
    pub face: String,
    pub sign: String,
    pub level: i32,
    pub fans: i64,
    pub following: i64,
    pub videos: i64,
    pub official_desc: String,
    pub vip_label: String,
    pub is_followed: bool,
    #[serde(default)]
    pub top_photo: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpaceCollectionItem {
    pub id: i64,
    pub mid: i64,
    pub is_season: bool,
    pub title: String,
    pub cover: String,
    pub intro: String,
    pub total: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FavFolder {
    pub id: i64,
    pub mid: i64,
    pub title: String,
    pub cover: String,
    pub media_count: i64,
    pub is_private: bool,
    pub is_favored: bool,
    pub folder_type: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImSession {
    pub talker_id: i64,
    pub talker_name: String,
    pub talker_face: String,
    pub unread_count: i64,
    pub ack_seqno: i64,
    pub max_seqno: i64,
    pub at_time: i64,
    pub last_msg_preview: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImMessage {
    pub sender_uid: i64,
    pub msg_type: i32,
    pub timestamp: i64,
    pub content_text: String,
    pub image_url: Option<String>,
    pub share_title: String,
    pub share_thumb: Option<String>,
    pub share_bvid: Option<String>,
    pub share_url: Option<String>,
    pub msg_seqno: i64,
    pub is_recalled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MsgFeedItem {
    pub id: i64,
    pub user_mid: i64,
    pub user_name: String,
    pub user_face: String,
    pub title: String,
    pub content: String,
    pub target_uri: String,
    pub image_url: Option<String>,
    pub subject_id: i64,
    pub source_id: i64,
    pub root_id: i64,
    pub business_id: i32,
    pub is_liked: bool,
    pub time: i64,
    pub counts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UnreadSummary {
    pub reply: i64,
    pub at: i64,
    pub like: i64,
    pub im_follow: i64,
    pub im_unfollow: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrendingKeyword {
    pub keyword: String,
    pub show_name: String,
    pub badge: String,
}

#[derive(Debug, Clone, Copy)]
pub struct PartitionChannel {
    pub tid: i32,
    pub name: &'static str,
}

pub const PARTITIONS: &[PartitionChannel] = &[
    PartitionChannel { tid: 1001, name: "影视" },
    PartitionChannel { tid: 1002, name: "娱乐" },
    PartitionChannel { tid: 1003, name: "音乐" },
    PartitionChannel { tid: 1004, name: "舞蹈" },
    PartitionChannel { tid: 1005, name: "动画" },
    PartitionChannel { tid: 1006, name: "绘画" },
    PartitionChannel { tid: 1007, name: "鬼畜" },
    PartitionChannel { tid: 1008, name: "游戏" },
    PartitionChannel { tid: 1009, name: "资讯" },
    PartitionChannel { tid: 1010, name: "知识" },
    PartitionChannel { tid: 1011, name: "人工智能" },
    PartitionChannel { tid: 1012, name: "科技数码" },
    PartitionChannel { tid: 1013, name: "汽车" },
    PartitionChannel { tid: 1014, name: "时尚美妆" },
    PartitionChannel { tid: 1015, name: "家装房产" },
    PartitionChannel { tid: 1016, name: "户外潮流" },
    PartitionChannel { tid: 1017, name: "健身" },
    PartitionChannel { tid: 1018, name: "体育运动" },
    PartitionChannel { tid: 1019, name: "手工" },
    PartitionChannel { tid: 1020, name: "美食" },
    PartitionChannel { tid: 1021, name: "小剧场" },
    PartitionChannel { tid: 1022, name: "旅游出行" },
    PartitionChannel { tid: 1023, name: "三农" },
    PartitionChannel { tid: 1024, name: "动物" },
    PartitionChannel { tid: 1025, name: "亲子" },
    PartitionChannel { tid: 1026, name: "健康" },
    PartitionChannel { tid: 1027, name: "情感" },
    PartitionChannel { tid: 1029, name: "vlog" },
    PartitionChannel { tid: 1030, name: "生活兴趣" },
    PartitionChannel { tid: 1031, name: "生活经验" },
];
