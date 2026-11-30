//! Windows DWM native rounded corners & borderless fullscreen border suppression.
//! Dynamically loads `dwmapi.dll` and `user32.dll` at runtime (zero extra crate dependencies).

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const GCLP_HBRBACKGROUND: i32 = -10;

    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWCP_ROUND: u32 = 2;
    const DWMWA_COLOR_NONE: u32 = 0xFFFFFFFE;

    type Hwnd = *mut c_void;
    type Bool = i32;
    type Lparam = isize;
    type EnumWindowsProc = unsafe extern "system" fn(Hwnd, Lparam) -> Bool;

    type DwmSetWindowAttributeFn =
        unsafe extern "system" fn(Hwnd, u32, *const c_void, u32) -> i32;
    type EnumWindowsFn = unsafe extern "system" fn(EnumWindowsProc, Lparam) -> Bool;
    type GetWindowThreadProcessIdFn = unsafe extern "system" fn(Hwnd, *mut u32) -> u32;
    type IsWindowVisibleFn = unsafe extern "system" fn(Hwnd) -> Bool;
    type IsZoomedFn = unsafe extern "system" fn(Hwnd) -> Bool;
    type GetWindowRectFn = unsafe extern "system" fn(Hwnd, *mut RectWin) -> Bool;
    type MonitorFromWindowFn = unsafe extern "system" fn(Hwnd, u32) -> *mut c_void;
    type GetMonitorInfoWFn = unsafe extern "system" fn(*mut c_void, *mut MonitorInfo) -> Bool;
    type SetClassLongPtrWFn = unsafe extern "system" fn(Hwnd, i32, isize) -> isize;
    type CreateSolidBrushFn = unsafe extern "system" fn(u32) -> *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct RectWin {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: RectWin,
        rc_work: RectWin,
        dw_flags: u32,
    }

    struct WinApi {
        _dwm_lib: libloading::Library,
        _user_lib: libloading::Library,
        _gdi_lib: libloading::Library,
        dwm_set_attr: DwmSetWindowAttributeFn,
        enum_windows: EnumWindowsFn,
        get_wnd_pid: GetWindowThreadProcessIdFn,
        is_visible: IsWindowVisibleFn,
        is_zoomed: IsZoomedFn,
        get_window_rect: GetWindowRectFn,
        monitor_from_window: MonitorFromWindowFn,
        get_monitor_info: GetMonitorInfoWFn,
        set_class_long_ptr: Option<SetClassLongPtrWFn>,
        dark_brush: isize,
        light_brush: isize,
    }

    unsafe impl Send for WinApi {}
    unsafe impl Sync for WinApi {}

    static WIN_API: OnceLock<Option<WinApi>> = OnceLock::new();

    fn api() -> Option<&'static WinApi> {
        WIN_API
            .get_or_init(|| unsafe {
                let dwm_lib = libloading::Library::new("dwmapi.dll").ok()?;
                let user_lib = libloading::Library::new("user32.dll").ok()?;
                let gdi_lib = libloading::Library::new("gdi32.dll").ok()?;
                let dwm_set_attr = *dwm_lib
                    .get::<DwmSetWindowAttributeFn>(b"DwmSetWindowAttribute\0")
                    .ok()?;
                let enum_windows = *user_lib.get::<EnumWindowsFn>(b"EnumWindows\0").ok()?;
                let get_wnd_pid = *user_lib
                    .get::<GetWindowThreadProcessIdFn>(b"GetWindowThreadProcessId\0")
                    .ok()?;
                let is_visible = *user_lib.get::<IsWindowVisibleFn>(b"IsWindowVisible\0").ok()?;
                let is_zoomed = *user_lib.get::<IsZoomedFn>(b"IsZoomed\0").ok()?;
                let get_window_rect = *user_lib
                    .get::<GetWindowRectFn>(b"GetWindowRect\0")
                    .ok()?;
                let monitor_from_window = *user_lib
                    .get::<MonitorFromWindowFn>(b"MonitorFromWindow\0")
                    .ok()?;
                let get_monitor_info = *user_lib
                    .get::<GetMonitorInfoWFn>(b"GetMonitorInfoW\0")
                    .ok()?;
                let set_class_long_ptr = user_lib
                    .get::<SetClassLongPtrWFn>(b"SetClassLongPtrW\0")
                    .ok()
                    .map(|f| *f);
                let (dark_brush, light_brush) = gdi_lib
                    .get::<CreateSolidBrushFn>(b"CreateSolidBrush\0")
                    .ok()
                    .map(|f| {
                        let cb = *f;
                        // COLORREF is 0x00BBGGRR
                        (cb(0x00161414) as isize, cb(0x00F8F6F8) as isize)
                    })
                    .unwrap_or((0, 0));
                Some(WinApi {
                    _dwm_lib: dwm_lib,
                    _user_lib: user_lib,
                    _gdi_lib: gdi_lib,
                    dwm_set_attr,
                    enum_windows,
                    get_wnd_pid,
                    is_visible,
                    is_zoomed,
                    get_window_rect,
                    monitor_from_window,
                    get_monitor_info,
                    set_class_long_ptr,
                    dark_brush,
                    light_brush,
                })
            })
            .as_ref()
    }

    struct EnumCtx {
        pid: u32,
        dark_mode: bool,
        api: &'static WinApi,
    }

    unsafe extern "system" fn enum_cb(hwnd: Hwnd, lparam: Lparam) -> Bool {
        unsafe {
            let ctx = &*(lparam as *const EnumCtx);
            let mut wnd_pid: u32 = 0;
            (ctx.api.get_wnd_pid)(hwnd, &mut wnd_pid);
            if wnd_pid != ctx.pid || (ctx.api.is_visible)(hwnd) == 0 {
                return 1;
            }

            let zoomed = (ctx.api.is_zoomed)(hwnd) != 0;
            let mut w_rect = RectWin::default();
            let mut is_fullscreen = false;
            if (ctx.api.get_window_rect)(hwnd, &mut w_rect) != 0 {
                let hmon = (ctx.api.monitor_from_window)(hwnd, 2); // MONITOR_DEFAULTTONEAREST
                if !hmon.is_null() {
                    let mut mi = MonitorInfo {
                        cb_size: std::mem::size_of::<MonitorInfo>() as u32,
                        rc_monitor: RectWin::default(),
                        rc_work: RectWin::default(),
                        dw_flags: 0,
                    };
                    if (ctx.api.get_monitor_info)(hmon, &mut mi) != 0 {
                        let m = mi.rc_monitor;
                        if w_rect.left <= m.left
                            && w_rect.top <= m.top
                            && w_rect.right >= m.right
                            && w_rect.bottom >= m.bottom
                        {
                            is_fullscreen = true;
                        }
                    }
                }
            }

            // Keep DWM borderless & suppress Windows accent blue border (especially visible in fullscreen)
            let corner_pref: u32 = if zoomed || is_fullscreen {
                DWMWCP_DONOTROUND
            } else {
                DWMWCP_ROUND
            };
            let _ = (ctx.api.dwm_set_attr)(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );

            // Suppress Windows accent blue border (especially visible at bottom in fullscreen)
            let border_none: u32 = DWMWA_COLOR_NONE;
            let _ = (ctx.api.dwm_set_attr)(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border_none as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );

            let dark_val: i32 = if ctx.dark_mode { 1 } else { 0 };
            let _ = (ctx.api.dwm_set_attr)(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_val as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );

            // Replace Win32 class white background brush so new/resizing viewports NEVER flash white!
            if let Some(set_cls) = ctx.api.set_class_long_ptr {
                let brush = if ctx.dark_mode {
                    ctx.api.dark_brush
                } else {
                    ctx.api.light_brush
                };
                if brush != 0 {
                    let _ = set_cls(hwnd, GCLP_HBRBACKGROUND, brush);
                }
            }
        }
        1
    }

    pub fn sync_windows_dwm_chrome(dark_mode: bool) {
        let Some(api) = api() else { return };
        let ctx = EnumCtx {
            pid: std::process::id(),
            dark_mode,
            api,
        };
        unsafe {
            (api.enum_windows)(enum_cb, &ctx as *const EnumCtx as Lparam);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub fn sync_windows_dwm_chrome(_dark_mode: bool) {}
}

pub use imp::sync_windows_dwm_chrome;
