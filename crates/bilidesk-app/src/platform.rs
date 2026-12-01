//! Windows DWM native rounded corners, borderless fullscreen (covering taskbar),
//! border suppression, and window focus/maximize helpers.
//! Dynamically loads `dwmapi.dll`, `user32.dll`, and `gdi32.dll` at runtime.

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
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub fn sync_windows_dwm_chrome(_dark_mode: bool) {}
    pub fn set_player_window_fullscreen(_fullscreen: bool, _dark_mode: bool) {}
    pub fn toggle_player_window_maximize(_dark_mode: bool) -> bool { false }
    pub fn is_player_window_maximized() -> bool { false }
    pub fn toggle_main_window_maximize(_dark_mode: bool) -> bool { false }
    pub fn is_main_window_maximized() -> bool { false }
    pub fn reset_player_window_placement() {}
    pub fn focus_main_window() {}
    pub fn focus_player_window() {}
    pub fn hide_window_before_close(_want_main: bool) {}
    pub fn hide_all_process_windows() {}
}

pub use imp::{
    focus_main_window, focus_player_window, hide_all_process_windows, hide_window_before_close,
    is_main_window_maximized, is_player_window_maximized, reset_player_window_placement,
    set_player_window_fullscreen, sync_windows_dwm_chrome, toggle_main_window_maximize,
    toggle_player_window_maximize,
};
