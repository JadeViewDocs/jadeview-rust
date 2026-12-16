use crate::{Result, app::Session, ffi};
use serde_json::Value;
use std::{
    ffi::{CStr, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

type Handler = Arc<dyn Fn(Event) + Send + Sync>;

static HANDLERS: LazyLock<Mutex<std::collections::HashMap<u64, Handler>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

/// One native application, window or WebView event.
#[derive(Clone, Debug)]
pub struct Event {
    pub name: String,
    pub event_type: u32,
    pub source_kind: u32,
    pub source_id: u64,
    pub window_id: u32,
    pub webview_id: u32,
    pub sequence: u64,
    pub request_id: u64,
    pub replayed: bool,
    pub state: u32,
    pub error_code: i32,
    pub data: Value,
}

/// Owns one native event subscription and releases it on drop.
pub struct EventSubscription {
    subscription: u64,
    token: u64,
    session: Arc<Session>,
}

impl EventSubscription {
    pub fn id(&self) -> u64 {
        self.subscription
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        if let Ok(native) = self.session.usable() {
            unsafe { (native.unsubscribe_event)(self.subscription) };
        }
        let mut handlers = HANDLERS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        handlers.remove(&self.token);
    }
}

pub(crate) fn watch_app(
    session: &Arc<Session>,
    handler: impl Fn(Event) + Send + Sync + 'static,
) -> Result<EventSubscription> {
    let native = session.usable()?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let subscription = unsafe {
        (native.on_app_event)(
            0,
            Some(dispatch),
            token as usize as *mut c_void,
        )
    };
    finish(session, subscription, token, handler, "on_app_event")
}

pub(crate) fn watch_window(
    session: &Arc<Session>,
    window: u32,
    handler: impl Fn(Event) + Send + Sync + 'static,
) -> Result<EventSubscription> {
    let native = session.usable()?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let subscription = unsafe {
        (native.on_window_event)(
            window,
            0,
            Some(dispatch),
            token as usize as *mut c_void,
        )
    };
    finish(session, subscription, token, handler, "on_window_event")
}

pub(crate) fn watch_webview(
    session: &Arc<Session>,
    webview: u32,
    handler: impl Fn(Event) + Send + Sync + 'static,
) -> Result<EventSubscription> {
    let native = session.usable()?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let subscription = unsafe {
        (native.on_webview_event)(
            webview,
            0,
            Some(dispatch),
            token as usize as *mut c_void,
        )
    };
    finish(session, subscription, token, handler, "on_webview_event")
}

fn finish(
    session: &Arc<Session>,
    subscription: u64,
    token: u64,
    handler: impl Fn(Event) + Send + Sync + 'static,
    operation: &'static str,
) -> Result<EventSubscription> {
    if subscription == 0 {
        return Err(session
            .usable()
            .map_or_else(|error| error, |native| native.error(operation)));
    }
    HANDLERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(token, Arc::new(handler));
    Ok(EventSubscription {
        subscription,
        token,
        session: session.clone(),
    })
}

unsafe extern "system" fn dispatch(event: *const ffi::JadeEvent, user: *mut c_void) {
    if event.is_null() {
        return;
    }
    let token = user as usize as u64;
    let handler = HANDLERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&token)
        .cloned();
    let Some(handler) = handler else {
        return;
    };
    let Some(event) = (unsafe { read(event) }) else {
        return;
    };
    let _ = catch_unwind(AssertUnwindSafe(|| handler(event)));
}

unsafe fn read(event: *const ffi::JadeEvent) -> Option<Event> {    let event = unsafe { &*event };
    let name = if event.name.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(event.name) }
            .to_string_lossy()
            .into_owned()
    };
    let data = if event.data.is_null() || event.data_size == 0 {
        Value::Null
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(event.data, event.data_size) };
        serde_json::from_slice(bytes).unwrap_or_else(|_| {
            Value::String(String::from_utf8_lossy(bytes).into_owned())
        })
    };
    Some(Event {
        name,
        event_type: event.event_type,
        source_kind: event.source_kind,
        source_id: event.source_id,
        window_id: event.window_id,
        webview_id: event.webview_id,
        sequence: event.sequence,
        request_id: event.request_id,
        replayed: event.flags & 1 != 0,
        state: event.state,
        error_code: event.error_code,
        data,
    })
}

/// Subscribe to application events.
pub fn on_app_event(
    handler: impl Fn(Event) + Send + Sync + 'static,
) -> Result<EventSubscription> {
    watch_app(&crate::app::global_session()?, handler)
}

/// Subscribe to one window's events.
pub fn on_window_event(
    window_id: u32,
    handler: impl Fn(Event) + Send + Sync + 'static,
) -> Result<EventSubscription> {
    watch_window(&crate::app::global_session()?, window_id, handler)
}

/// Subscribe to one WebView's events.
pub fn on_webview_event(
    webview_id: u32,
    handler: impl Fn(Event) + Send + Sync + 'static,
) -> Result<EventSubscription> {
    watch_webview(&crate::app::global_session()?, webview_id, handler)
}
