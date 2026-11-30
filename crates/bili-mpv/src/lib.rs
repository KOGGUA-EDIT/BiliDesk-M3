//! Dynamic libmpv-2.dll wrapper with OpenGL FBO rendering support and DASH dual-stream playback.
//! Zero egui/UI dependencies.

pub mod ffi;
pub mod player;

pub use ffi::{MpvError, Result};
pub use player::{MediaHeaders, MpvPlayer, PlaybackState, PlayerEvent};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_load_libmpv_and_control() {
        let player = MpvPlayer::new("auto-safe").expect("libmpv-2.dll should load and initialize");
        player.set_volume(75.0).expect("set_volume");
        player.set_speed(1.5).expect("set_speed");
        player.set_mute(true).expect("set_mute");
        player.set_audio_only(true).expect("set_audio_only");
        player.set_audio_only(false).expect("set_audio_only false");
        let st = player.state();
        assert!(st.idle);
    }
}
