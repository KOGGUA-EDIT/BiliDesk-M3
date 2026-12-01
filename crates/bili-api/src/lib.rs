//! Pure Bilibili HTTP / WebSocket API client, WBI signing, SponsorBlock, and media download layer.
//! Zero UI dependencies.

pub mod auth;
pub mod client;
pub mod download;
pub mod error;
pub mod feed;
pub mod interact;
pub mod live;
pub mod media;
pub mod models;
pub mod playurl;
pub mod search;
pub mod social;
pub mod wbi;

pub use client::BiliClient;
pub use download::{sanitize_filename, DownloadProgress};
pub use error::{BiliError, Result};
pub use feed::av_to_bv;
pub use models::*;
pub use playurl::{filter_cdn_urls, quality_label, select_best_audio_stream, select_best_video_stream};
pub use search::SearchVideoOrder;
