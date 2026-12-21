//! Windows DWM native rounded corners, borderless fullscreen (covering taskbar),
//! border suppression, and window focus/maximize helpers.
//! Dynamically loads `dwmapi.dll`, `user32.dll`, and `gdi32.dll` at runtime.

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HyprBorderStyle {
    pub width: f32,
    /// Unmultiplied RGBA from Hyprland's `general:col.active_border`.
    pub active_rgba: [u8; 4],
    /// Unmultiplied RGBA from Hyprland's `general:col.inactive_border`.
    pub inactive_rgba: [u8; 4],
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
    const DWMWA_CLOAK: u32 = 13;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const GCLP_HBRBACKGROUND: i32 = -10;
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;

    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWCP_ROUND: u32 = 2;
    const DWMWA_COLOR_NONE: u32 = 0xFFFFFFFE;

    const WS_CAPTION: isize = 0x00C0_0000;
    const WS_THICKFRAME: isize = 0x0004_0000;
    const WS_BORDER: isize = 0x0080_0000;
    const WS_DLGFRAME: isize = 0x0040_0000;
    const WS_SYSMENU: isize = 0x0008_0000;
    const WS_MAXIMIZE: isize = 0x0100_0000;
    const WS_POPUP: isize = 0x8000_0000u32 as isize;
    const WS_VISIBLE: isize = 0x1000_0000;

    const WS_EX_DLGMODALFRAME: isize = 0x0000_0001;
    const WS_EX_WINDOWEDGE: isize = 0x0000_0100;
    const WS_EX_CLIENTEDGE: isize = 0x0000_0200;

    const HWND_TOP: *mut c_void = 0 as *mut c_void;
    const HWND_TOPMOST: *mut c_void = (-1isize) as *mut c_void;
    const HWND_NOTOPMOST: *mut c_void = (-2isize) as *mut c_void;

    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SW_HIDE: i32 = 0;
    const SW_RESTORE: i32 = 9;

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
    type IsIconicFn = unsafe extern "system" fn(Hwnd) -> Bool;
    type GetWindowRectFn = unsafe extern "system" fn(Hwnd, *mut RectWin) -> Bool;
    type GetWindowTextWFn = unsafe extern "system" fn(Hwnd, *mut u16, i32) -> i32;
    type MonitorFromWindowFn = unsafe extern "system" fn(Hwnd, u32) -> *mut c_void;
    type GetMonitorInfoWFn = unsafe extern "system" fn(*mut c_void, *mut MonitorInfo) -> Bool;
    type SetClassLongPtrWFn = unsafe extern "system" fn(Hwnd, i32, isize) -> isize;
    type GetWindowLongPtrWFn = unsafe extern "system" fn(Hwnd, i32) -> isize;
    type SetWindowLongPtrWFn = unsafe extern "system" fn(Hwnd, i32, isize) -> isize;
    type SetWindowPosFn =
        unsafe extern "system" fn(Hwnd, Hwnd, i32, i32, i32, i32, u32) -> Bool;
    type ShowWindowFn = unsafe extern "system" fn(Hwnd, i32) -> Bool;
    type SetForegroundWindowFn = unsafe extern "system" fn(Hwnd) -> Bool;
    type CreateSolidBrushFn = unsafe extern "system" fn(u32) -> *mut c_void;

    #[repr(C)]
    #[derive(Default, Clone, Copy, PartialEq, Eq)]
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
        is_iconic: IsIconicFn,
        get_window_rect: GetWindowRectFn,
        get_window_text: GetWindowTextWFn,
        monitor_from_window: MonitorFromWindowFn,
        get_monitor_info: GetMonitorInfoWFn,
        set_class_long_ptr: Option<SetClassLongPtrWFn>,
        get_window_long_ptr: Option<GetWindowLongPtrWFn>,
        set_window_long_ptr: Option<SetWindowLongPtrWFn>,
        set_window_pos: SetWindowPosFn,
        show_window: ShowWindowFn,
        set_foreground: SetForegroundWindowFn,
        dark_brush: isize,
        light_brush: isize,
    }

    unsafe impl Send for WinApi {}
    unsafe impl Sync for WinApi {}

    static WIN_API: OnceLock<Option<WinApi>> = OnceLock::new();

    #[derive(Default)]
    struct SavedWindowPlacement {
        fullscreen_active: bool,
        maximized_active: bool,
        saved_rect: Option<RectWin>,
        saved_style: Option<isize>,
    }

    static PLAYER_PLACEMENT: OnceLock<Mutex<SavedWindowPlacement>> = OnceLock::new();
    static MAIN_PLACEMENT: OnceLock<Mutex<SavedWindowPlacement>> = OnceLock::new();

    fn placement() -> &'static Mutex<SavedWindowPlacement> {
        PLAYER_PLACEMENT.get_or_init(|| Mutex::new(SavedWindowPlacement::default()))
    }

    fn main_placement() -> &'static Mutex<SavedWindowPlacement> {
        MAIN_PLACEMENT.get_or_init(|| Mutex::new(SavedWindowPlacement::default()))
    }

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
                let is_iconic = *user_lib.get::<IsIconicFn>(b"IsIconic\0").ok()?;
                let get_window_rect = *user_lib
                    .get::<GetWindowRectFn>(b"GetWindowRect\0")
                    .ok()?;
                let get_window_text = *user_lib
                    .get::<GetWindowTextWFn>(b"GetWindowTextW\0")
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
                let get_window_long_ptr = user_lib
                    .get::<GetWindowLongPtrWFn>(b"GetWindowLongPtrW\0")
                    .ok()
                    .map(|f| *f);
                let set_window_long_ptr = user_lib
                    .get::<SetWindowLongPtrWFn>(b"SetWindowLongPtrW\0")
                    .ok()
                    .map(|f| *f);
                let set_window_pos = *user_lib
                    .get::<SetWindowPosFn>(b"SetWindowPos\0")
                    .ok()?;
                let show_window = *user_lib.get::<ShowWindowFn>(b"ShowWindow\0").ok()?;
                let set_foreground = *user_lib
                    .get::<SetForegroundWindowFn>(b"SetForegroundWindow\0")
                    .ok()?;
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
                    is_iconic,
                    get_window_rect,
                    get_window_text,
                    monitor_from_window,
                    get_monitor_info,
                    set_class_long_ptr,
                    get_window_long_ptr,
                    set_window_long_ptr,
                    set_window_pos,
                    show_window,
                    set_foreground,
                    dark_brush,
                    light_brush,
                })
            })
            .as_ref()
    }

    unsafe fn window_title(api: &WinApi, hwnd: Hwnd) -> String {
        let mut buf = [0u16; 256];
        let len = unsafe { (api.get_window_text)(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }

    unsafe fn get_monitor_rects(api: &WinApi, hwnd: Hwnd) -> Option<(RectWin, RectWin)> {
        let hmon = unsafe { (api.monitor_from_window)(hwnd, 2) }; // MONITOR_DEFAULTTONEAREST
        if hmon.is_null() {
            return None;
        }
        let mut mi = MonitorInfo {
            cb_size: std::mem::size_of::<MonitorInfo>() as u32,
            rc_monitor: RectWin::default(),
            rc_work: RectWin::default(),
            dw_flags: 0,
        };
        if unsafe { (api.get_monitor_info)(hmon, &mut mi) } != 0 {
            Some((mi.rc_monitor, mi.rc_work))
        } else {
            None
        }
    }

    /// Enforce pure frameless `WS_POPUP` (matching vismos) so Windows NEVER adds a rectangular
    /// system drop shadow during launch/open/close and NEVER falls back to Win7 Classic borders!
    /// Uses native Win11 rounded corners when windowed (`round = true`) and square corners when maximized/fullscreen.
    unsafe fn apply_dwm_borderless(api: &WinApi, hwnd: Hwnd, round: bool, dark_mode: bool, disable_transitions: bool) {
        if let (Some(get_style), Some(set_style)) = (api.get_window_long_ptr, api.set_window_long_ptr) {
            let style = unsafe { get_style(hwnd, GWL_STYLE) };
            let ex_style = unsafe { get_style(hwnd, GWL_EXSTYLE) };
            let bad_style = WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME | WS_SYSMENU;
            let bad_ex = WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME;
            if (style & bad_style) != 0 || (ex_style & bad_ex) != 0 || (style & WS_POPUP) == 0 {
                let new_style = (style & !bad_style) | WS_POPUP;
                let new_ex = ex_style & !bad_ex;
                let _ = unsafe { set_style(hwnd, GWL_STYLE, new_style) };
                let _ = unsafe { set_style(hwnd, GWL_EXSTYLE, new_ex) };
                let _ = unsafe {
                    (api.set_window_pos)(
                        hwnd,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    )
                };
            }
        }

        // Keep DWM rendering ENABLED (never DWMNCRP_DISABLED which shows Win7 Classic borders!),
        // and ALWAYS use DWMWCP_DONOTROUND so Windows NEVER attaches a delayed DWM drop shadow,
        // 1px hairline border, or top black-to-white gradient artifact — Vulkan paints crisp 14px corners directly!
        let corner_pref: u32 = DWMWCP_DONOTROUND;
        let _ = unsafe {
            (api.dwm_set_attr)(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        let border_none: u32 = DWMWA_COLOR_NONE;
        let _ = unsafe {
            (api.dwm_set_attr)(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border_none as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        let dark_val: i32 = if dark_mode { 1 } else { 0 };
        let _ = unsafe {
            (api.dwm_set_attr)(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_val as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            )
        };
        if disable_transitions {
            let disable: i32 = 1;
            let _ = unsafe {
                (api.dwm_set_attr)(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    &disable as *const i32 as *const c_void,
                    std::mem::size_of::<i32>() as u32,
                )
            };
        }
    }

    struct FindCtx {
        pid: u32,
        api: &'static WinApi,
        want_main: bool,
        found: Hwnd,
    }

    unsafe extern "system" fn find_cb(hwnd: Hwnd, lparam: Lparam) -> Bool {
        unsafe {
            let ctx = &mut *(lparam as *mut FindCtx);
            let mut wnd_pid: u32 = 0;
            (ctx.api.get_wnd_pid)(hwnd, &mut wnd_pid);
            if wnd_pid != ctx.pid {
                return 1;
            }
            let title = window_title(ctx.api, hwnd);
            if title.is_empty() {
                return 1;
            }
            let is_main = title == "BiliDesk-M3" || title == "BiliDesk-Q";
            if ctx.want_main {
                if is_main {
                    ctx.found = hwnd;
                    return 0;
                }
            } else if !is_main
                && (title.contains("BiliDesk")
                    || title.contains("本地播放")
                    || title.starts_with("[直播]"))
            {
                ctx.found = hwnd;
                return 0;
            }
        }
        1
    }

    fn find_process_window(want_main: bool) -> Option<Hwnd> {
        let api = api()?;
        let mut ctx = FindCtx {
            pid: std::process::id(),
            api,
            want_main,
            found: std::ptr::null_mut(),
        };
        unsafe {
            (api.enum_windows)(find_cb, &mut ctx as *mut FindCtx as Lparam);
        }
        if ctx.found.is_null() {
            None
        } else {
            Some(ctx.found)
        }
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

            let title = window_title(ctx.api, hwnd);
            let is_player = !title.is_empty() && title != "BiliDesk-M3" && title != "BiliDesk-Q";

            let zoomed = (ctx.api.is_zoomed)(hwnd) != 0;
            let mut w_rect = RectWin::default();
            let mut covers_screen = false;
            if (ctx.api.get_window_rect)(hwnd, &mut w_rect) != 0 {
                if let Some((m, work)) = get_monitor_rects(ctx.api, hwnd) {
                    if (w_rect.left <= m.left && w_rect.top <= m.top && w_rect.right >= m.right && w_rect.bottom >= m.bottom)
                        || (w_rect.left <= work.left && w_rect.top <= work.top && w_rect.right >= work.right && w_rect.bottom >= work.bottom)
                    {
                        covers_screen = true;
                    }
                }
            }

            // Disable DWM default open/close/maximize stretch transitions on the player window
            // so our own synchronized Vulkan alpha+scale+shadow animations look crisp with ZERO artifacts!
            apply_dwm_borderless(
                ctx.api,
                hwnd,
                !(zoomed || covers_screen),
                ctx.dark_mode,
                is_player,
            );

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

    /// True borderless Win32 fullscreen covering the entire monitor (including taskbar),
    /// with DWM border suppressed (no blue edge) and exact windowed rect restoration.
    pub fn set_player_window_fullscreen(fullscreen: bool, dark_mode: bool) {
        let Some(api) = api() else { return };
        let Some(hwnd) = find_process_window(false) else { return };
        let Ok(mut st) = placement().lock() else { return };

        if st.fullscreen_active == fullscreen {
            return;
        }

        unsafe {
            if fullscreen {
                if !st.maximized_active && st.saved_rect.is_none() {
                    let mut r = RectWin::default();
                    if (api.get_window_rect)(hwnd, &mut r) != 0 {
                        st.saved_rect = Some(r);
                    }
                }
                if st.saved_style.is_none() {
                    if let Some(get_style) = api.get_window_long_ptr {
                        st.saved_style = Some(get_style(hwnd, GWL_STYLE));
                    }
                }
                if let Some(set_style) = api.set_window_long_ptr {
                    let cur = api
                        .get_window_long_ptr
                        .map(|f| f(hwnd, GWL_STYLE))
                        .unwrap_or(0);
                    let next = (cur & !(WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE)) | WS_POPUP | WS_VISIBLE;
                    let _ = set_style(hwnd, GWL_STYLE, next);
                }
                if let Some((m, _work)) = get_monitor_rects(api, hwnd) {
                    let _ = (api.set_window_pos)(
                        hwnd,
                        HWND_TOPMOST,
                        m.left,
                        m.top,
                        m.right - m.left,
                        m.bottom - m.top,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
                apply_dwm_borderless(api, hwnd, false, dark_mode, true);
                st.fullscreen_active = true;
            } else {
                if let (Some(set_style), Some(orig_style)) = (api.set_window_long_ptr, st.saved_style) {
                    let _ = set_style(hwnd, GWL_STYLE, orig_style);
                }
                let target_rect = if st.maximized_active {
                    get_monitor_rects(api, hwnd).map(|(_, w)| w)
                } else {
                    st.saved_rect.take()
                };
                if let Some(r) = target_rect {
                    let _ = (api.set_window_pos)(
                        hwnd,
                        HWND_NOTOPMOST,
                        r.left,
                        r.top,
                        (r.right - r.left).max(400),
                        (r.bottom - r.top).max(260),
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                } else {
                    let _ = (api.set_window_pos)(
                        hwnd,
                        HWND_NOTOPMOST,
                        120,
                        80,
                        1240,
                        720,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                    );
                }
                apply_dwm_borderless(api, hwnd, !st.maximized_active, dark_mode, true);
                st.fullscreen_active = false;
            }
        }
    }

    /// Clean borderless maximize/restore using `rc_work` (zero Windows 1/2 top-left shrink glitch!).
    pub fn toggle_player_window_maximize(dark_mode: bool) -> bool {
        let Some(api) = api() else { return false };
        let Some(hwnd) = find_process_window(false) else { return false };
        let Ok(mut st) = placement().lock() else { return false };

        unsafe {
            if st.fullscreen_active {
                st.fullscreen_active = false;
            }
            if !st.maximized_active {
                let mut r = RectWin::default();
                if (api.get_window_rect)(hwnd, &mut r) != 0 {
                    st.saved_rect = Some(r);
                }
                if let Some((_, work)) = get_monitor_rects(api, hwnd) {
                    let _ = (api.set_window_pos)(
                        hwnd,
                        HWND_TOP,
                        work.left,
                        work.top,
                        work.right - work.left,
                        work.bottom - work.top,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                    );
                }
                apply_dwm_borderless(api, hwnd, false, dark_mode, true);
                st.maximized_active = true;
            } else {
                let r = st.saved_rect.take().unwrap_or(RectWin {
                    left: 120,
                    top: 80,
                    right: 1360,
                    bottom: 800,
                });
                let _ = (api.set_window_pos)(
                    hwnd,
                    HWND_NOTOPMOST,
                    r.left,
                    r.top,
                    (r.right - r.left).max(400),
                    (r.bottom - r.top).max(260),
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                apply_dwm_borderless(api, hwnd, true, dark_mode, true);
                st.maximized_active = false;
            }
            st.maximized_active
        }
    }

    pub fn is_player_window_maximized() -> bool {
        placement().lock().map(|s| s.maximized_active).unwrap_or(false)
    }

    /// Clean borderless maximize/restore for the main window using `rc_work` (NO `SW_MAXIMIZE` -> ZERO blue border!).
    pub fn toggle_main_window_maximize(dark_mode: bool) -> bool {
        let Some(api) = api() else { return false };
        let Some(hwnd) = find_process_window(true) else { return false };
        let Ok(mut st) = main_placement().lock() else { return false };

        unsafe {
            if !st.maximized_active {
                let mut r = RectWin::default();
                if (api.get_window_rect)(hwnd, &mut r) != 0 {
                    st.saved_rect = Some(r);
                }
                if let Some((_, work)) = get_monitor_rects(api, hwnd) {
                    let _ = (api.set_window_pos)(
                        hwnd,
                        HWND_TOP,
                        work.left,
                        work.top,
                        work.right - work.left,
                        work.bottom - work.top,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                    );
                }
                apply_dwm_borderless(api, hwnd, false, dark_mode, false);
                st.maximized_active = true;
            } else {
                let r = st.saved_rect.take().unwrap_or(RectWin {
                    left: 160,
                    top: 90,
                    right: 1440,
                    bottom: 890,
                });
                let _ = (api.set_window_pos)(
                    hwnd,
                    HWND_NOTOPMOST,
                    r.left,
                    r.top,
                    (r.right - r.left).max(800),
                    (r.bottom - r.top).max(520),
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                apply_dwm_borderless(api, hwnd, true, dark_mode, false);
                st.maximized_active = false;
            }
            st.maximized_active
        }
    }

    pub fn is_main_window_maximized() -> bool {
        main_placement().lock().map(|s| s.maximized_active).unwrap_or(false)
    }

    pub fn reset_player_window_placement() {
        if let Ok(mut st) = placement().lock() {
            *st = SavedWindowPlacement::default();
        }
    }

    pub fn focus_main_window() {
        let Some(api) = api() else { return };
        let Some(hwnd) = find_process_window(true) else { return };
        unsafe {
            if (api.is_iconic)(hwnd) != 0 {
                let _ = (api.show_window)(hwnd, SW_RESTORE);
            }
            let _ = (api.set_foreground)(hwnd);
        }
    }

    /// Bring an already-open player window to the front (uncloak, restore if minimized/hidden and focus).
    pub fn focus_player_window() {
        let Some(api) = api() else { return };
        let Some(hwnd) = find_process_window(false) else { return };
        unsafe {
            let uncloak: u32 = 0;
            let _ = (api.dwm_set_attr)(
                hwnd,
                DWMWA_CLOAK,
                &uncloak as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            if (api.is_iconic)(hwnd) != 0 || (api.is_visible)(hwnd) == 0 {
                let _ = (api.show_window)(hwnd, SW_RESTORE);
            }
            let _ = (api.set_window_pos)(
                hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = (api.set_foreground)(hwnd);
        }
    }

    /// Instantly cloak via `DWMWA_CLOAK = 1` + disable transitions + `SW_HIDE` BEFORE destroying
    /// the Vulkan swapchain, eliminating ALL Win11 close gradient/GDI titlebar ghost artifacts!
    pub fn hide_window_before_close(want_main: bool) {
        let Some(api) = api() else { return };
        if let Some(hwnd) = find_process_window(want_main) {
            unsafe {
                let one: u32 = 1;
                let _ = (api.dwm_set_attr)(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    &one as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = (api.dwm_set_attr)(
                    hwnd,
                    DWMWA_CLOAK,
                    &one as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = (api.show_window)(hwnd, SW_HIDE);
            }
        }
    }

    pub fn hide_all_process_windows() {
        hide_window_before_close(false);
        hide_window_before_close(true);
    }

    /// Windows keeps DWM chrome stable for the whole lifetime, no splash-time shadow dance needed.
    pub fn linux_restore_window_chrome(_delay_ms: u64, _restore_border: bool) {}

    pub fn linux_mark_dynamic_chrome_active() {}

    #[allow(dead_code)]
    pub fn linux_hypr_border_style() -> Option<super::HyprBorderStyle> {
        None
    }

    pub fn linux_minimize_window(_target: &str) -> bool {
        false
    }

    pub fn linux_minimize_active_player() -> bool {
        false
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    use super::HyprBorderStyle;

    const BILIDESK_CLASS_RE: &str = "^(BiliDesk-M3|bilidesk-app|bilidesk-m3)$";
    const BILIDESK_TITLE_RE: &str = "^(BiliDesk-M3|安装 BiliDesk-M3)$";

    static HYPR_BORDER_CACHE: OnceLock<Option<HyprBorderStyle>> = OnceLock::new();
    static DYNAMIC_CHROME_ACTIVE: AtomicBool = AtomicBool::new(false);

    /// Marks that the `hypr-dynamic-chrome` Wayland protocol is handling border/shadow
    /// atomically so fallback `hyprctl` window rules are never injected.
    pub fn linux_mark_dynamic_chrome_active() {
        DYNAMIC_CHROME_ACTIVE.store(true, Ordering::SeqCst);
    }

    fn parse_hypr_gradient_rgba(output: &str) -> Option<[u8; 4]> {
        let parse_line = |line: &str| -> Option<[u8; 4]> {
            let after_colon = line.split_once(':').map(|(_, rhs)| rhs).unwrap_or(line);
            for tok in after_colon.split_whitespace() {
                let hex = tok
                    .strip_prefix("0x")
                    .or_else(|| tok.strip_prefix("0X"))
                    .unwrap_or(tok);
                if hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    if let Ok(argb) = u32::from_str_radix(hex, 16) {
                        let a = ((argb >> 24) & 0xff) as u8;
                        let r = ((argb >> 16) & 0xff) as u8;
                        let g = ((argb >> 8) & 0xff) as u8;
                        let b = (argb & 0xff) as u8;
                        return Some([r, g, b, a]);
                    }
                }
            }
            None
        };

        for line in output.lines() {
            if line.contains("gradient data:") {
                if let Some(rgba) = parse_line(line) {
                    return Some(rgba);
                }
            }
        }
        for line in output.lines() {
            if let Some(rgba) = parse_line(line) {
                return Some(rgba);
            }
        }
        None
    }

    fn query_hypr_border_style() -> Option<HyprBorderStyle> {
        if !is_hyprland() {
            return None;
        }
        let border_size = hyprland_border_size();
        if border_size == 0 {
            return None;
        }
        let out = std::process::Command::new("hyprctl")
            .args(["getoption", "general:col.active_border"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let active_rgba = parse_hypr_gradient_rgba(&text)?;
        let inactive_rgba = std::process::Command::new("hyprctl")
            .args(["getoption", "general:col.inactive_border"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_hypr_gradient_rgba(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(active_rgba);
        Some(HyprBorderStyle {
            width: border_size as f32,
            active_rgba,
            inactive_rgba,
        })
    }

    /// Returns cached Hyprland border style without blocking the UI thread.
    #[allow(dead_code)]
    pub fn linux_hypr_border_style() -> Option<HyprBorderStyle> {
        HYPR_BORDER_CACHE.get().copied().flatten()
    }

    fn parse_hypr_clients_json(json: &str) -> Vec<(String, String, String, String)> {
        // Returns (address, class, title, workspace_name)
        let Ok(val) = serde_json::from_str::<serde_json::Value>(json) else {
            return Vec::new();
        };
        let Some(arr) = val.as_array() else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|c| {
                let addr = c.get("address")?.as_str()?.to_string();
                let cls = c
                    .get("class")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = c
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let ws = c
                    .get("workspace")
                    .and_then(|w| w.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Some((addr, cls, title, ws))
            })
            .collect()
    }

    fn hypr_clients() -> Vec<(String, String, String, String)> {
        let Ok(out) = std::process::Command::new("hyprctl")
            .args(["clients", "-j"])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        parse_hypr_clients_json(&String::from_utf8_lossy(&out.stdout))
    }

    fn is_bilidesk_class(cls: &str) -> bool {
        let c = cls.to_ascii_lowercase();
        c == "bilidesk-app" || c == "bilidesk-m3"
    }

    fn hypr_minimize_addr(target: &str) -> bool {
        if let Some(home) = std::env::var_os("HOME") {
            let script = std::path::PathBuf::from(home).join(".local/bin/hypr-win-minimize");
            if script.exists() {
                if std::process::Command::new(&script)
                    .arg(target)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .is_ok()
                {
                    return true;
                }
            }
        }
        false
    }

    pub fn linux_minimize_window(app_id: &str) -> bool {
        if !is_hyprland() {
            return false;
        }
        // Prefer the exact main window address when multiple bilidesk windows exist.
        let target = hypr_clients()
            .into_iter()
            .find(|(_, cls, title, ws)| {
                is_bilidesk_class(cls) && title == "BiliDesk-M3" && ws != "special:minimized"
            })
            .map(|(addr, _, _, _)| addr)
            .unwrap_or_else(|| app_id.to_string());
        hypr_minimize_addr(&target)
    }

    pub fn linux_minimize_active_player() -> bool {
        if !is_hyprland() {
            return false;
        }
        let target = hypr_clients()
            .into_iter()
            .find(|(_, cls, title, ws)| {
                (is_bilidesk_class(cls) || cls.is_empty())
                    && title != "BiliDesk-M3"
                    && !title.is_empty()
                    && ws != "special:minimized"
                    && (is_bilidesk_class(cls) || title.contains("BiliDesk"))
            })
            .map(|(addr, _, _, _)| addr);
        if let Some(addr) = target {
            return hypr_minimize_addr(&addr);
        }
        false
    }

    fn is_hyprland() -> bool {
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
    }

    fn hyprctl_ok(args: &[&str]) -> bool {
        match std::process::Command::new("hyprctl").args(args).output() {
            Ok(out) if out.status.success() => {
                let stdout = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
                let bad = |s: &str| {
                    s.contains("unknown request")
                        || s.contains("error:")
                        || s.contains("unknown field")
                        || s.contains("not enough arguments")
                };
                !bad(&stdout) && !bad(&stderr)
            }
            _ => false,
        }
    }

    /// Addresses of our own toplevels, used by the legacy (pre-0.55 hyprlang) shadow fallback.
    fn own_window_addresses() -> Vec<String> {
        let pid = std::process::id();
        let Ok(out) = std::process::Command::new("hyprctl")
            .args(["-j", "clients"])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let pid_pat_a = format!("\"pid\": {pid}");
        let pid_pat_b = format!("\"pid\":{pid}");
        // Clients JSON lists `"address"` before `"pid"` inside each client object, so pair each
        // address with the first matching pid that follows it.
        let mut result = Vec::new();
        let mut rest = text.as_ref();
        while let Some(idx) = rest.find("\"address\"") {
            let after = &rest[idx..];
            let next_addr = &rest[idx + 9..];
            // Next client object's address marks the end of the current object.
            let obj_end = next_addr.find("\"address\"").map(|p| p + 9).unwrap_or(after.len());
            let obj = &after[..obj_end];
            let has_our_pid = obj.contains(&pid_pat_a) || obj.contains(&pid_pat_b);
            if has_our_pid {
                if let Some(colon) = obj.find(':') {
                    let val = obj[colon + 1..].trim_start();
                    if let Some(stripped) = val.strip_prefix('"') {
                        if let Some(end) = stripped.find('"') {
                            result.push(stripped[..end].to_string());
                        }
                    }
                }
            }
            rest = &rest[idx + 9..];
        }
        result
    }

    /// Hyprland draws its own 2px border + drop shadow around every toplevel, even frameless /
    /// transparent ones, and both follow the *window rectangle*. BiliDesk-M3 paints its own M3
    /// card and animates a 216x216 squircle expanding to the full window inside that transparent
    /// window, so during launch the compositor border and shadow sit still at the full window
    /// bounds while only the app's card moves ("空窗描边 + 不动的大阴影").
    ///
    /// Fix: at window-open time Hyprland is told to draw no border and no shadow (the splash
    /// paints its own card shadow); once the splash has expanded and mounted the live UI the app
    /// restores the compositor border + shadow via `linux_restore_window_chrome()`.
    /// Best-effort and runtime-only; mirror of the Windows DWM chrome sync.
    pub fn sync_windows_dwm_chrome(_dark_mode: bool) {
        static STARTED: AtomicBool = AtomicBool::new(false);

        if DYNAMIC_CHROME_ACTIVE.load(Ordering::SeqCst)
            || !is_hyprland()
            || STARTED.swap(true, Ordering::SeqCst)
        {
            return;
        }

        std::thread::spawn(|| {
            let _ = HYPR_BORDER_CACHE.get_or_init(query_hypr_border_style);

            // Hyprland 0.55+ (Lua config): `hyprctl eval` registers runtime window rules.
            // Class and initial_title are separate rules (a single rule ANDs all props, and
            // Wayland toplevels may report an empty app_id, so title matching is the fallback).
            let lua_class = format!(
                "hl.window_rule({{ name = \"bilidesk-chrome-live-class\", match = {{ class = \"{BILIDESK_CLASS_RE}\" }}, no_blur = true, border_size = 0, no_shadow = true }})"
            );
            let lua_title = format!(
                "hl.window_rule({{ name = \"bilidesk-chrome-live-title\", match = {{ initial_title = \"{BILIDESK_TITLE_RE}\" }}, no_blur = true, border_size = 0, no_shadow = true }})"
            );
            let eval_ok = hyprctl_ok(&["eval", &lua_class]) && hyprctl_ok(&["eval", &lua_title]);
            if !eval_ok {
                // Older Hyprland (hyprlang): classic runtime rules.
                let _ = hyprctl_ok(&[
                    "keyword",
                    "windowrulev2",
                    &format!("noborder,noshadow,class:{BILIDESK_CLASS_RE}"),
                ]);
                let _ = hyprctl_ok(&[
                    "keyword",
                    "windowrulev2",
                    &format!("noborder,noshadow,title:{BILIDESK_TITLE_RE}"),
                ]);
            }
        });
    }

    /// Config value of `general.border_size` on Hyprland (falls back to 2), used when restoring
    /// the compositor border after the splash.
    fn hyprland_border_size() -> u32 {
        if let Ok(out) = std::process::Command::new("hyprctl")
            .args(["getoption", "general:border_size"])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let line = line.trim();
                    if let Some(rest) = line.strip_prefix("int:") {
                        if let Ok(v) = rest.trim().parse::<u32>() {
                            return v;
                        }
                    }
                }
            }
        }
        2
    }

    /// Called once the startup splash has finished (or when the player window has appeared):
    /// re-enable Hyprland's drop shadow (and optionally native border for the standalone player
    /// window). The main window keeps Hyprland `border_size = 0` permanently and paints its own
    /// Hyprland-matched border inside `win_rect` so there is zero position jump after splash.
    pub fn linux_restore_window_chrome(delay_ms: u64, restore_border: bool) {
        if DYNAMIC_CHROME_ACTIVE.load(Ordering::SeqCst) || !is_hyprland() {
            return;
        }
        std::thread::spawn(move || {
            if delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            let shadow_selectors = [
                format!("class:{BILIDESK_CLASS_RE}"),
                format!("title:{BILIDESK_TITLE_RE}"),
                "title:.*BiliDesk-M3.*".to_string(),
            ];
            let mut all_ok = true;
            for sel in &shadow_selectors {
                // `hyprctl eval` wraps the snippet in `return …`, so one statement per call.
                let shadow_lua = format!(
                    "hl.dispatch(hl.dsp.window.set_prop({{ window = \"{sel}\", prop = \"no_shadow\", value = 0 }}))"
                );
                all_ok &= hyprctl_ok(&["eval", &shadow_lua]);
            }
            if restore_border {
                let border_size = hyprland_border_size();
                let player_selectors = [
                    "title:.* - BiliDesk-M3$",
                    "title:^BiliDesk-M3 .+",
                    "title:^\\[直播\\] .+",
                    "title:.*本地播放$",
                ];
                for sel in &player_selectors {
                    let border_lua = format!(
                        "hl.dispatch(hl.dsp.window.set_prop({{ window = \"{sel}\", prop = \"border_size\", value = {border_size} }}))"
                    );
                    all_ok &= hyprctl_ok(&["eval", &border_lua]);
                }
            }
            if !all_ok {
                // Older Hyprland still has `hyprctl setprop address:0x… noshadow 0|1` etc.
                for addr in own_window_addresses() {
                    let _ = hyprctl_ok(&["setprop", &format!("address:{addr}"), "noshadow", "0"]);
                    if restore_border {
                        let border_size = hyprland_border_size();
                        let _ = hyprctl_ok(&[
                            "setprop",
                            &format!("address:{addr}"),
                            "bordersize",
                            &border_size.to_string(),
                        ]);
                    }
                }
            }
        });
    }

    pub fn set_player_window_fullscreen(_fullscreen: bool, _dark_mode: bool) {}
    pub fn toggle_player_window_maximize(_dark_mode: bool) -> bool { false }
    pub fn is_player_window_maximized() -> bool { false }
    pub fn toggle_main_window_maximize(_dark_mode: bool) -> bool { false }
    pub fn is_main_window_maximized() -> bool { false }
    pub fn reset_player_window_placement() {}
    fn hypr_focus_and_raise(addr: &str, ws: &str) {
        if ws.starts_with("special:") {
            let active_ws = std::process::Command::new("hyprctl")
                .args(["activeworkspace", "-j"])
                .output()
                .ok()
                .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()));
            if let Some(dst) = active_ws {
                let lua_move = format!(
                    r#"hl.dsp.window.move({{ workspace = "{dst}", window = "address:{addr}", follow = false }})"#,
                );
                if !hyprctl_ok(&["dispatch", &lua_move]) {
                    let _ = hyprctl_ok(&[
                        "dispatch",
                        "movetoworkspace",
                        &format!("{dst},address:{addr}"),
                    ]);
                }
            }
        }
        // Hyprland 0.55+ (Lua dispatcher)
        let lua_focus = format!(r#"hl.dsp.focus({{ window = "address:{addr}" }})"#,);
        if !hyprctl_ok(&["dispatch", &lua_focus]) {
            // Legacy hyprlang fallback
            let _ = hyprctl_ok(&["dispatch", "focuswindow", &format!("address:{addr}")]);
        }
    }

    pub fn focus_main_window() {
        if !is_hyprland() {
            return;
        }
        let main_win = hypr_clients().into_iter().find(|(_, cls, title, _)| {
            is_bilidesk_class(cls) && title == "BiliDesk-M3"
        });
        if let Some((addr, _, _, ws)) = main_win {
            hypr_focus_and_raise(&addr, &ws);
        }
    }

    pub fn focus_player_window() {
        if !is_hyprland() {
            return;
        }
        let player_win = hypr_clients().into_iter().find(|(_, cls, title, _)| {
            (is_bilidesk_class(cls) || cls.is_empty())
                && title != "BiliDesk-M3"
                && !title.is_empty()
                && (is_bilidesk_class(cls) || title.contains("BiliDesk"))
        });
        if let Some((addr, _, _, ws)) = player_win {
            hypr_focus_and_raise(&addr, &ws);
        }
    }
    pub fn hide_window_before_close(_want_main: bool) {}
    pub fn hide_all_process_windows() {}

    #[cfg(test)]
    mod tests {
        use super::parse_hypr_gradient_rgba;

        #[test]
        fn parse_hypr_gradient_single_color() {
            let out = "gradient data: ffbac3ff 0deg\nset: true\n";
            assert_eq!(parse_hypr_gradient_rgba(out), Some([0xba, 0xc3, 0xff, 0xff]));
        }

        #[test]
        fn parse_hypr_gradient_multi_color() {
            let out = "gradient data: ee33ccff ee00ff99 45deg\nset: true\n";
            assert_eq!(parse_hypr_gradient_rgba(out), Some([0x33, 0xcc, 0xff, 0xee]));
        }

        #[test]
        fn parse_hypr_gradient_invalid() {
            assert_eq!(parse_hypr_gradient_rgba(""), None);
            assert_eq!(parse_hypr_gradient_rgba("set: false\n"), None);
        }
    }
}

pub use imp::{
    focus_main_window, focus_player_window, hide_all_process_windows, hide_window_before_close,
    is_main_window_maximized, is_player_window_maximized, linux_mark_dynamic_chrome_active,
    linux_minimize_active_player, linux_minimize_window, linux_restore_window_chrome,
    reset_player_window_placement, set_player_window_fullscreen, sync_windows_dwm_chrome,
    toggle_main_window_maximize, toggle_player_window_maximize,
};
