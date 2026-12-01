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

#[derive(Debug, Clone)]
pub enum AppCmd {
    InitSession,
    StartQrLogin,
    PollQrLogin(String),
    Logout,

    // Home & Browse
    LoadRecommend { reset: bool },
    LoadPopular { reset: bool },
    LoadLiveHome { parent_area: i32, area: i32, reset: bool },
    LoadLiveAreas,
    LoadCinema,
    LoadBangumiHome,
    LoadRegion { tid: i32, name: String, reset: bool },

    // Dynamic
    LoadDynamic { host_mid: Option<i64>, reset: bool },
    LoadDynamicPortal,
    ThumbDynamic { id: String, like: bool },

    // Search
    LoadTrending,
    Search { keyword: String, tab: SearchTab, order: SearchVideoOrder, reset: bool },

    // Bangumi
    OpenBangumi(i64),
    ToggleBangumiFollow { season_id: i64, follow: bool },

    // Personal
    LoadHistoryVideo { reset: bool },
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
    LoadImMessages { talker_id: i64 },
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

    // Player
    PlayVideo { bvid: String, cid: i64, record_history: bool },
    SwitchVideoQuality(i32),
    PlayLive { room_id: i64, record_history: bool },
    SwitchLiveQuality(i32),
    PlayLocal { path: PathBuf, record_history: bool },
    LoadComments { oid: i64, comment_type: i32, mode: i32, reset: bool },
    LoadSubReplies { oid: i64, comment_type: i32, root_rpid: i64, page: i32 },
    PostComment { oid: i64, comment_type: i32, message: String, root: Option<i64>, parent: Option<i64> },
    LikeComment { oid: i64, comment_type: i32, rpid: i64, like: bool },
    DeleteComment { oid: i64, comment_type: i32, rpid: i64 },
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
    ImMessagesLoaded { talker_id: i64, messages: Vec<ImMessage> },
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
    LivePrepared {
        room: LiveRoomItem,
        play_info: LivePlayInfo,
    },
    LiveDanmakuReceived(LiveDanmakuMessage),
    CommentsLoaded { page: CommentPage, reset: bool },
    SubRepliesLoaded { root_rpid: i64, page: i32, replies: Vec<CommentItem> },
    EmotesLoaded(Vec<EmotePackage>),
    SubtitleCuesLoaded { track: SubtitleTrack, cues: Vec<SubtitleCue> },
    DownloadUpdated(DownloadProgress),
    ImageFetched { url: String, size: [usize; 2], rgba: Vec<u8> },
    ImageFailed(String),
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
    pub comment_input: String,
    pub reply_target: Option<(i64, i64, String)>,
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
    pub show_speed_popup: bool,
    pub show_coin_modal: bool,
    pub show_fav_modal: bool,
    pub show_download_modal: bool,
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

    // Fullscreen auto-hide bottom bar tracking
    pub last_pointer_move: Instant,
    pub last_pointer_pos: Option<egui::Pos2>,

    // Anchor rects for bottom control bar popups (vismos-style container morph)
    pub anchor_danmaku: Option<egui::Rect>,
    pub anchor_quality: Option<egui::Rect>,
    pub anchor_speed: Option<egui::Rect>,
    pub anchor_subtitle: Option<egui::Rect>,
    pub anchor_chapter: Option<egui::Rect>,
    pub anchor_coin: Option<egui::Rect>,
    pub anchor_fav: Option<egui::Rect>,
    pub anchor_download: Option<egui::Rect>,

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
            comment_input: String::new(),
            reply_target: None,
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
            show_speed_popup: false,
            show_coin_modal: false,
            show_fav_modal: false,
            show_download_modal: false,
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
            anchor_danmaku: None,
            anchor_quality: None,
            anchor_speed: None,
            anchor_subtitle: None,
            anchor_chapter: None,
            anchor_coin: None,
            anchor_fav: None,
            anchor_download: None,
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
        }
    }
}

pub struct AppState {
    pub paths: AppPaths,
    pub settings: AppSettings,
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

    // Search
    pub search_input: String,
    pub search_submitted: String,
    pub search_tab: SearchTab,
    pub search_video_order: SearchVideoOrder,
    pub search_page: i32,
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
    pub settings_tab: usize, // 0=通用, 1=播放, 2=快捷键, 3=数据管理, 4=关于
    pub settings_search: String,
    pub new_block_up_input: String,
    pub new_block_title_input: String,

    // Player
    pub player: PlayerViewState,

    // Async image texture cache (FIFO-evicted, semaphore-throttled, paced GPU upload!)
    pub textures: HashMap<String, egui::TextureHandle>,
    pub texture_order: VecDeque<String>,
    pub pending_images: HashSet<String>,
    pub failed_images: HashSet<String>,
    pub ready_images: VecDeque<(String, [usize; 2], Vec<u8>)>,
    pub image_sem: Arc<tokio::sync::Semaphore>,

    // UI chrome state
    pub search_expanded: bool,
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

        // Spawn command worker loop
        let worker_client = client.clone();
        let worker_evt_tx = evt_tx.clone();
        let worker_ctx = egui_ctx.clone();
        let worker_paths = paths.clone();
        let worker_settings = settings.clone();
        rt.spawn(async move {
            let mut cur_settings = worker_settings;
            while let Some(cmd) = cmd_rx.recv().await {
                let c = worker_client.clone();
                let tx = worker_evt_tx.clone();
                let ctx = worker_ctx.clone();
                let p = worker_paths.clone();
                let st = cur_settings.clone();
                if let AppCmd::InitSession = &cmd {
                    cur_settings = AppSettings::load(&p);
                }
                tokio::spawn(async move {
                    handle_cmd(cmd, c, p, st, tx, ctx).await;
                });
            }
        });

        let mut app = Self {
            paths,
            settings,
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
            search_input: String::new(),
            search_submitted: String::new(),
            search_tab: SearchTab::Video,
            search_video_order: SearchVideoOrder::TotalRank,
            search_page: 1,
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
            pending_images: HashSet::new(),
            failed_images: HashSet::new(),
            ready_images: VecDeque::new(),
            image_sem: Arc::new(tokio::sync::Semaphore::new(8)),
            search_expanded: false,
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
        };

        app.send(AppCmd::InitSession);
        app.send(AppCmd::LoadRecommend { reset: true });
        app.send(AppCmd::LoadTrending);
        app.send(AppCmd::LoadUnread);
        app
    }

    pub fn send(&self, cmd: AppCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn save_settings(&self) {
        let _ = self.settings.save(&self.paths);
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(ToastNotice {
            text: msg.into(),
            until: Instant::now() + Duration::from_secs(3),
        });
    }

    pub fn request_image(&mut self, url: &str, ctx: &egui::Context) -> Option<egui::TextureId> {
        if url.is_empty() {
            return None;
        }
        if let Some(handle) = self.textures.get(url) {
            return Some(handle.id());
        }
        if self.failed_images.contains(url) {
            return None;
        }
        if self.pending_images.insert(url.to_string()) {
            let u = url.to_string();
            let tx = self.evt_tx.clone();
            let c = self.client.clone();
            let egui_ctx = ctx.clone();
            let sem = self.image_sem.clone();
            self.rt.spawn(async move {
                let Ok(_permit) = sem.acquire_owned().await else {
                    return;
                };
                match c.get_bytes(&u, "https://www.bilibili.com/", false).await {
                    Ok(bytes) => {
                        // Offload CPU-heavy image decode + resize to blocking thread pool so Tokio
                        // network workers NEVER stall! Use fast Triangle filter (5x faster than Lanczos).
                        let decoded = tokio::task::spawn_blocking(move || {
                            let img = image::load_from_memory(&bytes).ok()?;
                            let (iw, ih) = (img.width(), img.height());
                            let scaled = if iw > 480 || ih > 320 {
                                img.resize(480, 320, image::imageops::FilterType::Triangle)
                            } else {
                                img
                            };
                            let rgba = scaled.to_rgba8();
                            let size = [rgba.width() as usize, rgba.height() as usize];
                            Some((size, rgba.into_raw()))
                        })
                        .await
                        .ok()
                        .flatten();

                        if let Some((size, rgba)) = decoded {
                            let _ = tx.send(AppEvt::ImageFetched { url: u, size, rgba });
                            egui_ctx.request_repaint();
                        } else {
                            let _ = tx.send(AppEvt::ImageFailed(u));
                        }
                    }
                    Err(_) => {
                        let _ = tx.send(AppEvt::ImageFailed(u));
                    }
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
                    self.nav_user = info;
                    let _ = SessionStore::save(&self.paths, &self.client.cookies());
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
                        self.send(AppCmd::LoadRecommend { reset: true });
                    }
                    QrPollStatus::Error(e) => {
                        self.qr_status_text = format!("登录失败: {}", e);
                    }
                },
                AppEvt::RecommendLoaded { items, reset, app_idx } => {
                    self.loading_more_recommend = false;
                    if reset {
                        self.recommend_items = items;
                    } else {
                        self.recommend_items.extend(items);
                    }
                    self.recommend_fresh_idx += 1;
                    if app_idx > 0 {
                        self.recommend_app_idx = app_idx;
                    }
                }
                AppEvt::PopularLoaded { items, reset } => {
                    self.loading_more_popular = false;
                    if reset {
                        self.popular_items = items;
                        self.popular_page = 2;
                    } else {
                        self.popular_items.extend(items);
                        self.popular_page += 1;
                    }
                }
                AppEvt::LiveHomeLoaded { rooms, following, reset } => {
                    if !following.is_empty() || reset {
                        self.live_following_rooms = following;
                    }
                    if reset {
                        self.live_rooms = rooms;
                        self.live_page = 2;
                    } else {
                        self.live_rooms.extend(rooms);
                        self.live_page += 1;
                    }
                }
                AppEvt::LiveAreasLoaded(areas) => self.live_areas = areas,
                AppEvt::CinemaLoaded { movies, tv, doc, variety } => {
                    self.cinema_movies = movies;
                    self.cinema_tv = tv;
                    self.cinema_doc = doc;
                    self.cinema_variety = variety;
                }
                AppEvt::BangumiHomeLoaded { followed, index } => {
                    self.bangumi_followed = followed;
                    self.bangumi_index = index;
                }
                AppEvt::RegionLoaded { items, reset } => {
                    if reset {
                        self.region_items = items;
                        self.region_display_id = 2;
                    } else {
                        self.region_items.extend(items);
                        self.region_display_id += 1;
                    }
                }
                AppEvt::DynamicLoaded { items, offset, has_more, reset } => {
                    self.dynamic_loading = false;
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
                    self.search_total = total;
                    if reset {
                        self.search_videos = items;
                        self.search_page = 2;
                    } else {
                        self.search_videos.extend(items);
                        self.search_page += 1;
                    }
                }
                AppEvt::SearchLiveLoaded { items, total, reset } => {
                    self.search_total = total;
                    if reset {
                        self.search_lives = items;
                        self.search_page = 2;
                    } else {
                        self.search_lives.extend(items);
                        self.search_page += 1;
                    }
                }
                AppEvt::SearchBangumiLoaded { items, reset } => {
                    if reset {
                        self.search_bangumis = items;
                        self.search_page = 2;
                    } else {
                        self.search_bangumis.extend(items);
                        self.search_page += 1;
                    }
                }
                AppEvt::SearchUserLoaded { items, total, reset } => {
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
                AppEvt::ImMessagesLoaded { talker_id, messages } => {
                    if self.im_selected_talker == talker_id {
                        self.im_messages = messages;
                        self.im_loading = false;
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
                AppEvt::FollowingsLoaded { items, .. } => self.center_followings = items,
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
                    self.send(AppCmd::LoadComments {
                        oid: aid,
                        comment_type: 1,
                        mode: self.player.comment_mode,
                        reset: true,
                    });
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

                    if let (Some(mpv), Some(url)) = (&self.mpv, play_info.stream_urls.first()) {
                        let headers = MediaHeaders {
                            referer: format!("https://live.bilibili.com/{}", room_id),
                            ..Default::default()
                        };
                        let _ = mpv.set_audio_only(false);
                        let _ = mpv.load_live(url, &headers);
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
                AppEvt::LiveDanmakuReceived(msg) => {
                    self.player.danmaku_engine.push_live(msg.clone());
                    self.player.live_chat.push(msg);
                    if self.player.live_chat.len() > 300 {
                        let drop_n = self.player.live_chat.len() - 300;
                        self.player.live_chat.drain(0..drop_n);
                    }
                }
                AppEvt::CommentsLoaded { page, reset } => {
                    self.player.comment_total = page.total_count;
                    self.player.comment_next_cursor = page.next_cursor;
                    self.player.comment_is_end = page.is_end;
                    if reset {
                        let mut all = page.top_comments;
                        all.extend(page.replies);
                        self.player.comments = all;
                        self.player.expanded_replies.clear();
                        self.player.loading_replies.clear();
                        self.player.reply_pages.clear();
                        self.player.reply_has_more.clear();
                    } else {
                        self.player.comments.extend(page.replies);
                    }
                }
                AppEvt::SubRepliesLoaded {
                    root_rpid,
                    page,
                    replies,
                } => {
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
            }
        }

        // Paced GPU texture uploads: upload at most 4 decoded images per frame to eliminate
        // frame-time spikes when opening image-heavy pages, and evict oldest textures smoothly
        // one-by-one (FIFO cap = 420) instead of wiping the entire cache!
        const MAX_UPLOADS_PER_FRAME: usize = 4;
        const MAX_CACHED_TEXTURES: usize = 420;
        let mut uploaded = 0usize;
        while uploaded < MAX_UPLOADS_PER_FRAME {
            let Some((url, size, rgba)) = self.ready_images.pop_front() else {
                break;
            };
            if self.textures.contains_key(&url) {
                continue;
            }
            while self.textures.len() >= MAX_CACHED_TEXTURES {
                if let Some(old_url) = self.texture_order.pop_front() {
                    self.textures.remove(&old_url);
                } else {
                    break;
                }
            }
            let img = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
            let handle = ctx.load_texture(url.clone(), img, egui::TextureOptions::LINEAR);
            self.textures.insert(url.clone(), handle);
            self.texture_order.push_back(url);
            uploaded += 1;
        }
        if !self.ready_images.is_empty() {
            ctx.request_repaint();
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
            let v_filtered = if self.settings.block_pcdn {
                filter_cdn_urls(&v_urls, preferred_host)
            } else {
                v_urls
            };
            let pref_audio = if self.settings.preferred_audio_tier > 0 {
                Some(self.settings.preferred_audio_tier)
            } else {
                None
            };
            let a_url = select_best_audio_stream(&playurl.audio_streams, pref_audio).and_then(|a| {
                let mut a_urls = vec![a.base_url.clone()];
                a_urls.extend(a.backup_urls.clone());
                let af = if self.settings.block_pcdn {
                    filter_cdn_urls(&a_urls, preferred_host)
                } else {
                    a_urls
                };
                af.into_iter().next()
            });

            if let Some(v_first) = v_filtered.first() {
                if self.player.listen_mode {
                    let _ = mpv.set_audio_only(true);
                    if let Some(ref audio) = a_url {
                        let _ = mpv.load_dash(audio, None, start_sec, &headers);
                        return;
                    }
                } else {
                    let _ = mpv.set_audio_only(false);
                }
                let _ = mpv.load_dash(v_first, a_url.as_deref(), start_sec, &headers);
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
        let was_open = self.player.window_open && !self.player.closing;
        self.player.loading_bvid = Some(bvid.clone());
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
        AppCmd::LoadRecommend { reset } => {
            if settings.recommend_source == RecommendSource::App {
                if let Ok((items, next_idx)) = client.get_recommend_app(reset, 0).await {
                    send(AppEvt::RecommendLoaded {
                        items,
                        reset,
                        app_idx: next_idx,
                    });
                }
            } else {
                match client.get_recommend_web(if reset { 1 } else { 2 }, &[]).await {
                    Ok(items) => send(AppEvt::RecommendLoaded {
                        items,
                        reset,
                        app_idx: 0,
                    }),
                    Err(e) => send(AppEvt::Toast(format!("推荐加载失败: {}", e))),
                }
            }
        }
        AppCmd::LoadPopular { reset } => {
            if let Ok(items) = client.get_popular(if reset { 1 } else { 2 }).await {
                send(AppEvt::PopularLoaded { items, reset });
            }
        }
        AppCmd::LoadLiveHome {
            parent_area,
            area,
            reset,
        } => {
            let following = if reset {
                client.get_following_live_rooms().await.unwrap_or_default()
            } else {
                Vec::new()
            };
            if let Ok(rooms) = client
                .get_live_room_list(parent_area, area, if reset { 1 } else { 2 })
                .await
            {
                send(AppEvt::LiveHomeLoaded {
                    rooms,
                    following,
                    reset,
                });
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
        AppCmd::LoadRegion { tid, reset, .. } => {
            if let Ok(items) = client.get_region_feed(tid, if reset { 1 } else { 2 }).await {
                send(AppEvt::RegionLoaded { items, reset });
            }
        }
        AppCmd::LoadDynamic { host_mid, reset } => {
            if let Ok(page) = client.get_dynamic_feed(None, host_mid).await {
                send(AppEvt::DynamicLoaded {
                    items: page.items,
                    offset: page.offset,
                    has_more: page.has_more,
                    reset,
                });
            }
        }
        AppCmd::LoadDynamicPortal => {
            if let Ok(ups) = client.get_dynamic_portal().await {
                send(AppEvt::DynamicPortalLoaded(ups));
            }
        }
        AppCmd::ThumbDynamic { id, like } => {
            let _ = client.thumb_dynamic(&id, like).await;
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
            reset,
        } => {
            let page = if reset { 1 } else { 2 };
            match tab {
                SearchTab::Video => match client.search_videos(&keyword, page, order).await {
                    Ok((items, total)) => send(AppEvt::SearchVideoLoaded { items, total, reset }),
                    Err(e) => send(AppEvt::Toast(format!("搜索失败: {}", e))),
                },
                SearchTab::Live => {
                    if let Ok((items, total)) = client.search_live(&keyword, page).await {
                        send(AppEvt::SearchLiveLoaded { items, total, reset });
                    }
                }
                SearchTab::Bangumi => {
                    if let Ok(items) = client.search_bangumi(&keyword, page).await {
                        send(AppEvt::SearchBangumiLoaded { items, reset });
                    }
                }
                SearchTab::User => {
                    if let Ok((items, total)) = client.search_users(&keyword, page).await {
                        send(AppEvt::SearchUserLoaded { items, total, reset });
                    }
                }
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
        AppCmd::LoadHistoryVideo { reset } => {
            if let Ok(items) = client.get_video_history(if reset { 1 } else { 2 }).await {
                send(AppEvt::HistoryVideoLoaded { items, reset });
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
        AppCmd::LoadImMessages { talker_id } => {
            if let Ok(messages) = client.fetch_im_messages(talker_id, None).await {
                if let Some(last) = messages.last() {
                    let _ = client.ack_im_session(talker_id, last.msg_seqno).await;
                }
                send(AppEvt::ImMessagesLoaded {
                    talker_id,
                    messages,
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
                    send(AppEvt::Toast(format!("加载视频信息失败: {}", e)));
                    return;
                }
            };
            let real_cid = if cid > 0 { cid } else { detail.cid };
            let qn = settings.effective_request_qn();
            let playurl = match client.get_playurl(&detail.bvid, real_cid, qn).await {
                Ok(p) => p,
                Err(e) => {
                    send(AppEvt::Toast(format!("获取播放地址失败: {}", e)));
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
            let (room, play_info) = tokio::join!(
                client.get_live_room_info(room_id),
                client.get_live_play_info(room_id, 10000),
            );
            match (room, play_info) {
                (Ok(r), Ok(p)) => send(AppEvt::LivePrepared {
                    room: r,
                    play_info: p,
                }),
                (Err(e), _) | (_, Err(e)) => send(AppEvt::Toast(format!("打开直播间失败: {}", e))),
            }
        }
        AppCmd::SwitchLiveQuality(qn) => {
            let _ = qn;
        }
        AppCmd::PlayLocal { .. } => {}
        AppCmd::LoadComments {
            oid,
            comment_type,
            mode,
            reset,
        } => {
            if let Ok(page) = client.get_comments(oid, comment_type, mode, None).await {
                send(AppEvt::CommentsLoaded { page, reset });
            }
        }
        AppCmd::LoadSubReplies {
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
                    root_rpid,
                    page,
                    replies,
                });
            } else {
                send(AppEvt::SubRepliesLoaded {
                    root_rpid,
                    page,
                    replies: Vec::new(),
                });
            }
        }
        AppCmd::PostComment {
            oid,
            comment_type,
            message,
            root,
            parent,
        } => match client
            .post_comment(oid, comment_type, &message, root, parent)
            .await
        {
            Ok(_) => {
                send(AppEvt::Toast("评论已发送".into()));
                if let Ok(page) = client.get_comments(oid, comment_type, 2, None).await {
                    send(AppEvt::CommentsLoaded { page, reset: true });
                }
            }
            Err(e) => send(AppEvt::Toast(format!("发送评论失败: {}", e))),
        },
        AppCmd::LikeComment {
            oid,
            comment_type,
            rpid,
            like,
        } => {
            let _ = client.like_comment(oid, comment_type, rpid, like).await;
        }
        AppCmd::DeleteComment {
            oid,
            comment_type,
            rpid,
        } => {
            if client.delete_comment(oid, comment_type, rpid).await.is_ok() {
                send(AppEvt::Toast("已删除评论".into()));
            }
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
    }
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
