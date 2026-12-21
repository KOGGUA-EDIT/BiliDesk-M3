use std::collections::{HashMap, VecDeque};

use bili_api::{DanmakuItem, LiveDanmakuMessage};

use crate::settings::AppSettings;

#[derive(Debug, Clone)]
pub struct RenderDanmaku {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub color: u32,
    pub font_size: f32,
    pub opacity: f32,
    pub pill_bg: bool,
    pub mode: i32,
}

#[derive(Debug, Clone)]
struct LiveSlot {
    text: String,
    color: u32,
    mode: i32,
    lane: usize,
    spawn_sec: f64,
    duration_sec: f64,
    est_width: f32,
}

pub struct DanmakuEngine {
    vod_items: Vec<DanmakuItem>,
    next_vod_idx: usize,
    active: Vec<LiveSlot>,
    live_queue: VecDeque<LiveDanmakuMessage>,
    last_time_sec: f64,
    live_clock_sec: f64,
    recent_counts: HashMap<String, (f64, u32)>,
}

impl Default for DanmakuEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DanmakuEngine {
    pub fn new() -> Self {
        Self {
            vod_items: Vec::new(),
            next_vod_idx: 0,
            active: Vec::new(),
            live_queue: VecDeque::new(),
            last_time_sec: 0.0,
            live_clock_sec: 0.0,
            recent_counts: HashMap::new(),
        }
    }

    pub fn load_vod(&mut self, mut items: Vec<DanmakuItem>) {
        items.sort_by_key(|d| d.progress_ms);
        self.vod_items = items;
        self.next_vod_idx = 0;
        self.active.clear();
        self.recent_counts.clear();
    }

    pub fn clear(&mut self) {
        self.vod_items.clear();
        self.next_vod_idx = 0;
        self.active.clear();
        self.live_queue.clear();
        self.recent_counts.clear();
    }

    pub fn seek(&mut self, time_sec: f64) {
        let target_ms = (time_sec * 1000.0) as i64;
        self.next_vod_idx = self
            .vod_items
            .partition_point(|d| d.progress_ms < target_ms);
        self.active.clear();
        self.last_time_sec = time_sec;
    }

    pub fn push_live(&mut self, msg: LiveDanmakuMessage) {
        if self.live_queue.len() < 200 {
            self.live_queue.push_back(msg);
        }
    }

    pub fn speed_durations(speed_level: u32) -> (f64, f64) {
        match speed_level {
            0 => (12.0, 6.0),
            1 => (10.0, 5.0),
            2 => (8.0, 4.0),
            3 => (6.5, 3.5),
            _ => (5.0, 3.0),
        }
    }

    fn passes_filter(&mut self, text: &str, mode: i32, color: u32, now_sec: f64, cfg: &AppSettings) -> bool {
        if !cfg.danmaku_enabled {
            return false;
        }
        let is_scroll = matches!(mode, 1..=3);
        let is_fixed = mode == 4 || mode == 5;
        let is_advanced = mode >= 6;
        if is_scroll && !cfg.danmaku_filter_scroll {
            return false;
        }
        if is_fixed && !cfg.danmaku_filter_fixed {
            return false;
        }
        if is_advanced && !cfg.danmaku_filter_advanced {
            return false;
        }
        if color != 0xFFFFFF && !cfg.danmaku_filter_colorful {
            return false;
        }
        if cfg.danmaku_smart_filter {
            if text.chars().count() > 30 {
                return false;
            }
            let entry = self.recent_counts.entry(text.to_string()).or_insert((now_sec, 0));
            if (now_sec - entry.0).abs() > 10.0 {
                *entry = (now_sec, 1);
            } else {
                entry.1 += 1;
                if entry.1 > 4 {
                    return false;
                }
            }
        }
        true
    }

    /// Advance danmaku state and return renderable items for a viewport of `(width, height)`.
    pub fn step(
        &mut self,
        media_time_sec: f64,
        dt_sec: f64,
        is_live: bool,
        paused: bool,
        width: f32,
        height: f32,
        cfg: &AppSettings,
    ) -> Vec<RenderDanmaku> {
        if !cfg.danmaku_enabled || width < 64.0 || height < 64.0 {
            return Vec::new();
        }

        let now = if is_live {
            if !paused {
                self.live_clock_sec += dt_sec.max(0.0);
            }
            self.live_clock_sec
        } else {
            if (media_time_sec - self.last_time_sec).abs() > 2.5 {
                self.seek(media_time_sec);
            }
            self.last_time_sec = media_time_sec;
            media_time_sec
        };

        // Prune expired slots
        self.active.retain(|s| now >= s.spawn_sec && now <= s.spawn_sec + s.duration_sec);

        let font_px = (22.0 * (cfg.danmaku_font_scale_percent as f32 / 100.0)).clamp(12.0, 56.0);
        let lane_height =
            (font_px * 1.45 + if cfg.danmaku_pill_background { 10.0 } else { 6.0 }).ceil();
        let usable_h = (height * (cfg.danmaku_area_percent as f32 / 100.0)).max(lane_height);
        let max_lanes = ((usable_h / lane_height).floor() as usize).clamp(1, 24);
        let (scroll_dur, fixed_dur) = Self::speed_durations(cfg.danmaku_speed_level);

        if is_live {
            let mut spawned = 0;
            while spawned < 4 {
                let Some(dm) = self.live_queue.pop_front() else { break };
                if self.passes_filter(&dm.text, dm.mode, dm.color, now, cfg) {
                    let color = if cfg.danmaku_colorful { dm.color } else { 0xFFFFFF };
                    self.try_spawn(
                        dm.text,
                        color,
                        dm.mode,
                        now,
                        scroll_dur,
                        fixed_dur,
                        width,
                        font_px,
                        max_lanes,
                    );
                    spawned += 1;
                }
            }
        } else {
            let now_ms = (now * 1000.0) as i64;
            while self.next_vod_idx < self.vod_items.len() {
                let item = &self.vod_items[self.next_vod_idx];
                if item.progress_ms > now_ms {
                    break;
                }
                let text = item.content.clone();
                let mode = item.mode;
                let color = if cfg.danmaku_colorful { item.color } else { 0xFFFFFF };
                let age_ms = now_ms - item.progress_ms;
                self.next_vod_idx += 1;
                if age_ms > 1500 {
                    continue;
                }
                if self.passes_filter(&text, mode, color, now, cfg) {
                    self.try_spawn(
                        text,
                        color,
                        mode,
                        now,
                        scroll_dur,
                        fixed_dur,
                        width,
                        font_px,
                        max_lanes,
                    );
                }
            }
        }

        let opacity = (cfg.danmaku_opacity_percent as f32 / 100.0).clamp(0.1, 1.0);
        let mut out = Vec::with_capacity(self.active.len());
        for s in &self.active {
            let progress = ((now - s.spawn_sec) / s.duration_sec).clamp(0.0, 1.0) as f32;
            let (x, y) = match s.mode {
                5 => {
                    // Top fixed
                    ((width - s.est_width) * 0.5, 8.0 + s.lane as f32 * lane_height)
                }
                4 => {
                    // Bottom fixed
                    (
                        (width - s.est_width) * 0.5,
                        (height - 54.0 - (s.lane as f32 + 1.0) * lane_height).max(8.0),
                    )
                }
                _ => {
                    // Scroll right-to-left
                    let total_dist = width + s.est_width + 24.0;
                    let x = width - progress * total_dist;
                    (x, 8.0 + s.lane as f32 * lane_height)
                }
            };
            out.push(RenderDanmaku {
                text: s.text.clone(),
                x,
                y,
                color: s.color,
                font_size: font_px,
                opacity,
                pill_bg: cfg.danmaku_pill_background,
                mode: s.mode,
            });
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn try_spawn(
        &mut self,
        text: String,
        color: u32,
        mode: i32,
        now: f64,
        scroll_dur: f64,
        fixed_dur: f64,
        width: f32,
        font_px: f32,
        max_lanes: usize,
    ) {
        if self.active.len() >= 120 {
            return;
        }
        let est_width = estimate_text_width(&text, font_px);
        let is_fixed = mode == 4 || mode == 5;
        let dur = if is_fixed { fixed_dur } else { scroll_dur };

        for lane in 0..max_lanes {
            let occupied = self.active.iter().any(|s| {
                if s.lane != lane {
                    return false;
                }
                if is_fixed {
                    return s.mode == mode;
                }
                if s.mode == 4 || s.mode == 5 {
                    return false;
                }
                let p = ((now - s.spawn_sec) / s.duration_sec) as f32;
                let s_right = width - p * (width + s.est_width + 24.0) + s.est_width;
                s_right > width - 16.0
            });
            if !occupied {
                self.active.push(LiveSlot {
                    text,
                    color,
                    mode,
                    lane,
                    spawn_sec: now,
                    duration_sec: dur,
                    est_width,
                });
                return;
            }
        }
    }
}

fn estimate_text_width(text: &str, font_px: f32) -> f32 {
    let mut w = 0.0f32;
    for ch in text.chars() {
        if ch.is_ascii() {
            w += font_px * 0.56;
        } else {
            w += font_px * 1.02;
        }
    }
    w + 16.0
}
