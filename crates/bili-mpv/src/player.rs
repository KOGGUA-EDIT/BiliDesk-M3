use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::ffi::{
    mpv_event_end_file, mpv_event_property, mpv_handle, mpv_opengl_fbo, mpv_opengl_init_params,
    mpv_render_context, mpv_render_param, to_cstring, MpvError, MpvEventId, MpvFormat, MpvLib,
    Result, MPV_END_FILE_REASON_EOF, MPV_RENDER_PARAM_API_TYPE,
    MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, MPV_RENDER_PARAM_FLIP_Y, MPV_RENDER_PARAM_INVALID,
    MPV_RENDER_PARAM_OPENGL_FBO, MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, MPV_RENDER_PARAM_SW_FORMAT,
    MPV_RENDER_PARAM_SW_POINTER, MPV_RENDER_PARAM_SW_SIZE, MPV_RENDER_PARAM_SW_STRIDE,
    MPV_RENDER_UPDATE_FRAME,
};

#[derive(Debug, Clone)]
pub struct PlaybackState {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub buffering: bool,
    pub eof_reached: bool,
    pub idle: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub video_width: i64,
    pub video_height: i64,
    pub fps: f64,
    pub cache_duration: f64,
    pub hwdec_current: String,
    pub audio_only: bool,
    pub last_error: Option<String>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: false,
            buffering: false,
            eof_reached: false,
            idle: true,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            video_width: 0,
            video_height: 0,
            fps: 30.0,
            cache_duration: 0.0,
            hwdec_current: String::new(),
            audio_only: false,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaHeaders {
    pub referer: String,
    pub user_agent: String,
}

impl Default for MediaHeaders {
    fn default() -> Self {
        Self {
            referer: "https://www.bilibili.com/".to_string(),
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    FileLoaded,
    EndOfFile,
    Error(String),
    SeekCompleted,
}

struct GlRenderState {
    ctx: *mut mpv_render_context,
    _callback_box: *mut Box<dyn Fn() + Send + Sync>,
}

// SAFETY: OpenGL render context is only accessed from the render/UI thread via Mutex.
unsafe impl Send for GlRenderState {}

pub struct MpvPlayer {
    lib: Arc<MpvLib>,
    handle: *mut mpv_handle,
    render: Mutex<Option<GlRenderState>>,
    state: Arc<Mutex<PlaybackState>>,
    events: Arc<Mutex<Vec<PlayerEvent>>>,
    frame_dirty: Arc<AtomicBool>,
    pending_video_fallbacks: Mutex<Vec<String>>,
    pending_audio_urls: Mutex<Vec<String>>,
    pending_start_sec: Mutex<Option<f64>>,
    has_loaded_current: AtomicBool,
    shutdown: Arc<AtomicBool>,
}

// SAFETY: libmpv handle APIs are thread-safe.
unsafe impl Send for MpvPlayer {}
unsafe impl Sync for MpvPlayer {}

unsafe extern "C" fn gl_get_proc_address_trampoline(
    ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        let f = &*(ctx as *const Box<dyn Fn(&str) -> *const c_void>);
        match CStr::from_ptr(name).to_str() {
            Ok(s) => f(s) as *mut c_void,
            Err(_) => ptr::null_mut(),
        }
    }
}

unsafe extern "C" fn render_update_trampoline(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    unsafe {
        let f = &*(cb_ctx as *const Box<dyn Fn() + Send + Sync>);
        f();
    }
}

impl MpvPlayer {
    pub fn new(hwdec: &str) -> Result<Arc<Self>> {
        let lib = MpvLib::load()?;
        let handle = unsafe { (lib.mpv_create)() };
        if handle.is_null() {
            return Err(MpvError::CreateFailed);
        }

        let set_opt = |k: &str, v: &str| -> Result<()> {
            let ck = to_cstring(k)?;
            let cv = to_cstring(v)?;
            let rc = unsafe { (lib.mpv_set_option_string)(handle, ck.as_ptr(), cv.as_ptr()) };
            lib.check(rc)
        };

        // Core options for embedded OpenGL texture rendering + Bilibili DASH streaming
        let _ = set_opt("vo", "libmpv");
        let _ = set_opt("hwdec", if hwdec.is_empty() { "auto-safe" } else { hwdec });
        let _ = set_opt("keep-open", "yes");
        let _ = set_opt("idle", "yes");
        let _ = set_opt("cache", "yes");
        let _ = set_opt("demuxer-max-bytes", "134217728"); // 128 MiB
        let _ = set_opt("demuxer-max-back-bytes", "67108864"); // 64 MiB
        let _ = set_opt("audio-client-name", "BiliDesk-Q");
        let _ = set_opt("osd-level", "0");
        let _ = set_opt("osc", "no");
        let _ = set_opt("input-default-bindings", "no");
        let _ = set_opt("input-vo-keyboard", "no");
        let _ = set_opt("terminal", "no");
        let _ = set_opt("msg-level", "all=warn");
        let _ = set_opt("ytdl", "no");

        let rc = unsafe { (lib.mpv_initialize)(handle) };
        lib.check(rc)?;

        // Observe key properties
        let observed = [
            ("time-pos", MpvFormat::Double),
            ("duration", MpvFormat::Double),
            ("pause", MpvFormat::Flag),
            ("paused-for-cache", MpvFormat::Flag),
            ("eof-reached", MpvFormat::Flag),
            ("idle-active", MpvFormat::Flag),
            ("volume", MpvFormat::Double),
            ("mute", MpvFormat::Flag),
            ("speed", MpvFormat::Double),
            ("width", MpvFormat::Int64),
            ("height", MpvFormat::Int64),
            ("estimated-vf-fps", MpvFormat::Double),
            ("demuxer-cache-duration", MpvFormat::Double),
            ("hwdec-current", MpvFormat::String),
        ];
        for (i, (name, fmt)) in observed.iter().enumerate() {
            let cname = to_cstring(name)?;
            unsafe {
                (lib.mpv_observe_property)(handle, (i + 1) as u64, cname.as_ptr(), *fmt as c_int);
            }
        }

        let player = Arc::new(Self {
            lib,
            handle,
            render: Mutex::new(None),
            state: Arc::new(Mutex::new(PlaybackState::default())),
            events: Arc::new(Mutex::new(Vec::new())),
            frame_dirty: Arc::new(AtomicBool::new(false)),
            pending_video_fallbacks: Mutex::new(Vec::new()),
            pending_audio_urls: Mutex::new(Vec::new()),
            pending_start_sec: Mutex::new(None),
            has_loaded_current: AtomicBool::new(false),
            shutdown: Arc::new(AtomicBool::new(false)),
        });

        // Spawn background event polling thread
        let weak_player = Arc::downgrade(&player);
        std::thread::Builder::new()
            .name("bili-mpv-events".to_string())
            .spawn(move || {
                while let Some(p) = weak_player.upgrade() {
                    if p.shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    p.poll_one_event(0.2);
                }
            })
            .ok();

        Ok(player)
    }

    pub fn init_opengl<F, U>(&self, get_proc_address: F, on_update: U) -> Result<()>
    where
        F: Fn(&str) -> *const c_void + 'static,
        U: Fn() + Send + Sync + 'static,
    {
        let mut guard = self.render.lock();
        if guard.is_some() {
            return Ok(());
        }

        let mut gpa_box: Box<dyn Fn(&str) -> *const c_void> = Box::new(get_proc_address);
        let mut gl_init = mpv_opengl_init_params {
            get_proc_address: gl_get_proc_address_trampoline,
            get_proc_address_ctx: (&mut gpa_box as *mut Box<dyn Fn(&str) -> *const c_void>)
                as *mut c_void,
        };
        let api_type = CString::new("opengl").unwrap();

        let mut params = [
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_API_TYPE,
                data: api_type.as_ptr() as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: &mut gl_init as *mut mpv_opengl_init_params as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let mut ctx: *mut mpv_render_context = ptr::null_mut();
        let rc = unsafe {
            (self.lib.mpv_render_context_create)(&mut ctx, self.handle, params.as_mut_ptr())
        };
        self.lib.check(rc)?;

        let dirty = self.frame_dirty.clone();
        let cb: Box<dyn Fn() + Send + Sync> = Box::new(move || {
            dirty.store(true, Ordering::Release);
            on_update();
        });
        let cb_ptr = Box::into_raw(Box::new(cb));

        unsafe {
            (self.lib.mpv_render_context_set_update_callback)(
                ctx,
                Some(render_update_trampoline),
                cb_ptr as *mut c_void,
            );
        }

        *guard = Some(GlRenderState {
            ctx,
            _callback_box: cb_ptr,
        });
        Ok(())
    }

    pub fn is_opengl_initialized(&self) -> bool {
        self.render.lock().is_some()
    }

    pub fn is_render_initialized(&self) -> bool {
        self.render.lock().is_some()
    }

    /// Initialize libmpv `MPV_RENDER_API_TYPE_SW` software/RGBA renderer (ideal for wgpu/Vulkan UI!).
    pub fn init_software<U>(&self, on_update: U) -> Result<()>
    where
        U: Fn() + Send + Sync + 'static,
    {
        let mut guard = self.render.lock();
        if guard.is_some() {
            return Ok(());
        }

        let api_type = CString::new("sw").unwrap();
        let mut params = [
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_API_TYPE,
                data: api_type.as_ptr() as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let mut ctx: *mut mpv_render_context = ptr::null_mut();
        let rc = unsafe {
            (self.lib.mpv_render_context_create)(&mut ctx, self.handle, params.as_mut_ptr())
        };
        self.lib.check(rc)?;

        let dirty = self.frame_dirty.clone();
        let cb: Box<dyn Fn() + Send + Sync> = Box::new(move || {
            dirty.store(true, Ordering::Release);
            on_update();
        });
        let cb_ptr = Box::into_raw(Box::new(cb));

        unsafe {
            (self.lib.mpv_render_context_set_update_callback)(
                ctx,
                Some(render_update_trampoline),
                cb_ptr as *mut c_void,
            );
        }

        *guard = Some(GlRenderState {
            ctx,
            _callback_box: cb_ptr,
        });
        Ok(())
    }

    /// Render the current video frame into an RGBA8 buffer (`width * height * 4` bytes).
    /// Returns `Ok(true)` if a fresh frame was drawn.
    pub fn render_to_rgba(&self, width: usize, height: usize, buf: &mut Vec<u8>) -> Result<bool> {
        let guard = self.render.lock();
        let Some(render) = guard.as_ref() else {
            return Ok(false);
        };

        let flags = unsafe { (self.lib.mpv_render_context_update)(render.ctx) };
        let should_draw = (flags & MPV_RENDER_UPDATE_FRAME) != 0
            || self.frame_dirty.swap(false, Ordering::AcqRel);
        if !should_draw && buf.len() == width * height * 4 {
            return Ok(false);
        }

        let w = width.max(2);
        let h = height.max(2);
        let stride: usize = w * 4;
        let needed = stride * h;
        if buf.len() != needed {
            buf.resize(needed, 0);
        }

        let mut sw_size: [c_int; 2] = [w as c_int, h as c_int];
        let sw_format = CString::new("rgba").unwrap();
        let mut sw_stride: usize = stride;
        let mut block: c_int = 0;

        let mut params = [
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_SW_SIZE,
                data: sw_size.as_mut_ptr() as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_SW_FORMAT,
                data: sw_format.as_ptr() as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_SW_STRIDE,
                data: &mut sw_stride as *mut usize as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_SW_POINTER,
                data: buf.as_mut_ptr() as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: &mut block as *mut c_int as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let rc = unsafe { (self.lib.mpv_render_context_render)(render.ctx, params.as_mut_ptr()) };
        self.lib.check(rc)?;
        unsafe {
            (self.lib.mpv_render_context_report_swap)(render.ctx);
        }
        Ok(true)
    }

    pub fn has_new_frame(&self) -> bool {
        self.frame_dirty.load(Ordering::Acquire)
    }

    pub fn render_to_fbo(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<bool> {
        let guard = self.render.lock();
        let Some(render) = guard.as_ref() else {
            return Ok(false);
        };

        let flags = unsafe { (self.lib.mpv_render_context_update)(render.ctx) };
        let should_draw = (flags & MPV_RENDER_UPDATE_FRAME) != 0
            || self.frame_dirty.swap(false, Ordering::AcqRel);

        let mut fbo_param = mpv_opengl_fbo {
            fbo,
            w: width.max(1),
            h: height.max(1),
            internal_format: 0,
        };
        let mut flip: c_int = if flip_y { 1 } else { 0 };
        let mut block: c_int = 0;

        let mut params = [
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_OPENGL_FBO,
                data: &mut fbo_param as *mut mpv_opengl_fbo as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_FLIP_Y,
                data: &mut flip as *mut c_int as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: &mut block as *mut c_int as *mut c_void,
            },
            mpv_render_param {
                r#type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let rc = unsafe { (self.lib.mpv_render_context_render)(render.ctx, params.as_mut_ptr()) };
        self.lib.check(rc)?;
        unsafe {
            (self.lib.mpv_render_context_report_swap)(render.ctx);
        }
        Ok(should_draw)
    }

    pub fn destroy_opengl(&self) {
        let mut guard = self.render.lock();
        if let Some(render) = guard.take() {
            unsafe {
                (self.lib.mpv_render_context_set_update_callback)(render.ctx, None, ptr::null_mut());
                (self.lib.mpv_render_context_free)(render.ctx);
                drop(Box::from_raw(render._callback_box));
            }
        }
    }

    fn apply_headers(&self, headers: &MediaHeaders) -> Result<()> {
        self.set_property_string("referrer", &headers.referer)?;
        self.set_property_string("user-agent", &headers.user_agent)?;
        let _ = self.set_property_string("http-header-fields", "Origin: https://www.bilibili.com");
        Ok(())
    }

    pub fn load_dash(
        &self,
        video_url: &str,
        audio_url: Option<&str>,
        start_sec: Option<f64>,
        headers: &MediaHeaders,
    ) -> Result<()> {
        let v_urls = vec![video_url.to_string()];
        let a_urls: Vec<String> = audio_url.into_iter().map(|s| s.to_string()).collect();
        self.load_dash_candidates(&v_urls, &a_urls, start_sec, headers)
    }

    /// Load a DASH stream with ordered CDN fallback URLs: if the primary CDN returns HTTP 403/404/timeout
    /// before playback starts, libmpv automatically retries the next mirror seamlessly!
    pub fn load_dash_candidates(
        &self,
        video_urls: &[String],
        audio_urls: &[String],
        start_sec: Option<f64>,
        headers: &MediaHeaders,
    ) -> Result<()> {
        let Some(first_video) = video_urls.first() else {
            return Ok(());
        };
        self.apply_headers(headers)?;
        *self.pending_video_fallbacks.lock() = video_urls.iter().skip(1).cloned().collect();
        *self.pending_audio_urls.lock() = audio_urls.to_vec();
        *self.pending_start_sec.lock() = start_sec.filter(|&s| s > 0.5);
        self.has_loaded_current.store(false, Ordering::Release);
        {
            let mut st = self.state.lock();
            st.eof_reached = false;
            st.last_error = None;
            st.buffering = true;
        }
        self.command(&["loadfile", first_video, "replace"])?;
        self.set_pause(false)?;
        Ok(())
    }

    pub fn load_live(&self, stream_url: &str, headers: &MediaHeaders) -> Result<()> {
        self.load_live_candidates(&[stream_url.to_string()], headers)
    }

    pub fn load_live_candidates(&self, stream_urls: &[String], headers: &MediaHeaders) -> Result<()> {
        let Some(first) = stream_urls.first() else {
            return Ok(());
        };
        self.apply_headers(headers)?;
        *self.pending_video_fallbacks.lock() = stream_urls.iter().skip(1).cloned().collect();
        self.pending_audio_urls.lock().clear();
        *self.pending_start_sec.lock() = None;
        self.has_loaded_current.store(false, Ordering::Release);
        {
            let mut st = self.state.lock();
            st.eof_reached = false;
            st.last_error = None;
            st.buffering = true;
        }
        self.command(&["loadfile", first, "replace"])?;
        self.set_pause(false)?;
        Ok(())
    }

    pub fn load_local(&self, file_path: &str, start_sec: Option<f64>) -> Result<()> {
        self.pending_video_fallbacks.lock().clear();
        self.pending_audio_urls.lock().clear();
        *self.pending_start_sec.lock() = start_sec.filter(|&s| s > 0.5);
        self.has_loaded_current.store(false, Ordering::Release);
        {
            let mut st = self.state.lock();
            st.eof_reached = false;
            st.last_error = None;
        }
        self.command(&["loadfile", file_path, "replace"])?;
        self.set_pause(false)?;
        Ok(())
    }

    pub fn stop(&self) -> Result<()> {
        self.pending_video_fallbacks.lock().clear();
        self.pending_audio_urls.lock().clear();
        *self.pending_start_sec.lock() = None;
        self.has_loaded_current.store(false, Ordering::Release);
        self.command(&["stop"])
    }

    pub fn set_pause(&self, paused: bool) -> Result<()> {
        self.set_property_flag("pause", paused)
    }

    pub fn toggle_pause(&self) -> Result<()> {
        let paused = self.state.lock().paused;
        self.set_pause(!paused)
    }

    pub fn seek_absolute(&self, sec: f64) -> Result<()> {
        let s = format!("{:.3}", sec.max(0.0));
        self.command(&["seek", &s, "absolute"])
    }

    /// Frame-accurate exact seek (used when releasing scrub or non-4K frame scrubbing).
    pub fn seek_absolute_exact(&self, sec: f64) -> Result<()> {
        if !sec.is_finite() {
            return Ok(());
        }
        let s = format!("{:.3}", sec.max(0.0));
        self.command(&["seek", &s, "absolute+exact"])
    }

    /// Fast keyframe-only seek (used while actively dragging the scrubber or scrubbing 4K video).
    pub fn seek_absolute_fast(&self, sec: f64) -> Result<()> {
        if !sec.is_finite() {
            return Ok(());
        }
        let s = format!("{:.3}", sec.max(0.0));
        self.command(&["seek", &s, "absolute+keyframes"])
    }

    pub fn seek_relative(&self, delta_sec: f64) -> Result<()> {
        let s = format!("{:.3}", delta_sec);
        self.command(&["seek", &s, "relative"])
    }

    pub fn set_speed(&self, speed: f64) -> Result<()> {
        let clamped = speed.clamp(0.1, 8.0);
        self.set_property_double("speed", clamped)
    }

    pub fn set_volume(&self, volume: f64) -> Result<()> {
        let clamped = volume.clamp(0.0, 150.0);
        self.set_property_double("volume", clamped)
    }

    pub fn set_mute(&self, muted: bool) -> Result<()> {
        self.set_property_flag("mute", muted)
    }

    pub fn toggle_mute(&self) -> Result<()> {
        let muted = self.state.lock().muted;
        self.set_mute(!muted)
    }

    pub fn set_audio_only(&self, audio_only: bool) -> Result<()> {
        self.state.lock().audio_only = audio_only;
        if audio_only {
            self.set_property_string("vid", "no")
        } else {
            self.set_property_string("vid", "auto")
        }
    }

    pub fn set_hwdec(&self, hwdec: &str) -> Result<()> {
        self.set_property_string("hwdec", hwdec)
    }

    pub fn state(&self) -> PlaybackState {
        self.state.lock().clone()
    }

    pub fn drain_events(&self) -> Vec<PlayerEvent> {
        std::mem::take(&mut *self.events.lock())
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let cstrings: Vec<CString> = args
            .iter()
            .map(|a| to_cstring(a))
            .collect::<Result<Vec<_>>>()?;
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.lib.mpv_command_async)(self.handle, 0, ptrs.as_mut_ptr()) };
        self.lib.check(rc)
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<()> {
        let cname = to_cstring(name)?;
        let cval = to_cstring(value)?;
        let rc =
            unsafe { (self.lib.mpv_set_property_string)(self.handle, cname.as_ptr(), cval.as_ptr()) };
        self.lib.check(rc)
    }

    pub fn set_property_flag(&self, name: &str, value: bool) -> Result<()> {
        let cname = to_cstring(name)?;
        let mut flag: c_int = if value { 1 } else { 0 };
        let rc = unsafe {
            (self.lib.mpv_set_property)(
                self.handle,
                cname.as_ptr(),
                MpvFormat::Flag as c_int,
                &mut flag as *mut c_int as *mut c_void,
            )
        };
        self.lib.check(rc)
    }

    pub fn set_property_double(&self, name: &str, value: f64) -> Result<()> {
        let cname = to_cstring(name)?;
        let mut val: c_double = value;
        let rc = unsafe {
            (self.lib.mpv_set_property)(
                self.handle,
                cname.as_ptr(),
                MpvFormat::Double as c_int,
                &mut val as *mut c_double as *mut c_void,
            )
        };
        self.lib.check(rc)
    }

    fn poll_one_event(&self, timeout_sec: f64) {
        let ev = unsafe { (self.lib.mpv_wait_event)(self.handle, timeout_sec) };
        if ev.is_null() {
            return;
        }
        let event_id = unsafe { (*ev).event_id };
        if event_id == MpvEventId::None as c_int {
            return;
        }
        if event_id == MpvEventId::Shutdown as c_int {
            self.shutdown.store(true, Ordering::Relaxed);
            return;
        }
        if event_id == MpvEventId::FileLoaded as c_int {
            self.has_loaded_current.store(true, Ordering::Release);
            let audio_urls = std::mem::take(&mut *self.pending_audio_urls.lock());
            for (idx, audio) in audio_urls.iter().enumerate() {
                let mode = if idx == 0 { "select" } else { "auto" };
                if self.command(&["audio-add", audio, mode]).is_ok() && idx == 0 {
                    break;
                }
            }
            if let Some(start) = self.pending_start_sec.lock().take() {
                let _ = self.seek_absolute(start);
            }
            self.state.lock().buffering = false;
            self.events.lock().push(PlayerEvent::FileLoaded);
            return;
        }
        if event_id == MpvEventId::EndFile as c_int {
            let data = unsafe { (*ev).data as *const mpv_event_end_file };
            if !data.is_null() {
                let reason = unsafe { (*data).reason };
                let err = unsafe { (*data).error };
                if reason == MPV_END_FILE_REASON_EOF {
                    self.state.lock().eof_reached = true;
                    self.events.lock().push(PlayerEvent::EndOfFile);
                } else if !self.has_loaded_current.load(Ordering::Acquire) {
                    // Opening failed (e.g. Akamai CDN 403 Forbidden or transient timeout):
                    // automatically retry the next backup CDN URL before reporting an error!
                    let next_url = {
                        let mut fb = self.pending_video_fallbacks.lock();
                        if fb.is_empty() {
                            None
                        } else {
                            Some(fb.remove(0))
                        }
                    };
                    if let Some(url) = next_url {
                        tracing::warn!("Primary CDN stream failed (err={}), retrying backup CDN", err);
                        let _ = self.command(&["loadfile", &url, "replace"]);
                        let _ = self.set_pause(false);
                        return;
                    }
                    if err < 0 {
                        let msg = format!("mpv playback error code {}", err);
                        self.state.lock().last_error = Some(msg.clone());
                        self.state.lock().buffering = false;
                        self.events.lock().push(PlayerEvent::Error(msg));
                    }
                } else if err < 0 {
                    let msg = format!("mpv playback error code {}", err);
                    self.state.lock().last_error = Some(msg.clone());
                    self.state.lock().buffering = false;
                    self.events.lock().push(PlayerEvent::Error(msg));
                }
            }
            return;
        }
        if event_id == MpvEventId::Seek as c_int {
            self.events.lock().push(PlayerEvent::SeekCompleted);
            return;
        }
        if event_id == MpvEventId::PropertyChange as c_int {
            let prop = unsafe { (*ev).data as *const mpv_event_property };
            if prop.is_null() {
                return;
            }
            let name = unsafe {
                if (*prop).name.is_null() {
                    return;
                }
                CStr::from_ptr((*prop).name).to_string_lossy()
            };
            let fmt = unsafe { (*prop).format };
            let data = unsafe { (*prop).data };
            if data.is_null() {
                return;
            }
            let mut st = self.state.lock();
            match name.as_ref() {
                "time-pos" if fmt == MpvFormat::Double as c_int => {
                    st.position = unsafe { *(data as *const c_double) };
                }
                "duration" if fmt == MpvFormat::Double as c_int => {
                    st.duration = unsafe { *(data as *const c_double) };
                }
                "pause" if fmt == MpvFormat::Flag as c_int => {
                    st.paused = unsafe { *(data as *const c_int) != 0 };
                }
                "paused-for-cache" if fmt == MpvFormat::Flag as c_int => {
                    st.buffering = unsafe { *(data as *const c_int) != 0 };
                }
                "eof-reached" if fmt == MpvFormat::Flag as c_int => {
                    st.eof_reached = unsafe { *(data as *const c_int) != 0 };
                }
                "idle-active" if fmt == MpvFormat::Flag as c_int => {
                    st.idle = unsafe { *(data as *const c_int) != 0 };
                }
                "volume" if fmt == MpvFormat::Double as c_int => {
                    st.volume = unsafe { *(data as *const c_double) };
                }
                "mute" if fmt == MpvFormat::Flag as c_int => {
                    st.muted = unsafe { *(data as *const c_int) != 0 };
                }
                "speed" if fmt == MpvFormat::Double as c_int => {
                    st.speed = unsafe { *(data as *const c_double) };
                }
                "width" if fmt == MpvFormat::Int64 as c_int => {
                    st.video_width = unsafe { *(data as *const i64) };
                }
                "height" if fmt == MpvFormat::Int64 as c_int => {
                    st.video_height = unsafe { *(data as *const i64) };
                }
                "estimated-vf-fps" if fmt == MpvFormat::Double as c_int => {
                    let f = unsafe { *(data as *const c_double) };
                    if f.is_finite() && f > 1.0 && f <= 240.0 {
                        st.fps = f;
                    }
                }
                "demuxer-cache-duration" if fmt == MpvFormat::Double as c_int => {
                    st.cache_duration = unsafe { *(data as *const c_double) };
                }
                "hwdec-current" if fmt == MpvFormat::String as c_int => {
                    let sptr = unsafe { *(data as *const *const c_char) };
                    if !sptr.is_null() {
                        st.hwdec_current =
                            unsafe { CStr::from_ptr(sptr).to_string_lossy().into_owned() };
                    }
                }
                _ => {}
            }
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.destroy_opengl();
        unsafe {
            (self.lib.mpv_wakeup)(self.handle);
            (self.lib.mpv_terminate_destroy)(self.handle);
        }
    }
}
