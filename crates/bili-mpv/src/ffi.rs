#![allow(non_camel_case_types, dead_code)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int, c_void};
use std::path::PathBuf;
use std::sync::Arc;

use libloading::{Library, Symbol};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MpvError {
    #[error("Failed to load libmpv: {0}")]
    LibraryLoad(String),
    #[error("Missing libmpv symbol: {0}")]
    MissingSymbol(String),
    #[error("mpv_create returned null")]
    CreateFailed,
    #[error("mpv error ({code}): {message}")]
    Api { code: i32, message: String },
    #[error("Nul byte in string argument")]
    InvalidString,
}

pub type Result<T> = std::result::Result<T, MpvError>;

#[repr(C)]
pub struct mpv_handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct mpv_render_context {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvFormat {
    None = 0,
    String = 1,
    OsdString = 2,
    Flag = 3,
    Int64 = 4,
    Double = 5,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvEventId {
    None = 0,
    Shutdown = 1,
    LogMessage = 2,
    GetPropertyReply = 3,
    SetPropertyReply = 4,
    CommandReply = 5,
    StartFile = 6,
    EndFile = 7,
    FileLoaded = 8,
    Idle = 11,
    Tick = 14,
    ClientMessage = 16,
    VideoReconfig = 17,
    AudioReconfig = 18,
    Seek = 20,
    PlaybackRestart = 21,
    PropertyChange = 22,
    QueueOverflow = 24,
    Hook = 25,
}

#[repr(C)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
pub const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
pub const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
pub const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;

pub const MPV_RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
pub struct mpv_render_param {
    pub r#type: c_int,
    pub data: *mut c_void,
}

pub type GetProcAddressFn =
    unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void;

#[repr(C)]
pub struct mpv_opengl_init_params {
    pub get_proc_address: GetProcAddressFn,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub type RenderUpdateFn = unsafe extern "C" fn(cb_ctx: *mut c_void);

pub struct MpvLib {
    _lib: Library,
    pub mpv_error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    pub mpv_free: unsafe extern "C" fn(*mut c_void),
    pub mpv_create: unsafe extern "C" fn() -> *mut mpv_handle,
    pub mpv_initialize: unsafe extern "C" fn(*mut mpv_handle) -> c_int,
    pub mpv_terminate_destroy: unsafe extern "C" fn(*mut mpv_handle),
    pub mpv_set_option_string:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    pub mpv_set_property:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int,
    pub mpv_set_property_string:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    pub mpv_get_property:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int,
    pub mpv_get_property_string:
        unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> *mut c_char,
    pub mpv_command: unsafe extern "C" fn(*mut mpv_handle, *mut *const c_char) -> c_int,
    pub mpv_command_async:
        unsafe extern "C" fn(*mut mpv_handle, u64, *mut *const c_char) -> c_int,
    pub mpv_command_string: unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> c_int,
    pub mpv_observe_property:
        unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int,
    pub mpv_wait_event: unsafe extern "C" fn(*mut mpv_handle, c_double) -> *mut mpv_event,
    pub mpv_wakeup: unsafe extern "C" fn(*mut mpv_handle),
    pub mpv_render_context_create: unsafe extern "C" fn(
        *mut *mut mpv_render_context,
        *mut mpv_handle,
        *mut mpv_render_param,
    ) -> c_int,
    pub mpv_render_context_set_update_callback:
        unsafe extern "C" fn(*mut mpv_render_context, Option<RenderUpdateFn>, *mut c_void),
    pub mpv_render_context_update: unsafe extern "C" fn(*mut mpv_render_context) -> u64,
    pub mpv_render_context_render:
        unsafe extern "C" fn(*mut mpv_render_context, *mut mpv_render_param) -> c_int,
    pub mpv_render_context_report_swap: unsafe extern "C" fn(*mut mpv_render_context),
    pub mpv_render_context_free: unsafe extern "C" fn(*mut mpv_render_context),
}

// SAFETY: libmpv functions are thread-safe to invoke across threads.
unsafe impl Send for MpvLib {}
unsafe impl Sync for MpvLib {}

impl MpvLib {
    pub fn load() -> Result<Arc<Self>> {
        let mut candidates: Vec<PathBuf> = Vec::new();

        // 1) Highest priority: explicit user override via BILIDESK_LIBMPV_PATH
        if let Ok(env_path) = std::env::var("BILIDESK_LIBMPV_PATH") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }

        // 2) Bundled alongside executable or working directory
        #[cfg(target_os = "windows")]
        {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    candidates.push(dir.join("libmpv-2.dll"));
                    candidates.push(dir.join("mpv-2.dll"));
                    candidates.push(dir.join("libs").join("libmpv-2.dll"));
                }
            }
            if let Ok(cwd) = std::env::current_dir() {
                candidates.push(cwd.join("libs").join("libmpv-2.dll"));
                candidates.push(cwd.join("libmpv-2.dll"));
            }
            candidates.push(PathBuf::from("libmpv-2.dll"));
            candidates.push(PathBuf::from("mpv-2.dll"));
        }

        #[cfg(target_os = "macos")]
        {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    candidates.push(dir.join("libmpv.dylib"));
                    candidates.push(dir.join("libmpv.2.dylib"));
                    candidates.push(dir.join("../Frameworks/libmpv.dylib"));
                    candidates.push(dir.join("../Frameworks/libmpv.2.dylib"));
                }
            }
            if let Ok(cwd) = std::env::current_dir() {
                candidates.push(cwd.join("libs").join("libmpv.dylib"));
                candidates.push(cwd.join("libmpv.dylib"));
            }
            // Homebrew (Apple Silicon & Intel) + standard system loader
            candidates.push(PathBuf::from("/opt/homebrew/lib/libmpv.dylib"));
            candidates.push(PathBuf::from("/opt/homebrew/lib/libmpv.2.dylib"));
            candidates.push(PathBuf::from("/usr/local/lib/libmpv.dylib"));
            candidates.push(PathBuf::from("/usr/local/lib/libmpv.2.dylib"));
            candidates.push(PathBuf::from("libmpv.dylib"));
            candidates.push(PathBuf::from("libmpv.2.dylib"));
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    candidates.push(dir.join("libmpv.so.2"));
                    candidates.push(dir.join("libmpv.so"));
                    candidates.push(dir.join("libs").join("libmpv.so.2"));
                }
            }
            if let Ok(cwd) = std::env::current_dir() {
                candidates.push(cwd.join("libs").join("libmpv.so.2"));
                candidates.push(cwd.join("libmpv.so.2"));
            }
            candidates.push(PathBuf::from("libmpv.so.2"));
            candidates.push(PathBuf::from("libmpv.so"));
            candidates.push(PathBuf::from("/usr/lib/x86_64-linux-gnu/libmpv.so.2"));
            candidates.push(PathBuf::from("/usr/lib/aarch64-linux-gnu/libmpv.so.2"));
            candidates.push(PathBuf::from("/usr/lib64/libmpv.so.2"));
            candidates.push(PathBuf::from("/usr/lib/libmpv.so.2"));
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            candidates.push(PathBuf::from("libmpv.so.2"));
            candidates.push(PathBuf::from("libmpv.so"));
        }

        let mut last_err = String::new();
        let mut loaded = None;
        for path in &candidates {
            match unsafe { Library::new(path) } {
                Ok(lib) => {
                    tracing::info!("Loaded libmpv from {:?}", path);
                    loaded = Some(lib);
                    break;
                }
                Err(e) => {
                    last_err = format!("{:?}: {}", path, e);
                }
            }
        }

        let lib = loaded.ok_or_else(|| {
            let tried: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
            MpvError::LibraryLoad(format!("tried [{}]; last error: {}", tried.join(", "), last_err))
        })?;

        macro_rules! load_sym {
            ($name:ident, $ty:ty) => {{
                let sym: Symbol<$ty> = unsafe {
                    lib.get(concat!(stringify!($name), "\0").as_bytes())
                        .map_err(|_| MpvError::MissingSymbol(stringify!($name).to_string()))?
                };
                *sym
            }};
        }

        let mpv_error_string = load_sym!(mpv_error_string, unsafe extern "C" fn(c_int) -> *const c_char);
        let mpv_free = load_sym!(mpv_free, unsafe extern "C" fn(*mut c_void));
        let mpv_create = load_sym!(mpv_create, unsafe extern "C" fn() -> *mut mpv_handle);
        let mpv_initialize = load_sym!(mpv_initialize, unsafe extern "C" fn(*mut mpv_handle) -> c_int);
        let mpv_terminate_destroy =
            load_sym!(mpv_terminate_destroy, unsafe extern "C" fn(*mut mpv_handle));
        let mpv_set_option_string = load_sym!(
            mpv_set_option_string,
            unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int
        );
        let mpv_set_property = load_sym!(
            mpv_set_property,
            unsafe extern "C" fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int
        );
        let mpv_set_property_string = load_sym!(
            mpv_set_property_string,
            unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int
        );
        let mpv_get_property = load_sym!(
            mpv_get_property,
            unsafe extern "C" fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int
        );
        let mpv_get_property_string = load_sym!(
            mpv_get_property_string,
            unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> *mut c_char
        );
        let mpv_command = load_sym!(
            mpv_command,
            unsafe extern "C" fn(*mut mpv_handle, *mut *const c_char) -> c_int
        );
        let mpv_command_async = load_sym!(
            mpv_command_async,
            unsafe extern "C" fn(*mut mpv_handle, u64, *mut *const c_char) -> c_int
        );
        let mpv_command_string = load_sym!(
            mpv_command_string,
            unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> c_int
        );
        let mpv_observe_property = load_sym!(
            mpv_observe_property,
            unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int
        );
        let mpv_wait_event = load_sym!(
            mpv_wait_event,
            unsafe extern "C" fn(*mut mpv_handle, c_double) -> *mut mpv_event
        );
        let mpv_wakeup = load_sym!(mpv_wakeup, unsafe extern "C" fn(*mut mpv_handle));
        let mpv_render_context_create = load_sym!(
            mpv_render_context_create,
            unsafe extern "C" fn(
                *mut *mut mpv_render_context,
                *mut mpv_handle,
                *mut mpv_render_param,
            ) -> c_int
        );
        let mpv_render_context_set_update_callback = load_sym!(
            mpv_render_context_set_update_callback,
            unsafe extern "C" fn(*mut mpv_render_context, Option<RenderUpdateFn>, *mut c_void)
        );
        let mpv_render_context_update = load_sym!(
            mpv_render_context_update,
            unsafe extern "C" fn(*mut mpv_render_context) -> u64
        );
        let mpv_render_context_render = load_sym!(
            mpv_render_context_render,
            unsafe extern "C" fn(*mut mpv_render_context, *mut mpv_render_param) -> c_int
        );
        let mpv_render_context_report_swap = load_sym!(
            mpv_render_context_report_swap,
            unsafe extern "C" fn(*mut mpv_render_context)
        );
        let mpv_render_context_free = load_sym!(
            mpv_render_context_free,
            unsafe extern "C" fn(*mut mpv_render_context)
        );

        Ok(Arc::new(Self {
            _lib: lib,
            mpv_error_string,
            mpv_free,
            mpv_create,
            mpv_initialize,
            mpv_terminate_destroy,
            mpv_set_option_string,
            mpv_set_property,
            mpv_set_property_string,
            mpv_get_property,
            mpv_get_property_string,
            mpv_command,
            mpv_command_async,
            mpv_command_string,
            mpv_observe_property,
            mpv_wait_event,
            mpv_wakeup,
            mpv_render_context_create,
            mpv_render_context_set_update_callback,
            mpv_render_context_update,
            mpv_render_context_render,
            mpv_render_context_report_swap,
            mpv_render_context_free,
        }))
    }

    pub fn check(&self, code: c_int) -> Result<()> {
        if code >= 0 {
            return Ok(());
        }
        let msg = unsafe {
            let ptr = (self.mpv_error_string)(code);
            if ptr.is_null() {
                "unknown mpv error".to_string()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        };
        Err(MpvError::Api { code, message: msg })
    }
}

pub fn to_cstring(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| MpvError::InvalidString)
}
