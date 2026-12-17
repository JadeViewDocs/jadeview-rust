//! JadeView Rust SDK for Windows MSVC desktop apps powered by WebView2.
//!
//! Start with [Window::new] for a single window or [JadeUIApp::new] for a
//! multi-window app with IPC. See the [JadeView website](https://jade.run/) for
//! setup and examples. Applications need the WebView2 Runtime when launched.

mod app;
mod clipboard;
mod event;
mod ffi;
mod menu;
mod notification;
mod runtime;
mod storage;
mod system;
mod tray;

pub use app::{
    Backdrop, Context, JadeUIApp, LogicalBounds, ObjectState, PhysicalBounds, Request,
    SplashOptions, Theme, TitleBar, WebView, WebViewBounds, WebViewSettings, Window, WindowFeatures,
    WindowHandle,
};
pub use clipboard::Clipboard;
pub use event::{
    Event, EventSubscription, on_app_event, on_webview_event, on_window_event,
};
pub use menu::{ContextMenuItem, Menu, MenuIcon, MenuItem, MenuKind, MenuPosition};
pub use notification::Notification;
pub use runtime::Runtime;
pub use storage::Storage;
pub use system::System;
pub use tray::Tray;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("A string contains an embedded NUL")]
    Nul(#[from] std::ffi::NulError),
    #[error("JadeView rejected {operation}: {message} (error {code})")]
    Native {
        operation: &'static str,
        code: i32,
        message: String,
    },
}

impl Error {
    pub fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
