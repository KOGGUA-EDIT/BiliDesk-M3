use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::{write_atomic, AppPaths};

// --- Resume Policy & Local Progress Store ---
pub const MIN_RESUME_SEC: f64 = 5.0;
pub const TAIL_GUARD_SEC: f64 = 10.0;
pub const COMPLETED_RATIO: f64 = 0.98;

pub fn is_near_end(pos_sec: f64, dur_sec: f64) -> bool {
    if dur_sec <= 0.0 {
        return false;
    }
    pos_sec >= dur_sec - TAIL_GUARD_SEC || (pos_sec / dur_sec) >= COMPLETED_RATIO
}

pub fn clamp_resume_sec(pos_sec: f64, dur_sec: f64) -> Option<f64> {
    if dur_sec <= MIN_RESUME_SEC + TAIL_GUARD_SEC {
        return None;
    }
    if pos_sec < MIN_RESUME_SEC || is_near_end(pos_sec, dur_sec) {
        return None;
    }
    Some(pos_sec.clamp(MIN_RESUME_SEC, (dur_sec - TAIL_GUARD_SEC).max(MIN_RESUME_SEC)))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaybackProgressStore {
    pub entries: HashMap<String, f64>, // key = "{bvid}_{cid}"
}

impl PlaybackProgressStore {
    pub fn load(paths: &AppPaths) -> Self {
        if let Ok(bytes) = fs::read(paths.progress_file()) {
            if let Ok(s) = serde_json::from_slice(&bytes) {
                return s;
            }
        }
        Self::default()
    }

    pub fn save(&self, paths: &AppPaths) {
        if let Ok(bytes) = serde_json::to_vec(&self) {
            let _ = write_atomic(&paths.progress_file(), &bytes);
        }
    }

    pub fn get(&self, bvid: &str, cid: i64) -> Option<f64> {
        self.entries.get(&format!("{}_{}", bvid, cid)).copied()
    }

    pub fn set(&mut self, bvid: &str, cid: i64, pos_sec: f64) {
        if self.entries.len() > 2000 {
            self.entries.clear();
        }
        self.entries.insert(format!("{}_{}", bvid, cid), pos_sec);
    }
}

// --- Fast-Forward Long-Press Speed Policy ---
pub const FF_STEPS: [f64; 3] = [1.5, 2.0, 3.0];

pub fn step_fast_forward_rate(current: f64, dir: i32) -> f64 {
    let idx = FF_STEPS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| ((*a - current).abs()).total_cmp(&((*b - current).abs())))
        .map(|(i, _)| i)
        .unwrap_or(1);
    let next = (idx as i32 + dir).rem_euclid(FF_STEPS.len() as i32) as usize;
    FF_STEPS[next]
}

// --- Player History Stack (Alt+Left / Alt+Right) ---
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerTarget {
    Video { bvid: String, cid: i64 },
    Live { room_id: i64 },
    Local { path: PathBuf },
}

#[derive(Debug, Default)]
pub struct PlayerHistoryStack {
    entries: Vec<PlayerTarget>,
    index: Option<usize>,
}

impl PlayerHistoryStack {
    pub fn push(&mut self, target: PlayerTarget) {
        if let Some(i) = self.index {
            if self.entries.get(i) == Some(&target) {
                return;
            }
            self.entries.truncate(i + 1);
        }
        self.entries.push(target);
        if self.entries.len() > 50 {
            self.entries.remove(0);
        }
        self.index = Some(self.entries.len() - 1);
    }

    pub fn can_back(&self) -> bool {
        self.index.is_some_and(|i| i > 0)
    }

    pub fn can_forward(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.entries.len())
    }

    pub fn back(&mut self) -> Option<PlayerTarget> {
        let i = self.index?;
        if i == 0 {
            return None;
        }
        self.index = Some(i - 1);
        self.entries.get(i - 1).cloned()
    }

    pub fn forward(&mut self) -> Option<PlayerTarget> {
        let i = self.index?;
        if i + 1 >= self.entries.len() {
            return None;
        }
        self.index = Some(i + 1);
        self.entries.get(i + 1).cloned()
    }
}

// --- Content Filter Service ---
pub fn should_filter_video(
    title: &str,
    author: &str,
    title_kw: &str,
    up_kw: &str,
    blocked_titles: &[String],
    blocked_ups: &[String],
) -> bool {
    let t_low = title.to_lowercase();
    let a_low = author.to_lowercase();
    if !title_kw.trim().is_empty() && t_low.contains(&title_kw.trim().to_lowercase()) {
        return true;
    }
    if !up_kw.trim().is_empty() && a_low.contains(&up_kw.trim().to_lowercase()) {
        return true;
    }
    if blocked_titles
        .iter()
        .any(|k| !k.is_empty() && t_low.contains(&k.to_lowercase()))
    {
        return true;
    }
    if blocked_ups
        .iter()
        .any(|u| !u.is_empty() && a_low == u.to_lowercase())
    {
        return true;
    }
    false
}

// --- Link Parser & Pluggable Link Handler ---
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedBiliLink {
    VideoBvid(String),
    VideoAid(i64),
    BangumiSeason(i64),
    LiveRoom(i64),
    UserSpace(i64),
    ExternalUrl(String),
}

pub fn parse_bili_link(input: &str) -> ParsedBiliLink {
    let s = input.trim();
    if let Some(idx) = s.find("BV1") {
        let bvid: String = s[idx..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if bvid.len() >= 10 {
            return ParsedBiliLink::VideoBvid(bvid);
        }
    }
    if let Some(rest) = s.split("live.bilibili.com/").nth(1) {
        let id_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = id_str.parse::<i64>() {
            return ParsedBiliLink::LiveRoom(id);
        }
    }
    if let Some(rest) = s.split("space.bilibili.com/").nth(1) {
        let id_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = id_str.parse::<i64>() {
            return ParsedBiliLink::UserSpace(id);
        }
    }
    if let Some(rest) = s.split("/ss").nth(1) {
        let id_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = id_str.parse::<i64>() {
            return ParsedBiliLink::BangumiSeason(id);
        }
    }
    if let Some(rest) = s.strip_prefix("av").or_else(|| s.strip_prefix("AV")) {
        let id_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = id_str.parse::<i64>() {
            return ParsedBiliLink::VideoAid(id);
        }
    }
    ParsedBiliLink::ExternalUrl(s.to_string())
}

/// Pluggable external link handler (default opens system browser; can later plug in `wry`).
pub trait LinkHandler: Send + Sync {
    fn open_external(&self, url: &str);
}

pub struct SystemBrowserLinkHandler;

impl LinkHandler for SystemBrowserLinkHandler {
    fn open_external(&self, url: &str) {
        let _ = open::that(url);
    }
}

// --- Local Cache / Download Scanner ---
#[derive(Debug, Clone)]
pub struct LocalMediaFile {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_ts: i64,
}

const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "flv", "avi", "mov", "webm", "ts", "m4v", "wmv"];

pub fn scan_local_media_files(dir: &Path) -> Vec<LocalMediaFile> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !VIDEO_EXTS.iter().any(|&v| v.eq_ignore_ascii_case(ext)) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            let modified_ts = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            out.push(LocalMediaFile {
                file_name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                size_bytes: meta.len(),
                modified_ts,
                path,
            });
        }
    }
    out.sort_by(|a, b| b.modified_ts.cmp(&a.modified_ts));
    out
}

pub fn format_count(n: i64) -> String {
    if n >= 100_000_000 {
        format!("{:.1}亿", n as f64 / 100_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}万", n as f64 / 10_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_duration(sec: i64) -> String {
    let s = sec.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let rem = s % 60;
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, rem)
    } else {
        format!("{:02}:{:02}", m, rem)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}
