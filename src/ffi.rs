use crate::{Error, Result};
use std::{
    ffi::{CStr, c_char, c_void},
    mem::{MaybeUninit, size_of},
};

pub(crate) const ABI: u32 = 0x0003_0004;
pub(crate) type Callback = extern "system" fn(u32, *const c_char) -> *mut c_char;
pub(crate) type EventCallback = unsafe extern "system" fn(*const JadeEvent, *mut c_void);
pub(crate) type PermissionCallback = unsafe extern "system" fn(u32, *const c_char) -> i32;

#[repr(C)]
struct AbiInfo {
    version: u32,
    pointer_bits: u32,
    window: u32,
    webview: u32,
}

#[repr(C)]
pub(crate) struct WindowOptions {
    pub struct_size: u32,
    pub abi_version: u32,
    pub title: *const c_char,
    pub width: i32,
    pub height: i32,
    pub resizable: i32,
    pub noframe: i32,
    pub title_bar_style: *const c_char,
    pub transparent: i32,
    pub background_color: *const c_char,
    pub always_on_top: i32,
    pub theme: *const c_char,
    pub maximized: i32,
    pub maximizable: i32,
    pub minimizable: i32,
    pub x: i32,
    pub y: i32,
    pub min_width: i32,
    pub min_height: i32,
    pub max_width: i32,
    pub max_height: i32,
    pub fullscreen: i32,
    pub focus: i32,
    pub hide_window: i32,
    pub use_page_icon: i32,
    pub skip_taskbar: i32,
    pub no_activate: i32,
    pub background_material: *const c_char,
    pub titlebar_back: i32,
    pub titlebar_refresh: i32,
    pub titlebar_icon: i32,
}

#[repr(C)]
pub(crate) struct WebviewSettings {
    pub struct_size: u32,
    pub abi_version: u32,
    pub autoplay: i32,
    pub background_throttling: i32,
    pub allow_right_click: i32,
    pub user_agent: *const c_char,
    pub preload_js: *const c_char,
    pub allow_fullscreen: i32,
    pub cors_allowed_origins: *const c_char,
    pub password_autofill: i32,
    pub form_autofill: i32,
    pub incognito: i32,
    pub disable_clipboard: i32,
    pub proxy_url: *const c_char,
    pub focused: i32,
    pub profile_name: *const c_char,
    pub devtools: i32,
    pub zoom_factor: f64,
    pub background_color: *const c_char,
}

#[repr(C)]
pub(crate) struct WindowFeatures {
    pub size: u32,
    pub abi: u32,
    pub content_protection: i32,
    pub auto_save_state: i32,
    pub splash: *const c_void,
    pub corner_radius: u32,
}

#[repr(C)]
pub(crate) struct SplashOptions {
    pub struct_size: u32,
    pub abi_version: u32,
    pub flags: u32,
    pub logo_path: *const c_char,
    pub logo_data: *const u8,
    pub logo_data_size: usize,
    pub background_color: u32,
    pub accent_color: u32,
    pub minimum_ms: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct MenuIconDesc {
    pub icon_path: *const c_char,
    pub icon_data: *const u8,
    pub icon_data_size: usize,
    pub icon_codepoint: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct MenuItemDesc {
    pub id: *const c_char,
    pub parent_id: *const c_char,
    pub label: *const c_char,
    pub accelerator: *const c_char,
    pub kind: u32,
    pub flags: u32,
    pub icon: MenuIconDesc,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct ContextMenuItemDesc {
    pub struct_size: u32,
    pub id: *const c_char,
    pub parent_id: *const c_char,
    pub label: *const c_char,
    pub accelerator: *const c_char,
    pub role: *const c_char,
    pub kind: u32,
    pub flags: u32,
    pub icon: MenuIconDesc,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct MenuPosition {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub(crate) struct NotificationParams {
    pub summary: *const c_char,
    pub body: *const c_char,
    pub icon: *const c_char,
    pub timeout: i32,
    pub button1: *const c_char,
    pub button2: *const c_char,
    pub text3: *const c_char,
    pub action: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct WebViewBounds {
    pub x: *const c_char,
    pub y: *const c_char,
    pub width: *const c_char,
    pub height: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct WebViewBoundsResult {
    pub bounds: WebViewBounds,
    pub logical: LogicalRect,
    pub physical: PhysicalRect,
}

#[repr(C)]
pub(crate) struct WebViewIdArray {
    pub ids: *const u32,
    pub count: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct ObjectState {
    pub kind: u32,
    pub state: u32,
    pub parent_window_id: u32,
    pub default_webview_id: u32,
    pub error_code: i32,
}

#[repr(C)]
pub(crate) struct RequestResult {
    pub state: u32,
    pub error_code: i32,
    pub object_id: u32,
    pub message: *mut c_char,
}

#[repr(C)]
pub(crate) struct JadeEvent {
    pub event_type: u32,
    pub source_kind: u32,
    pub source_id: u64,
    pub window_id: u32,
    pub webview_id: u32,
    pub sequence: u64,
    pub request_id: u64,
    pub flags: u32,
    pub state: u32,
    pub error_code: i32,
    pub name: *const c_char,
    pub data: *const u8,
    pub data_size: usize,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct ResourceCapabilities {
    pub supported_modes: u32,
    pub native_requires_private_view: u32,
    pub native_requires_permanent: u32,
    pub native_requires_dedicated_profile: u32,
    pub native_registered: u32,
    pub native_pending_cleanup: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct ResourceDeliveryInfo {
    pub mode: u32,
    pub reason: u32,
    pub native_error_code: i32,
    pub message: *mut c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct JapkMountCapabilities {
    pub backend: u32,
    pub available: i32,
    pub read_only: i32,
    pub caches_plaintext_to_disk: i32,
    pub original_archive_prefix: i32,
}

macro_rules! native {
    ($($name:ident: unsafe extern "system" fn($($argument:ty),* $(,)?) $(-> $output:ty)?;)+) => {
        #[allow(non_snake_case)]
        mod symbols {
            use super::*;
            unsafe extern "system" {
                $(pub fn $name($(_: $argument),*) $(-> $output)?;)+
                pub fn jade_get_abi_info(out: *mut AbiInfo, capacity: usize) -> i32;
            }
            unsafe extern "C" {
                pub fn jadeview_rust_manifest_anchor();
            }
        }

        #[allow(non_snake_case)]
        pub(crate) struct Native {
            $(pub $name: unsafe extern "system" fn($($argument),*) $(-> $output)?,)+
        }

        impl Native {
            pub fn linked() -> Result<Self> {
                // Force the COFF member carrying the Common Controls manifest dependency into the EXE.
                unsafe { symbols::jadeview_rust_manifest_anchor() };
                let mut info = MaybeUninit::<AbiInfo>::uninit();
                if unsafe { symbols::jade_get_abi_info(info.as_mut_ptr(), size_of::<AbiInfo>()) } != 0 {
                    return Err(Error::message("Could not read the linked JadeView ABI"));
                }
                let info = unsafe { info.assume_init() };
                if info.version != ABI || info.pointer_bits != usize::BITS
                    || info.window as usize != size_of::<WindowOptions>()
                    || info.webview as usize != size_of::<WebviewSettings>()
                {
                    return Err(Error::message(format!(
                        "Linked JadeView ABI mismatch (expected {ABI:#010x}/{}-bit, received {:#010x}/{}-bit, window {}, webview {})",
                        usize::BITS, info.version, info.pointer_bits, info.window, info.webview,
                    )));
                }
                Ok(Self { $($name: symbols::$name,)+ })
            }
        }
    };
}

native! {
    jadeview_version: unsafe extern "system" fn(*mut c_char, usize) -> i32;
    JadeView_init: unsafe extern "system" fn(i32, *const c_char, *const c_char, *const c_char, *const c_char, i32) -> i32;
    jadeview_exit_wait: unsafe extern "system" fn(u32) -> i32;
    jade_on: unsafe extern "system" fn(*const c_char, Callback) -> u32;
    jade_off: unsafe extern "system" fn(*const c_char, u32) -> i32;
    jade_last_error_code: unsafe extern "system" fn() -> i32;
    jade_last_error_message: unsafe extern "system" fn() -> *mut c_char;
    jade_text_create: unsafe extern "system" fn(*const c_char) -> *mut c_char;
    jade_text_free: unsafe extern "system" fn(*mut c_char);
    register_ipc_handler: unsafe extern "system" fn(*const c_char, Callback) -> i32;
    set_protocol_service_path: unsafe extern "system" fn(*const c_char, *mut c_char, usize, i32) -> i32;
    create_webview_window: unsafe extern "system" fn(*const c_char, u32, *const WindowOptions, *const WebviewSettings, *const WindowFeatures) -> u32;
    window_options_default: unsafe extern "system" fn(*mut WindowOptions, usize) -> i32;
    webview_settings_default: unsafe extern "system" fn(*mut WebviewSettings, usize) -> i32;
    get_default_webview: unsafe extern "system" fn(u32) -> u32;
    get_webview_parent_window_id: unsafe extern "system" fn(u32) -> u32;
    get_webview_url: unsafe extern "system" fn(u32, *mut c_char, i32) -> i32;
    get_webview_version: unsafe extern "system" fn(*mut c_char, usize) -> i32;
    is_windows_11: unsafe extern "system" fn() -> i32;
    clipboard_read_text: unsafe extern "system" fn(*mut c_char, i32) -> i32;
    clipboard_write_text: unsafe extern "system" fn(*const c_char) -> i32;
    set_window_title: unsafe extern "system" fn(u32, *const c_char) -> i32;
    set_window_theme: unsafe extern "system" fn(u32, *const c_char) -> i32;
    set_window_backdrop: unsafe extern "system" fn(u32, *const c_char) -> i32;
    set_window_background_color: unsafe extern "system" fn(u32, *const c_char) -> i32;
    set_window_size: unsafe extern "system" fn(u32, i32, i32) -> i32;
    set_window_focus: unsafe extern "system" fn(u32) -> i32;
    set_window_visible: unsafe extern "system" fn(u32, i32) -> i32;
    set_window_resizable: unsafe extern "system" fn(u32, i32) -> i32;
    set_titlebar_components: unsafe extern "system" fn(u32, i32, i32, i32, i32, i32) -> i32;
    minimize_window: unsafe extern "system" fn(u32) -> i32;
    toggle_maximize_window: unsafe extern "system" fn(u32) -> i32;
    close_window: unsafe extern "system" fn(u32) -> i32;
    navigate_webview: unsafe extern "system" fn(u32, *const c_char) -> u64;
    send_ipc_message: unsafe extern "system" fn(u32, *const c_char, *const c_char) -> i32;
    create_window: unsafe extern "system" fn(u32, *const WindowOptions, *const WindowFeatures) -> u32;
    create_webview: unsafe extern "system" fn(*const c_char, *const WebviewSettings) -> u32;
    add_webview: unsafe extern "system" fn(u32, *const c_char, *const WebviewSettings, *const WebViewBounds) -> u32;
    add_webview_to_window: unsafe extern "system" fn(u32, u32, *const WebViewBounds) -> u64;
    set_webview_bounds: unsafe extern "system" fn(u32, *const WebViewBounds) -> u64;
    get_webview_bounds: unsafe extern "system" fn(u32, *mut WebViewBoundsResult) -> i32;
    free_webview_bounds_result: unsafe extern "system" fn(*mut WebViewBoundsResult);
    reload_webview: unsafe extern "system" fn(u32) -> u64;
    execute_webview_script: unsafe extern "system" fn(u32, *const c_char) -> u64;
    set_webview_visible: unsafe extern "system" fn(u32, i32) -> u64;
    focus_webview: unsafe extern "system" fn(u32) -> u64;
    destroy_webview: unsafe extern "system" fn(u32) -> u64;
    recreate_webview: unsafe extern "system" fn(u32, *const c_char, *const WebviewSettings) -> u64;
    set_default_webview: unsafe extern "system" fn(u32, u32) -> i32;
    get_window_webviews: unsafe extern "system" fn(u32, *mut WebViewIdArray) -> i32;
    free_webview_id_array: unsafe extern "system" fn(*mut WebViewIdArray);
    get_webview_state: unsafe extern "system" fn(u32, *mut ObjectState) -> i32;
    get_window_state: unsafe extern "system" fn(u32, *mut ObjectState) -> i32;
    get_window_bounds: unsafe extern "system" fn(u32, *mut c_char, i32) -> i32;
    get_window_count: unsafe extern "system" fn() -> u32;
    get_window_theme: unsafe extern "system" fn(u32) -> i32;
    is_window_maximized: unsafe extern "system" fn(u32) -> i32;
    is_window_minimized: unsafe extern "system" fn(u32) -> i32;
    is_window_visible: unsafe extern "system" fn(u32) -> i32;
    is_window_focused: unsafe extern "system" fn(u32) -> i32;
    is_window_fullscreen: unsafe extern "system" fn(u32) -> i32;
    get_request_result: unsafe extern "system" fn(u64, *mut RequestResult) -> i32;
    free_request_result: unsafe extern "system" fn(*mut RequestResult);
    release_request: unsafe extern "system" fn(u64) -> i32;
    set_webview_zoom: unsafe extern "system" fn(u32, f64) -> i32;
    open_devtools: unsafe extern "system" fn(u32) -> i32;
    webview_go_back: unsafe extern "system" fn(u32) -> i32;
    webview_go_forward: unsafe extern "system" fn(u32) -> i32;
    webview_can_go_back: unsafe extern "system" fn(u32) -> i32;
    webview_can_go_forward: unsafe extern "system" fn(u32) -> i32;
    set_window_position: unsafe extern "system" fn(u32, i32, i32) -> i32;
    set_window_always_on_top: unsafe extern "system" fn(u32, i32) -> i32;
    set_window_fullscreen: unsafe extern "system" fn(u32, i32) -> i32;
    set_window_skip_taskbar: unsafe extern "system" fn(u32, i32) -> i32;
    set_window_no_activate: unsafe extern "system" fn(u32, i32) -> i32;
    set_content_protection: unsafe extern "system" fn(u32, i32) -> i32;
    set_window_frame: unsafe extern "system" fn(u32, *const c_char) -> i32;
    set_window_border_color: unsafe extern "system" fn(u32, *const c_char) -> i32;
    set_window_min_size: unsafe extern "system" fn(u32, i32, i32) -> i32;
    set_window_max_size: unsafe extern "system" fn(u32, i32, i32) -> i32;
    set_window_ignore_cursor_events: unsafe extern "system" fn(u32, i32) -> i32;
    set_titlebar_style: unsafe extern "system" fn(u32, i32, *const c_char, *const c_char, *const c_char, *const c_char, *const c_char) -> i32;
    set_webview_permission_handler: unsafe extern "system" fn(Option<PermissionCallback>) -> i32;
    on_app_event: unsafe extern "system" fn(u32, Option<EventCallback>, *mut c_void) -> u64;
    on_window_event: unsafe extern "system" fn(u32, u32, Option<EventCallback>, *mut c_void) -> u64;
    on_webview_event: unsafe extern "system" fn(u32, u32, Option<EventCallback>, *mut c_void) -> u64;
    unsubscribe_event: unsafe extern "system" fn(u64) -> u64;
    jade_menu_popup: unsafe extern "system" fn(u32, *const MenuItemDesc, u32, *const MenuPosition) -> i32;
    jade_window_set_menu: unsafe extern "system" fn(u32, *const MenuItemDesc, u32) -> i32;
    jade_webview_set_context_menu: unsafe extern "system" fn(u32, *const ContextMenuItemDesc, u32) -> i32;
    jade_webview_clear_context_menu: unsafe extern "system" fn(u32) -> i32;
    tray_create: unsafe extern "system" fn() -> u32;
    tray_destroy: unsafe extern "system" fn(u32) -> i32;
    tray_set_visible: unsafe extern "system" fn(u32, i32) -> i32;
    tray_set_tooltip: unsafe extern "system" fn(u32, *const c_char) -> i32;
    tray_set_icon_from_file: unsafe extern "system" fn(u32, *const c_char) -> i32;
    show_notification: unsafe extern "system" fn(*const NotificationParams) -> i32;
    yaml_set: unsafe extern "system" fn(*const c_char, *const c_char, *const c_char) -> i32;
    yaml_get: unsafe extern "system" fn(*const c_char, *const c_char, *mut c_char, usize) -> i32;
    get_displays_info: unsafe extern "system" fn(*mut c_char, usize) -> i32;
    getLocale: unsafe extern "system" fn(*mut c_char, usize) -> i32;
    getPath: unsafe extern "system" fn(*const c_char, *mut c_char, usize) -> i32;
    get_japk_mount_capabilities: unsafe extern "system" fn(*mut JapkMountCapabilities) -> i32;
    get_resource_capabilities: unsafe extern "system" fn(u32, *mut ResourceCapabilities) -> i32;
    get_resource_delivery_info: unsafe extern "system" fn(*const c_char, u32, *mut ResourceDeliveryInfo, usize) -> i32;
    free_resource_delivery_info: unsafe extern "system" fn(*mut ResourceDeliveryInfo);
    register_resource: unsafe extern "system" fn(*const c_char, u32, u32, *mut c_char, usize) -> i32;
    unregister_resource: unsafe extern "system" fn(*const c_char) -> i32;
}

impl Native {
    pub fn error(&self, operation: &'static str) -> Error {
        let code = unsafe { (self.jade_last_error_code)() };
        let pointer = unsafe { (self.jade_last_error_message)() };
        let message = if pointer.is_null() {
            "no additional details".to_owned()
        } else {
            let message = unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned();
            unsafe { (self.jade_text_free)(pointer) };
            message
        };
        Error::Native {
            operation,
            code,
            message,
        }
    }

    pub fn accepted(&self, value: i32, operation: &'static str) -> Result<()> {
        if value != 0 {
            Ok(())
        } else {
            Err(self.error(operation))
        }
    }

    /// Some native calls use 0 as success and a negative code as failure.
    pub fn ok(&self, value: i32, operation: &'static str) -> Result<()> {
        if value == 0 {
            Ok(())
        } else {
            Err(self.error(operation))
        }
    }
}
