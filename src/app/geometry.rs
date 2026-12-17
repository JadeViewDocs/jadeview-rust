use super::{Context, Theme, WebView, Window, WindowHandle, c_buffer};
use crate::{Error, Result, ffi};
use serde_json::Value;
use std::ffi::{CStr, CString, c_char};

/// A frame in physical pixels. Window bounds use screen coordinates;
/// WebView bounds use coordinates relative to their parent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysicalBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// A WebView frame in logical pixels relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicalBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The applied layout of a WebView, copied from the native snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct WebViewBounds {
    /// Original expressions for x, y, width and height. A field is `None`
    /// if the native snapshot does not include an expression for it.
    pub expressions: [Option<String>; 4],
    pub logical: LogicalBounds,
    pub physical: PhysicalBounds,
}

pub(super) struct BoundsInput([CString; 4]);

impl BoundsInput {
    pub(super) fn new([x, y, width, height]: [&str; 4]) -> Result<Self> {
        Ok(Self([
            CString::new(x)?,
            CString::new(y)?,
            CString::new(width)?,
            CString::new(height)?,
        ]))
    }

    pub(super) fn as_native(&self) -> ffi::WebViewBounds {
        let [x, y, width, height] = self.0.each_ref().map(|value| value.as_ptr());
        ffi::WebViewBounds {
            x,
            y,
            width,
            height,
        }
    }
}

impl Context {
    /// Count windows registered in the runtime, rather than Rust wrappers.
    pub fn window_count(&self) -> Result<u32> {
        let native = self.0.usable()?;
        Ok(unsafe { (native.get_window_count)() })
    }
}

macro_rules! window_flags {
    ($($name:ident => $native:ident : $description:literal;)*) => {
        impl WindowHandle {
            $(
                #[doc = $description]
                pub fn $name(&self) -> Result<bool> {
                    let native = self.ready_for_snapshot()?;
                    match unsafe { (native.$native)(self.id) } {
                        0 => Ok(false),
                        1 => Ok(true),
                        _ => Err(native.error(stringify!($native))),
                    }
                }
            )*
        }

        impl Window {
            $(
                #[doc = $description]
                pub fn $name(&self) -> Result<bool> {
                    self.handle()?.$name()
                }
            )*
        }
    }
}

window_flags! {
    is_maximized => is_window_maximized : "Whether this window is maximized. This is distinct from full screen.";
    is_minimized => is_window_minimized : "Whether this window is minimized.";
    is_visible => is_window_visible : "Whether this window is visible.";
    is_focused => is_window_focused : "Whether this window has focus.";
    is_fullscreen => is_window_fullscreen : "Whether this window is full screen.";
}

impl WindowHandle {
    fn ready_for_snapshot(&self) -> Result<&ffi::Native> {
        let native = self.session.usable()?;
        if !self.state()?.is_ready() {
            return Err(Error::message("The window is not ready"));
        }
        Ok(native)
    }

    /// The runtime's cached frame in physical pixels, not the logical units
    /// used by the size and position setters. This does not wait for pending
    /// changes to take effect.
    pub fn bounds(&self) -> Result<PhysicalBounds> {
        let native = self.ready_for_snapshot()?;
        let mut buffer = [0 as c_char; 256];
        native.accepted(
            unsafe {
                (native.get_window_bounds)(self.id, buffer.as_mut_ptr(), buffer.len() as i32)
            },
            "get_window_bounds",
        )?;
        window_bounds(serde_json::from_str(c_buffer(&buffer)?)?)
    }

    /// The effective window theme, Light or Dark even when the system
    /// setting is selected.
    pub fn effective_theme(&self) -> Result<Theme> {
        let native = self.ready_for_snapshot()?;
        match unsafe { (native.get_window_theme)(self.id) } {
            0 => Ok(Theme::Light),
            1 => Ok(Theme::Dark),
            _ => Err(native.error("get_window_theme")),
        }
    }
}

impl Window {
    /// See [`WindowHandle::bounds`].
    pub fn bounds(&self) -> Result<PhysicalBounds> {
        self.handle()?.bounds()
    }

    /// See [`WindowHandle::effective_theme`].
    pub fn effective_theme(&self) -> Result<Theme> {
        self.handle()?.effective_theme()
    }
}

impl WebView {
    /// Read the already applied layout of this view, without waiting for UI
    /// or transferring ownership of any native strings.
    pub fn bounds(&self) -> Result<WebViewBounds> {
        let native = self.session.usable()?;
        let mut raw = NativeBoundsResult {
            value: ffi::WebViewBoundsResult::default(),
            native,
        };
        native.ok(
            unsafe { (native.get_webview_bounds)(self.id, &mut raw.value) },
            "get_webview_bounds",
        )?;
        copy_layout(&raw.value)
    }
}

// Initializing the output to null and freeing it after copying are both part
// of the ABI, including when an error leaves a partially initialized result.
struct NativeBoundsResult<'a> {
    value: ffi::WebViewBoundsResult,
    native: &'a ffi::Native,
}

impl Drop for NativeBoundsResult<'_> {
    fn drop(&mut self) {
        unsafe { (self.native.free_webview_bounds_result)(&mut self.value) };
    }
}

fn copy_layout(layout: &ffi::WebViewBoundsResult) -> Result<WebViewBounds> {
    fn copy(value: *const c_char) -> Result<Option<String>> {
        if value.is_null() {
            return Ok(None);
        }
        unsafe { CStr::from_ptr(value) }
            .to_str()
            .map(|s| Some(s.to_owned()))
            .map_err(|_| Error::message("JadeView returned invalid UTF-8 in a WebView layout"))
    }

    let ffi::WebViewBounds {
        x,
        y,
        width,
        height,
    } = layout.bounds;
    let logical = &layout.logical;
    let physical = &layout.physical;
    Ok(WebViewBounds {
        expressions: [copy(x)?, copy(y)?, copy(width)?, copy(height)?],
        logical: LogicalBounds {
            x: logical.x,
            y: logical.y,
            width: logical.width,
            height: logical.height,
        },
        physical: PhysicalBounds {
            x: physical.x,
            y: physical.y,
            width: physical.width,
            height: physical.height,
        },
    })
}

fn window_bounds(value: Value) -> Result<PhysicalBounds> {
    fn invalid(field: &str) -> Error {
        Error::message(format!(
            "JadeView returned an invalid window bounds field: {field}"
        ))
    }
    let position = |name: &str| {
        value[name]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| invalid(name))
    };
    let size = |name: &str| {
        value[name]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| invalid(name))
    };
    Ok(PhysicalBounds {
        x: position("x")?,
        y: position("y")?,
        width: size("width")?,
        height: size("height")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_coordinates_can_be_negative_but_width_cannot() {
        use serde_json::json;
        assert_eq!(
            window_bounds(json!({"x": -400, "y": -80, "width": 960, "height": 640})).unwrap(),
            PhysicalBounds {
                x: -400,
                y: -80,
                width: 960,
                height: 640
            },
        );
        assert!(window_bounds(json!({"x": 0, "y": 0, "width": -1, "height": 10})).is_err());
        assert!(window_bounds(json!({"x": 0, "y": 0, "width": 10})).is_err());
    }

    #[test]
    fn expressions_round_trip_in_field_order_and_do_not_borrow_the_native_buffer() {
        let layout = BoundsInput::new(["3px", "-2px", "50%", "100%"]).unwrap();
        let raw = ffi::WebViewBoundsResult {
            bounds: layout.as_native(),
            ..Default::default()
        };
        let copy = copy_layout(&raw).unwrap();
        drop(layout);
        assert_eq!(
            copy.expressions,
            ["3px", "-2px", "50%", "100%"].map(|text| Some(text.into()))
        );
        assert_eq!(
            copy_layout(&ffi::WebViewBoundsResult::default())
                .unwrap()
                .expressions,
            [None, None, None, None]
        );
        assert!(BoundsInput::new(["0", "0", "50%\0", "100%"]).is_err());
    }
}
