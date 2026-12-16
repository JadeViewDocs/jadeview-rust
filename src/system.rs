use crate::{Error, Result, app::Session, ffi};
use serde_json::{Value, json};
use std::{
    ffi::{CString, c_char, c_void},
    mem::size_of,
    path::Path,
    sync::Arc,
};

pub(crate) fn notify(session: &Arc<Session>, summary: &str, body: &str) -> Result<()> {
    let native = session.usable()?;
    let summary = CString::new(summary)?;
    let body = CString::new(body)?;
    let params = ffi::NotificationParams {
        summary: summary.as_ptr(),
        body: body.as_ptr(),
        icon: std::ptr::null(),
        timeout: -1,
        button1: std::ptr::null(),
        button2: std::ptr::null(),
        text3: std::ptr::null(),
        action: std::ptr::null(),
    };
    native.accepted(
        unsafe { (native.show_notification)(&params) },
        "show_notification",
    )
}

pub(crate) fn locale(session: &Arc<Session>) -> Result<String> {
    let native = session.usable()?;
    let mut buffer = vec![0 as c_char; 64];
    loop {
        let code = unsafe { (native.getLocale)(buffer.as_mut_ptr(), buffer.len()) };
        match code {
            1.. => return Ok(crate::app::c_buffer(&buffer)?.to_owned()),
            0 => return Err(native.error("getLocale")),
            needed => {
                let needed = (-needed) as usize;
                if needed > 4096 {
                    return Err(Error::message("Locale value is too large"));
                }
                buffer.resize(needed, 0);
            }
        }
    }
}

pub(crate) fn path(session: &Arc<Session>, name: &str) -> Result<String> {
    let native = session.usable()?;
    let name = CString::new(name)?;
    let mut buffer = vec![0 as c_char; 1024];
    loop {
        let code =
            unsafe { (native.getPath)(name.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
        match code {
            1.. => return Ok(crate::app::c_buffer(&buffer)?.to_owned()),
            0 => return Err(native.error("getPath")),
            needed => {
                let needed = (-needed) as usize;
                if needed > 32768 {
                    return Err(Error::message("Path value is too large"));
                }
                buffer.resize(needed, 0);
            }
        }
    }
}

pub(crate) fn displays(session: &Arc<Session>) -> Result<Value> {
    let native = session.usable()?;
    let mut buffer = vec![0 as c_char; 16 * 1024];
    for size in [16 * 1024, 64 * 1024, 256 * 1024] {
        if buffer.len() != size {
            buffer.resize(size, 0);
        }
        let code =
            unsafe { (native.get_displays_info)(buffer.as_mut_ptr(), buffer.len()) };
        if code != 0 {
            let text = crate::app::c_buffer(&buffer)?;
            return Ok(serde_json::from_str(text).unwrap_or_else(|_| json!([])));
        }
    }
    Ok(json!([]))
}

pub(crate) fn japk_mount_capabilities(session: &Arc<Session>) -> Result<Value> {
    let native = session.usable()?;
    let mut caps = ffi::JapkMountCapabilities::default();
    native.ok(
        unsafe { (native.get_japk_mount_capabilities)(&mut caps) },
        "get_japk_mount_capabilities",
    )?;
    Ok(json!({
        "backend": caps.backend,
        "available": caps.available != 0,
        "read_only": caps.read_only != 0,
        "caches_plaintext_to_disk": caps.caches_plaintext_to_disk != 0,
        "original_archive_prefix": caps.original_archive_prefix != 0,
    }))
}

pub(crate) fn register_resource(
    session: &Arc<Session>,
    path: &Path,
    webview_id: u32,
    ttl_seconds: u32,
) -> Result<String> {
    let native = session.usable()?;
    let path = path
        .canonicalize()
        .map_err(|error| Error::message(format!("{}: {error}", path.display())))?;
    let path = path
        .to_str()
        .ok_or_else(|| Error::message("Resource paths must be valid UTF-8"))?;
    let path = CString::new(path)?;
    for size in [4096, 32768] {
        let mut buffer = vec![0 as c_char; size];
        let code = unsafe {
            (native.register_resource)(
                path.as_ptr(),
                webview_id,
                ttl_seconds,
                buffer.as_mut_ptr(),
                buffer.len(),
            )
        };
        if code == 1 {
            return Ok(crate::app::c_buffer(&buffer)?.to_owned());
        }
    }
    Err(native.error("register_resource"))
}

pub(crate) fn unregister_resource(session: &Arc<Session>, url: &str) -> Result<()> {
    let native = session.usable()?;
    let url = CString::new(url)?;
    native.accepted(
        unsafe { (native.unregister_resource)(url.as_ptr()) },
        "unregister_resource",
    )
}

pub(crate) fn resource_delivery_info(
    session: &Arc<Session>,
    url: &str,
    webview_id: u32,
) -> Result<Value> {
    let native = session.usable()?;
    let url = CString::new(url)?;
    let mut info = ffi::ResourceDeliveryInfo::default();
    native.ok(
        unsafe {
            (native.get_resource_delivery_info)(
                url.as_ptr(),
                webview_id,
                &mut info,
                size_of::<ffi::ResourceDeliveryInfo>(),
            )
        },
        "get_resource_delivery_info",
    )?;
    let message = if info.message.is_null() {
        String::new()
    } else {
        unsafe { std::ffi::CStr::from_ptr(info.message) }
            .to_string_lossy()
            .into_owned()
    };
    unsafe { (native.free_resource_delivery_info)(&mut info) };
    Ok(json!({
        "mode": if info.mode == 1 { "native" } else { "controlled" },
        "reason": info.reason,
        "native_error_code": info.native_error_code,
        "message": message,
    }))
}

pub(crate) fn resource_capabilities(session: &Arc<Session>, webview_id: u32) -> Result<Value> {
    let native = session.usable()?;
    let mut caps = ffi::ResourceCapabilities::default();
    native.ok(
        unsafe { (native.get_resource_capabilities)(webview_id, &mut caps) },
        "get_resource_capabilities",
    )?;
    Ok(json!({
        "supported_modes": caps.supported_modes,
        "controlled": caps.supported_modes & 1 != 0,
        "native": caps.supported_modes & 2 != 0,
        "native_requires_private_view": caps.native_requires_private_view != 0,
        "native_requires_permanent": caps.native_requires_permanent != 0,
        "native_requires_dedicated_profile": caps.native_requires_dedicated_profile != 0,
        "native_registered": caps.native_registered,
        "native_pending_cleanup": caps.native_pending_cleanup,
    }))
}

pub(crate) fn open_external(url: &str) -> Result<bool> {
    let parsed = url::Url::parse(url)
        .map_err(|error| Error::message(format!("Invalid URL: {error}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(Error::message("Only HTTP/HTTPS URLs can be opened externally"));
    }
    Ok(platform_open(url))
}

#[cfg(windows)]
fn platform_open(url: &str) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let wide = |text: &str| {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<u16>>()
    };
    let operation = wide("open");
    let file = wide(url);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        ) > 32
    }
}

#[cfg(not(windows))]
fn platform_open(url: &str) -> bool {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .is_ok()
}

/// Static system helpers matching the Python SDK's `System` object.
pub struct System;

impl System {
    pub fn version() -> Result<String> {
        let session = crate::app::global_session()?;
        let native = session.usable()?;
        let mut buffer = vec![0 as c_char; 128];
        native.accepted(
            unsafe { (native.jadeview_version)(buffer.as_mut_ptr(), buffer.len()) },
            "jadeview_version",
        )?;
        Ok(crate::app::c_buffer(&buffer)?.to_owned())
    }

    pub fn webview_version() -> Result<String> {
        let session = crate::app::global_session()?;
        let native = session.usable()?;
        let mut buffer = vec![0 as c_char; 128];
        native.accepted(
            unsafe { (native.get_webview_version)(buffer.as_mut_ptr(), buffer.len()) },
            "get_webview_version",
        )?;
        Ok(crate::app::c_buffer(&buffer)?.to_owned())
    }

    pub fn is_windows_11() -> bool {
        crate::app::global_session()
            .ok()
            .and_then(|session| session.usable().ok().map(|native| unsafe { (native.is_windows_11)() }))
            .is_some_and(|value| value != 0)
    }

    pub fn displays() -> Result<Value> {
        displays(&crate::app::global_session()?)
    }

    pub fn locale() -> Result<String> {
        locale(&crate::app::global_session()?)
    }

    pub fn get_path(name: &str) -> Result<String> {
        path(&crate::app::global_session()?, name)
    }

    pub fn japk_mount_capabilities() -> Result<Value> {
        japk_mount_capabilities(&crate::app::global_session()?)
    }

    pub fn register_resource(
        path: &Path,
        webview_id: u32,
        ttl_seconds: u32,
    ) -> Result<String> {
        register_resource(&crate::app::global_session()?, path, webview_id, ttl_seconds)
    }

    pub fn unregister_resource(url: &str) -> Result<bool> {
        unregister_resource(&crate::app::global_session()?, url)?;
        Ok(true)
    }

    pub fn resource_delivery_info(url: &str, webview_id: u32) -> Result<Value> {
        resource_delivery_info(&crate::app::global_session()?, url, webview_id)
    }

    pub fn resource_capabilities(webview_id: u32) -> Result<Value> {
        resource_capabilities(&crate::app::global_session()?, webview_id)
    }

    pub fn open_external(url: &str) -> Result<bool> {
        open_external(url)
    }
}
