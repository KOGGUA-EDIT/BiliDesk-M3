use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    PlayPause,
    SeekBackward,
    SeekForward,
    PreviousVideo,
    NextVideo,
    VolumeUp,
    VolumeDown,
    Mute,
    Fullscreen,
    ToggleDanmaku,
    ToggleSubtitle,
    Like,
    OpenUpSpace,
    Back,
    Refresh,
}

#[derive(Debug, Clone, Copy)]
pub struct ShortcutSpec {
    pub action: ShortcutAction,
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub default_key: &'static str,
}

pub const SHORTCUT_CATALOG: &[ShortcutSpec] = &[
    ShortcutSpec { action: ShortcutAction::PlayPause, id: "player.playPause", group: "播放", label: "播放 / 暂停", default_key: "Space" },
    ShortcutSpec { action: ShortcutAction::SeekBackward, id: "player.seekBackward", group: "播放", label: "快退 5 秒 (Shift=30秒)", default_key: "ArrowLeft" },
    ShortcutSpec { action: ShortcutAction::SeekForward, id: "player.seekForward", group: "播放", label: "快进 5 秒 (长按倍速)", default_key: "ArrowRight" },
    ShortcutSpec { action: ShortcutAction::PreviousVideo, id: "player.previousVideo", group: "播放", label: "上一个视频", default_key: "Alt+ArrowLeft" },
    ShortcutSpec { action: ShortcutAction::NextVideo, id: "player.nextVideo", group: "播放", label: "下一个视频", default_key: "Alt+ArrowRight" },
    ShortcutSpec { action: ShortcutAction::VolumeUp, id: "player.volumeUp", group: "音量", label: "增大音量", default_key: "ArrowUp" },
    ShortcutSpec { action: ShortcutAction::VolumeDown, id: "player.volumeDown", group: "音量", label: "减小音量", default_key: "ArrowDown" },
    ShortcutSpec { action: ShortcutAction::Mute, id: "player.mute", group: "音量", label: "静音切换", default_key: "M" },
    ShortcutSpec { action: ShortcutAction::Fullscreen, id: "player.fullscreen", group: "播放器", label: "全屏切换", default_key: "F" },
    ShortcutSpec { action: ShortcutAction::ToggleDanmaku, id: "player.danmaku", group: "播放器", label: "弹幕开关", default_key: "D" },
    ShortcutSpec { action: ShortcutAction::ToggleSubtitle, id: "player.subtitle", group: "播放器", label: "字幕开关", default_key: "C" },
    ShortcutSpec { action: ShortcutAction::Like, id: "player.like", group: "播放器", label: "点赞视频", default_key: "L" },
    ShortcutSpec { action: ShortcutAction::OpenUpSpace, id: "player.upSpace", group: "播放器", label: "打开 UP 主主页", default_key: "U" },
    ShortcutSpec { action: ShortcutAction::Back, id: "player.back", group: "导航", label: "返回上一级", default_key: "Escape" },
    ShortcutSpec { action: ShortcutAction::Refresh, id: "app.refresh", group: "导航", label: "刷新当前页面", default_key: "F5" },
];

pub fn effective_binding(overrides: &HashMap<String, String>, action: ShortcutAction) -> String {
    let spec = SHORTCUT_CATALOG
        .iter()
        .find(|s| s.action == action)
        .unwrap();
    overrides
        .get(spec.id)
        .cloned()
        .unwrap_or_else(|| spec.default_key.to_string())
}

pub fn find_conflict(
    overrides: &HashMap<String, String>,
    action: ShortcutAction,
    candidate: &str,
) -> Option<&'static str> {
    if candidate.is_empty() {
        return None;
    }
    for spec in SHORTCUT_CATALOG {
        if spec.action == action {
            continue;
        }
        if effective_binding(overrides, spec.action).eq_ignore_ascii_case(candidate) {
            return Some(spec.label);
        }
    }
    None
}
