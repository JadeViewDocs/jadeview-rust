use super::{BoundsInput, Request, WebView, Window, WindowHandle, lock};
use crate::{Error, Result};
use std::{ptr::null, sync::Arc};

const RESERVED: u32 = 1;
const CONFIGURED: u32 = 2;
const CREATING: u32 = 3;
const READY: u32 = 4;

impl WindowHandle {
    /// Mount a logical view created with [`Context::create_webview`](super::Context::create_webview).
    ///
    /// `None` uses the runtime's default layout. Otherwise pass x, y, width
    /// and height expressions, such as `["0", "0", "50%", "100%"]`.
    /// Keep the original handle (or a clone), not one rebuilt from its ID.
    /// Both objects must belong to the same application.
    ///
    /// The returned request reports when the native view is mounted, not
    /// when the page has loaded. This method does not set a default view or
    /// change allowed IPC origins. If needed, call [`Self::set_default_webview`]
    /// **after** the request succeeds. It is not a way to move a mounted view
    /// to a different window.
    ///
    /// If a request fails, check the view's state before retrying. A still
    /// detached, configured view is reusable; a failed or destroyed view
    /// needs a new call to `Context::create_webview`.
    pub fn attach_webview(&self, view: &WebView, bounds: Option<[&str; 4]>) -> Result<Request<()>> {
        if !Arc::ptr_eq(&self.session, &view.session) {
            return Err(Error::message(
                "The window and WebView belong to different applications",
            ));
        }
        if !view.standalone {
            return Err(Error::message(
                "Use the WebView returned by Context::create_webview",
            ));
        }
        let native = self.session.usable()?;
        if !lock(&self.session.owned).contains_key(&self.id) {
            return Err(Error::message(
                "The window no longer belongs to this application",
            ));
        }
        let window = self.state()?;
        if !matches!(window.state, RESERVED | CONFIGURED | CREATING | READY) {
            return Err(Error::message("The target window cannot accept a WebView"));
        }
        let state = view.state()?;
        check_detached(state.state, state.parent_window_id)?;
        let bounds = bounds.map(BoundsInput::new).transpose()?;
        let raw = bounds.as_ref().map(BoundsInput::as_native);
        // Native owns the parent relationship and queues creation; these
        // borrowed layout strings are inputs to this call only.
        let id = unsafe {
            (native.add_webview_to_window)(self.id, view.id, raw.as_ref().map_or(null(), |b| b))
        };
        Request::attachment(&self.session, id)
    }
}

impl Window {
    /// Mount an existing logical view. See [`WindowHandle::attach_webview`].
    pub fn attach_webview(&self, view: &WebView, bounds: Option<[&str; 4]>) -> Result<Request<()>> {
        self.handle()?.attach_webview(view, bounds)
    }
}

fn check_detached(state: u32, parent_window_id: u32) -> Result<()> {
    if parent_window_id != 0 {
        return Err(Error::message("The WebView already has a parent window"));
    }
    if !matches!(state, RESERVED | CONFIGURED) {
        return Err(Error::message("The WebView is not configured and detached"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unmounted_logical_view_can_be_attached() {
        assert!(check_detached(CONFIGURED, 0).is_ok());
        assert!(check_detached(CONFIGURED, 17).is_err());
        assert!(check_detached(CREATING, 0).is_err());
        assert!(check_detached(READY, 0).is_err());
        assert!(check_detached(7, 0).is_err());
        assert!(check_detached(8, 0).is_err());
    }
}
