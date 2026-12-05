//! Pure application core: session, settings, shortcuts, danmaku engine, parsers, caches, and policies.
//! Zero UI dependencies.

pub mod danmaku;
pub mod paths;
pub mod plugins;
pub mod policies;
pub mod session;
pub mod settings;
pub mod shortcuts;

pub use danmaku::{DanmakuEngine, RenderDanmaku};
pub use paths::AppPaths;
pub use plugins::{BuiltinSeed, PluginKind, PluginManifest, PluginStore};
pub use policies::*;
pub use session::SessionStore;
pub use settings::*;
pub use shortcuts::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resume_and_ff_policies() {
        assert_eq!(clamp_resume_sec(3.0, 120.0), None);
        assert_eq!(clamp_resume_sec(50.0, 120.0), Some(50.0));
        assert_eq!(clamp_resume_sec(115.0, 120.0), None);
        assert_eq!(step_fast_forward_rate(2.0, 1), 3.0);
        assert_eq!(step_fast_forward_rate(3.0, 1), 1.5);
        assert_eq!(step_fast_forward_rate(1.5, -1), 3.0);
    }

    #[test]
    fn test_link_parser() {
        assert_eq!(
            parse_bili_link("https://www.bilibili.com/video/BV1xx411c7mD?p=1"),
            ParsedBiliLink::VideoBvid("BV1xx411c7mD".into())
        );
        assert_eq!(
            parse_bili_link("https://live.bilibili.com/21452505"),
            ParsedBiliLink::LiveRoom(21452505)
        );
        assert_eq!(
            parse_bili_link("https://space.bilibili.com/946974"),
            ParsedBiliLink::UserSpace(946974)
        );
    }

    #[test]
    fn test_player_history_stack() {
        let mut s = PlayerHistoryStack::default();
        s.push(PlayerTarget::Video { bvid: "BV1a".into(), cid: 1 });
        s.push(PlayerTarget::Video { bvid: "BV1b".into(), cid: 2 });
        assert!(s.can_back());
        assert_eq!(s.back(), Some(PlayerTarget::Video { bvid: "BV1a".into(), cid: 1 }));
        assert!(s.can_forward());
        assert_eq!(s.forward(), Some(PlayerTarget::Video { bvid: "BV1b".into(), cid: 2 }));
    }
}
