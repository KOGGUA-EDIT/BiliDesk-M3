use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bili_api::{
    filter_cdn_urls, sanitize_filename, select_best_audio_stream, select_best_video_stream,
    AuthCookies, BangumiItem, BangumiSeasonDetail, BiliClient, ChapterPoint, CommentItem,
    CommentPage, DanmakuItem, DownloadProgress, DynamicItem, DynamicPortalUp, EmotePackage,
    FavFolder, ImMessage, ImSession, LiveArea, LiveDanmakuMessage, LivePlayInfo, LiveRoomItem,
    MsgFeedItem, NavUserInfo, PlayUrlResult, QrCodeSession, QrPollStatus, SearchVideoOrder,
    SpaceCollectionItem, SponsorSegment, SubtitleCue, SubtitleTrack, TrendingKeyword,
    UnreadSummary, UserCard, VideoDetail, VideoItem, VideoshotData,
};
use bili_core::{
    clamp_resume_sec, AppPaths, AppSettings, DanmakuEngine, LinkHandler, LocalMediaFile,
    PlaybackProgressStore, PlayerHistoryStack, PlayerTarget, RecommendSource, SessionStore,
    SystemBrowserLinkHandler,
};
use bili_mpv::{MediaHeaders, MpvPlayer};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageKey {
    Home,
    Dynamic,
    Region,
    Search,
    Mine,
    History,
    Favorites,
    WatchLater,
    Cache,
    Messages,
    Subscription,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbeddedPage {
    UserSpace(i64),
    Bangumi(i64),
    SpaceCollection {
        mid: i64,
        id: i64,
        is_season: bool,
        title: String,
    },
    UserCenter {
        mid: i64,
        tab: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeTab {
    Recommend,
    Popular,
    Live,
    Cinema,
    Bangumi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTab {
    Video,
    Live,
    Bangumi,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerKind {
    None,
    Video,
    Live,
    Local,
}

#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub text: String,
    pub until: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentTarget {
    Player,
    Dynamic,
}

#[derive(Debug, Clone)]
pub struct HoverPreviewState {
    pub aid: i64,
    pub bvid: String,
    pub cid: i64,
    pub started_at: Instant,
    pub last_seen_at: Instant,
    pub requested: bool,
    pub stream_loaded: bool,
    pub scrub_frac: Option<f32>,
    pub subtitle_cues: Vec<SubtitleCue>,
}

#[derive(Debug, Clone, Default)]
pub struct DynamicCommentsState {
    pub open: bool,
    pub dyn_item: Option<DynamicItem>,
    pub oid: i64,
    pub comment_type: i32,
    pub up_mid: i64,
    pub mode: i32, // 3=热门, 2=时间
    pub comments: Vec<CommentItem>,
    pub total: i64,
    pub next_cursor: i64,
    pub is_end: bool,
    pub loading: bool,
    pub loading_more: bool,
    pub input: String,
    pub show_emote: bool,
    pub inline_reply_target: Option<(i64, i64, String)>,
    pub inline_reply_input: String,
    pub show_inline_emote: bool,
    pub inline_pending_images: Vec<PathBuf>,
    pub expanded_comment_texts: HashSet<i64>,
    pub expanded_replies: HashMap<i64, Vec<CommentItem>>,
    pub loading_replies: HashSet<i64>,
    pub reply_pages: HashMap<i64, i32>,
    pub reply_has_more: HashMap<i64, bool>,
}

#[derive(Debug, Clone)]
pub struct ImageViewerState {
    pub open: bool,
    pub urls: Vec<String>,
    pub index: usize,
    pub zoom: f32,
    pub pan: egui::Vec2,
    /// Whether this lightbox belongs to the independent Player viewport (`true`) or Main window (`false`).
    pub in_player_viewport: bool,
}

impl Default for ImageViewerState {
    fn default() -> Self {
        Self {
            open: false,
            urls: Vec::new(),
            index: 0,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            in_player_viewport: false,
        }
    }
}

fn merge_dedup_videos(target: &mut Vec<VideoItem>, incoming: Vec<VideoItem>, reset: bool) {
    if reset {
        target.clear();
    }
    let mut seen_aids: HashSet<i64> = target.iter().map(|v| v.aid).filter(|&a| a > 0).collect();
    let mut seen_bvids: HashSet<String> = target
        .iter()
        .filter(|v| !v.bvid.is_empty())
        .map(|v| v.bvid.clone())
        .collect();
    for it in incoming {
        if it.aid > 0 && !seen_aids.insert(it.aid) {
            continue;
        }
        if !it.bvid.is_empty() && !seen_bvids.insert(it.bvid.clone()) {
            continue;
        }
        target.push(it);
    }
}

fn merge_dedup_live_rooms(target: &mut Vec<LiveRoomItem>, incoming: Vec<LiveRoomItem>, reset: bool) {
    if reset {
        target.clear();
    }
    let mut seen: HashSet<i64> = target.iter().map(|r| r.room_id).filter(|&id| id > 0).collect();
    for r in incoming {
        if r.room_id > 0 && !seen.insert(r.room_id) {
            continue;
        }
        target.push(r);
    }
}

fn merge_dedup_bangumis(target: &mut Vec<BangumiItem>, incoming: Vec<BangumiItem>, reset: bool) {
    if reset {
        target.clear();
    }
    let mut seen: HashSet<i64> = target.iter().map(|b| b.season_id).filter(|&id| id > 0).collect();
    for b in incoming {
        if b.season_id > 0 && !seen.insert(b.season_id) {
            continue;
        }
        target.push(b);
    }
}

fn merge_dedup_comments(target: &mut Vec<CommentItem>, incoming: Vec<CommentItem>, reset: bool) {
    if reset {
        target.clear();
    }
    let mut seen: HashSet<i64> = target.iter().map(|c| c.rpid).filter(|&id| id > 0).collect();
    for c in incoming {
        if c.rpid > 0 && !seen.insert(c.rpid) {
            continue;
        }
        target.push(c);
    }
}

#[derive(Debug, Clone)]
pub enum AppCmd {
    InitSession,
    StartQrLogin,
    PollQrLogin(String),
    Logout,

    // Home & Browse
    LoadRecommend { reset: bool, fresh_idx: i32, app_idx: i64, last_aids: Vec<i64> },
    LoadPopular { reset: bool, page: i32 },
    LoadLiveHome { parent_area: i32, area: i32, page: i32, reset: bool },
    LoadLiveAreas,
    LoadCinema,
    LoadBangumiHome,
    LoadRegion { tid: i32, name: String, display_id: i32, reset: bool },

    // Dynamic
    LoadDynamic { host_mid: Option<i64>, offset: Option<String>, reset: bool },
    LoadDynamicPortal,
    ThumbDynamic { id: String, like: bool },

    // Search
    LoadTrending,
    Search { keyword: String, tab: SearchTab, order: SearchVideoOrder, page: i32, reset: bool },

    // Bangumi
    OpenBangumi(i64),
    ToggleBangumiFollow { season_id: i64, follow: bool },

    // Personal
    LoadHistoryVideo { page: i32, reset: bool },
    LoadHistoryLive { reset: bool },
    DeleteHistoryItem(String),
    ClearHistory,
    LoadFavFolders,
    LoadFavFolderVideos { media_id: i64, keyword: String, page: i32 },
    CreateFavFolder { title: String, is_private: bool },
    DeleteFavFolder(i64),
    BatchRemoveFav { media_id: i64, aids: Vec<i64> },
    LoadWatchLater,
    AddWatchLater(i64),
    RemoveWatchLater(i64),
    ClearWatchLater,
    ScanLocalCache,
    LoadSubscriptions { tab: usize, page: i32 },

    // Messages
    LoadUnread,
    LoadImSessions,
    LoadImMessages { talker_id: i64, end_seqno: Option<i64> },
    SendImText { talker_id: i64, text: String },
    LoadMsgFeed(String),

    // User Space & Center
    OpenUserSpace(i64),
    LoadSpaceVideos { mid: i64, page: i32, keyword: String, order: String },
    LoadSpaceCollections(i64),
    OpenSpaceCollection { mid: i64, id: i64, is_season: bool, title: String },
    LoadFollowings { mid: i64, page: i32, keyword: String },
    LoadFollowers { mid: i64, page: i32 },
    ImportBlacklist,

    // Player & Shared Comments
    PlayVideo { bvid: String, cid: i64, record_history: bool },
    SwitchVideoQuality(i32),
    PlayLive { room_id: i64, record_history: bool },
    SwitchLiveQuality(i32),
    PlayLocal { path: PathBuf, record_history: bool },
    LoadComments { target: CommentTarget, oid: i64, comment_type: i32, mode: i32, next_cursor: Option<i64>, reset: bool },
    LoadSubReplies { target: CommentTarget, oid: i64, comment_type: i32, root_rpid: i64, page: i32 },
    PostComment { target: CommentTarget, oid: i64, comment_type: i32, message: String, root: Option<i64>, parent: Option<i64>, pictures: Vec<PathBuf> },
    LikeComment { target: CommentTarget, oid: i64, comment_type: i32, rpid: i64, like: bool },
    DislikeComment { target: CommentTarget, oid: i64, comment_type: i32, rpid: i64, dislike: bool },
    DeleteComment { target: CommentTarget, oid: i64, comment_type: i32, rpid: i64 },
    LoadCardVideoshot { aid: i64, cid: i64 },
    LoadCardHoverPreview { aid: i64, bvid: String, cid: i64 },
    FetchUpFace(i64),
    LoadEmotes,
    LoadSubtitleTrack(SubtitleTrack),
    ToggleVideoLike,
    GiveVideoCoins { count: i32, also_like: bool },
    TripleVideo,
    ToggleFollowUp { mid: i64, follow: bool },
    DealFavForCurrent { add: Vec<i64>, del: Vec<i64> },
    SendLiveDanmaku(String),
    DownloadCurrentVideo { qn: i32, dest_dir: PathBuf },
    ReportProgress { aid: i64, cid: i64, sec: i64 },
    CopyImageToClipboard { url: String },
    SaveImageAs { url: String, dest: PathBuf },
    DownloadImageToDefault { url: String },
    ToggleUgcSeasonFav { season_id: i64, fav: bool, title: String },
}

#[derive(Debug)]
pub enum AppEvt {
    Toast(String),
    NavLoaded(NavUserInfo),
    QrGenerated(QrCodeSession),
    QrStatus(QrPollStatus),

    RecommendLoaded { items: Vec<VideoItem>, reset: bool, app_idx: i64 },
    PopularLoaded { items: Vec<VideoItem>, reset: bool },
    LiveHomeLoaded { rooms: Vec<LiveRoomItem>, following: Vec<LiveRoomItem>, reset: bool },
    LiveAreasLoaded(Vec<LiveArea>),
    CinemaLoaded { movies: Vec<BangumiItem>, tv: Vec<BangumiItem>, doc: Vec<BangumiItem>, variety: Vec<BangumiItem> },
    BangumiHomeLoaded { followed: Vec<BangumiItem>, index: Vec<BangumiItem> },
    RegionLoaded { items: Vec<VideoItem>, reset: bool },

    DynamicLoaded { items: Vec<DynamicItem>, offset: String, has_more: bool, reset: bool },
    DynamicPortalLoaded(Vec<DynamicPortalUp>),

    TrendingLoaded(Vec<TrendingKeyword>),
    SearchVideoLoaded { items: Vec<VideoItem>, total: i64, reset: bool },
    SearchLiveLoaded { items: Vec<LiveRoomItem>, total: i64, reset: bool },
    SearchBangumiLoaded { items: Vec<BangumiItem>, reset: bool },
    SearchUserLoaded { items: Vec<UserCard>, total: i64, reset: bool },

    BangumiDetailLoaded(BangumiSeasonDetail),
    HistoryVideoLoaded { items: Vec<VideoItem>, reset: bool },
    HistoryLiveLoaded { items: Vec<LiveRoomItem>, view_at: i64, max_id: i64, reset: bool },
    FavFoldersLoaded(Vec<FavFolder>),
    FavVideosLoaded { items: Vec<VideoItem>, total: i64, has_more: bool },
    WatchLaterLoaded(Vec<VideoItem>),
    LocalCacheScanned(Vec<LocalMediaFile>),
    SubscriptionsLoaded { tab: usize, folders: Vec<FavFolder>, bangumis: Vec<BangumiItem> },

    UnreadLoaded(UnreadSummary),
    ImSessionsLoaded(Vec<ImSession>),
    ImMessagesLoaded { talker_id: i64, messages: Vec<ImMessage>, prepend: bool },
    MsgFeedLoaded { kind: String, items: Vec<MsgFeedItem> },

    UserSpaceLoaded(UserCard),
    SpaceVideosLoaded { items: Vec<VideoItem>, total: i64 },
    SpaceCollectionsLoaded(Vec<SpaceCollectionItem>),
    CollectionArchivesLoaded { items: Vec<VideoItem>, total: i64 },
    FollowingsLoaded { items: Vec<UserCard>, total: i64 },
    FollowersLoaded { items: Vec<UserCard>, total: i64 },
    BlacklistImported(Vec<String>),

    // Player events
    VideoPrepared {
        detail: VideoDetail,
        cid: i64,
        playurl: PlayUrlResult,
        related: Vec<VideoItem>,
        subtitles: Vec<SubtitleTrack>,
        chapters: Vec<ChapterPoint>,
        danmaku: Vec<DanmakuItem>,
        videoshot: Option<VideoshotData>,
        sponsors: Vec<SponsorSegment>,
    },
    VideoExtrasLoaded {
        bvid: String,
        cid: i64,
        related: Vec<VideoItem>,
        subtitles: Vec<SubtitleTrack>,
        chapters: Vec<ChapterPoint>,
        danmaku: Vec<DanmakuItem>,
        videoshot: Option<VideoshotData>,
        sponsors: Vec<SponsorSegment>,
    },
    VideoQualitySwitched(PlayUrlResult),
    VideoLoadFailed(String),
    LivePrepared {
        room: LiveRoomItem,
        play_info: LivePlayInfo,
    },
    LiveHistoryLoaded(Vec<LiveDanmakuMessage>),
    LiveDanmakuReceived(LiveDanmakuMessage),
    CommentsLoaded { target: CommentTarget, oid: i64, page: CommentPage, reset: bool },
    SubRepliesLoaded { target: CommentTarget, root_rpid: i64, page: i32, replies: Vec<CommentItem> },
    CommentActionResult { target: CommentTarget, rpid: i64, ok: bool, err: Option<String>, deleted: bool },
    CardVideoshotLoaded { aid: i64, data: Option<VideoshotData> },
    CardHoverPreviewReady {
        aid: i64,
        bvid: String,
        playurl: Option<PlayUrlResult>,
        videoshot: Option<VideoshotData>,
        subtitle_cues: Vec<SubtitleCue>,
    },
    UpFaceLoaded { mid: i64, face: String },
    EmotesLoaded(Vec<EmotePackage>),
    SubtitleCuesLoaded { track: SubtitleTrack, cues: Vec<SubtitleCue> },
    DownloadUpdated(DownloadProgress),
    ImageFetched { url: String, size: [usize; 2], rgba: Vec<u8> },
    ImageFailed(String),
    UgcSeasonFavResult { season_id: i64, fav: bool, title: String, err: Option<String> },
}

pub struct PlayerViewState {
    pub window_open: bool,
    pub kind: PlayerKind,
    pub detail: Option<VideoDetail>,
    pub current_cid: i64,
    pub playurl: Option<PlayUrlResult>,
    pub current_qn: i32,
    pub related: Vec<VideoItem>,
    pub subtitles: Vec<SubtitleTrack>,
    pub active_subtitle: Option<SubtitleTrack>,
    pub subtitle_cues: Vec<SubtitleCue>,
    pub subtitle_delay_sec: f64,
    pub chapters: Vec<ChapterPoint>,
    pub videoshot: Option<VideoshotData>,
    pub sponsors: Vec<SponsorSegment>,
    pub skipped_sponsor_uuids: HashSet<String>,
    pub undo_sponsor_toast: Option<(SponsorSegment, Instant)>,

    // Live
    pub live_room: Option<LiveRoomItem>,
    pub live_play_info: Option<LivePlayInfo>,
    pub live_chat: Vec<LiveDanmakuMessage>,
    pub live_send_input: String,
    pub live_ws_cancel: Option<tokio::sync::oneshot::Sender<()>>,

    // Local
    pub local_path: Option<PathBuf>,

    // Danmaku engine
    pub danmaku_engine: DanmakuEngine,

    // Comments
    pub info_tab: usize, // 0=简介, 1=评论
    pub comment_mode: i32, // 3=热门, 2=时间
    pub comments: Vec<CommentItem>,
    pub comment_total: i64,
    pub comment_next_cursor: i64,
    pub comment_is_end: bool,
    pub loading_more_comments: bool,
    pub comment_input: String,
    pub reply_target: Option<(i64, i64, String)>,
    pub inline_reply_target: Option<(i64, i64, String)>,
    pub inline_reply_input: String,
    pub show_inline_emote: bool,
    pub inline_pending_images: Vec<PathBuf>,
    pub comment_pending_images: Vec<PathBuf>,
    pub expanded_comment_texts: HashSet<i64>,
    pub expanded_replies: HashMap<i64, Vec<CommentItem>>,
    pub loading_replies: HashSet<i64>,
    pub reply_pages: HashMap<i64, i32>,
    pub reply_has_more: HashMap<i64, bool>,
    pub emotes: Vec<EmotePackage>,
    pub show_emote_panel: bool,

    // Window modes
    pub fullscreen: bool,
    pub fill_window: bool,
    pub mini_window: bool,
    pub listen_mode: bool,
    pub show_danmaku_popup: bool,
    pub show_subtitle_popup: bool,
    pub show_chapter_popup: bool,
    pub show_quality_popup: bool,
    pub show_sr_popup: bool,
    pub show_denoise_popup: bool,
    pub show_speed_popup: bool,
    pub show_coin_modal: bool,
    pub show_fav_modal: bool,
    pub show_download_modal: bool,
    pub show_more_action_popup: bool,
    pub custom_speed_input: String,

    // Long-press fast-forward state
    pub ff_active: bool,
    pub rate_before_ff: f64,
    pub osd_notice: Option<(String, Instant)>,

    // Auto-play countdown
    pub autoplay_countdown: Option<(VideoItem, Instant)>,
    pub autoplay_cancelled_for_cid: Option<i64>,
    pub video_loaded_at: Instant,

    // History stack (Alt+Left / Alt+Right)
    pub history_stack: PlayerHistoryStack,

    // Immediate loading feedback when switching video / clicking related video
    pub loading_bvid: Option<String>,
    pub loading_title: String,

    // Fullscreen auto-hide bottom bar & cursor tracking
    pub last_pointer_move: Instant,
    pub last_pointer_pos: Option<egui::Pos2>,
    pub cursor_hidden: bool,

    // Anchor rects for bottom control bar popups (vismos-style container morph)
    pub anchor_danmaku: Option<egui::Rect>,
    pub anchor_quality: Option<egui::Rect>,
    pub anchor_sr: Option<egui::Rect>,
    pub anchor_denoise: Option<egui::Rect>,
    pub anchor_speed: Option<egui::Rect>,
    pub anchor_subtitle: Option<egui::Rect>,
    pub anchor_chapter: Option<egui::Rect>,
    pub anchor_coin: Option<egui::Rect>,
    pub anchor_fav: Option<egui::Rect>,
    pub anchor_download: Option<egui::Rect>,
    pub anchor_more_action: Option<egui::Rect>,

    // Bilibili web-style coin & fav modal state
    pub coin_selected_count: i32,
    pub coin_also_like: bool,
    pub fav_checked_ids: HashSet<i64>,
    pub fav_initial_ids: HashSet<i64>,
    pub fav_modal_synced: bool,

    // Viewport open/close animation & frame cache clear
    pub viewport_warmup_frames: u8,
    pub open_started: Option<Instant>,
    pub closing: bool,
    pub close_started: Option<Instant>,
    pub clear_video_frame_requested: bool,
    pub focus_main_requested: bool,
    pub last_load_error: Option<String>,

    // Info tab (简介 <-> 评论) horizontal slide transition
    pub prev_info_tab: Option<usize>,
    pub info_tab_trans_dir: f32,

    // Long-press Like -> Bilibili Triple Combo charge & burst animation
    pub triple_press_started: Option<Instant>,
    pub triple_triggered_in_hold: bool,
    pub triple_burst_at: Option<Instant>,

    // Last report timestamp
    pub last_progress_report: Instant,
    // Collapsible video description state
    pub desc_expanded: bool,

    // MuxVideo-style scrubbing (direct picture frame-by-frame drag + throttled slider scrub)
    pub scrub_preview_sec: Option<f64>,
    pub pic_scrub_pressed: bool,
    pub pic_scrub_active: bool,
    pub pic_scrub_start_x: f32,
    pub pic_scrub_frame0: f64,
    pub pic_scrub_last_target: f64,
    pub pic_scrub_seek_at: Instant,
    pub slider_was_dragging: bool,
    pub slider_last_seek_t: f64,
    pub slider_last_target: f64,
    // Interactive vertical splitter dragging between video stage and right info/comment panel
    pub side_panel_dragging: bool,
}

impl Default for PlayerViewState {
    fn default() -> Self {
        Self {
            window_open: false,
            kind: PlayerKind::None,
            detail: None,
            current_cid: 0,
            playurl: None,
            current_qn: 80,
            related: Vec::new(),
            subtitles: Vec::new(),
            active_subtitle: None,
            subtitle_cues: Vec::new(),
            subtitle_delay_sec: 0.0,
            chapters: Vec::new(),
            videoshot: None,
            sponsors: Vec::new(),
            skipped_sponsor_uuids: HashSet::new(),
            undo_sponsor_toast: None,

            live_room: None,
            live_play_info: None,
            live_chat: Vec::new(),
            live_send_input: String::new(),
            live_ws_cancel: None,

            local_path: None,
            danmaku_engine: DanmakuEngine::new(),

            info_tab: 0,
            comment_mode: 3,
            comments: Vec::new(),
            comment_total: 0,
            comment_next_cursor: 0,
            comment_is_end: true,
            loading_more_comments: false,
            comment_input: String::new(),
            reply_target: None,
            inline_reply_target: None,
            inline_reply_input: String::new(),
            show_inline_emote: false,
            inline_pending_images: Vec::new(),
            comment_pending_images: Vec::new(),
            expanded_comment_texts: HashSet::new(),
            expanded_replies: HashMap::new(),
            loading_replies: HashSet::new(),
            reply_pages: HashMap::new(),
            reply_has_more: HashMap::new(),
            emotes: Vec::new(),
            show_emote_panel: false,

            fullscreen: false,
            fill_window: false,
            mini_window: false,
            listen_mode: false,
            show_danmaku_popup: false,
            show_subtitle_popup: false,
            show_chapter_popup: false,
            show_quality_popup: false,
            show_sr_popup: false,
            show_denoise_popup: false,
            show_speed_popup: false,
            show_coin_modal: false,
            show_fav_modal: false,
            show_download_modal: false,
            show_more_action_popup: false,
            custom_speed_input: "1.0".to_string(),

            ff_active: false,
            rate_before_ff: 1.0,
            osd_notice: None,
            autoplay_countdown: None,
            autoplay_cancelled_for_cid: None,
            video_loaded_at: Instant::now(),
            history_stack: PlayerHistoryStack::default(),
            loading_bvid: None,
            loading_title: String::new(),
            last_pointer_move: Instant::now(),
            last_pointer_pos: None,
            cursor_hidden: false,
            anchor_danmaku: None,
            anchor_quality: None,
            anchor_sr: None,
            anchor_denoise: None,
            anchor_speed: None,
            anchor_subtitle: None,
            anchor_chapter: None,
            anchor_coin: None,
            anchor_fav: None,
            anchor_download: None,
            anchor_more_action: None,
            coin_selected_count: 1,
            coin_also_like: true,
            fav_checked_ids: HashSet::new(),
            fav_initial_ids: HashSet::new(),
            fav_modal_synced: false,
            viewport_warmup_frames: 0,
            open_started: None,
            closing: false,
            close_started: None,
            clear_video_frame_requested: false,
            focus_main_requested: false,
            last_load_error: None,
            prev_info_tab: None,
            info_tab_trans_dir: 1.0,
            triple_press_started: None,
            triple_triggered_in_hold: false,
            triple_burst_at: None,
            last_progress_report: Instant::now(),
            desc_expanded: false,
            scrub_preview_sec: None,
            pic_scrub_pressed: false,
            pic_scrub_active: false,
            pic_scrub_start_x: 0.0,
            pic_scrub_frame0: 0.0,
            pic_scrub_last_target: 0.0,
            pic_scrub_seek_at: Instant::now(),
            slider_was_dragging: false,
            slider_last_seek_t: -1.0,
            slider_last_target: 0.0,
            side_panel_dragging: false,
        }
    }
}

pub struct AppState {
    pub paths: AppPaths,
    pub settings: AppSettings,
    shared_settings: Arc<parking_lot::RwLock<AppSettings>>,
    pub progress_store: PlaybackProgressStore,
    pub client: Arc<BiliClient>,
    pub mpv: Option<Arc<MpvPlayer>>,
    pub mpv_init_error: Option<String>,
    pub link_handler: Box<dyn LinkHandler>,

    pub rt: Arc<tokio::runtime::Runtime>,
    pub cmd_tx: mpsc::UnboundedSender<AppCmd>,
    pub evt_rx: mpsc::UnboundedReceiver<AppEvt>,
    evt_tx: mpsc::UnboundedSender<AppEvt>,

    // Auth & User
    pub nav_user: NavUserInfo,
    pub show_login_modal: bool,
    pub qr_session: Option<QrCodeSession>,
    pub qr_status_text: String,
    pub last_qr_poll: Instant,

    // Navigation
    pub page: PageKey,
    pub embedded_stack: Vec<EmbeddedPage>,
    pub show_partition_overlay: bool,
    pub show_filter_popup: bool,
    pub toast: Option<ToastNotice>,
    pub active_download: Option<DownloadProgress>,

    // Home
    pub home_tab: HomeTab,
    pub recommend_items: Vec<VideoItem>,
    pub recommend_fresh_idx: i32,
    pub recommend_app_idx: i64,
    pub loading_more_recommend: bool,
    pub popular_items: Vec<VideoItem>,
    pub popular_page: i32,
    pub loading_more_popular: bool,
    pub live_areas: Vec<LiveArea>,
    pub live_parent_area: i32,
    pub live_sub_area: i32,
    pub live_following_rooms: Vec<LiveRoomItem>,
    pub live_rooms: Vec<LiveRoomItem>,
    pub live_page: i32,
    pub loading_more_live: bool,
    pub cinema_movies: Vec<BangumiItem>,
    pub cinema_tv: Vec<BangumiItem>,
    pub cinema_doc: Vec<BangumiItem>,
    pub cinema_variety: Vec<BangumiItem>,
    pub bangumi_followed: Vec<BangumiItem>,
    pub bangumi_index: Vec<BangumiItem>,

    // Region
    pub region_tid: i32,
    pub region_name: String,
    pub region_display_id: i32,
    pub region_items: Vec<VideoItem>,

    // Dynamic
    pub dynamic_portal: Vec<DynamicPortalUp>,
    pub dynamic_selected_mid: Option<i64>,
    pub dynamic_items: Vec<DynamicItem>,
    pub dynamic_offset: String,
    pub dynamic_has_more: bool,
    pub dynamic_filter_kw: String,
    pub dynamic_up_search: String,
    pub dynamic_up_search_expanded: bool,
    pub dynamic_slide_dir: f32,
    pub dynamic_loading: bool,
    pub loading_more_dynamic: bool,

    // Search
    pub search_input: String,
    pub search_submitted: String,
    pub search_tab: SearchTab,
    pub search_video_order: SearchVideoOrder,
    pub search_page: i32,
    pub loading_more_search: bool,
    pub search_trending: Vec<TrendingKeyword>,
    pub search_videos: Vec<VideoItem>,
    pub search_lives: Vec<LiveRoomItem>,
    pub search_bangumis: Vec<BangumiItem>,
    pub search_users: Vec<UserCard>,
    pub search_total: i64,

    // Bangumi Detail
    pub bangumi_detail: Option<BangumiSeasonDetail>,

    // Personal pages
    pub history_tab: usize, // 0=video, 1=live
    pub history_videos: Vec<VideoItem>,
    pub history_lives: Vec<LiveRoomItem>,
    pub history_page: i32,
    pub history_live_view_at: i64,
    pub history_live_max: i64,
    pub history_search: String,
    pub history_edit_mode: bool,
    pub history_selected: HashSet<String>,
    pub loading_more_history: bool,

    pub fav_folders: Vec<FavFolder>,
    pub fav_selected_id: i64,
    pub fav_videos: Vec<VideoItem>,
    pub fav_page: i32,
    pub fav_total: i64,
    pub fav_search: String,
    pub fav_new_folder_name: String,
    pub fav_new_folder_private: bool,
    pub fav_loading: bool,

    pub watch_later_items: Vec<VideoItem>,
    pub local_cache_files: Vec<LocalMediaFile>,

    pub sub_tab: usize, // 0=合集, 1=追番, 2=追剧
    pub sub_folders: Vec<FavFolder>,
    pub sub_bangumis: Vec<BangumiItem>,

    pub unread: UnreadSummary,
    pub msg_tab: usize, // 0=聊天, 1=回复我的, 2=@我的, 3=收到的赞
    pub im_sessions: Vec<ImSession>,
    pub im_selected_talker: i64,
    pub im_messages: Vec<ImMessage>,
    pub im_loading: bool,
    pub im_has_more: bool,
    pub im_loading_more: bool,
    pub im_input: String,
    pub msg_feed_reply: Vec<MsgFeedItem>,
    pub msg_feed_at: Vec<MsgFeedItem>,
    pub msg_feed_like: Vec<MsgFeedItem>,
    pub msg_feed_loading: bool,
    pub msg_reply_target_id: Option<i64>,
    pub msg_reply_input: String,
    pub mine_tab: usize,
    pub prev_mine_tab: Option<usize>,
    pub mine_tab_trans_dir: f32,

    // User Space / Collection / Center
    pub space_user: Option<UserCard>,
    pub space_tab: usize, // 0=投稿, 1=图文, 2=合集
    pub space_videos: Vec<VideoItem>,
    pub space_video_total: i64,
    pub space_video_page: i32,
    pub space_video_kw: String,
    pub space_video_order: String,
    pub space_collections: Vec<SpaceCollectionItem>,
    pub collection_archives: Vec<VideoItem>,
    pub center_followings: Vec<UserCard>,
    pub center_followers: Vec<UserCard>,
    pub center_follow_kw: String,

    // Settings
    pub settings_tab: usize, // 0=外观, 1=播放, 2=弹幕, 3=字幕, 4=网络, 5=快捷键, 6=插件, 7=通用, 8=关于
    pub settings_search: String,
    pub new_block_up_input: String,
    pub new_block_title_input: String,

    // Player
    pub player: PlayerViewState,

    // Async image texture cache (disk cache + CDN thumb + split download/decode gates + fast paced GPU upload!)
    pub textures: HashMap<String, egui::TextureHandle>,
    pub texture_order: VecDeque<String>,
    pub texture_loaded_at: HashMap<egui::TextureId, Instant>,
    pub wgpu_target_format: Option<egui_wgpu::wgpu::TextureFormat>,
    pub pending_images: HashSet<String>,
    pub failed_images: HashSet<String>,
    pub ready_images: VecDeque<(String, [usize; 2], Vec<u8>)>,
    pub download_sem: Arc<tokio::sync::Semaphore>,
    pub decode_sem: Arc<tokio::sync::Semaphore>,
    pub img_cache_dir: PathBuf,
    /// Card first-seen timestamps (egui seconds) for smooth 0.5s opacity fade-in on refresh / load-more.
    pub card_first_seen: HashMap<String, f64>,

    // UI chrome state
    pub search_expanded: bool,
    pub search_bar_rect: Option<egui::Rect>,
    pub search_dropdown_rect: Option<egui::Rect>,
    pub monet_logo_tex: Option<egui::TextureHandle>,
    pub monet_logo_color: egui::Color32,
    pub prev_page: Option<PageKey>,
    pub page_trans_dir: f32,
    pub prev_home_tab: Option<HomeTab>,
    pub home_tab_trans_dir: f32,
    pub prev_settings_tab: Option<usize>,
    pub settings_trans_dir: f32,
    pub qr_loaded_gen: u64,
    pub anchor_filter_btn: Option<egui::Rect>,

    // YouTube-style hover video preview (reusable lightweight libmpv + videoshot scrub + CC), card `⋮` menu, UP avatar & followed cache
    pub hover_preview: Option<HoverPreviewState>,
    pub hover_mpv: Option<Arc<MpvPlayer>>,
    pub hover_renderer: Arc<parking_lot::Mutex<crate::video::VideoTextureRenderer>>,
    pub hover_muted: bool,
    pub hover_cc_enabled: bool,
    pub videoshot_cache: HashMap<i64, Option<VideoshotData>>,
    pub pending_videoshots: HashSet<i64>,
    pub card_menu_open: Option<(String, egui::Pos2)>,
    pub up_face_cache: HashMap<i64, String>,
    pub pending_up_faces: HashSet<i64>,
    pub followed_mids: HashSet<i64>,

    // Native in-app Dynamic Comments Drawer & Lightbox Image Viewer
    pub dyn_comments: DynamicCommentsState,
    pub image_viewer: ImageViewerState,
}

impl AppState {
    pub fn new(egui_ctx: egui::Context) -> Self {
        let paths = AppPaths::resolve();
        let settings = AppSettings::load(&paths);
        let progress_store = PlaybackProgressStore::load(&paths);
        let cookies = SessionStore::load(&paths);
        let client = Arc::new(BiliClient::new(cookies).expect("BiliClient init"));

        let hwdec = if settings.hardware_decoding_enabled {
            "auto-safe"
        } else {
            "no"
        };
        let (mpv, mpv_init_error) = match MpvPlayer::new(hwdec) {
            Ok(p) => {
                let _ = p.set_volume(settings.player_volume);
                (Some(p), None)
            }
            Err(e) => (None, Some(e.to_string())),
        };

        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime"),
        );
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<AppCmd>();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel::<AppEvt>();

        let shared_settings = Arc::new(parking_lot::RwLock::new(settings.clone()));
        let img_cache_dir = paths.image_cache_dir();

        // Spawn command worker loop
        let worker_client = client.clone();
        let worker_evt_tx = evt_tx.clone();
        let worker_ctx = egui_ctx.clone();
        let worker_paths = paths.clone();
        let worker_settings = shared_settings.clone();
        rt.spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                let c = worker_client.clone();
                let tx = worker_evt_tx.clone();
                let ctx = worker_ctx.clone();
                let p = worker_paths.clone();
                let st = worker_settings.read().clone();
                tokio::spawn(async move {
                    handle_cmd(cmd, c, p, st, tx, ctx).await;
                });
            }
        });

        let mut app = Self {
            paths,
            settings,
            shared_settings,
            progress_store,
            client,
            mpv,
            mpv_init_error,
            link_handler: Box::new(SystemBrowserLinkHandler),
            rt,
            cmd_tx,
            evt_rx,
            evt_tx,
            nav_user: NavUserInfo::default(),
            show_login_modal: false,
            qr_session: None,
            qr_status_text: String::new(),
            last_qr_poll: Instant::now(),
            page: PageKey::Home,
            embedded_stack: Vec::new(),
            show_partition_overlay: false,
            show_filter_popup: false,
            toast: None,
            active_download: None,
            home_tab: HomeTab::Recommend,
            recommend_items: Vec::new(),
            recommend_fresh_idx: 1,
            recommend_app_idx: 0,
            loading_more_recommend: false,
            popular_items: Vec::new(),
            popular_page: 1,
            loading_more_popular: false,
            live_areas: Vec::new(),
            live_parent_area: 0,
            live_sub_area: 0,
            live_following_rooms: Vec::new(),
            live_rooms: Vec::new(),
            live_page: 1,
            loading_more_live: false,
            cinema_movies: Vec::new(),
            cinema_tv: Vec::new(),
            cinema_doc: Vec::new(),
            cinema_variety: Vec::new(),
            bangumi_followed: Vec::new(),
            bangumi_index: Vec::new(),
            region_tid: 1005,
            region_name: "动画".to_string(),
            region_display_id: 1,
            region_items: Vec::new(),
            dynamic_portal: Vec::new(),
            dynamic_selected_mid: None,
            dynamic_items: Vec::new(),
            dynamic_offset: String::new(),
            dynamic_has_more: false,
            dynamic_filter_kw: String::new(),
            dynamic_up_search: String::new(),
            dynamic_up_search_expanded: false,
            dynamic_slide_dir: 1.0,
            dynamic_loading: false,
            loading_more_dynamic: false,
            search_input: String::new(),
            search_submitted: String::new(),
            search_tab: SearchTab::Video,
            search_video_order: SearchVideoOrder::TotalRank,
            search_page: 1,
            loading_more_search: false,
            search_trending: Vec::new(),
            search_videos: Vec::new(),
            search_lives: Vec::new(),
            search_bangumis: Vec::new(),
            search_users: Vec::new(),
            search_total: 0,
            bangumi_detail: None,
            history_tab: 0,
            history_videos: Vec::new(),
            history_lives: Vec::new(),
            history_page: 1,
            history_live_view_at: 0,
            history_live_max: 0,
            history_search: String::new(),
            history_edit_mode: false,
            history_selected: HashSet::new(),
            loading_more_history: false,
            fav_folders: Vec::new(),
            fav_selected_id: 0,
            fav_videos: Vec::new(),
            fav_page: 1,
            fav_total: 0,
            fav_search: String::new(),
            fav_new_folder_name: String::new(),
            fav_new_folder_private: false,
            fav_loading: false,
            watch_later_items: Vec::new(),
            local_cache_files: Vec::new(),
            sub_tab: 0,
            sub_folders: Vec::new(),
            sub_bangumis: Vec::new(),
            unread: UnreadSummary::default(),
            msg_tab: 0,
            im_sessions: Vec::new(),
            im_selected_talker: 0,
            im_messages: Vec::new(),
            im_loading: false,
            im_has_more: true,
            im_loading_more: false,
            im_input: String::new(),
            msg_feed_reply: Vec::new(),
            msg_feed_at: Vec::new(),
            msg_feed_like: Vec::new(),
            msg_feed_loading: false,
            msg_reply_target_id: None,
            msg_reply_input: String::new(),
            mine_tab: 0,
            prev_mine_tab: None,
            mine_tab_trans_dir: 1.0,
            space_user: None,
            space_tab: 0,
            space_videos: Vec::new(),
            space_video_total: 0,
            space_video_page: 1,
            space_video_kw: String::new(),
            space_video_order: "pubdate".to_string(),
            space_collections: Vec::new(),
            collection_archives: Vec::new(),
            center_followings: Vec::new(),
            center_followers: Vec::new(),
            center_follow_kw: String::new(),
            settings_tab: 0,
            settings_search: String::new(),
            new_block_up_input: String::new(),
            new_block_title_input: String::new(),
            player: PlayerViewState::default(),
            textures: HashMap::new(),
            texture_order: VecDeque::new(),
            texture_loaded_at: HashMap::new(),
            wgpu_target_format: None,
            pending_images: HashSet::new(),
            failed_images: HashSet::new(),
            ready_images: VecDeque::new(),
            download_sem: Arc::new(tokio::sync::Semaphore::new(16)),
            decode_sem: Arc::new(tokio::sync::Semaphore::new(4)),
            img_cache_dir,
            card_first_seen: HashMap::new(),
            search_expanded: false,
            search_bar_rect: None,
            search_dropdown_rect: None,
            monet_logo_tex: None,
            monet_logo_color: egui::Color32::TRANSPARENT,
            prev_page: None,
            page_trans_dir: 1.0,
            prev_home_tab: None,
            home_tab_trans_dir: 1.0,
            prev_settings_tab: None,
            settings_trans_dir: 1.0,
            qr_loaded_gen: 0,
            anchor_filter_btn: None,
            hover_preview: None,
            hover_mpv: None,
            hover_renderer: Arc::new(parking_lot::Mutex::new(crate::video::VideoTextureRenderer::default())),
            hover_muted: true,
            hover_cc_enabled: false,
            videoshot_cache: HashMap::new(),
            pending_videoshots: HashSet::new(),
            card_menu_open: None,
            up_face_cache: HashMap::new(),
            pending_up_faces: HashSet::new(),
            followed_mids: HashSet::new(),
            dyn_comments: DynamicCommentsState::default(),
            image_viewer: ImageViewerState::default(),
        };

        app.send(AppCmd::InitSession);
        app.load_recommend(true);
        app.send(AppCmd::LoadTrending);
        app.send(AppCmd::LoadUnread);
        app
    }

    pub fn send(&self, cmd: AppCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn save_settings(&self) {
        *self.shared_settings.write() = self.settings.clone();
        let _ = self.settings.save(&self.paths);
    }

    pub fn load_recommend(&mut self, reset: bool) {
        if reset {
            self.loading_more_recommend = false;
            self.card_first_seen.clear();
        } else {
            if self.loading_more_recommend {
                return;
            }
            self.loading_more_recommend = true;
        }
        let fresh_idx = if reset {
            self.recommend_fresh_idx.max(1)
        } else {
            self.recommend_fresh_idx.max(1) + 1
        };
        let last_aids: Vec<i64> = self
            .recommend_items
            .iter()
            .rev()
            .take(12)
            .map(|v| v.aid)
            .filter(|&a| a > 0)
            .collect();
        self.send(AppCmd::LoadRecommend {
            reset,
            fresh_idx,
            app_idx: if reset { 0 } else { self.recommend_app_idx },
            last_aids,
        });
    }

    pub fn load_popular(&mut self, reset: bool) {
        if reset {
            self.loading_more_popular = false;
            self.card_first_seen.clear();
        } else {
            if self.loading_more_popular {
                return;
            }
            self.loading_more_popular = true;
        }
        let page = if reset { 1 } else { self.popular_page.max(2) };
        self.send(AppCmd::LoadPopular { reset, page });
    }

    pub fn load_live_home(&mut self, parent_area: i32, area: i32, reset: bool) {
        if reset {
            self.loading_more_live = false;
            self.card_first_seen.clear();
        } else {
            if self.loading_more_live {
                return;
            }
            self.loading_more_live = true;
        }
        let page = if reset { 1 } else { self.live_page.max(2) };
        self.send(AppCmd::LoadLiveHome {
            parent_area,
            area,
            page,
            reset,
        });
    }

    pub fn load_dynamic(&mut self, host_mid: Option<i64>, reset: bool) {
        if reset {
            self.loading_more_dynamic = false;
            self.dynamic_loading = true;
            self.dynamic_offset.clear();
        } else {
            if self.loading_more_dynamic || !self.dynamic_has_more || self.dynamic_offset.is_empty() {
                return;
            }
            self.loading_more_dynamic = true;
        }
        let offset = if reset {
            None
        } else {
            Some(self.dynamic_offset.clone())
        };
        self.send(AppCmd::LoadDynamic {
            host_mid,
            offset,
            reset,
        });
    }

    pub fn load_search(&mut self, keyword: String, tab: SearchTab, order: SearchVideoOrder, reset: bool) {
        if reset {
            self.loading_more_search = false;
        } else {
            if self.loading_more_search {
                return;
            }
            self.loading_more_search = true;
        }
        let page = if reset { 1 } else { self.search_page.max(2) };
        self.send(AppCmd::Search {
            keyword,
            tab,
            order,
            page,
            reset,
        });
    }

    pub fn load_comments(&mut self, oid: i64, comment_type: i32, mode: i32, reset: bool) {
        if oid <= 0 {
            return;
        }
        if reset {
            self.player.loading_more_comments = false;
        } else {
            if self.player.loading_more_comments || self.player.comment_is_end {
                return;
            }
            self.player.loading_more_comments = true;
        }
        let next_cursor = if reset {
            None
        } else {
            Some(self.player.comment_next_cursor)
        };
        self.send(AppCmd::LoadComments {
            target: CommentTarget::Player,
            oid,
            comment_type,
            mode,
            next_cursor,
            reset,
        });
    }

    /// Open native in-app Dynamic Comments Drawer for a dynamic item.
    pub fn open_dynamic_comments(&mut self, d: DynamicItem) {
        let (oid, comment_type) = if !d.comment_id_str.is_empty() && d.comment_type > 0 {
            (d.comment_id_str.parse::<i64>().unwrap_or(0), d.comment_type)
        } else if let Some(ref v) = d.video {
            (v.aid, 1)
        } else {
            (d.id_str.parse::<i64>().unwrap_or(0), 17)
        };
        if oid <= 0 {
            self.show_toast("该动态暂不支持本地评论，已在浏览器打开");
            let _ = open::that(format!("https://t.bilibili.com/{}", d.id_str));
            return;
        }
        let up_mid = d.author_mid;
        let total = d.comment_count;
        self.dyn_comments = DynamicCommentsState {
            open: true,
            dyn_item: Some(d),
            oid,
            comment_type,
            up_mid,
            mode: 3,
            total,
            loading: true,
            is_end: false,
            ..Default::default()
        };
        if self.player.emotes.is_empty() {
            self.send(AppCmd::LoadEmotes);
        }
        self.load_dynamic_comments(true);
    }

    pub fn load_dynamic_comments(&mut self, reset: bool) {
        let oid = self.dyn_comments.oid;
        let comment_type = self.dyn_comments.comment_type;
        let mode = self.dyn_comments.mode;
        if oid <= 0 {
            return;
        }
        if reset {
            self.dyn_comments.loading = true;
            self.dyn_comments.loading_more = false;
        } else {
            if self.dyn_comments.loading_more || self.dyn_comments.is_end {
                return;
            }
            self.dyn_comments.loading_more = true;
        }
        let next_cursor = if reset {
            None
        } else {
            Some(self.dyn_comments.next_cursor)
        };
        self.send(AppCmd::LoadComments {
            target: CommentTarget::Dynamic,
            oid,
            comment_type,
            mode,
            next_cursor,
            reset,
        });
    }

    pub fn toggle_dynamic_comment_like(&mut self, rpid: i64) {
        if !self.nav_user.is_login {
            self.show_toast("请先登录后再点赞");
            return;
        }
        let oid = self.dyn_comments.oid;
        let comment_type = self.dyn_comments.comment_type;
        let mut target_like = true;
        let apply = |c: &mut CommentItem, target: &mut bool| -> bool {
            if c.rpid == rpid {
                let next = !c.is_liked;
                *target = next;
                c.is_liked = next;
                if next {
                    c.like_count += 1;
                    c.is_disliked = false;
                } else {
                    c.like_count = (c.like_count - 1).max(0);
                }
                return true;
            }
            false
        };
        for c in &mut self.dyn_comments.comments {
            if !apply(c, &mut target_like) {
                for s in &mut c.sub_replies {
                    apply(s, &mut target_like);
                }
            }
        }
        for subs in self.dyn_comments.expanded_replies.values_mut() {
            for s in subs {
                apply(s, &mut target_like);
            }
        }
        self.send(AppCmd::LikeComment {
            target: CommentTarget::Dynamic,
            oid,
            comment_type,
            rpid,
            like: target_like,
        });
    }

    pub fn toggle_dynamic_comment_dislike(&mut self, rpid: i64) {
        if !self.nav_user.is_login {
            self.show_toast("请先登录后再操作");
            return;
        }
        let oid = self.dyn_comments.oid;
        let comment_type = self.dyn_comments.comment_type;
        let mut target_dislike = true;
        let apply = |c: &mut CommentItem, target: &mut bool| -> bool {
            if c.rpid == rpid {
                let next = !c.is_disliked;
                *target = next;
                c.is_disliked = next;
                if next && c.is_liked {
                    c.is_liked = false;
                    c.like_count = (c.like_count - 1).max(0);
                }
                return true;
            }
            false
        };
        for c in &mut self.dyn_comments.comments {
            if !apply(c, &mut target_dislike) {
                for s in &mut c.sub_replies {
                    apply(s, &mut target_dislike);
                }
            }
        }
        for subs in self.dyn_comments.expanded_replies.values_mut() {
            for s in subs {
                apply(s, &mut target_dislike);
            }
        }
        self.send(AppCmd::DislikeComment {
            target: CommentTarget::Dynamic,
            oid,
            comment_type,
            rpid,
            dislike: target_dislike,
        });
    }

    pub fn delete_dynamic_comment(&mut self, rpid: i64) {
        if !self.nav_user.is_login {
            self.show_toast("请先登录后再操作");
            return;
        }
        let oid = self.dyn_comments.oid;
        let comment_type = self.dyn_comments.comment_type;
        let prev_len = self.dyn_comments.comments.len();
        self.dyn_comments.comments.retain(|c| c.rpid != rpid);
        if self.dyn_comments.comments.len() < prev_len {
            self.dyn_comments.total = (self.dyn_comments.total - 1).max(0);
        }
        for c in &mut self.dyn_comments.comments {
            let before = c.sub_replies.len();
            c.sub_replies.retain(|s| s.rpid != rpid);
            if c.sub_replies.len() < before {
                c.rcount = (c.rcount - 1).max(0);
            }
        }
        for subs in self.dyn_comments.expanded_replies.values_mut() {
            subs.retain(|s| s.rpid != rpid);
        }
        self.dyn_comments.expanded_replies.remove(&rpid);
        self.send(AppCmd::DeleteComment {
            target: CommentTarget::Dynamic,
            oid,
            comment_type,
            rpid,
        });
    }

    /// Open the native in-app Lightbox Image Viewer on a gallery of image URLs (Main window).
    pub fn open_image_viewer(&mut self, urls: Vec<String>, index: usize) {
        self.open_image_viewer_in(urls, index, false);
    }

    /// Open the native in-app Lightbox Image Viewer inside the triggering viewport
    /// (`in_player_viewport = true` for Player window, `false` for Main window).
    pub fn open_image_viewer_in(
        &mut self,
        urls: Vec<String>,
        index: usize,
        in_player_viewport: bool,
    ) {
        if urls.is_empty() {
            return;
        }
        let idx = index.min(urls.len() - 1);
        self.image_viewer = ImageViewerState {
            open: true,
            urls,
            index: idx,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            in_player_viewport,
        };
    }

    /// Resolve a UP's circular avatar texture: uses `existing_url` when present, or falls back to
    /// `up_face_cache` (lazily fetching `/x/web-interface/card` once per mid for feeds that omit face!).
    pub fn resolve_up_face(
        &mut self,
        mid: i64,
        existing_url: &str,
        ctx: &egui::Context,
    ) -> Option<egui::TextureId> {
        if !existing_url.is_empty() {
            return self.request_image(existing_url, ctx);
        }
        if mid <= 0 {
            return None;
        }
        if let Some(cached) = self.up_face_cache.get(&mid).cloned() {
            if cached.is_empty() {
                return None;
            }
            return self.request_image(&cached, ctx);
        }
        if self.pending_up_faces.len() < 48 && self.pending_up_faces.insert(mid) {
            self.send(AppCmd::FetchUpFace(mid));
        }
        None
    }

    /// Request a cached videoshot storyboard for YouTube-style hover preview on video cards.
    pub fn ensure_card_videoshot(&mut self, aid: i64, cid: i64) {
        if aid <= 0 || self.videoshot_cache.contains_key(&aid) {
            return;
        }
        if self.pending_videoshots.insert(aid) {
            self.send(AppCmd::LoadCardVideoshot { aid, cid });
        }
    }

    /// Stop active hover preview playback immediately (e.g. pointer leaves card or main player opens).
    pub fn stop_hover_preview(&mut self) {
        self.hover_preview = None;
        if let Some(ref mpv) = self.hover_mpv {
            let _ = mpv.set_mute(true);
            let _ = mpv.stop();
        }
        self.hover_renderer.lock().clear();
    }

    /// Start playing a fetched hover preview stream in the reusable lightweight `hover_mpv` instance.
    fn start_hover_mpv_from_playurl(
        &mut self,
        ctx: &egui::Context,
        bvid: &str,
        playurl: &PlayUrlResult,
    ) {
        if self.hover_mpv.is_none() {
            if let Ok(p) = MpvPlayer::new("no") {
                let _ = p.set_mute(self.hover_muted || self.player.window_open);
                let _ = p.set_volume(self.settings.player_volume);
                self.hover_mpv = Some(p);
            }
        }
        let Some(ref mpv) = self.hover_mpv else {
            return;
        };
        let headers = MediaHeaders {
            referer: format!("https://www.bilibili.com/video/{}", bvid),
            ..Default::default()
        };
        let preferred_host = self.settings.effective_cdn_host();
        // Force mute if main player window is open so audio never clashes
        let _ = mpv.set_mute(self.hover_muted || self.player.window_open);
        let _ = mpv.set_volume(self.settings.player_volume);
        {
            let mut hr = self.hover_renderer.lock();
            hr.clear();
            // Ensure software render context is attached BEFORE loadfile starts!
            hr.ensure_init(ctx, mpv);
        }

        // Pick lowest/fastest video stream (<=480P) for instant hover preview start!
        let v_stream = playurl
            .video_streams
            .iter()
            .filter(|s| s.id <= 32)
            .max_by_key(|s| s.id)
            .or_else(|| playurl.video_streams.iter().min_by_key(|s| s.id));
        if let Some(vs) = v_stream {
            let mut v_urls = vec![vs.base_url.clone()];
            v_urls.extend(vs.backup_urls.clone());
            // Always run CDN ordering (demotes Akamai 403 mirrors behind bilivideo mirrors)
            let v_filtered = filter_cdn_urls(&v_urls, preferred_host);
            if !v_filtered.is_empty() {
                let a_urls: Vec<String> = playurl
                    .audio_streams
                    .iter()
                    .min_by_key(|a| a.bandwidth)
                    .map(|a| {
                        let mut urls = vec![a.base_url.clone()];
                        urls.extend(a.backup_urls.clone());
                        filter_cdn_urls(&urls, preferred_host)
                    })
                    .unwrap_or_default();
                let _ = mpv.load_dash_candidates(&v_filtered, &a_urls, None, &headers);
                return;
            }
        }
        if let Some(ref durl) = playurl.durl_url {
            let _ = mpv.load_dash(durl, None, None, &headers);
        }
    }

    /// Optimistic comment Like toggle (handles both top-level and sub-replies!).
    pub fn toggle_comment_like(&mut self, oid: i64, comment_type: i32, rpid: i64) {
        if !self.nav_user.is_login {
            self.show_toast("请先登录后再点赞");
            return;
        }
        let mut target_like = true;
        let apply = |c: &mut CommentItem, target: &mut bool| -> bool {
            if c.rpid == rpid {
                let next = !c.is_liked;
                *target = next;
                c.is_liked = next;
                if next {
                    c.like_count += 1;
                    c.is_disliked = false;
                } else {
                    c.like_count = (c.like_count - 1).max(0);
                }
                return true;
            }
            false
        };
        for c in &mut self.player.comments {
            if !apply(c, &mut target_like) {
                for s in &mut c.sub_replies {
                    apply(s, &mut target_like);
                }
            }
        }
        for subs in self.player.expanded_replies.values_mut() {
            for s in subs {
                apply(s, &mut target_like);
            }
        }
        self.send(AppCmd::LikeComment {
            target: CommentTarget::Player,
            oid,
            comment_type,
            rpid,
            like: target_like,
        });
    }

    /// Optimistic comment Dislike toggle (mutually exclusive with Like).
    pub fn toggle_comment_dislike(&mut self, oid: i64, comment_type: i32, rpid: i64) {
        if !self.nav_user.is_login {
            self.show_toast("请先登录后再操作");
            return;
        }
        let mut target_dislike = true;
        let apply = |c: &mut CommentItem, target: &mut bool| -> bool {
            if c.rpid == rpid {
                let next = !c.is_disliked;
                *target = next;
                c.is_disliked = next;
                if next && c.is_liked {
                    c.is_liked = false;
                    c.like_count = (c.like_count - 1).max(0);
                }
                return true;
            }
            false
        };
        for c in &mut self.player.comments {
            if !apply(c, &mut target_dislike) {
                for s in &mut c.sub_replies {
                    apply(s, &mut target_dislike);
                }
            }
        }
        for subs in self.player.expanded_replies.values_mut() {
            for s in subs {
                apply(s, &mut target_dislike);
            }
        }
        self.send(AppCmd::DislikeComment {
            target: CommentTarget::Player,
            oid,
            comment_type,
            rpid,
            dislike: target_dislike,
        });
    }

    /// Optimistic comment Delete (removes from local tree + calls `/x/v2/reply/del`).
    pub fn delete_comment_item(&mut self, oid: i64, comment_type: i32, rpid: i64) {
        if !self.nav_user.is_login {
            self.show_toast("请先登录后再操作");
            return;
        }
        let prev_len = self.player.comments.len();
        self.player.comments.retain(|c| c.rpid != rpid);
        if self.player.comments.len() < prev_len {
            self.player.comment_total = (self.player.comment_total - 1).max(0);
        }
        for c in &mut self.player.comments {
            let before = c.sub_replies.len();
            c.sub_replies.retain(|s| s.rpid != rpid);
            if c.sub_replies.len() < before {
                c.rcount = (c.rcount - 1).max(0);
            }
        }
        for subs in self.player.expanded_replies.values_mut() {
            subs.retain(|s| s.rpid != rpid);
        }
        self.player.expanded_replies.remove(&rpid);
        self.send(AppCmd::DeleteComment {
            target: CommentTarget::Player,
            oid,
            comment_type,
            rpid,
        });
    }

    /// Optimistic dynamic card like toggle.
    pub fn toggle_dynamic_like(&mut self, id_str: &str) {
        let mut next_like = true;
        for d in &mut self.dynamic_items {
            if d.id_str == id_str {
                next_like = !d.is_liked;
                d.is_liked = next_like;
                if next_like {
                    d.like_count += 1;
                } else {
                    d.like_count = (d.like_count - 1).max(0);
                }
                break;
            }
        }
        self.send(AppCmd::ThumbDynamic {
            id: id_str.to_string(),
            like: next_like,
        });
    }

    /// Smooth 0.5-second opacity fade-in for newly appeared cards on refresh / load-more.
    pub fn card_fade_alpha(&mut self, key: &str, ctx: &egui::Context) -> f32 {
        let now = ctx.input(|i| i.time);
        if self.card_first_seen.len() > 800 {
            self.card_first_seen.clear();
        }
        let t0 = *self.card_first_seen.entry(key.to_string()).or_insert(now);
        let dt = (now - t0).max(0.0) as f32;
        if dt < 0.5 {
            ctx.request_repaint();
            // Ease-out cubic opacity pull-up over 0.50s
            let p = (dt / 0.5).clamp(0.0, 1.0);
            1.0 - (1.0 - p).powi(2)
        } else {
            1.0
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(ToastNotice {
            text: msg.into(),
            until: Instant::now() + Duration::from_secs(3),
        });
    }

    /// Rewrite Bilibili `hdslb.com` image URLs to request CDN-resized WebP thumbnails (15x~30x smaller,
    /// instant network download & ultra-fast decode — matching/beating native C# CoverLoader!).
    fn cdn_thumb_url(url: &str, max_w: u32) -> String {
        if max_w >= 1600 {
            return url.to_string();
        }
        if url.contains("hdslb.com")
            && !url.contains('@')
            && !url.contains('?')
            && !url.to_ascii_lowercase().ends_with(".gif")
        {
            if url.contains("/bfs/face/") && max_w <= 480 {
                format!("{}@128w_128h.webp", url)
            } else {
                format!("{}@{}w.webp", url, max_w)
            }
        } else {
            url.to_string()
        }
    }

    pub fn request_image(&mut self, url: &str, ctx: &egui::Context) -> Option<egui::TextureId> {
        self.request_image_sized(url, 480, ctx)
    }

    /// Load & decode a local image file once into the egui texture cache (for comment attachment previews).
    pub fn request_local_image(
        &mut self,
        path: &std::path::Path,
        ctx: &egui::Context,
    ) -> Option<egui::TextureId> {
        let cache_key = format!("local:{}", path.display());
        if let Some(handle) = self.textures.get(&cache_key) {
            return Some(handle.id());
        }
        if self.failed_images.contains(&cache_key) {
            return None;
        }
        let Ok(bytes) = std::fs::read(path) else {
            self.failed_images.insert(cache_key);
            return None;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            self.failed_images.insert(cache_key);
            return None;
        };
        let thumb = img.thumbnail(256, 256).to_rgba8();
        let (w, h) = (thumb.width() as usize, thumb.height() as usize);
        let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], thumb.as_raw());
        let tex = ctx.load_texture(cache_key.clone(), color_img, egui::TextureOptions::LINEAR);
        let tid = tex.id();
        self.textures.insert(cache_key, tex);
        Some(tid)
    }

    /// High-resolution variant for large dynamic cover cards & expanded previews (`max_w = 800`).
    pub fn request_image_hd(&mut self, url: &str, ctx: &egui::Context) -> Option<egui::TextureId> {
        self.request_image_sized(url, 800, ctx)
    }

    /// Full-resolution variant for in-app Lightbox image viewer & videoshot sprite sheets (`max_w = 2048`, no CDN shrink).
    pub fn request_image_original(&mut self, url: &str, ctx: &egui::Context) -> Option<egui::TextureId> {
        self.request_image_sized(url, 2048, ctx)
    }

    pub fn request_image_sized(
        &mut self,
        url: &str,
        max_w: u32,
        ctx: &egui::Context,
    ) -> Option<egui::TextureId> {
        if url.is_empty() {
            return None;
        }
        let cache_key = if max_w > 480 {
            format!("{}|w{}", url, max_w)
        } else {
            url.to_string()
        };
        if let Some(handle) = self.textures.get(&cache_key) {
            return Some(handle.id());
        }
        if self.failed_images.contains(&cache_key) {
            return None;
        }
        if self.pending_images.insert(cache_key.clone()) {
            let fetch_url = Self::cdn_thumb_url(url, max_w);
            let fallback_url = url.to_string();
            let tx = self.evt_tx.clone();
            let c = self.client.clone();
            let egui_ctx = ctx.clone();
            let dl_sem = self.download_sem.clone();
            let dec_sem = self.decode_sem.clone();
            let cache_dir = self.img_cache_dir.clone();
            let max_h = if max_w >= 1600 {
                max_w
            } else {
                (max_w * 3 / 4).max(320)
            };

            self.rt.spawn(async move {
                use md5::{Digest, Md5};
                let mut hasher = Md5::new();
                hasher.update(fetch_url.as_bytes());
                let digest = hasher.finalize();
                let mut hex = String::with_capacity(32);
                for b in digest {
                    use std::fmt::Write;
                    let _ = write!(&mut hex, "{:02x}", b);
                }
                let disk_path = cache_dir.join(format!("{}.img", hex));

                let decode_bytes = |bytes: Vec<u8>, dec_sem: Arc<tokio::sync::Semaphore>| async move {
                    let Ok(_dec_permit) = dec_sem.acquire_owned().await else {
                        return None;
                    };
                    tokio::task::spawn_blocking(move || {
                        let img = image::load_from_memory(&bytes).ok()?;
                        let (iw, ih) = (img.width(), img.height());
                        let scaled = if iw > max_w || ih > max_h {
                            img.resize(max_w, max_h, image::imageops::FilterType::Triangle)
                        } else {
                            img
                        };
                        let rgba = scaled.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        Some((size, rgba.into_raw()))
                    })
                    .await
                    .ok()
                    .flatten()
                };

                // 1. Check local disk cache first (validate decode; purge corrupt file if decode fails!)
                if let Ok(cached) = tokio::fs::read(&disk_path).await {
                    if !cached.is_empty() {
                        if let Some((size, rgba)) = decode_bytes(cached, dec_sem.clone()).await {
                            let _ = tx.send(AppEvt::ImageFetched {
                                url: cache_key,
                                size,
                                rgba,
                            });
                            egui_ctx.request_repaint();
                            return;
                        } else {
                            let _ = tokio::fs::remove_file(&disk_path).await;
                        }
                    }
                }

                // 2. Download CDN-resized URL first; if fetch OR decode fails, fall back to original URL!
                let Ok(_dl_permit) = dl_sem.acquire_owned().await else {
                    return;
                };
                let mut final_decoded = None;
                let mut cacheable_bytes: Option<Vec<u8>> = None;

                if let Ok(b) = c.get_bytes(&fetch_url, "https://www.bilibili.com/", false).await {
                    if !b.is_empty() {
                        if let Some(dec) = decode_bytes(b.clone(), dec_sem.clone()).await {
                            final_decoded = Some(dec);
                            cacheable_bytes = Some(b);
                        }
                    }
                }
                if final_decoded.is_none() && fetch_url != fallback_url {
                    if let Ok(b) = c.get_bytes(&fallback_url, "https://www.bilibili.com/", false).await {
                        if !b.is_empty() {
                            if let Some(dec) = decode_bytes(b.clone(), dec_sem.clone()).await {
                                final_decoded = Some(dec);
                                cacheable_bytes = Some(b);
                            }
                        }
                    }
                }

                if let Some((size, rgba)) = final_decoded {
                    if let Some(raw) = cacheable_bytes {
                        let dp = disk_path.clone();
                        tokio::spawn(async move {
                            let _ = tokio::fs::write(&dp, &raw).await;
                        });
                    }
                    let _ = tx.send(AppEvt::ImageFetched {
                        url: cache_key,
                        size,
                        rgba,
                    });
                    egui_ctx.request_repaint();
                } else {
                    let _ = tx.send(AppEvt::ImageFailed(cache_key));
                }
            });
        }
        None
    }

    pub fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.evt_rx.try_recv() {
            match ev {
                AppEvt::Toast(msg) => self.show_toast(msg),
                AppEvt::NavLoaded(info) => {
                    let logged_in = info.is_login;
                    self.nav_user = info;
                    let _ = SessionStore::save(&self.paths, &self.client.cookies());
                    if logged_in && self.dynamic_portal.is_empty() {
                        self.send(AppCmd::LoadDynamicPortal);
                    }
                }
                AppEvt::QrGenerated(sess) => {
                    self.qr_session = Some(sess);
                    self.qr_loaded_gen = self.qr_loaded_gen.wrapping_add(1);
                    crate::theme::spring_reset(
                        ctx,
                        egui::Id::new(("m3-qr-scale", self.qr_loaded_gen)),
                        0.62,
                        0.0,
                    );
                    self.qr_status_text = "请使用哔哩哔哩 App 扫码登录".into();
                }
                AppEvt::QrStatus(st) => match st {
                    QrPollStatus::Waiting => {}
                    QrPollStatus::Scanned => {
                        self.qr_status_text = "已扫码，请在手机上确认登录".into();
                    }
                    QrPollStatus::Expired => {
                        self.qr_status_text = "二维码已过期，请点击刷新".into();
                    }
                    QrPollStatus::Success(cookies) => {
                        let _ = SessionStore::save(&self.paths, &cookies);
                        self.show_login_modal = false;
                        self.qr_session = None;
                        self.show_toast("登录成功！");
                        self.send(AppCmd::InitSession);
                        self.send(AppCmd::LoadUnread);
                        self.load_recommend(true);
                    }
                    QrPollStatus::Error(e) => {
                        self.qr_status_text = format!("登录失败: {}", e);
                    }
                },
                AppEvt::RecommendLoaded { items, reset, app_idx } => {
                    self.loading_more_recommend = false;
                    merge_dedup_videos(&mut self.recommend_items, items, reset);
                    self.recommend_fresh_idx += 1;
                    if app_idx > 0 {
                        self.recommend_app_idx = app_idx;
                    }
                }
                AppEvt::PopularLoaded { items, reset } => {
                    self.loading_more_popular = false;
                    merge_dedup_videos(&mut self.popular_items, items, reset);
                    if reset {
                        self.popular_page = 2;
                    } else {
                        self.popular_page += 1;
                    }
                }
                AppEvt::LiveHomeLoaded { rooms, following, reset } => {
                    self.loading_more_live = false;
                    if !following.is_empty() || reset {
                        merge_dedup_live_rooms(&mut self.live_following_rooms, following, true);
                    }
                    merge_dedup_live_rooms(&mut self.live_rooms, rooms, reset);
                    if reset {
                        self.live_page = 2;
                    } else {
                        self.live_page += 1;
                    }
                }
                AppEvt::LiveAreasLoaded(areas) => self.live_areas = areas,
                AppEvt::CinemaLoaded { movies, tv, doc, variety } => {
                    merge_dedup_bangumis(&mut self.cinema_movies, movies, true);
                    merge_dedup_bangumis(&mut self.cinema_tv, tv, true);
                    merge_dedup_bangumis(&mut self.cinema_doc, doc, true);
                    merge_dedup_bangumis(&mut self.cinema_variety, variety, true);
                }
                AppEvt::BangumiHomeLoaded { followed, index } => {
                    merge_dedup_bangumis(&mut self.bangumi_followed, followed, true);
                    merge_dedup_bangumis(&mut self.bangumi_index, index, true);
                }
                AppEvt::RegionLoaded { items, reset } => {
                    merge_dedup_videos(&mut self.region_items, items, reset);
                    if reset {
                        self.region_display_id = 2;
                    } else {
                        self.region_display_id += 1;
                    }
                }
                AppEvt::DynamicLoaded { items, offset, has_more, reset } => {
                    self.dynamic_loading = false;
                    self.loading_more_dynamic = false;
                    // Update persisted read timestamps and re-light dots ONLY when a creator truly posted newer content!
                    if reset {
                        if let Some(sel_mid) = self.dynamic_selected_mid {
                            let max_ts = items
                                .iter()
                                .map(|d| d.pub_ts)
                                .max()
                                .unwrap_or(0)
                                .max(chrono::Utc::now().timestamp());
                            self.settings.dynamic_read_ts.insert(sel_mid, max_ts);
                            self.save_settings();
                            for u in &mut self.dynamic_portal {
                                if u.mid == sel_mid {
                                    u.has_update = false;
                                }
                            }
                        } else {
                            // Main "All Dynamics" feed: check if any followed creator has a post newer than our read ts
                            let mut latest_by_mid: std::collections::HashMap<i64, i64> =
                                std::collections::HashMap::new();
                            for d in &items {
                                if d.author_mid > 0 && d.pub_ts > 0 {
                                    let entry = latest_by_mid.entry(d.author_mid).or_insert(0);
                                    if d.pub_ts > *entry {
                                        *entry = d.pub_ts;
                                    }
                                }
                            }
                            for u in &mut self.dynamic_portal {
                                if let Some(&new_ts) = latest_by_mid.get(&u.mid) {
                                    if let Some(&read_ts) = self.settings.dynamic_read_ts.get(&u.mid) {
                                        u.has_update = new_ts > read_ts;
                                    }
                                }
                            }
                        }
                        self.dynamic_items = items;
                    } else {
                        self.dynamic_items.extend(items);
                    }
                    self.dynamic_offset = offset;
                    self.dynamic_has_more = has_more;
                }
                AppEvt::DynamicPortalLoaded(mut ups) => {
                    // Suppress already-read creator dots across restarts unless a newer post is detected
                    let mut latest_by_mid: std::collections::HashMap<i64, i64> =
                        std::collections::HashMap::new();
                    for d in &self.dynamic_items {
                        if d.author_mid > 0 && d.pub_ts > 0 {
                            let entry = latest_by_mid.entry(d.author_mid).or_insert(0);
                            if d.pub_ts > *entry {
                                *entry = d.pub_ts;
                            }
                        }
                    }
                    for u in &mut ups {
                        if u.mid > 0 {
                            self.followed_mids.insert(u.mid);
                        }
                        if let Some(&read_ts) = self.settings.dynamic_read_ts.get(&u.mid) {
                            let has_newer = latest_by_mid
                                .get(&u.mid)
                                .copied()
                                .map(|ts| ts > read_ts)
                                .unwrap_or(false);
                            u.has_update = has_newer;
                        }
                    }
                    self.dynamic_portal = ups;
                }
                AppEvt::TrendingLoaded(list) => self.search_trending = list,
                AppEvt::SearchVideoLoaded { items, total, reset } => {
                    self.loading_more_search = false;
                    self.search_total = total;
                    merge_dedup_videos(&mut self.search_videos, items, reset);
                    if reset {
                        self.search_page = 2;
                    } else {
                        self.search_page += 1;
                    }
                }
                AppEvt::SearchLiveLoaded { items, total, reset } => {
                    self.loading_more_search = false;
                    self.search_total = total;
                    merge_dedup_live_rooms(&mut self.search_lives, items, reset);
                    if reset {
                        self.search_page = 2;
                    } else {
                        self.search_page += 1;
                    }
                }
                AppEvt::SearchBangumiLoaded { items, reset } => {
                    self.loading_more_search = false;
                    merge_dedup_bangumis(&mut self.search_bangumis, items, reset);
                    if reset {
                        self.search_page = 2;
                    } else {
                        self.search_page += 1;
                    }
                }
                AppEvt::SearchUserLoaded { items, total, reset } => {
                    self.loading_more_search = false;
                    self.search_total = total;
                    if reset {
                        self.search_users = items;
                        self.search_page = 2;
                    } else {
                        self.search_users.extend(items);
                        self.search_page += 1;
                    }
                }
                AppEvt::BangumiDetailLoaded(d) => self.bangumi_detail = Some(d),
                AppEvt::HistoryVideoLoaded { items, reset } => {
                    self.loading_more_history = false;
                    if reset {
                        self.history_videos = items;
                        self.history_page = 2;
                    } else {
                        self.history_videos.extend(items);
                        self.history_page += 1;
                    }
                }
                AppEvt::HistoryLiveLoaded { items, view_at, max_id, reset } => {
                    self.history_live_view_at = view_at;
                    self.history_live_max = max_id;
                    if reset {
                        self.history_lives = items;
                    } else {
                        self.history_lives.extend(items);
                    }
                }
                AppEvt::FavFoldersLoaded(folders) => {
                    if self.fav_selected_id == 0 {
                        if let Some(first) = folders.first() {
                            self.fav_selected_id = first.id;
                            self.send(AppCmd::LoadFavFolderVideos {
                                media_id: first.id,
                                keyword: String::new(),
                                page: 1,
                            });
                        }
                    }
                    self.fav_folders = folders;
                }
                AppEvt::FavVideosLoaded { items, total, .. } => {
                    self.fav_loading = false;
                    self.fav_videos = items;
                    self.fav_total = total;
                }
                AppEvt::WatchLaterLoaded(items) => self.watch_later_items = items,
                AppEvt::LocalCacheScanned(files) => self.local_cache_files = files,
                AppEvt::SubscriptionsLoaded { tab, folders, bangumis } => {
                    if tab == 0 {
                        self.sub_folders = folders;
                    } else {
                        self.sub_bangumis = bangumis;
                    }
                }
                AppEvt::UnreadLoaded(u) => self.unread = u,
                AppEvt::ImSessionsLoaded(s) => self.im_sessions = s,
                AppEvt::ImMessagesLoaded {
                    talker_id,
                    messages,
                    prepend,
                } => {
                    if self.im_selected_talker == talker_id {
                        self.im_loading = false;
                        self.im_loading_more = false;
                        if prepend {
                            if messages.is_empty() {
                                self.im_has_more = false;
                            } else {
                                let existing: HashSet<i64> =
                                    self.im_messages.iter().map(|m| m.msg_seqno).collect();
                                let mut older: Vec<ImMessage> = messages
                                    .into_iter()
                                    .filter(|m| !existing.contains(&m.msg_seqno))
                                    .collect();
                                if older.is_empty() {
                                    self.im_has_more = false;
                                } else {
                                    older.extend(self.im_messages.drain(..));
                                    self.im_messages = older;
                                }
                            }
                        } else {
                            self.im_has_more = messages.len() >= 20;
                            self.im_messages = messages;
                        }
                    }
                }
                AppEvt::MsgFeedLoaded { kind, items } => {
                    self.msg_feed_loading = false;
                    match kind.as_str() {
                        "reply" => self.msg_feed_reply = items,
                        "at" => self.msg_feed_at = items,
                        "like" => self.msg_feed_like = items,
                        _ => {}
                    }
                }
                AppEvt::UserSpaceLoaded(u) => self.space_user = Some(u),
                AppEvt::SpaceVideosLoaded { items, total } => {
                    self.space_videos = items;
                    self.space_video_total = total;
                }
                AppEvt::SpaceCollectionsLoaded(c) => self.space_collections = c,
                AppEvt::CollectionArchivesLoaded { items, .. } => self.collection_archives = items,
                AppEvt::FollowingsLoaded { items, .. } => {
                    for u in &items {
                        if u.mid > 0 {
                            self.followed_mids.insert(u.mid);
                        }
                    }
                    self.center_followings = items;
                }
                AppEvt::FollowersLoaded { items, .. } => self.center_followers = items,
                AppEvt::BlacklistImported(names) => {
                    let mut added = 0;
                    for n in names {
                        if !n.is_empty() && !self.settings.filter_blocked_ups.contains(&n) {
                            self.settings.filter_blocked_ups.push(n);
                            added += 1;
                        }
                    }
                    self.save_settings();
                    self.show_toast(format!("已从 B 站黑名单导入 {} 位 UP 主", added));
                }
                AppEvt::VideoPrepared {
                    detail,
                    cid,
                    playurl,
                    related,
                    subtitles,
                    chapters,
                    danmaku,
                    videoshot,
                    sponsors,
                } => {
                    // Stop previous live WS if any
                    if let Some(cancel) = self.player.live_ws_cancel.take() {
                        let _ = cancel.send(());
                    }
                    self.player.window_open = true;
                    self.player.loading_bvid = None;
                    self.player.loading_title.clear();
                    self.player.last_load_error = None;
                    self.player.kind = PlayerKind::Video;
                    self.player.current_cid = cid;
                    self.player.current_qn = playurl.quality;
                    self.player.related = related;
                    self.player.subtitles = subtitles.clone();
                    self.player.subtitle_cues.clear();
                    self.player.active_subtitle = None;
                    self.player.chapters = chapters;
                    self.player.videoshot = videoshot;
                    self.player.sponsors = sponsors;
                    self.player.skipped_sponsor_uuids.clear();
                    self.player.danmaku_engine.load_vod(danmaku);
                    if !self.player.window_open || self.player.closing {
                        return;
                    }
                    self.player.autoplay_countdown = None;

                    // Start libmpv playback
                    let start_sec = if self.settings.auto_resume {
                        self.progress_store
                            .get(&detail.bvid, cid)
                            .or_else(|| {
                                if playurl.last_play_cid == cid && playurl.last_play_time_ms > 0 {
                                    Some(playurl.last_play_time_ms as f64 / 1000.0)
                                } else {
                                    None
                                }
                            })
                            .and_then(|s| clamp_resume_sec(s, detail.duration_sec as f64))
                    } else {
                        None
                    };

                    self.start_mpv_from_playurl(&detail.bvid, &playurl, start_sec);
                    self.player.playurl = Some(playurl);
                    if !self.player.window_open || self.player.closing {
                        return;
                    }
                    self.player.autoplay_countdown = None;
                    self.player.autoplay_cancelled_for_cid = None;
                    self.player.video_loaded_at = Instant::now();

                    // Auto-load preferred subtitle if enabled
                    if self.settings.subtitle_enabled {
                        if let Some(tr) = subtitles
                            .iter()
                            .find(|t| t.lan == self.settings.subtitle_lan)
                            .or_else(|| subtitles.first())
                            .cloned()
                        {
                            self.send(AppCmd::LoadSubtitleTrack(tr));
                        }
                    }

                    let aid = detail.aid;
                    self.player.detail = Some(detail);
                    self.load_comments(aid, 1, self.player.comment_mode, true);
                }
                AppEvt::VideoExtrasLoaded {
                    bvid,
                    cid,
                    related,
                    subtitles,
                    chapters,
                    danmaku,
                    videoshot,
                    sponsors,
                } => {
                    let matches_cur = self
                        .player
                        .detail
                        .as_ref()
                        .is_some_and(|d| d.bvid == bvid && self.player.current_cid == cid);
                    if matches_cur {
                        self.player.related = related;
                        self.player.chapters = chapters;
                        self.player.videoshot = videoshot;
                        self.player.sponsors = sponsors;
                        self.player.danmaku_engine.load_vod(danmaku);
                        if self.settings.subtitle_enabled && self.player.active_subtitle.is_none() {
                            if let Some(tr) = subtitles
                                .iter()
                                .find(|t| t.lan == self.settings.subtitle_lan)
                                .or_else(|| subtitles.first())
                                .cloned()
                            {
                                self.send(AppCmd::LoadSubtitleTrack(tr));
                            }
                        }
                        self.player.subtitles = subtitles;
                    }
                }
                AppEvt::VideoQualitySwitched(playurl) => {
                    if !self.player.window_open || self.player.closing {
                        return;
                    }
                    let cur_pos = self.mpv.as_ref().map(|m| m.state().position);
                    let bvid = self
                        .player
                        .detail
                        .as_ref()
                        .map(|d| d.bvid.clone())
                        .unwrap_or_default();
                    self.player.current_qn = playurl.quality;
                    self.start_mpv_from_playurl(&bvid, &playurl, cur_pos);
                    self.player.playurl = Some(playurl);
                }
                AppEvt::VideoLoadFailed(err) => {
                    self.player.loading_bvid = None;
                    self.player.last_load_error = Some(err.clone());
                    self.show_toast(err);
                }
                AppEvt::LivePrepared { room, play_info } => {
                    if !self.player.window_open || self.player.closing {
                        return;
                    }
                    if let Some(cancel) = self.player.live_ws_cancel.take() {
                        let _ = cancel.send(());
                    }
                    self.player.window_open = true;
                    self.player.kind = PlayerKind::Live;
                    self.player.live_chat.clear();
                    self.player.danmaku_engine.clear();
                    let room_id = room.room_id;

                    if let Some(mpv) = &self.mpv {
                        if !play_info.stream_urls.is_empty() {
                            let headers = MediaHeaders {
                                referer: format!("https://live.bilibili.com/{}", room_id),
                                ..Default::default()
                            };
                            let _ = mpv.set_audio_only(false);
                            let _ = mpv.load_live_candidates(&play_info.stream_urls, &headers);
                        }
                    }

                    // Start live danmaku WebSocket stream
                    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
                    self.player.live_ws_cancel = Some(cancel_tx);
                    let (dm_tx, mut dm_rx) = mpsc::unbounded_channel();
                    let c = self.client.clone();
                    let evt_tx = self.evt_tx.clone();
                    let egui_ctx = ctx.clone();
                    self.rt.spawn(async move {
                        let _ = c.run_live_danmaku_stream(room_id, dm_tx, cancel_rx).await;
                    });
                    self.rt.spawn(async move {
                        while let Some(msg) = dm_rx.recv().await {
                            let _ = evt_tx.send(AppEvt::LiveDanmakuReceived(msg));
                            egui_ctx.request_repaint();
                        }
                    });

                    self.player.live_room = Some(room);
                    self.player.live_play_info = Some(play_info);
                }
                AppEvt::LiveHistoryLoaded(hist) => {
                    if self.player.live_chat.is_empty() {
                        self.player.live_chat = hist;
                    } else {
                        let mut merged = hist;
                        merged.extend(self.player.live_chat.drain(..));
                        if merged.len() > 300 {
                            let drop_n = merged.len() - 300;
                            merged.drain(0..drop_n);
                        }
                        self.player.live_chat = merged;
                    }
                }
                AppEvt::LiveDanmakuReceived(msg) => {
                    self.player.danmaku_engine.push_live(msg.clone());
                    self.player.live_chat.push(msg);
                    if self.player.live_chat.len() > 300 {
                        let drop_n = self.player.live_chat.len() - 300;
                        self.player.live_chat.drain(0..drop_n);
                    }
                }
                AppEvt::CommentsLoaded { target, oid, page, reset } => match target {
                    CommentTarget::Player => {
                        self.player.loading_more_comments = false;
                        self.player.comment_total = page.total_count;
                        self.player.comment_next_cursor = page.next_cursor;
                        self.player.comment_is_end = page.is_end;
                        if reset {
                            let mut all = page.top_comments;
                            all.extend(page.replies);
                            merge_dedup_comments(&mut self.player.comments, all, true);
                            self.player.expanded_replies.clear();
                            self.player.expanded_comment_texts.clear();
                            self.player.loading_replies.clear();
                            self.player.reply_pages.clear();
                            self.player.reply_has_more.clear();
                            self.player.inline_reply_target = None;
                            self.player.inline_reply_input.clear();
                        } else {
                            merge_dedup_comments(&mut self.player.comments, page.replies, false);
                        }
                    }
                    CommentTarget::Dynamic => {
                        if self.dyn_comments.oid != oid {
                            continue;
                        }
                        self.dyn_comments.loading = false;
                        self.dyn_comments.loading_more = false;
                        if page.total_count > 0 || reset {
                            self.dyn_comments.total = page.total_count;
                        }
                        self.dyn_comments.next_cursor = page.next_cursor;
                        self.dyn_comments.is_end = page.is_end;
                        if reset {
                            let mut all = page.top_comments;
                            all.extend(page.replies);
                            merge_dedup_comments(&mut self.dyn_comments.comments, all, true);
                            self.dyn_comments.expanded_replies.clear();
                            self.dyn_comments.expanded_comment_texts.clear();
                            self.dyn_comments.loading_replies.clear();
                            self.dyn_comments.reply_pages.clear();
                            self.dyn_comments.reply_has_more.clear();
                            self.dyn_comments.inline_reply_target = None;
                            self.dyn_comments.inline_reply_input.clear();
                        } else {
                            merge_dedup_comments(&mut self.dyn_comments.comments, page.replies, false);
                        }
                    }
                },
                AppEvt::CommentActionResult {
                    target: _,
                    rpid: _,
                    ok,
                    err,
                    deleted,
                } => {
                    if !ok {
                        if let Some(e) = err {
                            self.show_toast(format!("评论操作失败: {}", e));
                        }
                    } else if deleted {
                        self.show_toast("评论已删除");
                    }
                }
                AppEvt::SubRepliesLoaded {
                    target,
                    root_rpid,
                    page,
                    replies,
                } => match target {
                    CommentTarget::Player => {
                        self.player.loading_replies.remove(&root_rpid);
                        let has_more = replies.len() >= 20;
                        self.player.reply_pages.insert(root_rpid, page);
                        self.player.reply_has_more.insert(root_rpid, has_more);
                        if page <= 1 {
                            self.player.expanded_replies.insert(root_rpid, replies);
                        } else {
                            self.player
                                .expanded_replies
                                .entry(root_rpid)
                                .or_default()
                                .extend(replies);
                        }
                    }
                    CommentTarget::Dynamic => {
                        self.dyn_comments.loading_replies.remove(&root_rpid);
                        let has_more = replies.len() >= 20;
                        self.dyn_comments.reply_pages.insert(root_rpid, page);
                        self.dyn_comments.reply_has_more.insert(root_rpid, has_more);
                        if page <= 1 {
                            self.dyn_comments.expanded_replies.insert(root_rpid, replies);
                        } else {
                            self.dyn_comments
                                .expanded_replies
                                .entry(root_rpid)
                                .or_default()
                                .extend(replies);
                        }
                    }
                },
                AppEvt::CardVideoshotLoaded { aid, data } => {
                    self.pending_videoshots.remove(&aid);
                    if self.videoshot_cache.len() > 64 {
                        self.videoshot_cache.clear();
                    }
                    self.videoshot_cache.insert(aid, data);
                }
                AppEvt::CardHoverPreviewReady {
                    aid,
                    bvid,
                    playurl,
                    videoshot,
                    subtitle_cues,
                } => {
                    self.pending_videoshots.remove(&aid);
                    if let Some(vs) = videoshot {
                        if self.videoshot_cache.len() > 64 {
                            self.videoshot_cache.clear();
                        }
                        self.videoshot_cache.insert(aid, Some(vs));
                    }
                    let still_same = self
                        .hover_preview
                        .as_ref()
                        .is_some_and(|hp| hp.aid == aid);
                    if still_same {
                        if let Some(ref mut hp) = self.hover_preview {
                            hp.subtitle_cues = subtitle_cues;
                            hp.stream_loaded = playurl.is_some();
                        }
                        if let Some(pu) = playurl {
                            self.start_hover_mpv_from_playurl(ctx, &bvid, &pu);
                        }
                    }
                }
                AppEvt::UpFaceLoaded { mid, face } => {
                    self.pending_up_faces.remove(&mid);
                    if self.up_face_cache.len() > 500 {
                        self.up_face_cache.clear();
                    }
                    self.up_face_cache.insert(mid, face);
                }
                AppEvt::EmotesLoaded(pkgs) => self.player.emotes = pkgs,
                AppEvt::SubtitleCuesLoaded { track, cues } => {
                    self.player.active_subtitle = Some(track);
                    self.player.subtitle_cues = cues;
                }
                AppEvt::DownloadUpdated(prog) => {
                    if prog.done {
                        if let Some(ref e) = prog.error {
                            self.show_toast(format!("下载失败: {}", e));
                        } else {
                            self.show_toast(format!("下载完成: {}", prog.title));
                        }
                    }
                    self.active_download = Some(prog);
                }
                AppEvt::ImageFetched { url, size, rgba } => {
                    self.pending_images.remove(&url);
                    self.ready_images.push_back((url, size, rgba));
                }
                AppEvt::ImageFailed(url) => {
                    self.pending_images.remove(&url);
                    if self.failed_images.len() > 256 {
                        self.failed_images.clear();
                    }
                    self.failed_images.insert(url);
                }
                AppEvt::UgcSeasonFavResult {
                    season_id,
                    fav,
                    title,
                    err,
                } => {
                    if let Some(e) = err {
                        if let Some(s) = self
                            .player
                            .detail
                            .as_mut()
                            .and_then(|d| d.ugc_season.as_mut())
                        {
                            if s.id == season_id {
                                s.is_subscribed = !fav;
                            }
                        }
                        self.show_toast(format!("操作合集订阅失败: {}", e));
                    } else {
                        if let Some(s) = self
                            .player
                            .detail
                            .as_mut()
                            .and_then(|d| d.ugc_season.as_mut())
                        {
                            if s.id == season_id {
                                s.is_subscribed = fav;
                            }
                        }
                        self.show_toast(if fav {
                            format!("已订阅合集「{}」", title)
                        } else {
                            format!("已取消订阅合集「{}」", title)
                        });
                    }
                }
            }
        }

        // Time-budgeted fast GPU texture uploads: upload up to 20 decoded images per frame
        // within a 4.0ms budget so an entire 30-card grid pops in almost instantaneously!
        const MAX_UPLOADS_PER_FRAME: usize = 20;
        const MAX_CACHED_TEXTURES: usize = 640;
        let upload_start = Instant::now();
        let mut uploaded = 0usize;
        while uploaded < MAX_UPLOADS_PER_FRAME
            && (uploaded == 0 || upload_start.elapsed() < Duration::from_millis(4))
        {
            let Some((url, size, rgba)) = self.ready_images.pop_front() else {
                break;
            };
            if self.textures.contains_key(&url) {
                continue;
            }
            while self.textures.len() >= MAX_CACHED_TEXTURES {
                if let Some(old_url) = self.texture_order.pop_front() {
                    if let Some(old_handle) = self.textures.remove(&old_url) {
                        self.texture_loaded_at.remove(&old_handle.id());
                    }
                } else {
                    break;
                }
            }
            let img = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
            let handle = ctx.load_texture(url.clone(), img, egui::TextureOptions::LINEAR);
            self.texture_loaded_at.insert(handle.id(), Instant::now());
            self.textures.insert(url.clone(), handle);
            self.texture_order.push_back(url);
            uploaded += 1;
        }
        if !self.ready_images.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Smooth cubic ease-out opacity fade-in (`0.0 -> 1.0` over 320ms) when a newly decoded
    /// thumbnail / cover texture finishes loading, eliminating jarring solid-to-image pops.
    pub fn texture_fade_alpha(&self, tid: egui::TextureId, ctx: &egui::Context) -> f32 {
        const FADE_DUR: f32 = 0.32;
        let Some(t0) = self.texture_loaded_at.get(&tid) else {
            return 1.0;
        };
        let raw = (t0.elapsed().as_secs_f32() / FADE_DUR).clamp(0.0, 1.0);
        if raw < 1.0 {
            ctx.request_repaint();
            1.0 - (1.0 - raw).powi(3)
        } else {
            1.0
        }
    }

    fn start_mpv_from_playurl(&self, bvid: &str, playurl: &PlayUrlResult, start_sec: Option<f64>) {
        let Some(mpv) = &self.mpv else {
            return;
        };
        let headers = MediaHeaders {
            referer: format!("https://www.bilibili.com/video/{}", bvid),
            ..Default::default()
        };
        let preferred_host = self.settings.effective_cdn_host();

        if let Some(v) = select_best_video_stream(
            &playurl.video_streams,
            self.settings.effective_request_qn(),
            self.settings.prefer_hevc,
        ) {
            let mut v_urls = vec![v.base_url.clone()];
            v_urls.extend(v.backup_urls.clone());
            // Always order CDN mirrors so Akamai (which returns 403 to libmpv) is demoted
            // behind bilivideo mirrors, and pass the FULL list for automatic backup fallback!
            let v_filtered = if self.settings.block_pcdn {
                filter_cdn_urls(&v_urls, preferred_host)
            } else {
                // Keep PCDN if user disabled blocking, but still demote Akamai behind bilivideo mirrors
                let (mut ok, mut ak): (Vec<String>, Vec<String>) = v_urls
                    .into_iter()
                    .partition(|u| {
                        let l = u.to_ascii_lowercase();
                        !l.contains("akamaized.net") && !l.contains("mirrorakam")
                    });
                ok.append(&mut ak);
                ok
            };
            let pref_audio = if self.settings.preferred_audio_tier > 0 {
                Some(self.settings.preferred_audio_tier)
            } else {
                None
            };
            let a_filtered: Vec<String> = select_best_audio_stream(&playurl.audio_streams, pref_audio)
                .map(|a| {
                    let mut a_urls = vec![a.base_url.clone()];
                    a_urls.extend(a.backup_urls.clone());
                    if self.settings.block_pcdn {
                        filter_cdn_urls(&a_urls, preferred_host)
                    } else {
                        let (mut ok, mut ak): (Vec<String>, Vec<String>) = a_urls
                            .into_iter()
                            .partition(|u| {
                                let l = u.to_ascii_lowercase();
                                !l.contains("akamaized.net") && !l.contains("mirrorakam")
                            });
                        ok.append(&mut ak);
                        ok
                    }
                })
                .unwrap_or_default();

            if !v_filtered.is_empty() {
                if self.player.listen_mode {
                    let _ = mpv.set_audio_only(true);
                    if !a_filtered.is_empty() {
                        let _ = mpv.load_dash_candidates(&a_filtered, &[], start_sec, &headers);
                        return;
                    }
                } else {
                    let _ = mpv.set_audio_only(false);
                }
                let _ = mpv.load_dash_candidates(&v_filtered, &a_filtered, start_sec, &headers);
                return;
            }
        }

        if let Some(ref durl) = playurl.durl_url {
            let _ = mpv.set_audio_only(self.player.listen_mode);
            let _ = mpv.load_dash(durl, None, start_sec, &headers);
        }
    }

    pub fn open_video(&mut self, bvid: String, cid: i64) {
        if bvid.is_empty() {
            return;
        }
        self.stop_hover_preview();
        let was_open = self.player.window_open && !self.player.closing;
        self.player.loading_bvid = Some(bvid.clone());
        self.player.last_load_error = None;
        self.player.desc_expanded = false;
        self.player.clear_video_frame_requested = true;
        self.player.closing = false;
        self.player.close_started = None;
        if !was_open {
            self.player.open_started = Some(Instant::now());
            self.player.viewport_warmup_frames = 0;
        } else {
            crate::platform::focus_player_window();
        }
        if let Some(mpv) = &self.mpv {
            let _ = mpv.stop();
        }
        self.player.history_stack.push(PlayerTarget::Video {
            bvid: bvid.clone(),
            cid,
        });
        self.player.window_open = true;
        self.send(AppCmd::PlayVideo {
            bvid,
            cid,
            record_history: true,
        });
    }

    pub fn open_live(&mut self, room_id: i64) {
        if room_id <= 0 {
            return;
        }
        self.stop_hover_preview();
        let was_open = self.player.window_open && !self.player.closing;
        self.player.clear_video_frame_requested = true;
        self.player.closing = false;
        self.player.close_started = None;
        if !was_open {
            self.player.open_started = Some(Instant::now());
            self.player.viewport_warmup_frames = 0;
        } else {
            crate::platform::focus_player_window();
        }
        if let Some(mpv) = &self.mpv {
            let _ = mpv.stop();
        }
        self.player
            .history_stack
            .push(PlayerTarget::Live { room_id });
        self.player.window_open = true;
        self.send(AppCmd::PlayLive {
            room_id,
            record_history: true,
        });
    }

    pub fn open_local(&mut self, path: PathBuf) {
        self.stop_hover_preview();
        let was_open = self.player.window_open && !self.player.closing;
        self.player.clear_video_frame_requested = true;
        self.player.closing = false;
        self.player.close_started = None;
        if !was_open {
            self.player.open_started = Some(Instant::now());
            self.player.viewport_warmup_frames = 0;
        } else {
            crate::platform::focus_player_window();
        }
        self.player
            .history_stack
            .push(PlayerTarget::Local { path: path.clone() });
        self.player.window_open = true;
        self.player.kind = PlayerKind::Local;
        self.player.local_path = Some(path.clone());
        self.player.danmaku_engine.clear();
        if let Some(mpv) = &self.mpv {
            let _ = mpv.set_audio_only(false);
            let _ = mpv.load_local(&path.to_string_lossy(), None);
        }
    }

    pub fn open_user_space(&mut self, mid: i64) {
        if mid <= 0 {
            return;
        }
        self.embedded_stack.push(EmbeddedPage::UserSpace(mid));
        self.space_tab = 0;
        self.space_video_page = 1;
        self.space_video_kw.clear();
        self.send(AppCmd::OpenUserSpace(mid));
    }

    pub fn open_bangumi(&mut self, season_id: i64) {
        if season_id <= 0 {
            return;
        }
        self.embedded_stack.push(EmbeddedPage::Bangumi(season_id));
        self.send(AppCmd::OpenBangumi(season_id));
    }
}

async fn handle_cmd(
    cmd: AppCmd,
    client: Arc<BiliClient>,
    paths: AppPaths,
    settings: AppSettings,
    tx: mpsc::UnboundedSender<AppEvt>,
    ctx: egui::Context,
) {
    let send = |ev: AppEvt| {
        let _ = tx.send(ev);
        ctx.request_repaint();
    };

    match cmd {
        AppCmd::InitSession => {
            let _ = client.ensure_buvid().await;
            if let Ok(info) = client.get_nav().await {
                send(AppEvt::NavLoaded(info));
            }
        }
        AppCmd::StartQrLogin => match client.qr_generate().await {
            Ok(s) => send(AppEvt::QrGenerated(s)),
            Err(e) => send(AppEvt::Toast(format!("获取二维码失败: {}", e))),
        },
        AppCmd::PollQrLogin(key) => {
            if let Ok(st) = client.qr_poll(&key).await {
                send(AppEvt::QrStatus(st));
            }
        }
        AppCmd::Logout => {
            let mut c = client.cookies();
            c.clear_auth_keep_buvid();
            client.set_cookies(c.clone());
            let _ = SessionStore::save(&paths, &c);
            send(AppEvt::NavLoaded(NavUserInfo::default()));
            send(AppEvt::Toast("已退出登录".into()));
        }
        AppCmd::LoadRecommend {
            reset,
            fresh_idx,
            app_idx,
            last_aids,
        } => {
            if settings.recommend_source == RecommendSource::App {
                match client.get_recommend_app(reset, app_idx).await {
                    Ok((items, next_idx)) => send(AppEvt::RecommendLoaded {
                        items,
                        reset,
                        app_idx: next_idx,
                    }),
                    Err(e) => {
                        send(AppEvt::RecommendLoaded {
                            items: Vec::new(),
                            reset: false,
                            app_idx,
                        });
                        send(AppEvt::Toast(format!("推荐加载失败: {}", e)));
                    }
                }
            } else {
                match client.get_recommend_web(fresh_idx.max(1), &last_aids).await {
                    Ok(items) => send(AppEvt::RecommendLoaded {
                        items,
                        reset,
                        app_idx: 0,
                    }),
                    Err(e) => {
                        send(AppEvt::RecommendLoaded {
                            items: Vec::new(),
                            reset: false,
                            app_idx: 0,
                        });
                        send(AppEvt::Toast(format!("推荐加载失败: {}", e)));
                    }
                }
            }
        }
        AppCmd::LoadPopular { reset, page } => {
            match client.get_popular(page.max(1)).await {
                Ok(items) => send(AppEvt::PopularLoaded { items, reset }),
                Err(_) => send(AppEvt::PopularLoaded {
                    items: Vec::new(),
                    reset: false,
                }),
            }
        }
        AppCmd::LoadLiveHome {
            parent_area,
            area,
            page,
            reset,
        } => {
            let (following, rooms_res) = if reset {
                let (f, r) = tokio::join!(
                    client.get_following_live_rooms(),
                    client.get_live_room_list(parent_area, area, page.max(1)),
                );
                (f.unwrap_or_default(), r)
            } else {
                (
                    Vec::new(),
                    client.get_live_room_list(parent_area, area, page.max(1)).await,
                )
            };
            match rooms_res {
                Ok(rooms) => send(AppEvt::LiveHomeLoaded {
                    rooms,
                    following,
                    reset,
                }),
                Err(_) => send(AppEvt::LiveHomeLoaded {
                    rooms: Vec::new(),
                    following,
                    reset: false,
                }),
            }
        }
        AppCmd::LoadLiveAreas => {
            if let Ok(areas) = client.get_live_areas().await {
                send(AppEvt::LiveAreasLoaded(areas));
            }
        }
        AppCmd::LoadCinema => {
            let (m, tv, d, v) = tokio::join!(
                client.get_bangumi_index(2, 2, 1),
                client.get_bangumi_index(5, 2, 1),
                client.get_bangumi_index(3, 2, 1),
                client.get_bangumi_index(7, 2, 1),
            );
            send(AppEvt::CinemaLoaded {
                movies: m.map(|x| x.0).unwrap_or_default(),
                tv: tv.map(|x| x.0).unwrap_or_default(),
                doc: d.map(|x| x.0).unwrap_or_default(),
                variety: v.map(|x| x.0).unwrap_or_default(),
            });
        }
        AppCmd::LoadBangumiHome => {
            let followed = if client.is_logged_in() {
                client
                    .get_bangumi_follow_list(client.uid(), 1, 1)
                    .await
                    .map(|x| x.0)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let index = client
                .get_bangumi_index(1, 2, 1)
                .await
                .map(|x| x.0)
                .unwrap_or_default();
            send(AppEvt::BangumiHomeLoaded { followed, index });
        }
        AppCmd::LoadRegion {
            tid,
            display_id,
            reset,
            ..
        } => {
            if let Ok(items) = client.get_region_feed(tid, display_id.max(1)).await {
                send(AppEvt::RegionLoaded { items, reset });
            }
        }
        AppCmd::LoadDynamic {
            host_mid,
            offset,
            reset,
        } => {
            match client.get_dynamic_feed(offset.as_deref(), host_mid).await {
                Ok(page) => send(AppEvt::DynamicLoaded {
                    items: page.items,
                    offset: page.offset,
                    has_more: page.has_more,
                    reset,
                }),
                Err(_) => send(AppEvt::DynamicLoaded {
                    items: Vec::new(),
                    offset: String::new(),
                    has_more: false,
                    reset: false,
                }),
            }
        }
        AppCmd::LoadDynamicPortal => {
            if let Ok(ups) = client.get_dynamic_portal().await {
                send(AppEvt::DynamicPortalLoaded(ups));
            }
        }
        AppCmd::ThumbDynamic { id, like } => {
            if let Err(e) = client.thumb_dynamic(&id, like).await {
                send(AppEvt::Toast(format!("动态点赞失败: {}", e)));
            }
        }
        AppCmd::LoadTrending => {
            if let Ok(list) = client.get_search_trending().await {
                send(AppEvt::TrendingLoaded(list));
            }
        }
        AppCmd::Search {
            keyword,
            tab,
            order,
            page,
            reset,
        } => {
            let page = page.max(1);
            match tab {
                SearchTab::Video => match client.search_videos(&keyword, page, order).await {
                    Ok((items, total)) => send(AppEvt::SearchVideoLoaded { items, total, reset }),
                    Err(e) => {
                        send(AppEvt::SearchVideoLoaded {
                            items: Vec::new(),
                            total: 0,
                            reset: false,
                        });
                        send(AppEvt::Toast(format!("搜索失败: {}", e)));
                    }
                },
                SearchTab::Live => match client.search_live(&keyword, page).await {
                    Ok((items, total)) => send(AppEvt::SearchLiveLoaded { items, total, reset }),
                    Err(_) => send(AppEvt::SearchLiveLoaded {
                        items: Vec::new(),
                        total: 0,
                        reset: false,
                    }),
                },
                SearchTab::Bangumi => match client.search_bangumi(&keyword, page).await {
                    Ok(items) => send(AppEvt::SearchBangumiLoaded { items, reset }),
                    Err(_) => send(AppEvt::SearchBangumiLoaded {
                        items: Vec::new(),
                        reset: false,
                    }),
                },
                SearchTab::User => match client.search_users(&keyword, page).await {
                    Ok((items, total)) => send(AppEvt::SearchUserLoaded { items, total, reset }),
                    Err(_) => send(AppEvt::SearchUserLoaded {
                        items: Vec::new(),
                        total: 0,
                        reset: false,
                    }),
                },
            }
        }
        AppCmd::OpenBangumi(sid) => {
            if let Ok(d) = client.get_bangumi_season_detail(sid).await {
                send(AppEvt::BangumiDetailLoaded(d));
            }
        }
        AppCmd::ToggleBangumiFollow { season_id, follow } => {
            match client.set_bangumi_follow(season_id, follow).await {
                Ok(_) => send(AppEvt::Toast(if follow { "已追番" } else { "已取消追番" }.into())),
                Err(e) => send(AppEvt::Toast(format!("操作失败: {}", e))),
            }
        }
        AppCmd::LoadHistoryVideo { page, reset } => {
            match client.get_video_history(page.max(1)).await {
                Ok(items) => send(AppEvt::HistoryVideoLoaded { items, reset }),
                Err(_) => send(AppEvt::HistoryVideoLoaded {
                    items: Vec::new(),
                    reset: false,
                }),
            }
        }
        AppCmd::LoadHistoryLive { reset } => {
            if let Ok((items, va, mx)) = client.get_live_history(0, 0).await {
                send(AppEvt::HistoryLiveLoaded {
                    items,
                    view_at: va,
                    max_id: mx,
                    reset,
                });
            }
        }
        AppCmd::DeleteHistoryItem(kid) => {
            if client.delete_history_item(&kid).await.is_ok() {
                send(AppEvt::Toast("已删除历史记录".into()));
            }
        }
        AppCmd::ClearHistory => {
            if client.clear_history().await.is_ok() {
                send(AppEvt::HistoryVideoLoaded {
                    items: Vec::new(),
                    reset: true,
                });
                send(AppEvt::Toast("已清空历史记录".into()));
            }
        }
        AppCmd::LoadFavFolders => {
            if client.is_logged_in() {
                if let Ok(folders) = client.get_created_fav_folders(client.uid(), None).await {
                    send(AppEvt::FavFoldersLoaded(folders));
                }
            }
        }
        AppCmd::LoadFavFolderVideos {
            media_id,
            keyword,
            page,
        } => {
            if let Ok((items, total, has_more)) =
                client.get_fav_folder_videos(media_id, page, &keyword).await
            {
                send(AppEvt::FavVideosLoaded {
                    items,
                    total,
                    has_more,
                });
            }
        }
        AppCmd::CreateFavFolder { title, is_private } => {
            match client.create_fav_folder(&title, is_private).await {
                Ok(_) => {
                    send(AppEvt::Toast(format!("已新建收藏夹「{}」", title)));
                    if let Ok(folders) = client.get_created_fav_folders(client.uid(), None).await {
                        send(AppEvt::FavFoldersLoaded(folders));
                    }
                }
                Err(e) => send(AppEvt::Toast(format!("创建失败: {}", e))),
            }
        }
        AppCmd::DeleteFavFolder(id) => {
            if client.delete_fav_folder(id).await.is_ok() {
                send(AppEvt::Toast("已删除收藏夹".into()));
                if let Ok(folders) = client.get_created_fav_folders(client.uid(), None).await {
                    send(AppEvt::FavFoldersLoaded(folders));
                }
            }
        }
        AppCmd::BatchRemoveFav { media_id, aids } => {
            if client.batch_del_fav_resources(media_id, &aids).await.is_ok() {
                send(AppEvt::Toast("已移出收藏".into()));
            }
        }
        AppCmd::LoadWatchLater => {
            if let Ok(items) = client.get_watch_later().await {
                send(AppEvt::WatchLaterLoaded(items));
            }
        }
        AppCmd::AddWatchLater(aid) => match client.add_watch_later(aid).await {
            Ok(_) => send(AppEvt::Toast("已加入稍后再看".into())),
            Err(e) => send(AppEvt::Toast(format!("添加失败: {}", e))),
        },
        AppCmd::RemoveWatchLater(aid) => {
            if client.remove_watch_later(aid).await.is_ok() {
                send(AppEvt::Toast("已移出稍后再看".into()));
                if let Ok(items) = client.get_watch_later().await {
                    send(AppEvt::WatchLaterLoaded(items));
                }
            }
        }
        AppCmd::ClearWatchLater => {
            if client.clear_watch_later().await.is_ok() {
                send(AppEvt::WatchLaterLoaded(Vec::new()));
                send(AppEvt::Toast("已清空稍后再看".into()));
            }
        }
        AppCmd::ScanLocalCache => {
            let dir = settings.effective_download_dir(&paths);
            let files = bili_core::scan_local_media_files(&dir);
            send(AppEvt::LocalCacheScanned(files));
        }
        AppCmd::LoadSubscriptions { tab, page } => {
            if !client.is_logged_in() {
                return;
            }
            if tab == 0 {
                if let Ok((folders, _)) = client.get_collected_folders(client.uid(), page).await {
                    send(AppEvt::SubscriptionsLoaded {
                        tab,
                        folders,
                        bangumis: Vec::new(),
                    });
                }
            } else {
                let ftype = if tab == 1 { 1 } else { 2 };
                if let Ok((bangumis, _)) =
                    client.get_bangumi_follow_list(client.uid(), ftype, page).await
                {
                    send(AppEvt::SubscriptionsLoaded {
                        tab,
                        folders: Vec::new(),
                        bangumis,
                    });
                }
            }
        }
        AppCmd::LoadUnread => {
            if let Ok(u) = client.get_unread_summary().await {
                send(AppEvt::UnreadLoaded(u));
            }
        }
        AppCmd::LoadImSessions => {
            if let Ok(s) = client.get_im_sessions().await {
                send(AppEvt::ImSessionsLoaded(s));
            }
        }
        AppCmd::LoadImMessages {
            talker_id,
            end_seqno,
        } => {
            let prepend = end_seqno.is_some();
            if let Ok(messages) = client.fetch_im_messages(talker_id, end_seqno).await {
                if !prepend {
                    if let Some(last) = messages.last() {
                        let _ = client.ack_im_session(talker_id, last.msg_seqno).await;
                    }
                }
                send(AppEvt::ImMessagesLoaded {
                    talker_id,
                    messages,
                    prepend,
                });
            } else {
                send(AppEvt::ImMessagesLoaded {
                    talker_id,
                    messages: Vec::new(),
                    prepend,
                });
            }
        }
        AppCmd::SendImText { talker_id, text } => {
            match client.send_im_text(talker_id, &text).await {
                Ok(_) => {
                    if let Ok(messages) = client.fetch_im_messages(talker_id, None).await {
                        send(AppEvt::ImMessagesLoaded {
                            talker_id,
                            messages,
                            prepend: false,
                        });
                    }
                }
                Err(e) => send(AppEvt::Toast(format!("发送私信失败: {}", e))),
            }
        }
        AppCmd::LoadMsgFeed(kind) => {
            if let Ok(items) = client.get_msg_feed(&kind).await {
                send(AppEvt::MsgFeedLoaded { kind, items });
            }
        }
        AppCmd::OpenUserSpace(mid) => {
            if let Ok(u) = client.get_user_space_info(mid).await {
                send(AppEvt::UserSpaceLoaded(u));
            }
            if let Ok((vids, total)) = client.get_space_videos(mid, 1, "", "pubdate").await {
                send(AppEvt::SpaceVideosLoaded { items: vids, total });
            }
        }
        AppCmd::LoadSpaceVideos {
            mid,
            page,
            keyword,
            order,
        } => {
            if let Ok((items, total)) = client.get_space_videos(mid, page, &keyword, &order).await {
                send(AppEvt::SpaceVideosLoaded { items, total });
            }
        }
        AppCmd::LoadSpaceCollections(mid) => {
            if let Ok(c) = client.get_space_collections(mid, 1).await {
                send(AppEvt::SpaceCollectionsLoaded(c));
            }
        }
        AppCmd::OpenSpaceCollection {
            mid,
            id,
            is_season,
            ..
        } => {
            if let Ok((items, total)) = client.get_collection_archives(mid, id, is_season, 1).await {
                send(AppEvt::CollectionArchivesLoaded { items, total });
            }
        }
        AppCmd::LoadFollowings { mid, page, keyword } => {
            if let Ok((items, total)) = client.get_followings(mid, page, &keyword).await {
                send(AppEvt::FollowingsLoaded { items, total });
            }
        }
        AppCmd::LoadFollowers { mid, page } => {
            if let Ok((items, total)) = client.get_followers(mid, page).await {
                send(AppEvt::FollowersLoaded { items, total });
            }
        }
        AppCmd::ImportBlacklist => {
            if let Ok(list) = client.get_blacklist().await {
                send(AppEvt::BlacklistImported(
                    list.into_iter().map(|(_, n)| n).collect(),
                ));
            }
        }
        AppCmd::PlayVideo { bvid, cid, .. } => {
            let detail = match client.get_video_detail(&bvid).await {
                Ok(d) => d,
                Err(e) => {
                    send(AppEvt::VideoLoadFailed(format!("加载视频信息失败: {}", e)));
                    return;
                }
            };
            let real_cid = if cid > 0 { cid } else { detail.cid };
            let qn = settings.effective_request_qn();
            let playurl = match client.get_playurl(&detail.bvid, real_cid, qn).await {
                Ok(p) => p,
                Err(e) => {
                    send(AppEvt::VideoLoadFailed(format!("获取播放地址失败: {}", e)));
                    return;
                }
            };

            let sponsor_cats = if settings.sponsor_block_enabled {
                settings.sponsor_block_categories.clone()
            } else {
                Vec::new()
            };

            let bvid_bg = detail.bvid.clone();
            let aid_bg = detail.aid;
            let dur_bg = detail.duration_sec;

            // Start playback IMMEDIATELY with detail + playurl (zero blocking on SponsorBlock/danmaku!)
            send(AppEvt::VideoPrepared {
                detail,
                cid: real_cid,
                playurl,
                related: Vec::new(),
                subtitles: Vec::new(),
                chapters: Vec::new(),
                danmaku: Vec::new(),
                videoshot: None,
                sponsors: Vec::new(),
            });

            // Fetch non-blocking extras (related, danmaku, subtitles, chapters, videoshot, sponsorblock) concurrently in background
            let c_bg = client.clone();
            let tx_bg = tx.clone();
            let ctx_bg = ctx.clone();
            tokio::spawn(async move {
                let (related, v2_meta, danmaku, videoshot, sponsors) = tokio::join!(
                    c_bg.get_related_videos(&bvid_bg),
                    c_bg.get_player_v2_meta(&bvid_bg, real_cid),
                    c_bg.get_video_danmaku(real_cid, dur_bg),
                    c_bg.get_videoshot(aid_bg, real_cid),
                    c_bg.get_sponsor_segments(&bvid_bg, real_cid, &sponsor_cats),
                );
                let (subtitles, chapters, _) = v2_meta.unwrap_or_default();
                let _ = tx_bg.send(AppEvt::VideoExtrasLoaded {
                    bvid: bvid_bg,
                    cid: real_cid,
                    related: related.unwrap_or_default(),
                    subtitles,
                    chapters,
                    danmaku: danmaku.unwrap_or_default(),
                    videoshot: videoshot.ok(),
                    sponsors: sponsors.unwrap_or_default(),
                });
                ctx_bg.request_repaint();
            });
        }
        AppCmd::SwitchVideoQuality(qn) => {
            let _ = qn;
        }
        AppCmd::PlayLive { room_id, .. } => {
            let (room, play_info, hist) = tokio::join!(
                client.get_live_room_info(room_id),
                client.get_live_play_info(room_id, 10000),
                client.get_live_danmaku_history(room_id),
            );
            match (room, play_info) {
                (Ok(r), Ok(p)) => {
                    send(AppEvt::LivePrepared {
                        room: r,
                        play_info: p,
                    });
                    if let Ok(h) = hist {
                        if !h.is_empty() {
                            send(AppEvt::LiveHistoryLoaded(h));
                        }
                    }
                }
                (Err(e), _) | (_, Err(e)) => send(AppEvt::Toast(format!("打开直播间失败: {}", e))),
            }
        }
        AppCmd::SwitchLiveQuality(qn) => {
            let _ = qn;
        }
        AppCmd::PlayLocal { .. } => {}
        AppCmd::LoadComments {
            target,
            oid,
            comment_type,
            mode,
            next_cursor,
            reset,
        } => {
            match client
                .get_comments(oid, comment_type, mode, next_cursor)
                .await
            {
                Ok(page) => send(AppEvt::CommentsLoaded { target, oid, page, reset }),
                Err(_) => send(AppEvt::CommentsLoaded {
                    target,
                    oid,
                    page: CommentPage {
                        is_end: true,
                        ..Default::default()
                    },
                    reset: false,
                }),
            }
        }
        AppCmd::LoadSubReplies {
            target,
            oid,
            comment_type,
            root_rpid,
            page,
        } => {
            if let Ok(replies) = client
                .get_comment_replies(oid, comment_type, root_rpid, page)
                .await
            {
                send(AppEvt::SubRepliesLoaded {
                    target,
                    root_rpid,
                    page,
                    replies,
                });
            } else {
                send(AppEvt::SubRepliesLoaded {
                    target,
                    root_rpid,
                    page,
                    replies: Vec::new(),
                });
            }
        }
        AppCmd::PostComment {
            target,
            oid,
            comment_type,
            message,
            root,
            parent,
            pictures,
        } => {
            let mut uploaded = Vec::with_capacity(pictures.len());
            let mut upload_err: Option<String> = None;
            for p in &pictures {
                match client.upload_comment_image(p).await {
                    Ok(info) => uploaded.push(info),
                    Err(e) => {
                        upload_err = Some(format!("图片上传失败: {}", e));
                        break;
                    }
                }
            }
            if let Some(err) = upload_err {
                send(AppEvt::Toast(err));
                return;
            }
            match client
                .post_comment(oid, comment_type, &message, root, parent, &uploaded)
                .await
            {
                Ok(_) => {
                    send(AppEvt::Toast("评论已发送".into()));
                    if let Some(root_rpid) = root {
                        if let Ok(replies) = client
                            .get_comment_replies(oid, comment_type, root_rpid, 1)
                            .await
                        {
                            send(AppEvt::SubRepliesLoaded {
                                target,
                                root_rpid,
                                page: 1,
                                replies,
                            });
                        }
                    } else if let Ok(page) = client.get_comments(oid, comment_type, 2, None).await {
                        send(AppEvt::CommentsLoaded {
                            target,
                            oid,
                            page,
                            reset: true,
                        });
                    }
                }
                Err(e) => send(AppEvt::Toast(format!("发送评论失败: {}", e))),
            }
        }
        AppCmd::LikeComment {
            target,
            oid,
            comment_type,
            rpid,
            like,
        } => match client.like_comment(oid, comment_type, rpid, like).await {
            Ok(_) => send(AppEvt::CommentActionResult {
                target,
                rpid,
                ok: true,
                err: None,
                deleted: false,
            }),
            Err(e) => send(AppEvt::CommentActionResult {
                target,
                rpid,
                ok: false,
                err: Some(e.to_string()),
                deleted: false,
            }),
        },
        AppCmd::DislikeComment {
            target,
            oid,
            comment_type,
            rpid,
            dislike,
        } => match client.dislike_comment(oid, comment_type, rpid, dislike).await {
            Ok(_) => send(AppEvt::CommentActionResult {
                target,
                rpid,
                ok: true,
                err: None,
                deleted: false,
            }),
            Err(e) => send(AppEvt::CommentActionResult {
                target,
                rpid,
                ok: false,
                err: Some(e.to_string()),
                deleted: false,
            }),
        },
        AppCmd::DeleteComment {
            target,
            oid,
            comment_type,
            rpid,
        } => match client.delete_comment(oid, comment_type, rpid).await {
            Ok(_) => send(AppEvt::CommentActionResult {
                target,
                rpid,
                ok: true,
                err: None,
                deleted: true,
            }),
            Err(e) => send(AppEvt::CommentActionResult {
                target,
                rpid,
                ok: false,
                err: Some(e.to_string()),
                deleted: false,
            }),
        },
        AppCmd::LoadCardVideoshot { aid, cid } => {
            let data = client.get_videoshot(aid, cid).await.ok().filter(|v| !v.images.is_empty());
            send(AppEvt::CardVideoshotLoaded { aid, data });
        }
        AppCmd::LoadCardHoverPreview { aid, bvid, cid } => {
            let real_cid = if cid > 0 {
                cid
            } else if !bvid.is_empty() {
                client.get_video_detail(&bvid).await.map(|d| d.cid).unwrap_or(0)
            } else {
                0
            };
            let (pu_res, vs_res, v2_res) = tokio::join!(
                async {
                    if !bvid.is_empty() && real_cid > 0 {
                        client.get_playurl(&bvid, real_cid, 32).await.ok()
                    } else {
                        None
                    }
                },
                client.get_videoshot(aid, real_cid),
                async {
                    if !bvid.is_empty() && real_cid > 0 {
                        client.get_player_v2_meta(&bvid, real_cid).await.ok()
                    } else {
                        None
                    }
                }
            );
            let mut subtitle_cues = Vec::new();
            if let Some((subs, _, _)) = v2_res {
                if let Some(tr) = subs
                    .iter()
                    .find(|t| t.lan.contains("zh") || t.lan.contains("ai-zh"))
                    .or_else(|| subs.first())
                {
                    if let Ok(cues) = client.fetch_subtitle_cues(&tr.url).await {
                        subtitle_cues = cues;
                    }
                }
            }
            send(AppEvt::CardHoverPreviewReady {
                aid,
                bvid,
                playurl: pu_res,
                videoshot: vs_res.ok().filter(|v| !v.images.is_empty()),
                subtitle_cues,
            });
        }
        AppCmd::FetchUpFace(mid) => {
            let face = client.get_user_face(mid).await.unwrap_or_default();
            send(AppEvt::UpFaceLoaded { mid, face });
        }
        AppCmd::LoadEmotes => {
            if let Ok(pkgs) = client.get_emote_packages().await {
                send(AppEvt::EmotesLoaded(pkgs));
            }
        }
        AppCmd::LoadSubtitleTrack(track) => {
            if let Ok(cues) = client.fetch_subtitle_cues(&track.url).await {
                send(AppEvt::SubtitleCuesLoaded { track, cues });
            }
        }
        AppCmd::ToggleVideoLike | AppCmd::GiveVideoCoins { .. } | AppCmd::TripleVideo | AppCmd::DealFavForCurrent { .. } | AppCmd::SendLiveDanmaku(_) | AppCmd::DownloadCurrentVideo { .. } => {
            // Handled via dedicated spawn helpers from UI where current video/room context is known
        }
        AppCmd::ToggleFollowUp { mid, follow } => match client.set_follow_user(mid, follow).await {
            Ok(_) => send(AppEvt::Toast(if follow { "已关注 UP 主" } else { "已取消关注" }.into())),
            Err(e) => send(AppEvt::Toast(format!("操作失败: {}", e))),
        },
        AppCmd::ReportProgress { aid, cid, sec } => {
            let _ = client.report_history(aid, cid, sec).await;
        }
        AppCmd::CopyImageToClipboard { url } => {
            match client.get_bytes(&url, "https://www.bilibili.com/", false).await {
                Ok(bytes) => match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        match copy_rgba_to_windows_clipboard(rgba.width(), rgba.height(), rgba.as_raw()) {
                            Ok(()) => send(AppEvt::Toast("已复制图片到剪贴板".into())),
                            Err(e) => send(AppEvt::Toast(format!("复制图片失败: {}", e))),
                        }
                    }
                    Err(e) => send(AppEvt::Toast(format!("解析图片失败: {}", e))),
                },
                Err(e) => send(AppEvt::Toast(format!("下载图片失败: {}", e))),
            }
        }
        AppCmd::SaveImageAs { url, dest } => {
            match client.get_bytes(&url, "https://www.bilibili.com/", false).await {
                Ok(bytes) => {
                    if let Some(parent) = dest.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::write(&dest, &bytes) {
                        Ok(()) => send(AppEvt::Toast(format!("图片已保存到 {}", dest.display()))),
                        Err(e) => send(AppEvt::Toast(format!("保存图片失败: {}", e))),
                    }
                }
                Err(e) => send(AppEvt::Toast(format!("下载图片失败: {}", e))),
            }
        }
        AppCmd::DownloadImageToDefault { url } => {
            match client.get_bytes(&url, "https://www.bilibili.com/", false).await {
                Ok(bytes) => {
                    let dir = settings.effective_image_download_dir(&paths);
                    if let Err(e) = std::fs::create_dir_all(&dir) {
                        send(AppEvt::Toast(format!("创建图片下载目录失败: {}", e)));
                        return;
                    }
                    let ext = infer_image_ext(&url, &bytes);
                    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
                    let digest = <md5::Md5 as md5::Digest>::digest(url.as_bytes());
                    let short = format!("{:02x}{:02x}{:02x}", digest[0], digest[1], digest[2]);
                    let fname = format!("bili_img_{}_{}.{}", ts, short, ext);
                    let dest = dir.join(&fname);
                    match std::fs::write(&dest, &bytes) {
                        Ok(()) => send(AppEvt::Toast(format!("图片已下载：{}", fname))),
                        Err(e) => send(AppEvt::Toast(format!("写入图片失败: {}", e))),
                    }
                }
                Err(e) => send(AppEvt::Toast(format!("下载图片失败: {}", e))),
            }
        }
        AppCmd::ToggleUgcSeasonFav {
            season_id,
            fav,
            title,
        } => match client.toggle_ugc_season_fav(season_id, fav).await {
            Ok(()) => send(AppEvt::UgcSeasonFavResult {
                season_id,
                fav,
                title,
                err: None,
            }),
            Err(e) => send(AppEvt::UgcSeasonFavResult {
                season_id,
                fav,
                title,
                err: Some(e.to_string()),
            }),
        },
    }
}

fn infer_image_ext(url: &str, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return "png";
    }
    if bytes.starts_with(b"GIF8") {
        return "gif";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "webp";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "jpg";
    }
    let clean = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if clean.ends_with(".png") {
        "png"
    } else if clean.ends_with(".webp") {
        "webp"
    } else if clean.ends_with(".gif") {
        "gif"
    } else if clean.ends_with(".jpeg") {
        "jpeg"
    } else {
        "jpg"
    }
}

#[cfg(windows)]
fn copy_rgba_to_windows_clipboard(width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    use std::ffi::c_void;

    const CF_DIB: u32 = 8;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(h_wnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    let pixel_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "图片尺寸溢出".to_string())?;
    if rgba.len() < pixel_bytes {
        return Err("图片像素数据不完整".into());
    }

    let hdr_size = std::mem::size_of::<BitmapInfoHeader>();
    let total_size = hdr_size + pixel_bytes;

    unsafe {
        let h_mem = GlobalAlloc(GMEM_MOVEABLE, total_size);
        if h_mem.is_null() {
            return Err("分配剪贴板内存失败".into());
        }
        let ptr = GlobalLock(h_mem) as *mut u8;
        if ptr.is_null() {
            GlobalFree(h_mem);
            return Err("锁定剪贴板内存失败".into());
        }

        let hdr = BitmapInfoHeader {
            bi_size: hdr_size as u32,
            bi_width: width as i32,
            bi_height: -(height as i32), // top-down DIB
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0, // BI_RGB
            bi_size_image: pixel_bytes as u32,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };
        std::ptr::copy_nonoverlapping(&hdr as *const BitmapInfoHeader as *const u8, ptr, hdr_size);

        let dst_pixels = std::slice::from_raw_parts_mut(ptr.add(hdr_size), pixel_bytes);
        for (src_px, dst_px) in rgba[..pixel_bytes].chunks_exact(4).zip(dst_pixels.chunks_exact_mut(4)) {
            dst_px[0] = src_px[2]; // B
            dst_px[1] = src_px[1]; // G
            dst_px[2] = src_px[0]; // R
            dst_px[3] = src_px[3]; // A
        }
        GlobalUnlock(h_mem);

        if OpenClipboard(std::ptr::null_mut()) == 0 {
            GlobalFree(h_mem);
            return Err("无法打开系统剪贴板".into());
        }
        EmptyClipboard();
        let res = SetClipboardData(CF_DIB, h_mem);
        CloseClipboard();
        if res.is_null() {
            GlobalFree(h_mem);
            return Err("写入系统剪贴板失败".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn copy_rgba_to_windows_clipboard(_width: u32, _height: u32, _rgba: &[u8]) -> Result<(), String> {
    Err("仅支持 Windows 图片剪贴板".into())
}

impl AppState {
    pub fn spawn_switch_video_quality(&self, bvid: String, cid: i64, qn: i32) {
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        self.rt.spawn(async move {
            match c.get_playurl(&bvid, cid, qn).await {
                Ok(p) => {
                    let _ = tx.send(AppEvt::VideoQualitySwitched(p));
                }
                Err(e) => {
                    let _ = tx.send(AppEvt::Toast(format!("切换清晰度失败: {}", e)));
                }
            }
        });
    }

    pub fn spawn_switch_live_quality(&self, room: LiveRoomItem, qn: i32) {
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        self.rt.spawn(async move {
            match c.get_live_play_info(room.room_id, qn).await {
                Ok(p) => {
                    let _ = tx.send(AppEvt::LivePrepared { room, play_info: p });
                }
                Err(e) => {
                    let _ = tx.send(AppEvt::Toast(format!("切换直播画质失败: {}", e)));
                }
            }
        });
    }

    pub fn spawn_video_like(&mut self) {
        let Some(d) = self.player.detail.as_mut() else { return };
        let target = !d.is_liked;
        d.is_liked = target;
        if target { d.like += 1; } else { d.like = (d.like - 1).max(0); }
        let bvid = d.bvid.clone();
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        self.rt.spawn(async move {
            match c.set_video_like(&bvid, target).await {
                Ok(_) => { let _ = tx.send(AppEvt::Toast(if target { "已点赞" } else { "已取消点赞" }.into())); }
                Err(e) => { let _ = tx.send(AppEvt::Toast(format!("点赞失败: {}", e))); }
            }
        });
    }

    pub fn spawn_video_coin(&mut self, count: i32, also_like: bool) {
        let Some(d) = self.player.detail.as_mut() else { return };
        d.user_coins = (d.user_coins + count).min(2);
        d.coin += count as i64;
        if also_like { d.is_liked = true; }
        let bvid = d.bvid.clone();
        let aid = d.aid;
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        self.rt.spawn(async move {
            match c.add_video_coin(&bvid, aid, count, also_like).await {
                Ok(_) => { let _ = tx.send(AppEvt::Toast(format!("投币 {} 枚成功！", count))); }
                Err(e) => { let _ = tx.send(AppEvt::Toast(format!("投币失败: {}", e))); }
            }
        });
    }

    pub fn spawn_video_triple(&mut self) {
        let Some(d) = self.player.detail.as_mut() else { return };
        d.is_liked = true;
        d.user_coins = 2;
        d.is_favored = true;
        let bvid = d.bvid.clone();
        let aid = d.aid;
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        self.rt.spawn(async move {
            match c.triple_video(&bvid, aid).await {
                Ok(_) => { let _ = tx.send(AppEvt::Toast("一键三连成功！".into())); }
                Err(e) => { let _ = tx.send(AppEvt::Toast(format!("三连失败: {}", e))); }
            }
        });
    }

    pub fn spawn_send_live_danmaku(&mut self) {
        let msg = self.player.live_send_input.trim().to_string();
        if msg.is_empty() {
            return;
        }
        let Some(room) = &self.player.live_room else { return };
        let room_id = room.room_id;
        self.player.live_send_input.clear();
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        self.rt.spawn(async move {
            match c.send_live_danmaku(room_id, &msg).await {
                Ok(_) => { let _ = tx.send(AppEvt::Toast("弹幕已发送".into())); }
                Err(e) => { let _ = tx.send(AppEvt::Toast(format!("发送弹幕失败: {}", e))); }
            }
        });
    }

    pub fn spawn_download_video(&self, qn: i32, dest_dir: PathBuf) {
        let Some(d) = self.player.detail.clone() else { return };
        let cid = self.player.current_cid;
        let c = self.client.clone();
        let tx = self.evt_tx.clone();
        let prefer_hevc = self.settings.prefer_hevc;
        let block_pcdn = self.settings.block_pcdn;
        let cdn_host = self.settings.effective_cdn_host();

        self.rt.spawn(async move {
            let task_id = uuid::Uuid::new_v4().to_string();
            let title = d.title.clone();
            let _ = tx.send(AppEvt::DownloadUpdated(DownloadProgress {
                task_id: task_id.clone(),
                title: title.clone(),
                downloaded_bytes: 0,
                total_bytes: 0,
                stage: "获取下载地址".into(),
                done: false,
                error: None,
                output_path: None,
            }));

            let playurl = match c.get_playurl(&d.bvid, cid, qn).await {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(AppEvt::DownloadUpdated(DownloadProgress {
                        task_id,
                        title,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        stage: "失败".into(),
                        done: true,
                        error: Some(e.to_string()),
                        output_path: None,
                    }));
                    return;
                }
            };

            let _ = std::fs::create_dir_all(&dest_dir);
            let fname = format!("{}_{}.mp4", sanitize_filename(&d.title), d.bvid);
            let out_path = dest_dir.join(fname);

            let (v_urls, a_urls) = if let Some(v) =
                select_best_video_stream(&playurl.video_streams, qn, prefer_hevc)
            {
                let mut vu = vec![v.base_url.clone()];
                vu.extend(v.backup_urls.clone());
                let vf = if block_pcdn { filter_cdn_urls(&vu, cdn_host) } else { vu };

                let af = select_best_audio_stream(&playurl.audio_streams, None).map(|a| {
                    let mut au = vec![a.base_url.clone()];
                    au.extend(a.backup_urls.clone());
                    if block_pcdn { filter_cdn_urls(&au, cdn_host) } else { au }
                });
                (vf, af)
            } else if let Some(durl) = playurl.durl_url {
                (vec![durl], None)
            } else {
                let _ = tx.send(AppEvt::DownloadUpdated(DownloadProgress {
                    task_id,
                    title,
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    stage: "无可用流".into(),
                    done: true,
                    error: Some("未找到可下载的视频流".into()),
                    output_path: None,
                }));
                return;
            };

            let tx_p = tx.clone();
            let tid_p = task_id.clone();
            let title_p = title.clone();
            let res = c
                .download_video_dash(&d.bvid, &v_urls, a_urls.as_deref(), &out_path, |dl, tot, stg| {
                    let _ = tx_p.send(AppEvt::DownloadUpdated(DownloadProgress {
                        task_id: tid_p.clone(),
                        title: title_p.clone(),
                        downloaded_bytes: dl,
                        total_bytes: tot,
                        stage: stg.to_string(),
                        done: false,
                        error: None,
                        output_path: None,
                    }));
                })
                .await;

            match res {
                Ok(path) => {
                    let _ = tx.send(AppEvt::DownloadUpdated(DownloadProgress {
                        task_id,
                        title,
                        downloaded_bytes: 1,
                        total_bytes: 1,
                        stage: "已完成".into(),
                        done: true,
                        error: None,
                        output_path: Some(path),
                    }));
                }
                Err(e) => {
                    let _ = tx.send(AppEvt::DownloadUpdated(DownloadProgress {
                        task_id,
                        title,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        stage: "失败".into(),
                        done: true,
                        error: Some(e.to_string()),
                        output_path: None,
                    }));
                }
            }
        });
    }
}
