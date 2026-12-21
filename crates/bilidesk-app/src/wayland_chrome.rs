//! Optional Wayland protocol client for `hypr-dynamic-chrome` (`hypr_dynamic_chrome_v1`).
//!
//! When running under Hyprland with the `hypr-dynamic-chrome` plugin loaded, this binds
//! `hypr_dynamic_chrome_manager_v1` on a private `wl_event_queue` (without touching `winit`'s
//! queue) and submits the surface-local rounded rectangle + border/shadow opacity on each frame
//! so Hyprland applies them atomically on `wl_surface.commit`.

#[cfg(target_os = "linux")]
mod imp {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::ptr;

    use egui::Rect;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

    const WL_DISPLAY_GET_REGISTRY: u32 = 1;
    const WL_REGISTRY_BIND: u32 = 0;
    const WL_MARSHAL_FLAG_DESTROY: u32 = 1 << 0;

    const MANAGER_DESTROY: u32 = 0;
    const MANAGER_GET_CHROME: u32 = 1;

    const CHROME_DESTROY: u32 = 0;
    const CHROME_SET_CHROME: u32 = 1;
    const CHROME_CLEAR: u32 = 2;

    #[repr(C)]
    struct WlProxy {
        _opaque: [u8; 0],
    }

    #[repr(C)]
    struct WlEventQueue {
        _opaque: [u8; 0],
    }

    #[repr(C)]
    struct WlMessage {
        name: *const c_char,
        signature: *const c_char,
        types: *const *const WlInterface,
    }

    #[repr(C)]
    struct WlInterface {
        name: *const c_char,
        version: c_int,
        method_count: c_int,
        methods: *const WlMessage,
        event_count: c_int,
        events: *const WlMessage,
    }

    // `WlInterface` / `WlMessage` contain raw pointers to static items; they are immutable
    // static protocol descriptors matching `wayland-scanner` output.
    unsafe impl Sync for WlInterface {}
    unsafe impl Sync for WlMessage {}

    #[repr(C)]
    struct WlRegistryListener {
        global: Option<
            unsafe extern "C" fn(
                data: *mut c_void,
                registry: *mut WlProxy,
                name: u32,
                interface: *const c_char,
                version: u32,
            ),
        >,
        global_remove: Option<
            unsafe extern "C" fn(data: *mut c_void, registry: *mut WlProxy, name: u32),
        >,
    }

    #[link(name = "wayland-client")]
    unsafe extern "C" {
        static wl_registry_interface: WlInterface;
        static wl_surface_interface: WlInterface;

        fn wl_display_create_queue(display: *mut c_void) -> *mut WlEventQueue;
        fn wl_display_roundtrip_queue(display: *mut c_void, queue: *mut WlEventQueue) -> c_int;
        fn wl_display_flush(display: *mut c_void) -> c_int;
        fn wl_event_queue_destroy(queue: *mut WlEventQueue);

        fn wl_proxy_create_wrapper(proxy: *mut c_void) -> *mut c_void;
        fn wl_proxy_wrapper_destroy(proxy_wrapper: *mut c_void);
        fn wl_proxy_set_queue(proxy: *mut WlProxy, queue: *mut WlEventQueue);
        fn wl_proxy_get_version(proxy: *mut WlProxy) -> u32;
        fn wl_proxy_add_listener(
            proxy: *mut WlProxy,
            implementation: *const *const c_void,
            data: *mut c_void,
        ) -> c_int;
        fn wl_proxy_marshal_flags(
            proxy: *mut WlProxy,
            opcode: u32,
            interface: *const WlInterface,
            version: u32,
            flags: u32,
            ...
        ) -> *mut WlProxy;
        fn wl_proxy_destroy(proxy: *mut WlProxy);
    }

    #[repr(transparent)]
    struct InterfacePtr(*const WlInterface);
    unsafe impl Sync for InterfacePtr {}

    static CHROME_TYPES: [InterfacePtr; 9] = [
        InterfacePtr(ptr::null()),
        InterfacePtr(ptr::null()),
        InterfacePtr(ptr::null()),
        InterfacePtr(ptr::null()),
        InterfacePtr(ptr::null()),
        InterfacePtr(ptr::null()),
        InterfacePtr(ptr::null()),
        InterfacePtr(&HYPR_DYNAMIC_CHROME_V1_INTERFACE),
        InterfacePtr(unsafe { &wl_surface_interface }),
    ];

    static MANAGER_REQUESTS: [WlMessage; 2] = [
        WlMessage {
            name: c"destroy".as_ptr(),
            signature: c"".as_ptr(),
            types: CHROME_TYPES.as_ptr().cast(),
        },
        WlMessage {
            name: c"get_chrome".as_ptr(),
            signature: c"no".as_ptr(),
            types: unsafe { CHROME_TYPES.as_ptr().add(7).cast() },
        },
    ];

    static HYPR_DYNAMIC_CHROME_MANAGER_V1_INTERFACE: WlInterface = WlInterface {
        name: c"hypr_dynamic_chrome_manager_v1".as_ptr(),
        version: 1,
        method_count: 2,
        methods: MANAGER_REQUESTS.as_ptr(),
        event_count: 0,
        events: ptr::null(),
    };

    static CHROME_REQUESTS: [WlMessage; 3] = [
        WlMessage {
            name: c"destroy".as_ptr(),
            signature: c"".as_ptr(),
            types: CHROME_TYPES.as_ptr().cast(),
        },
        WlMessage {
            name: c"set_chrome".as_ptr(),
            signature: c"fffffuu".as_ptr(),
            types: CHROME_TYPES.as_ptr().cast(),
        },
        WlMessage {
            name: c"clear".as_ptr(),
            signature: c"".as_ptr(),
            types: CHROME_TYPES.as_ptr().cast(),
        },
    ];

    static HYPR_DYNAMIC_CHROME_V1_INTERFACE: WlInterface = WlInterface {
        name: c"hypr_dynamic_chrome_v1".as_ptr(),
        version: 1,
        method_count: 3,
        methods: CHROME_REQUESTS.as_ptr(),
        event_count: 0,
        events: ptr::null(),
    };

    struct RegistrySearch {
        found_name: Option<u32>,
        found_version: u32,
    }

    unsafe extern "C" fn on_registry_global(
        data: *mut c_void,
        _registry: *mut WlProxy,
        name: u32,
        interface: *const c_char,
        version: u32,
    ) {
        if data.is_null() || interface.is_null() {
            return;
        }
        let search = unsafe { &mut *(data as *mut RegistrySearch) };
        let iface = unsafe { CStr::from_ptr(interface) };
        if iface.to_bytes() == b"hypr_dynamic_chrome_manager_v1" {
            search.found_name = Some(name);
            search.found_version = version;
        }
    }

    unsafe extern "C" fn on_registry_global_remove(
        _data: *mut c_void,
        _registry: *mut WlProxy,
        _name: u32,
    ) {
    }

    static REGISTRY_LISTENER: WlRegistryListener = WlRegistryListener {
        global: Some(on_registry_global),
        global_remove: Some(on_registry_global_remove),
    };

    fn to_wl_fixed(v: f32) -> i32 {
        (f64::from(v) * 256.0).round() as i32
    }

    fn to_alpha_u32(alpha: f32) -> u32 {
        (alpha.clamp(0.0, 1.0) * 65535.0).round() as u32
    }

    pub struct WaylandDynamicChrome {
        display: *mut c_void,
        manager: *mut WlProxy,
        chrome: *mut WlProxy,
    }

    impl WaylandDynamicChrome {
        pub fn try_new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
            let display_ptr = match cc.display_handle().ok()?.as_raw() {
                RawDisplayHandle::Wayland(h) => h.display.as_ptr(),
                _ => return None,
            };
            let surface_ptr = match cc.window_handle().ok()?.as_raw() {
                RawWindowHandle::Wayland(h) => h.surface.as_ptr(),
                _ => return None,
            };

            unsafe {
                let queue = wl_display_create_queue(display_ptr);
                if queue.is_null() {
                    return None;
                }
                let wrapper = wl_proxy_create_wrapper(display_ptr);
                if wrapper.is_null() {
                    wl_event_queue_destroy(queue);
                    return None;
                }
                wl_proxy_set_queue(wrapper as *mut WlProxy, queue);

                let disp_ver = wl_proxy_get_version(display_ptr as *mut WlProxy).max(1);
                let registry = wl_proxy_marshal_flags(
                    wrapper as *mut WlProxy,
                    WL_DISPLAY_GET_REGISTRY,
                    &wl_registry_interface,
                    disp_ver,
                    0,
                    ptr::null_mut::<c_void>(),
                );
                if registry.is_null() {
                    wl_proxy_wrapper_destroy(wrapper);
                    wl_event_queue_destroy(queue);
                    return None;
                }

                let mut search = RegistrySearch {
                    found_name: None,
                    found_version: 0,
                };
                wl_proxy_add_listener(
                    registry,
                    (&REGISTRY_LISTENER as *const WlRegistryListener).cast(),
                    (&mut search as *mut RegistrySearch).cast(),
                );
                wl_display_roundtrip_queue(display_ptr, queue);

                let Some(global_name) = search.found_name else {
                    wl_proxy_destroy(registry);
                    wl_proxy_wrapper_destroy(wrapper);
                    wl_event_queue_destroy(queue);
                    return None;
                };

                let ver = search.found_version.min(1).max(1);
                let manager = wl_proxy_marshal_flags(
                    registry,
                    WL_REGISTRY_BIND,
                    &HYPR_DYNAMIC_CHROME_MANAGER_V1_INTERFACE,
                    ver,
                    0,
                    global_name,
                    HYPR_DYNAMIC_CHROME_MANAGER_V1_INTERFACE.name,
                    ver,
                    ptr::null_mut::<c_void>(),
                );

                wl_proxy_destroy(registry);
                wl_proxy_wrapper_destroy(wrapper);

                if manager.is_null() {
                    wl_event_queue_destroy(queue);
                    return None;
                }
                wl_proxy_set_queue(manager, ptr::null_mut());

                let chrome = wl_proxy_marshal_flags(
                    manager,
                    MANAGER_GET_CHROME,
                    &HYPR_DYNAMIC_CHROME_V1_INTERFACE,
                    ver,
                    0,
                    ptr::null_mut::<c_void>(),
                    surface_ptr,
                );
                wl_event_queue_destroy(queue);

                if chrome.is_null() {
                    wl_proxy_marshal_flags(
                        manager,
                        MANAGER_DESTROY,
                        ptr::null(),
                        ver,
                        WL_MARSHAL_FLAG_DESTROY,
                    );
                    return None;
                }

                let this = Self {
                    display: display_ptr,
                    manager,
                    chrome,
                };
                // Suppress Hyprland's default border/shadow before frame 1 commits.
                this.set_chrome(Rect::ZERO, 0.0, 0.0, 0.0);
                Some(this)
            }
        }

        pub fn set_chrome(&self, rect: Rect, radius: f32, border_alpha: f32, shadow_alpha: f32) {
            let x = to_wl_fixed(rect.left());
            let y = to_wl_fixed(rect.top());
            let w = to_wl_fixed(rect.width().max(0.0));
            let h = to_wl_fixed(rect.height().max(0.0));
            let r = to_wl_fixed(radius.max(0.0));
            let ba = to_alpha_u32(border_alpha);
            let sa = to_alpha_u32(shadow_alpha);

            unsafe {
                wl_proxy_marshal_flags(
                    self.chrome,
                    CHROME_SET_CHROME,
                    ptr::null(),
                    1,
                    0,
                    x,
                    y,
                    w,
                    h,
                    r,
                    ba,
                    sa,
                );
                wl_display_flush(self.display);
            }
        }

        pub fn clear(&self) {
            unsafe {
                wl_proxy_marshal_flags(self.chrome, CHROME_CLEAR, ptr::null(), 1, 0);
                wl_display_flush(self.display);
            }
        }
    }

    impl Drop for WaylandDynamicChrome {
        fn drop(&mut self) {
            unsafe {
                if !self.chrome.is_null() {
                    wl_proxy_marshal_flags(
                        self.chrome,
                        CHROME_DESTROY,
                        ptr::null(),
                        1,
                        WL_MARSHAL_FLAG_DESTROY,
                    );
                    self.chrome = ptr::null_mut();
                }
                if !self.manager.is_null() {
                    wl_proxy_marshal_flags(
                        self.manager,
                        MANAGER_DESTROY,
                        ptr::null(),
                        1,
                        WL_MARSHAL_FLAG_DESTROY,
                    );
                    self.manager = ptr::null_mut();
                }
                wl_display_flush(self.display);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use egui::Rect;

    pub struct WaylandDynamicChrome;

    impl WaylandDynamicChrome {
        pub fn try_new(_cc: &eframe::CreationContext<'_>) -> Option<Self> {
            None
        }

        pub fn set_chrome(&self, _rect: Rect, _radius: f32, _border_alpha: f32, _shadow_alpha: f32) {}

        pub fn clear(&self) {}
    }
}

pub use imp::WaylandDynamicChrome;
