use crate::{
    Error, Result, Runtime,
    event::{self, EventSubscription},
    ffi, menu, storage, system,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, CString, c_char, c_void},
    fs,
    mem::{MaybeUninit, size_of},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, RwLock, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use url::Url;

type Handler = Box<dyn Fn(WebView, Value) -> Result<Value> + Send + Sync>;
type ReadyHandler = Box<dyn Fn() -> Result<()> + Send + Sync>;

static ACTIVE: Mutex<Option<Arc<Session>>> = Mutex::new(None);
const LIFECYCLE_EVENTS: &[(&CStr, ffi::Callback)] = &[
    (c"app-ready", on_ready),
    (c"window-all-closed", on_all_closed),
    (c"window-create-failed", on_window_failed),
    (c"window-closed", on_window_closed),
    #[cfg(target_os = "linux")]
    (c"webview-did-start-loading", on_loading),
];

enum Event {
    Ready(Value),
    AllClosed,
    Failed,
    Exit,
}

pub(crate) struct Session {
    native: ffi::Native,
    runtime: Runtime,
    frontend: RwLock<Option<Url>>,
    active: AtomicBool,
    owned: Mutex<HashMap<u32, Url>>,
    trusted_views: Mutex<HashSet<u32>>,
    permission: Mutex<Option<Box<dyn Fn(u32, &str) -> i32 + Send + Sync>>>,
    #[cfg(target_os = "linux")]
    first_loads: Mutex<HashMap<u32, Url>>,
    events: mpsc::Sender<Event>,
    channels: Mutex<Vec<(String, Handler)>>,
}

impl Session {
    pub(crate) fn usable(&self) -> Result<&ffi::Native> {
        if !self.active.load(Ordering::Acquire) {
            return Err(Error::message("The JadeView application has stopped"));
        }
        Ok(&self.native)
    }

    fn trusted(&self, view: &WebView) -> Result<()> {
        let window = view.window()?;
        let window_id = window
            .id()
            .ok_or_else(|| Error::message("The parent window is not available"))?;
        let default = window.default_webview().ok().map(|handle| handle.id());
        if default != Some(view.id) && !lock(&self.trusted_views).contains(&view.id) {
            return Err(Error::message(
                "IPC requires a WebView created by this JadeView application",
            ));
        }
        let origin = lock(&self.owned)
            .get(&window_id)
            .cloned()
            .ok_or_else(|| Error::message("IPC source is outside this application"))?;
        let current =
            Url::parse(&view.get_url()?).map_err(|error| Error::message(error.to_string()))?;
        let matched = current.scheme() == origin.scheme()
            && current.host_str() == origin.host_str()
            && current.port_or_known_default() == origin.port_or_known_default();
        let jade_https = origin.scheme() == "jade"
            && current.scheme() == "https"
            && origin
                .host_str()
                .is_some_and(|host| current.host_str() == Some(&format!("jade.{host}")))
            && current.port_or_known_default() == Some(443);
        #[cfg(target_os = "linux")]
        let jade_loopback = origin.scheme() == "jade"
            && lock(&self.first_loads).get(&view.id).is_some_and(|first| {
                first.scheme() == "https"
                    && first.host_str() == Some("127.0.0.1")
                    && first.port().is_some()
                    && first.path() == origin.path()
                    && current.origin() == first.origin()
            });
        #[cfg(not(target_os = "linux"))]
        let jade_loopback = false;

        if (matched || jade_https || jade_loopback)
            && current.username().is_empty()
            && current.password().is_none()
        {
            Ok(())
        } else {
            Err(Error::message(
                "IPC source was navigated outside the configured origin",
            ))
        }
    }

    pub(crate) fn frontend_url(&self, page: &str) -> Result<String> {
        self.frontend
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .ok_or_else(|| Error::message("No local frontend is configured"))?
            .join(page)
            .map(|url| url.into())
            .map_err(|error| Error::message(error.to_string()))
    }

    pub(crate) fn clipboard_read_text(&self) -> Result<String> {
        let native = self.usable()?;
        let mut buffer = vec![0 as c_char; 4096];
        loop {
            native.accepted(
                unsafe { (native.clipboard_read_text)(buffer.as_mut_ptr(), buffer.len() as i32) },
                "clipboard_read_text",
            )?;
            let text = c_buffer(&buffer)?;
            if text.len() + 4 < buffer.len() {
                return Ok(text.into());
            }
            if buffer.len() == 8 * 1024 * 1024 {
                return Err(Error::message("Clipboard text exceeds the 8 MiB limit"));
            }
            buffer.resize(buffer.len() * 2, 0);
        }
    }

    pub(crate) fn clipboard_write_text(&self, text: &str) -> Result<()> {
        let native = self.usable()?;
        let text = CString::new(text)?;
        native.accepted(
            unsafe { (native.clipboard_write_text)(text.as_ptr()) },
            "clipboard_write_text",
        )
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

fn session() -> Option<Arc<Session>> {
    lock(&ACTIVE).clone()
}

fn send_event(event: Event) {
    if let Some(session) = session() {
        let _ = session.events.send(event);
    }
}

fn payload(pointer: *const c_char) -> Result<Value> {
    if pointer.is_null() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_slice(
        unsafe { CStr::from_ptr(pointer) }.to_bytes(),
    )?)
}

extern "system" fn on_ready(_: u32, data: *const c_char) -> *mut c_char {
    send_event(Event::Ready(payload(data).unwrap_or(Value::Null)));
    null_mut()
}

extern "system" fn on_all_closed(_: u32, _: *const c_char) -> *mut c_char {
    send_event(Event::AllClosed);
    null_mut()
}

extern "system" fn on_window_failed(_: u32, _: *const c_char) -> *mut c_char {
    send_event(Event::Failed);
    null_mut()
}

extern "system" fn on_window_closed(id: u32, _: *const c_char) -> *mut c_char {
    if let Some(session) = session() {
        lock(&session.owned).remove(&id);
    }
    null_mut()
}

#[cfg(target_os = "linux")]
extern "system" fn on_loading(id: u32, data: *const c_char) -> *mut c_char {
    if let Some(session) = session() {
        let first = payload(data)
            .ok()
            .and_then(|value| Url::parse(value["url"].as_str()?).ok());
        if let Some(url) = first {
            if url.as_str() != "about:blank" {
                lock(&session.first_loads).entry(id).or_insert(url);
            }
        }
    }
    null_mut()
}

pub(crate) const MAX_CHANNELS: usize = 8;

fn dispatch_channel(index: usize, source: u32, data: *const c_char) -> *mut c_char {
    let Some(session) = session() else {
        return null_mut();
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let view = WebView {
            id: source,
            session: session.clone(),
        };
        session.trusted(&view)?;
        let channels = lock(&session.channels);
        let (_, handler) = channels
            .get(index)
            .ok_or_else(|| Error::message("IPC channel is unavailable"))?;
        handler(view, payload(data)?)
    }));
    let value = match result {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => json!({"ok": false, "error": error.to_string()}),
        Err(_) => json!({"ok": false, "error": "The Rust IPC handler panicked"}),
    };
    let Ok(value) = CString::new(value.to_string()) else {
        return null_mut();
    };
    unsafe { (session.native.jade_text_create)(value.as_ptr()) }
}

macro_rules! channel_callbacks {
    ($($name:ident => $index:expr),* $(,)?) => {
        $(extern "system" fn $name(source: u32, data: *const c_char) -> *mut c_char {
            dispatch_channel($index, source, data)
        })*
        const CHANNEL_CALLBACKS: [ffi::Callback; MAX_CHANNELS] = [$($name),*];
    };
}

channel_callbacks! {
    on_channel_0 => 0,
    on_channel_1 => 1,
    on_channel_2 => 2,
    on_channel_3 => 3,
    on_channel_4 => 4,
    on_channel_5 => 5,
    on_channel_6 => 6,
    on_channel_7 => 7,
}

extern "system" fn on_permission(view: u32, request: *const c_char) -> i32 {
    let Some(session) = session() else {
        return 0;
    };
    let request = if request.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(request) }
            .to_string_lossy()
            .into_owned()
    };
    lock(&session.permission)
        .as_ref()
        .is_some_and(|handler| handler(view, &request) == 1)
        .into()
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    fn native(self) -> &'static CStr {
        match self {
            Self::System => c"System",
            Self::Light => c"Light",
            Self::Dark => c"Dark",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Backdrop {
    #[default]
    Default,
    Mica,
    MicaAlt,
    JadeMica,
    Acrylic,
    MicaKeepActive,
    MicaAltKeepActive,
    JadeMicaKeepActive,
    AcrylicKeepActive,
}

impl Backdrop {
    fn native(self) -> &'static CStr {
        match self {
            Self::Default => c"default",
            Self::Mica => c"mica",
            Self::MicaAlt => c"micaAlt",
            Self::JadeMica => c"jademica",
            Self::Acrylic => c"acrylic",
            Self::MicaKeepActive => c"mica_keepActive",
            Self::MicaAltKeepActive => c"micaAlt_keepActive",
            Self::JadeMicaKeepActive => c"jademica_keepActive",
            Self::AcrylicKeepActive => c"acrylic_keepActive",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub enum TitleBar {
    #[default]
    Default,
    Overlay,
    RoundedOverlay,
    Hidden,
}

impl TitleBar {
    fn native(self) -> &'static CStr {
        match self {
            Self::Default => c"default",
            Self::Overlay => c"BarOverlay",
            Self::RoundedOverlay => c"BarOverlay_Rounded",
            Self::Hidden => c"hidden",
        }
    }
}

#[derive(Clone)]
enum WindowSource {
    Local(String),
    Remote(String),
}

/// Startup splash shown while the first WebView is being attached.
#[derive(Clone, Debug, Default)]
pub struct SplashOptions {
    pub logo_path: Option<PathBuf>,
    pub logo_data: Option<Vec<u8>>,
    pub background_color: u32,
    pub accent_color: u32,
    pub minimum_ms: u32,
}

/// Creation-only window features.
#[derive(Clone, Debug, Default)]
pub struct WindowFeatures {
    pub content_protection: bool,
    pub auto_save_state: bool,
    pub splash: Option<SplashOptions>,
    pub corner_radius: u32,
}

/// Options applied to the WebView created with or attached to a window.
#[derive(Clone, Debug)]
pub struct WebViewSettings {
    pub autoplay: bool,
    pub background_throttling: u32,
    pub allow_right_click: bool,
    pub user_agent: Option<String>,
    pub preload_js: Option<String>,
    pub allow_fullscreen: bool,
    pub password_autofill: bool,
    pub form_autofill: bool,
    pub incognito: bool,
    pub disable_clipboard: bool,
    pub devtools: Option<bool>,
    pub zoom_factor: f64,
    pub background_color: Option<String>,
    pub profile_name: Option<String>,
    pub ipc_allowed_origins: Option<String>,
    pub focused: Option<bool>,
}

impl Default for WebViewSettings {
    fn default() -> Self {
        Self {
            autoplay: false,
            background_throttling: 0,
            allow_right_click: true,
            user_agent: None,
            preload_js: None,
            allow_fullscreen: false,
            password_autofill: false,
            form_autofill: false,
            incognito: false,
            disable_clipboard: false,
            devtools: None,
            zoom_factor: 0.0,
            background_color: None,
            profile_name: None,
            ipc_allowed_origins: None,
            focused: None,
        }
    }
}

impl WebViewSettings {
    pub fn autoplay(mut self, enabled: bool) -> Self {
        self.autoplay = enabled;
        self
    }

    pub fn background_throttling(mut self, value: u32) -> Self {
        self.background_throttling = value;
        self
    }

    pub fn allow_right_click(mut self, enabled: bool) -> Self {
        self.allow_right_click = enabled;
        self
    }

    pub fn user_agent(mut self, value: impl Into<String>) -> Self {
        self.user_agent = Some(value.into());
        self
    }

    pub fn preload_js(mut self, value: impl Into<String>) -> Self {
        self.preload_js = Some(value.into());
        self
    }

    pub fn allow_fullscreen(mut self, enabled: bool) -> Self {
        self.allow_fullscreen = enabled;
        self
    }

    pub fn password_autofill(mut self, enabled: bool) -> Self {
        self.password_autofill = enabled;
        self
    }

    pub fn form_autofill(mut self, enabled: bool) -> Self {
        self.form_autofill = enabled;
        self
    }

    pub fn incognito(mut self, enabled: bool) -> Self {
        self.incognito = enabled;
        self
    }

    pub fn disable_clipboard(mut self, enabled: bool) -> Self {
        self.disable_clipboard = enabled;
        self
    }

    pub fn devtools(mut self, enabled: bool) -> Self {
        self.devtools = Some(enabled);
        self
    }

    pub fn zoom_factor(mut self, value: f64) -> Self {
        self.zoom_factor = value;
        self
    }

    pub fn background_color(mut self, value: impl Into<String>) -> Self {
        self.background_color = Some(value.into());
        self
    }

    pub fn profile_name(mut self, value: impl Into<String>) -> Self {
        self.profile_name = Some(value.into());
        self
    }

    pub fn ipc_allowed_origins(mut self, value: impl Into<String>) -> Self {
        self.ipc_allowed_origins = Some(value.into());
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = Some(focused);
        self
    }
}

/// A window description. It can run on its own or be opened by an App.
#[derive(Clone)]
pub(crate) struct WindowConfig {
    title: String,
    size: (i32, i32),
    min_size: Option<(i32, i32)>,
    max_size: Option<(i32, i32)>,
    position: Option<(i32, i32)>,
    source: WindowSource,
    theme: Theme,
    backdrop: Backdrop,
    titlebar: TitleBar,
    resizable: bool,
    visible: bool,
    frameless: bool,
    chrome_buttons: bool,
    titlebar_components: Option<(bool, bool, bool)>,
    always_on_top: bool,
    maximized: bool,
    maximizable: bool,
    minimizable: bool,
    fullscreen: bool,
    transparent: Option<bool>,
    background_color: Option<String>,
    content_protection: bool,
    auto_save_state: bool,
    splash: Option<SplashOptions>,
    corner_radius: u32,
    skip_taskbar: bool,
    no_activate: bool,
    with_webview: bool,
    settings: WebViewSettings,
}

impl WindowConfig {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            size: (960, 640),
            min_size: None,
            max_size: None,
            position: None,
            source: WindowSource::Local("index.html".into()),
            theme: Theme::System,
            backdrop: Backdrop::Default,
            titlebar: TitleBar::Default,
            resizable: true,
            visible: true,
            frameless: false,
            chrome_buttons: true,
            titlebar_components: None,
            always_on_top: false,
            maximized: false,
            maximizable: true,
            minimizable: true,
            fullscreen: false,
            transparent: None,
            background_color: None,
            content_protection: false,
            auto_save_state: false,
            splash: None,
            corner_radius: 0,
            skip_taskbar: false,
            no_activate: false,
            with_webview: true,
            settings: WebViewSettings::default(),
        }
    }

    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.source = WindowSource::Remote(url.into());
        self
    }

    pub fn page(mut self, page: impl Into<String>) -> Self {
        self.source = WindowSource::Local(page.into());
        self
    }

    pub fn size(mut self, width: i32, height: i32) -> Self {
        self.size = (width, height);
        self
    }

    pub fn min_size(mut self, width: i32, height: i32) -> Self {
        self.min_size = Some((width, height));
        self
    }

    pub fn max_size(mut self, width: i32, height: i32) -> Self {
        self.max_size = Some((width, height));
        self
    }

    pub fn position(mut self, x: i32, y: i32) -> Self {
        self.position = Some((x, y));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    pub fn backdrop(mut self, backdrop: Backdrop) -> Self {
        self.backdrop = backdrop;
        self
    }

    pub fn titlebar(mut self, titlebar: TitleBar) -> Self {
        self.titlebar = titlebar;
        self
    }

    pub fn browser_buttons(mut self, enabled: bool) -> Self {
        self.chrome_buttons = enabled;
        self
    }

    pub fn titlebar_components(
        mut self,
        back: bool,
        refresh: bool,
        icon: bool,
    ) -> Self {
        self.titlebar_components = Some((back, refresh, icon));
        self
    }

    pub fn resizable(mut self, enabled: bool) -> Self {
        self.resizable = enabled;
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn frameless(mut self, enabled: bool) -> Self {
        self.frameless = enabled;
        self
    }

    pub fn always_on_top(mut self, enabled: bool) -> Self {
        self.always_on_top = enabled;
        self
    }

    pub fn maximized(mut self, enabled: bool) -> Self {
        self.maximized = enabled;
        self
    }

    pub fn maximizable(mut self, enabled: bool) -> Self {
        self.maximizable = enabled;
        self
    }

    pub fn minimizable(mut self, enabled: bool) -> Self {
        self.minimizable = enabled;
        self
    }

    pub fn fullscreen(mut self, enabled: bool) -> Self {
        self.fullscreen = enabled;
        self
    }

    pub fn transparent(mut self, enabled: bool) -> Self {
        self.transparent = Some(enabled);
        self
    }

    pub fn background_color(mut self, color: impl Into<String>) -> Self {
        self.background_color = Some(color.into());
        self
    }

    pub fn content_protection(mut self, enabled: bool) -> Self {
        self.content_protection = enabled;
        self
    }

    pub fn auto_save_state(mut self, enabled: bool) -> Self {
        self.auto_save_state = enabled;
        self
    }

    pub fn splash(mut self, splash: SplashOptions) -> Self {
        self.splash = Some(splash);
        self
    }

    pub fn corner_radius(mut self, preset: u32) -> Self {
        self.corner_radius = preset;
        self
    }

    pub fn skip_taskbar(mut self, enabled: bool) -> Self {
        self.skip_taskbar = enabled;
        self
    }

    pub fn no_activate(mut self, enabled: bool) -> Self {
        self.no_activate = enabled;
        self
    }

    pub fn settings(mut self, settings: WebViewSettings) -> Self {
        self.settings = settings;
        self
    }

    pub fn devtools(mut self, enabled: bool) -> Self {
        self.settings.devtools = Some(enabled);
        self
    }

    pub fn with_webview(mut self, enabled: bool) -> Self {
        self.with_webview = enabled;
        self
    }

    pub(crate) fn edit(&mut self, update: impl FnOnce(Self) -> Self) {
        let copy = self.clone();
        *self = update(copy);
    }
}

/// The Python-style application object. Call [`JadeUIApp::initialize`] once,
/// then create windows with [`Window`].
pub struct JadeUIApp {
    id: String,
    name: Option<String>,
    frontend: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    devtools: bool,
    channels: Vec<(String, Handler)>,
    ready: Vec<ReadyHandler>,
    permission: Option<Box<dyn Fn(u32, &str) -> i32 + Send + Sync>>,
    session: Option<Arc<Session>>,
    receiver: Option<mpsc::Receiver<Event>>,
    registered: Vec<(&'static CStr, u32)>,
    started: bool,
}

impl JadeUIApp {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: None,
            frontend: None,
            data_dir: None,
            devtools: false,
            channels: Vec::new(),
            ready: Vec::new(),
            permission: None,
            session: None,
            receiver: None,
            registered: Vec::new(),
            started: false,
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn frontend(mut self, path: impl Into<PathBuf>) -> Self {
        self.frontend = Some(path.into());
        self
    }

    pub fn data_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(path.into());
        self
    }

    /// Enable the global developer mode used by JadeView WebView settings.
    pub fn devtools(mut self, enabled: bool) -> Self {
        self.devtools = enabled;
        self
    }

    /// Decide WebView permission requests. Return 1 to allow, 0 for the default decision.
    pub fn permission(
        mut self,
        handler: impl Fn(u32, &str) -> i32 + Send + Sync + 'static,
    ) -> Self {
        self.permission = Some(Box::new(handler));
        self
    }

    /// Register one IPC channel. Multiple channels are supported.
    pub fn on_ipc(
        mut self,
        channel: impl Into<String>,
        callback: impl Fn(WebView, Value) -> Result<Value> + Send + Sync + 'static,
    ) -> Self {
        self.channels.push((channel.into(), Box::new(callback)));
        self
    }

    /// Run once the application reports ready.
    pub fn on_ready(
        mut self,
        callback: impl Fn() -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.ready.push(Box::new(callback));
        self
    }

    /// Initialize the native runtime. Windows can be created after this returns.
    pub fn initialize(mut self) -> Result<Self> {
        self.start()?;
        Ok(self)
    }

    fn start(&mut self) -> Result<()> {
        if self.session.is_some() {
            return Ok(());
        }
        if self.id.is_empty()
            || !self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_'))
            || self.id == "."
            || self.id == ".."
            || self.id.ends_with('.')
        {
            return Err(Error::message(
                "An app ID must contain letters, digits, dots, underscores or hyphens",
            ));
        }
        if self.channels.len() > MAX_CHANNELS {
            return Err(Error::message(format!(
                "At most {MAX_CHANNELS} IPC channels are supported"
            )));
        }
        let id = CString::new(self.id.as_str())?;
        let name = CString::new(self.name.as_deref().unwrap_or(&self.id))?;
        let data_dir = match self.data_dir.clone() {
            Some(path) => path,
            None => dirs::data_local_dir()
                .ok_or_else(|| Error::message("Choose a JadeView data directory"))?
                .join(&self.id)
                .join("webview"),
        };
        fs::create_dir_all(&data_dir)?;
        let data_dir = path_string(&data_dir)?;
        let frontend = self
            .frontend
            .clone()
            .or_else(|| Path::new("web").is_dir().then(|| PathBuf::from("web")));
        let native = ffi::Native::linked()?;
        let runtime = Runtime::from_native(&native)?;
        let (events, receiver) = mpsc::channel();
        let session = Arc::new(Session {
            native,
            runtime,
            frontend: RwLock::new(None),
            active: AtomicBool::new(false),
            owned: Mutex::new(HashMap::new()),
            trusted_views: Mutex::new(HashSet::new()),
            permission: Mutex::new(self.permission.take()),
            events,
            channels: Mutex::new(std::mem::take(&mut self.channels)),
            #[cfg(target_os = "linux")]
            first_loads: Mutex::new(HashMap::new()),
        });
        {
            let mut slot = lock(&ACTIVE);
            if slot.is_some() {
                return Err(Error::message(
                    "A JadeView application is already running in this process",
                ));
            }
            *slot = Some(session.clone());
        }
        let mut registered = Vec::new();
        let mut started = false;
        let devmode = i32::from(self.devtools);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let native = &session.native;
            for (event, callback) in LIFECYCLE_EVENTS {
                let token = unsafe { (native.jade_on)(event.as_ptr(), *callback) };
                if token == 0 {
                    return Err(native.error("jade_on"));
                }
                registered.push((*event, token));
            }
            let result = unsafe {
                (native.JadeView_init)(
                    devmode,
                    null(),
                    data_dir.as_ptr(),
                    name.as_ptr(),
                    id.as_ptr(),
                    0,
                )
            };
            if result == 0 {
                if let Ok(Event::Ready(info)) = receiver.try_recv() {
                    if let Some(message) =
                        info["message"].as_str().or_else(|| info["error"].as_str())
                    {
                        return Err(Error::message(message));
                    }
                }
                return Err(native.error("JadeView_init"));
            }
            started = true;
            match receiver.recv_timeout(Duration::from_secs(30)) {
                Ok(Event::Ready(info)) if info["ok"] == true => {}
                Ok(Event::Ready(info)) => {
                    return Err(Error::message(format!(
                        "JadeView initialization failed: {info}"
                    )));
                }
                _ => return Err(Error::message("Timed out waiting for JadeView app-ready")),
            }
            session.active.store(true, Ordering::Release);
            if lock(&session.permission).is_some() {
                native.accepted(
                    unsafe { (native.set_webview_permission_handler)(Some(on_permission)) },
                    "set_webview_permission_handler",
                )?;
            }
            if let Some(frontend) = frontend {
                let url = mount_frontend(native, &frontend)?;
                *session
                    .frontend
                    .write()
                    .unwrap_or_else(|error| error.into_inner()) = Some(url);
            }
            let channels = lock(&session.channels);
            for (index, (channel, _)) in channels.iter().enumerate() {
                let channel = CString::new(channel.as_str())?;
                native.accepted(
                    unsafe {
                        (native.register_ipc_handler)(channel.as_ptr(), CHANNEL_CALLBACKS[index])
                    },
                    "register_ipc_handler",
                )?;
            }
            Ok(())
        }))
        .unwrap_or_else(|_| Err(Error::message("The application initialization panicked")));
        if let Err(error) = result {
            cleanup(&session, &registered, started);
            return Err(error);
        }
        self.session = Some(session);
        self.receiver = Some(receiver);
        self.registered = registered;
        self.started = true;
        let ready = std::mem::take(&mut self.ready);
        for callback in ready {
            if let Err(error) = callback() {
                self.shutdown();
                return Err(error);
            }
        }
        Ok(())
    }

    /// Block until every window is closed or [`JadeUIApp::quit`] is called.
    pub fn run(mut self) -> Result<()> {
        self.start()?;
        let receiver = self
            .receiver
            .take()
            .ok_or_else(|| Error::message("The application is not initialized"))?;
        while let Ok(event) = receiver.recv() {
            match event {
                Event::AllClosed | Event::Exit => break,
                Event::Failed => {}
                Event::Ready(_) => {}
            }
        }
        self.shutdown();
        Ok(())
    }

    fn shutdown(&mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        session.active.store(false, Ordering::Release);
        if self.started {
            unsafe { (session.native.jadeview_exit_wait)(30_000) };
        } else {
            for (event, token) in self.registered.drain(..) {
                unsafe { (session.native.jade_off)(event.as_ptr(), token) };
            }
        }
        self.started = false;
        lock(&ACTIVE).take();
    }

    /// Ask the message loop to exit. Safe to call from event handlers.
    pub fn quit(&self) {
        if let Some(session) = &self.session {
            let _ = session.events.send(Event::Exit);
        }
    }

    pub fn request_exit() -> Result<()> {
        global_session()?
            .events
            .send(Event::Exit)
            .map_err(|_| Error::message("The JadeView message loop has stopped"))
    }

    pub fn is_ready(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.active.load(Ordering::Acquire))
    }

    pub fn frontend_url(&self, page: &str) -> Result<String> {
        self.session
            .as_ref()
            .ok_or_else(|| Error::message("The application is not initialized"))?
            .frontend_url(page)
    }
}

fn cleanup(session: &Arc<Session>, registered: &[(&'static CStr, u32)], started: bool) {
    session.active.store(false, Ordering::Release);
    if started {
        unsafe { (session.native.jadeview_exit_wait)(30_000) };
    } else {
        for (event, token) in registered {
            unsafe { (session.native.jade_off)(event.as_ptr(), *token) };
        }
    }
    lock(&ACTIVE).take();
}

pub(crate) fn global_session() -> Result<Arc<Session>> {
    session().ok_or_else(|| Error::message("No JadeUIApp is running in this process"))
}

fn path_string(path: &Path) -> Result<CString> {
    let canonical = path
        .canonicalize()
        .map_err(|error| Error::message(format!("{}: {error}", path.display())))?;
    let text = canonical
        .to_str()
        .ok_or_else(|| Error::message("JadeView paths must be valid UTF-8"))?;
    Ok(CString::new(text)?)
}

fn mount_frontend(native: &ffi::Native, path: &Path) -> Result<Url> {
    let path = path_string(path)?;
    let mut url = [0 as c_char; 1024];
    native.accepted(
        unsafe {
            (native.set_protocol_service_path)(path.as_ptr(), url.as_mut_ptr(), url.len(), 0)
        },
        "set_protocol_service_path",
    )?;
    let text = c_buffer(&url)?;
    Url::parse(text)
        .map_err(|error| Error::message(format!("Invalid JadeView frontend URL: {error}")))
}

pub(crate) fn c_buffer(buffer: &[c_char]) -> Result<&str> {
    let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), buffer.len()) };
    CStr::from_bytes_until_nul(bytes)
        .ok()
        .and_then(|string| string.to_str().ok())
        .ok_or_else(|| Error::message("JadeView returned an invalid UTF-8 string"))
}

#[derive(Clone)]
pub struct Context(Arc<Session>);

impl Context {
    pub fn runtime(&self) -> &Runtime {
        &self.0.runtime
    }

    pub fn frontend_url(&self, page: &str) -> Result<String> {
        self.0
            .frontend
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .ok_or_else(|| Error::message("No local frontend is configured"))?
            .join(page)
            .map(|url| url.into())
            .map_err(|error| Error::message(error.to_string()))
    }

    pub fn engine_version(&self) -> Result<String> {
        let native = self.0.usable()?;
        let mut buffer = [0 as c_char; 128];
        native.accepted(
            unsafe { (native.get_webview_version)(buffer.as_mut_ptr(), buffer.len()) },
            "get_webview_version",
        )?;
        Ok(c_buffer(&buffer)?.into())
    }

    pub fn is_windows_11(&self) -> bool {
        self.0
            .usable()
            .is_ok_and(|native| unsafe { (native.is_windows_11)() } != 0)
    }

    pub fn clipboard_read_text(&self) -> Result<String> {
        let native = self.0.usable()?;
        let mut buffer = vec![0 as c_char; 4096];
        loop {
            native.accepted(
                unsafe { (native.clipboard_read_text)(buffer.as_mut_ptr(), buffer.len() as i32) },
                "clipboard_read_text",
            )?;
            let text = c_buffer(&buffer)?;
            if text.len() + 4 < buffer.len() {
                return Ok(text.into());
            }
            if buffer.len() == 8 * 1024 * 1024 {
                return Err(Error::message("Clipboard text exceeds the 8 MiB limit"));
            }
            buffer.resize(buffer.len() * 2, 0);
        }
    }

    pub fn clipboard_write_text(&self, text: &str) -> Result<()> {
        let native = self.0.usable()?;
        let text = CString::new(text)?;
        native.accepted(
            unsafe { (native.clipboard_write_text)(text.as_ptr()) },
            "clipboard_write_text",
        )
    }

    pub fn exit(&self) {
        let _ = self.0.events.send(Event::Exit);
    }

    pub(crate) fn open(&self, window: WindowConfig) -> Result<WindowHandle> {
        self.create(window, true)
    }

    /// Create a native window without a WebView. Attach one later with
    /// [`WindowHandle::attach_webview`].
    pub(crate) fn open_empty(&self, window: WindowConfig) -> Result<WindowHandle> {
        self.create(window, false)
    }

    /// Create a standalone WebView for use as a layout pane.
    pub fn create_webview(
        &self,
        url: impl AsRef<str>,
        settings: &WebViewSettings,
    ) -> Result<WebView> {
        let native = self.0.usable()?;
        let url = CString::new(url.as_ref())?;
        let settings = webview_settings(native, settings)?;
        let id = unsafe { (native.create_webview)(url.as_ptr(), &settings.value) };
        if id == 0 {
            return Err(native.error("create_webview"));
        }
        lock(&self.0.trusted_views).insert(id);
        Ok(WebView {
            id,
            session: self.0.clone(),
        })
    }

    /// Allow IPC from a WebView created through [`Context::create_webview`].
    pub fn trust(&self, view: &WebView) {
        lock(&self.0.trusted_views).insert(view.id);
    }

    fn create(&self, window: WindowConfig, with_webview: bool) -> Result<WindowHandle> {
        let native = self.0.usable()?;
        let mut options = MaybeUninit::<ffi::WindowOptions>::uninit();
        if unsafe {
            (native.window_options_default)(options.as_mut_ptr(), size_of::<ffi::WindowOptions>())
        } != 0
        {
            return Err(native.error("window_options_default"));
        }
        let mut options = unsafe { options.assume_init() };
        let title = CString::new(window.title)?;
        options.title = title.as_ptr();
        (options.width, options.height) = window.size;
        if let Some(minimum) = window.min_size {
            (options.min_width, options.min_height) = minimum;
        }
        if let Some(maximum) = window.max_size {
            (options.max_width, options.max_height) = maximum;
        }
        if let Some((x, y)) = window.position {
            (options.x, options.y) = (x, y);
        }
        let background = window
            .background_color
            .as_deref()
            .map(CString::new)
            .transpose()?;
        options.background_color = background
            .as_ref()
            .map_or(null(), |value| value.as_ptr());
        options.theme = window.theme.native().as_ptr();
        options.title_bar_style = window.titlebar.native().as_ptr();
        options.background_material = window.backdrop.native().as_ptr();
        options.transparent = i32::from(
            window
                .transparent
                .unwrap_or(!matches!(window.backdrop, Backdrop::Default)),
        );
        options.resizable = i32::from(window.resizable);
        options.noframe = i32::from(window.frameless);
        options.hide_window = i32::from(!window.visible);
        options.always_on_top = i32::from(window.always_on_top);
        options.maximized = i32::from(window.maximized);
        options.maximizable = i32::from(window.maximizable);
        options.minimizable = i32::from(window.minimizable);
        options.fullscreen = i32::from(window.fullscreen);
        options.skip_taskbar = i32::from(window.skip_taskbar);
        options.no_activate = i32::from(window.no_activate);
        let (back, refresh, icon) = window.titlebar_components.unwrap_or((
            window.chrome_buttons,
            window.chrome_buttons,
            window.chrome_buttons,
        ));
        options.titlebar_back = i32::from(back);
        options.titlebar_refresh = i32::from(refresh);
        options.titlebar_icon = i32::from(icon);

        let settings = webview_settings(native, &window.settings)?;
        let splash = window
            .splash
            .as_ref()
            .map(splash_options)
            .transpose()?;
        let features = ffi::WindowFeatures {
            size: size_of::<ffi::WindowFeatures>() as u32,
            abi: ffi::ABI,
            content_protection: i32::from(window.content_protection),
            auto_save_state: i32::from(window.auto_save_state),
            splash: splash.as_ref().map_or(null(), |splash| {
                &splash.value as *const ffi::SplashOptions as *const c_void
            }),
            corner_radius: window.corner_radius,
        };
        let origin = if with_webview {
            let source = match window.source {
                WindowSource::Remote(url) => url,
                WindowSource::Local(page) => self.frontend_url(&page)?,
            };
            let parsed = Url::parse(&source)
                .map_err(|error| Error::message(format!("Invalid window URL: {error}")))?;
            let url = CString::new(source)?;
            let id = unsafe {
                (native.create_webview_window)(
                    url.as_ptr(),
                    0,
                    &options,
                    &settings.value,
                    &features,
                )
            };
            if id == 0 {
                return Err(native.error("create_webview_window"));
            }
            (id, parsed)
        } else {
            let id = unsafe { (native.create_window)(0, &options, &features) };
            if id == 0 {
                return Err(native.error("create_window"));
            }
            let origin = self
                .0
                .frontend
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
                .ok_or_else(|| Error::message("No local frontend is configured"))?;
            (id, origin)
        };
        lock(&self.0.owned).insert(origin.0, origin.1);
        Ok(WindowHandle {
            id: origin.0,
            session: self.0.clone(),
        })
    }

    /// Create a handle for a known WebView ID owned by this application.
    pub fn webview(&self, id: u32) -> WebView {
        WebView {
            id,
            session: self.0.clone(),
        }
    }

    /// Create a handle for a known Window ID owned by this application.
    pub fn window(&self, id: u32) -> WindowHandle {
        WindowHandle {
            id,
            session: self.0.clone(),
        }
    }

    pub fn watch_app(
        &self,
        handler: impl Fn(crate::Event) + Send + Sync + 'static,
    ) -> Result<EventSubscription> {
        event::watch_app(&self.0, handler)
    }

    /// Pop a standalone menu. `None` uses the cursor position.
    pub fn popup_menu(
        &self,
        items: &[menu::MenuItem],
        position: Option<menu::MenuPosition>,
    ) -> Result<()> {
        menu::popup(&self.0, 0, items, position)
    }

    pub fn create_tray(&self) -> Result<crate::Tray> {
        crate::Tray::create(self.0.clone())
    }

    pub fn notify(&self, summary: &str, body: &str) -> Result<()> {
        system::notify(&self.0, summary, body)
    }

    pub fn storage_set(&self, file: &str, key: &str, value: &Value) -> Result<()> {
        storage::set(&self.0, file, key, value)
    }

    pub fn storage_get(&self, file: &str, key: &str) -> Result<Value> {
        storage::get(&self.0, file, key)
    }

    pub fn locale(&self) -> Result<String> {
        system::locale(&self.0)
    }

    pub fn path(&self, name: &str) -> Result<String> {
        system::path(&self.0, name)
    }

    pub fn displays(&self) -> Result<Value> {
        system::displays(&self.0)
    }

    pub fn japk_mount_capabilities(&self) -> Result<Value> {
        system::japk_mount_capabilities(&self.0)
    }

    pub fn resource_register(
        &self,
        path: &Path,
        webview_id: u32,
        ttl_seconds: u32,
    ) -> Result<String> {
        system::register_resource(&self.0, path, webview_id, ttl_seconds)
    }

    pub fn resource_unregister(&self, url: &str) -> Result<()> {
        system::unregister_resource(&self.0, url)
    }

    pub fn resource_delivery_info(&self, url: &str, webview_id: u32) -> Result<Value> {
        system::resource_delivery_info(&self.0, url, webview_id)
    }

    pub fn resource_capabilities(&self, webview_id: u32) -> Result<Value> {
        system::resource_capabilities(&self.0, webview_id)
    }

    pub fn open_external(&self, url: &str) -> Result<bool> {
        system::open_external(url)
    }
}

struct SettingsBuffers {
    value: ffi::WebviewSettings,
    _strings: Vec<CString>,
}

fn webview_settings(
    native: &ffi::Native,
    settings: &WebViewSettings,
) -> Result<SettingsBuffers> {
    let mut value = MaybeUninit::<ffi::WebviewSettings>::uninit();
    if unsafe {
        (native.webview_settings_default)(value.as_mut_ptr(), size_of::<ffi::WebviewSettings>())
    } != 0
    {
        return Err(native.error("webview_settings_default"));
    }
    let mut value = unsafe { value.assume_init() };
    let mut strings = Vec::new();
    let mut keep = |text: &str| -> Result<*const c_char> {
        let text = CString::new(text)?;
        strings.push(text);
        Ok(strings.last().map_or(null(), |value| value.as_ptr()))
    };
    value.autoplay = i32::from(settings.autoplay);
    value.background_throttling = settings.background_throttling as i32;
    value.allow_right_click = i32::from(settings.allow_right_click);
    value.user_agent = match &settings.user_agent {
        Some(text) => keep(text)?,
        None => null(),
    };
    value.preload_js = match &settings.preload_js {
        Some(text) => keep(text)?,
        None => null(),
    };
    value.allow_fullscreen = i32::from(settings.allow_fullscreen);
    value.password_autofill = i32::from(settings.password_autofill);
    value.form_autofill = i32::from(settings.form_autofill);
    value.incognito = i32::from(settings.incognito);
    value.disable_clipboard = i32::from(settings.disable_clipboard);
    value.devtools = match settings.devtools {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    };
    value.zoom_factor = settings.zoom_factor;
    value.background_color = match &settings.background_color {
        Some(color) => keep(color)?,
        None => null(),
    };
    value.profile_name = match &settings.profile_name {
        Some(name) => keep(name)?,
        None => null(),
    };
    value.cors_allowed_origins = match &settings.ipc_allowed_origins {
        Some(origins) => keep(origins)?,
        None => null(),
    };
    value.focused = match settings.focused {
        None => 0,
        Some(true) => 1,
        Some(false) => 0,
    };
    Ok(SettingsBuffers {
        value,
        _strings: strings,
    })
}

struct SplashBuffers {
    value: ffi::SplashOptions,
    _path: Option<CString>,
    _data: Vec<u8>,
}

fn splash_options(options: &SplashOptions) -> Result<SplashBuffers> {
    let path = options
        .logo_path
        .as_ref()
        .map(|path| {
            path.to_str()
                .ok_or_else(|| Error::message("Splash paths must be valid UTF-8"))
                .and_then(|text| Ok(CString::new(text)?))
        })
        .transpose()?;
    let data = options.logo_data.clone().unwrap_or_default();
    Ok(SplashBuffers {
        value: ffi::SplashOptions {
            struct_size: size_of::<ffi::SplashOptions>() as u32,
            abi_version: ffi::ABI,
            flags: 0,
            logo_path: path.as_ref().map_or(null(), |path| path.as_ptr()),
            logo_data: if data.is_empty() {
                null()
            } else {
                data.as_ptr()
            },
            logo_data_size: data.len(),
            background_color: options.background_color,
            accent_color: options.accent_color,
            minimum_ms: options.minimum_ms,
        },
        _path: path,
        _data: data,
    })
}

#[derive(Clone)]
pub struct WindowHandle {
    id: u32,
    session: Arc<Session>,
}

/// Snapshot of a native window or WebView lifecycle state.
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectState {
    pub kind: u32,
    pub state: u32,
    pub parent_window_id: u32,
    pub default_webview_id: u32,
    pub error_code: i32,
}

impl From<ffi::ObjectState> for ObjectState {
    fn from(state: ffi::ObjectState) -> Self {
        Self {
            kind: state.kind,
            state: state.state,
            parent_window_id: state.parent_window_id,
            default_webview_id: state.default_webview_id,
            error_code: state.error_code,
        }
    }
}

macro_rules! window_actions {
    ($($name:ident ($($argument:ident: $ty:ty => $value:expr),*) => $native:ident;)+) => {
        $(pub fn $name(&self, $($argument: $ty),*) -> Result<()> {
            let native = self.session.usable()?;
            native.accepted(unsafe { (native.$native)(self.id, $($value),*) }, stringify!($native))
        })+
    };
}

impl WindowHandle {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn webview(&self) -> Result<WebView> {
        let native = self.session.usable()?;
        let id = unsafe { (native.get_default_webview)(self.id) };
        if id == 0 {
            return Err(native.error("get_default_webview"));
        }
        Ok(WebView {
            id,
            session: self.session.clone(),
        })
    }

    window_actions! {
        set_theme(theme: Theme => theme.native().as_ptr()) => set_window_theme;
        set_backdrop(backdrop: Backdrop => backdrop.native().as_ptr()) => set_window_backdrop;
        set_size(width: i32 => width, height: i32 => height) => set_window_size;
        set_position(x: i32 => x, y: i32 => y) => set_window_position;
        set_resizable(resizable: bool => i32::from(resizable)) => set_window_resizable;
        set_visible(visible: bool => i32::from(visible)) => set_window_visible;
        set_always_on_top(topmost: bool => i32::from(topmost)) => set_window_always_on_top;
        set_fullscreen(fullscreen: bool => i32::from(fullscreen)) => set_window_fullscreen;
        set_content_protection(enabled: bool => i32::from(enabled)) => set_content_protection;
        set_skip_taskbar(skip: bool => i32::from(skip)) => set_window_skip_taskbar;
        set_no_activate(no_activate: bool => i32::from(no_activate)) => set_window_no_activate;
        set_ignore_cursor_events(ignore: bool => i32::from(ignore)) => set_window_ignore_cursor_events;
        set_min_size(width: i32 => width, height: i32 => height) => set_window_min_size;
        set_max_size(width: i32 => width, height: i32 => height) => set_window_max_size;
        set_titlebar_components(back: bool => i32::from(back), refresh: bool => i32::from(refresh),
            icon: bool => i32::from(icon), minimize: bool => i32::from(minimize),
            maximize: bool => i32::from(maximize)) => set_titlebar_components;
        focus() => set_window_focus;
        minimize() => minimize_window;
        toggle_maximize() => toggle_maximize_window;
        close() => close_window;
    }

    pub fn state(&self) -> Result<ObjectState> {
        let native = self.session.usable()?;
        let mut state = MaybeUninit::<ffi::ObjectState>::uninit();
        native.ok(
            unsafe { (native.get_window_state)(self.id, state.as_mut_ptr()) },
            "get_window_state",
        )?;
        Ok(unsafe { state.assume_init() }.into())
    }

    pub fn webviews(&self) -> Result<Vec<WebView>> {
        let native = self.session.usable()?;
        let mut array = ffi::WebViewIdArray {
            ids: null(),
            count: 0,
        };
        native.ok(
            unsafe { (native.get_window_webviews)(self.id, &mut array) },
            "get_window_webviews",
        )?;
        let ids = if array.ids.is_null() || array.count == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(array.ids, array.count) }.to_vec()
        };
        unsafe { (native.free_webview_id_array)(&mut array) };
        Ok(ids
            .into_iter()
            .map(|id| WebView {
                id,
                session: self.session.clone(),
            })
            .collect())
    }

    /// Attach a WebView to a window created with [`Window::with_webview`] set to false.
    pub fn attach_webview(
        &self,
        url: &str,
        settings: &WebViewSettings,
        bounds: Option<[&str; 4]>,
    ) -> Result<WebView> {
        let native = self.session.usable()?;
        let url = CString::new(url)?;
        let settings = webview_settings(native, settings)?;
        let bound_strings = bounds.map(|bounds| bounds.map(CString::new));
        let bound_strings = match bound_strings {
            Some(bounds) => Some(bounds.map(|value| value.map_err(Error::from)).into_iter().collect::<Result<Vec<_>>>()?),
            None => None,
        };
        let bounds = bound_strings.as_ref().map(|values| ffi::WebViewBounds {
            x: values[0].as_ptr(),
            y: values[1].as_ptr(),
            width: values[2].as_ptr(),
            height: values[3].as_ptr(),
        });
        let id = unsafe {
            (native.add_webview)(
                self.id,
                url.as_ptr(),
                &settings.value,
                bounds.as_ref().map_or(null(), |bounds| bounds),
            )
        };
        if id == 0 {
            return Err(native.error("add_webview"));
        }
        native.ok(
            unsafe { (native.set_default_webview)(self.id, id) },
            "set_default_webview",
        )?;
        lock(&self.session.trusted_views).insert(id);
        Ok(WebView {
            id,
            session: self.session.clone(),
        })
    }

    /// Attach an additional WebView (layout pane) without making it the default.
    pub fn add_webview(
        &self,
        url: &str,
        settings: &WebViewSettings,
        bounds: [&str; 4],
    ) -> Result<WebView> {
        let native = self.session.usable()?;
        let url = CString::new(url)?;
        let settings = webview_settings(native, settings)?;
        let values = bounds.map(CString::new);
        let values = values
            .into_iter()
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let bounds = ffi::WebViewBounds {
            x: values[0].as_ptr(),
            y: values[1].as_ptr(),
            width: values[2].as_ptr(),
            height: values[3].as_ptr(),
        };
        let id = unsafe { (native.add_webview)(self.id, url.as_ptr(), &settings.value, &bounds) };
        if id == 0 {
            return Err(native.error("add_webview"));
        }
        lock(&self.session.trusted_views).insert(id);
        Ok(WebView {
            id,
            session: self.session.clone(),
        })
    }

    pub fn set_default_webview(&self, view: &WebView) -> Result<()> {
        let native = self.session.usable()?;
        native.ok(
            unsafe { (native.set_default_webview)(self.id, view.id) },
            "set_default_webview",
        )
    }

    pub fn set_title(&self, title: &str) -> Result<()> {
        let native = self.session.usable()?;
        let title = CString::new(title)?;
        native.accepted(
            unsafe { (native.set_window_title)(self.id, title.as_ptr()) },
            "set_window_title",
        )
    }

    pub fn set_background_color(&self, color: &str) -> Result<()> {
        let native = self.session.usable()?;
        let color = CString::new(color)?;
        native.accepted(
            unsafe { (native.set_window_background_color)(self.id, color.as_ptr()) },
            "set_window_background_color",
        )
    }

    pub fn set_border_color(&self, color: Option<&str>) -> Result<()> {
        let native = self.session.usable()?;
        let color = color.map(CString::new).transpose()?;
        native.accepted(
            unsafe {
                (native.set_window_border_color)(
                    self.id,
                    color.as_ref().map_or(null(), |color| color.as_ptr()),
                )
            },
            "set_window_border_color",
        )
    }

    pub fn set_frame_style(&self, style: &str) -> Result<()> {
        let native = self.session.usable()?;
        let style = CString::new(style)?;
        native.accepted(
            unsafe { (native.set_window_frame)(self.id, style.as_ptr()) },
            "set_window_frame",
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_titlebar_style(
        &self,
        height: i32,
        background: Option<&str>,
        foreground: Option<&str>,
        button_background: Option<&str>,
        button_hover_background: Option<&str>,
        button_hover_foreground: Option<&str>,
    ) -> Result<()> {
        let native = self.session.usable()?;
        let values = [
            background,
            foreground,
            button_background,
            button_hover_background,
            button_hover_foreground,
        ]
        .map(|value| value.map(CString::new).transpose());
        let values = values
            .into_iter()
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let pointers = [
            values[0].as_ref().map_or(null(), |value| value.as_ptr()),
            values[1].as_ref().map_or(null(), |value| value.as_ptr()),
            values[2].as_ref().map_or(null(), |value| value.as_ptr()),
            values[3].as_ref().map_or(null(), |value| value.as_ptr()),
            values[4].as_ref().map_or(null(), |value| value.as_ptr()),
        ];
        native.accepted(
            unsafe {
                (native.set_titlebar_style)(
                    self.id,
                    height,
                    pointers[0],
                    pointers[1],
                    pointers[2],
                    pointers[3],
                    pointers[4],
                )
            },
            "set_titlebar_style",
        )
    }

    pub fn set_menu(&self, items: &[menu::MenuItem]) -> Result<()> {
        menu::set_window(&self.session, self.id, items)
    }

    pub fn popup_menu(
        &self,
        items: &[menu::MenuItem],
        position: Option<menu::MenuPosition>,
    ) -> Result<()> {
        menu::popup(&self.session, self.id, items, position)
    }

    pub fn watch(
        &self,
        handler: impl Fn(crate::Event) + Send + Sync + 'static,
    ) -> Result<EventSubscription> {
        event::watch_window(&self.session, self.id, handler)
    }
}

#[derive(Clone)]
pub struct WebView {
    id: u32,
    session: Arc<Session>,
}

/// An asynchronous native request. Call [`Request::wait`] to read its result.
pub struct Request {
    id: u64,
    session: Arc<Session>,
}

impl Request {
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Wait for the request to finish and return its JSON result.
    pub fn wait(&self) -> Result<Value> {
        let native = self.session.usable()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(35);
        loop {
            let mut result = ffi::RequestResult {
                state: 0,
                error_code: 0,
                object_id: 0,
                message: null_mut(),
            };
            if unsafe { (native.get_request_result)(self.id, &mut result) } != 0 {
                unsafe { (native.release_request)(self.id) };
                return Err(native.error("get_request_result"));
            }
            let message = if result.message.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(result.message) }
                    .to_string_lossy()
                    .into_owned()
            };
            unsafe { (native.free_request_result)(&mut result) };
            match result.state {
                3 => {
                    unsafe { (native.release_request)(self.id) };
                    return Ok(serde_json::from_str(&message)
                        .unwrap_or_else(|_| Value::String(message)));
                }
                4 | 5 => {
                    unsafe { (native.release_request)(self.id) };
                    return Err(Error::message(if message.is_empty() {
                        "WebView request failed".to_owned()
                    } else {
                        message
                    }));
                }
                _ if std::time::Instant::now() >= deadline => {
                    unsafe { (native.release_request)(self.id) };
                    return Err(Error::message("Timed out waiting for WebView request"));
                }
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

fn request(session: &Arc<Session>, id: u64, operation: &'static str) -> Result<Request> {
    if id == 0 {
        return Err(session
            .usable()
            .map_or_else(|error| error, |native| native.error(operation)));
    }
    Ok(Request {
        id,
        session: session.clone(),
    })
}

impl WebView {
    pub fn get(id: u32) -> Result<Self> {
        Ok(Self {
            id,
            session: global_session()?,
        })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn parent_window_id(&self) -> u32 {
        self.session.usable().map_or(0, |native| unsafe {
            (native.get_webview_parent_window_id)(self.id)
        })
    }

    pub fn window(&self) -> Result<Window> {
        Window::get(self.parent_window_id())
            .ok_or_else(|| Error::message("The parent window is no longer available"))
    }

    pub fn get_url(&self) -> Result<String> {
        let native = self.session.usable()?;
        let mut buffer = [0 as c_char; 4096];
        native.accepted(
            unsafe { (native.get_webview_url)(self.id, buffer.as_mut_ptr(), buffer.len() as i32) },
            "get_webview_url",
        )?;
        Ok(c_buffer(&buffer)?.into())
    }

    pub fn navigate(&self, url: &str) -> Result<Request> {
        let native = self.session.usable()?;
        let url = CString::new(url)?;
        let id = unsafe { (native.navigate_webview)(self.id, url.as_ptr()) };
        request(&self.session, id, "navigate_webview")
    }

    pub fn reload(&self) -> Result<Request> {
        let native = self.session.usable()?;
        let id = unsafe { (native.reload_webview)(self.id) };
        request(&self.session, id, "reload_webview")
    }

    pub fn evaluate(&self, script: &str) -> Result<Request> {
        let native = self.session.usable()?;
        let script = CString::new(script)?;
        let id = unsafe { (native.execute_webview_script)(self.id, script.as_ptr()) };
        request(&self.session, id, "execute_webview_script")
    }

    pub fn go_back(&self) -> Result<bool> {
        let native = self.session.usable()?;
        Ok(unsafe { (native.webview_go_back)(self.id) } == 1)
    }

    pub fn go_forward(&self) -> Result<bool> {
        let native = self.session.usable()?;
        Ok(unsafe { (native.webview_go_forward)(self.id) } == 1)
    }

    pub fn can_go_back(&self) -> Result<bool> {
        let native = self.session.usable()?;
        Ok(unsafe { (native.webview_can_go_back)(self.id) } == 1)
    }

    pub fn can_go_forward(&self) -> Result<bool> {
        let native = self.session.usable()?;
        Ok(unsafe { (native.webview_can_go_forward)(self.id) } == 1)
    }

    pub fn set_zoom(&self, level: f64) -> Result<bool> {
        let native = self.session.usable()?;
        Ok(unsafe { (native.set_webview_zoom)(self.id, level) } == 1)
    }

    pub fn open_devtools(&self) -> Result<bool> {
        let native = self.session.usable()?;
        Ok(unsafe { (native.open_devtools)(self.id) } == 1)
    }

    pub fn state(&self) -> Result<ObjectState> {
        let native = self.session.usable()?;
        let mut state = MaybeUninit::<ffi::ObjectState>::uninit();
        native.ok(
            unsafe { (native.get_webview_state)(self.id, state.as_mut_ptr()) },
            "get_webview_state",
        )?;
        Ok(unsafe { state.assume_init() }.into())
    }

    pub fn wait_ready(&self, timeout: Duration) -> Result<ObjectState> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let state = self.state()?;
            if state.state == 4 || matches!(state.state, 5..=9) {
                return Ok(state);
            }
            if std::time::Instant::now() >= deadline {
                return Err(Error::message("Timed out waiting for the WebView to become ready"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn set_bounds(&self, bounds: [&str; 4]) -> Result<Request> {
        let native = self.session.usable()?;
        let values = bounds.map(CString::new);
        let values = values
            .into_iter()
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let bounds = ffi::WebViewBounds {
            x: values[0].as_ptr(),
            y: values[1].as_ptr(),
            width: values[2].as_ptr(),
            height: values[3].as_ptr(),
        };
        let id = unsafe { (native.set_webview_bounds)(self.id, &bounds) };
        request(&self.session, id, "set_webview_bounds")
    }

    pub fn set_visible(&self, visible: bool) -> Result<Request> {
        let native = self.session.usable()?;
        let id = unsafe { (native.set_webview_visible)(self.id, i32::from(visible)) };
        request(&self.session, id, "set_webview_visible")
    }

    pub fn focus(&self) -> Result<Request> {
        let native = self.session.usable()?;
        let id = unsafe { (native.focus_webview)(self.id) };
        request(&self.session, id, "focus_webview")
    }

    pub fn destroy(&self) -> Result<Request> {
        let native = self.session.usable()?;
        let id = unsafe { (native.destroy_webview)(self.id) };
        request(&self.session, id, "destroy_webview")
    }

    pub fn recreate(&self, url: &str, settings: &WebViewSettings) -> Result<Request> {
        let native = self.session.usable()?;
        let url = CString::new(url)?;
        let settings = webview_settings(native, settings)?;
        let id =
            unsafe { (native.recreate_webview)(self.id, url.as_ptr(), &settings.value) };
        request(&self.session, id, "recreate_webview")
    }

    pub fn set_context_menu(&self, template: &Value) -> Result<bool> {
        let items = menu::context_items(template)?;
        menu::set_context(&self.session, self.id, &items)?;
        Ok(true)
    }

    pub fn clear_context_menu(&self) -> Result<bool> {
        menu::clear_context(&self.session, self.id)?;
        Ok(true)
    }

    pub fn watch(
        &self,
        handler: impl Fn(crate::Event) + Send + Sync + 'static,
    ) -> Result<EventSubscription> {
        event::watch_webview(&self.session, self.id, handler)
    }

    pub fn emit(&self, event: &str, value: &Value) -> Result<()> {
        let native = self.session.usable()?;
        let event = CString::new(event)?;
        let value = CString::new(value.to_string())?;
        native.accepted(
            unsafe { (native.send_ipc_message)(self.id, event.as_ptr(), value.as_ptr()) },
            "send_ipc_message",
        )
    }
}

struct WindowInner {
    config: Mutex<WindowConfig>,
    handle: Mutex<Option<WindowHandle>>,
}

static WINDOWS: LazyLock<Mutex<HashMap<u32, Weak<WindowInner>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A window that can be configured before [`Window::show`] and controlled after.
#[derive(Clone)]
pub struct Window {
    inner: Arc<WindowInner>,
}

impl Window {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(WindowInner {
                config: Mutex::new(WindowConfig::new(title)),
                handle: Mutex::new(None),
            }),
        }
    }

    fn update(&self, update: impl FnOnce(WindowConfig) -> WindowConfig) {
        let mut config = self
            .inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        config.edit(update);
    }

    pub fn url(self, url: impl Into<String>) -> Self {
        self.update(|config| config.url(url));
        self
    }

    pub fn page(self, page: impl Into<String>) -> Self {
        self.update(|config| config.page(page));
        self
    }

    pub fn size(self, width: i32, height: i32) -> Self {
        self.update(|config| config.size(width, height));
        self
    }

    pub fn min_size(self, width: i32, height: i32) -> Self {
        self.update(|config| config.min_size(width, height));
        self
    }

    pub fn max_size(self, width: i32, height: i32) -> Self {
        self.update(|config| config.max_size(width, height));
        self
    }

    pub fn position(self, x: i32, y: i32) -> Self {
        self.update(|config| config.position(x, y));
        self
    }

    pub fn theme(self, theme: Theme) -> Self {
        self.update(|config| config.theme(theme));
        self
    }

    pub fn backdrop(self, backdrop: Backdrop) -> Self {
        self.update(|config| config.backdrop(backdrop));
        self
    }

    pub fn titlebar(self, titlebar: TitleBar) -> Self {
        self.update(|config| config.titlebar(titlebar));
        self
    }

    pub fn browser_buttons(self, enabled: bool) -> Self {
        self.update(|config| config.browser_buttons(enabled));
        self
    }

    pub fn titlebar_components(self, back: bool, refresh: bool, icon: bool) -> Self {
        self.update(|config| config.titlebar_components(back, refresh, icon));
        self
    }

    pub fn resizable(self, enabled: bool) -> Self {
        self.update(|config| config.resizable(enabled));
        self
    }

    pub fn visible(self, visible: bool) -> Self {
        self.update(|config| config.visible(visible));
        self
    }

    pub fn frameless(self, enabled: bool) -> Self {
        self.update(|config| config.frameless(enabled));
        self
    }

    pub fn always_on_top(self, enabled: bool) -> Self {
        self.update(|config| config.always_on_top(enabled));
        self
    }

    pub fn maximized(self, enabled: bool) -> Self {
        self.update(|config| config.maximized(enabled));
        self
    }

    pub fn maximizable(self, enabled: bool) -> Self {
        self.update(|config| config.maximizable(enabled));
        self
    }

    pub fn minimizable(self, enabled: bool) -> Self {
        self.update(|config| config.minimizable(enabled));
        self
    }

    pub fn fullscreen(self, enabled: bool) -> Self {
        self.update(|config| config.fullscreen(enabled));
        self
    }

    pub fn transparent(self, enabled: bool) -> Self {
        self.update(|config| config.transparent(enabled));
        self
    }

    pub fn background_color(self, color: impl Into<String>) -> Self {
        self.update(|config| config.background_color(color));
        self
    }

    pub fn content_protection(self, enabled: bool) -> Self {
        self.update(|config| config.content_protection(enabled));
        self
    }

    pub fn auto_save_state(self, enabled: bool) -> Self {
        self.update(|config| config.auto_save_state(enabled));
        self
    }

    pub fn splash(self, splash: SplashOptions) -> Self {
        self.update(|config| config.splash(splash));
        self
    }

    pub fn corner_radius(self, preset: u32) -> Self {
        self.update(|config| config.corner_radius(preset));
        self
    }

    pub fn skip_taskbar(self, enabled: bool) -> Self {
        self.update(|config| config.skip_taskbar(enabled));
        self
    }

    pub fn no_activate(self, enabled: bool) -> Self {
        self.update(|config| config.no_activate(enabled));
        self
    }

    pub fn settings(self, settings: WebViewSettings) -> Self {
        self.update(|config| config.settings(settings));
        self
    }

    pub fn devtools(self, enabled: bool) -> Self {
        self.update(|config| config.devtools(enabled));
        self
    }

    pub fn with_webview(self, enabled: bool) -> Self {
        self.update(|config| config.with_webview(enabled));
        self
    }

    pub fn show(self) -> Result<Self> {
        if self.id().is_some() {
            self.focus()?;
            return Ok(self);
        }
        let session = global_session()?;
        let config = self
            .inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let context = Context(session);
        let with_webview = config.with_webview;
        let handle = if with_webview {
            context.open(config)?
        } else {
            context.open_empty(config)?
        };
        *self
            .inner
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(handle.clone());
        WINDOWS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(handle.id(), Arc::downgrade(&self.inner));
        Ok(self)
    }

    /// Quick start: initialize an application automatically when needed.
    pub fn run(self) -> Result<()> {
        let app = if global_session().is_err() {
            let id = executable_id();
            let mut app = JadeUIApp::new(id).name(self.title());
            let local = matches!(
                self.inner
                    .config
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .source,
                WindowSource::Local(_)
            );
            if local && Path::new("web").is_dir() {
                app = app.frontend("web");
            }
            Some(app.initialize()?)
        } else {
            None
        };
        let window = match self.show() {
            Ok(window) => window,
            Err(error) => {
                if let Some(app) = app {
                    app.quit();
                    let _ = app.run();
                }
                return Err(error);
            }
        };
        let _ = window.focus();
        if let Some(app) = app {
            app.run()?;
        }
        Ok(())
    }

    pub fn id(&self) -> Option<u32> {
        self.inner
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(WindowHandle::id)
    }

    pub fn get(id: u32) -> Option<Self> {
        let inner = WINDOWS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&id)
            .and_then(Weak::upgrade)?;
        if inner
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_none()
        {
            return None;
        }
        Some(Self { inner })
    }

    pub fn all() -> Vec<Self> {
        WINDOWS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .filter_map(Weak::upgrade)
            .map(|inner| Self { inner })
            .collect()
    }

    pub fn count() -> usize {
        Self::all().len()
    }

    pub fn title(&self) -> String {
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .title
            .clone()
    }

    fn handle(&self) -> Result<WindowHandle> {
        self.inner
            .handle
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .ok_or_else(|| Error::message("Call Window::show before controlling this window"))
    }

    pub fn set_title(&self, title: &str) -> Result<&Self> {
        self.handle()?.set_title(title)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .title = title.into();
        Ok(self)
    }

    pub fn set_size(&self, width: i32, height: i32) -> Result<&Self> {
        self.handle()?.set_size(width, height)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .size = (width, height);
        Ok(self)
    }

    pub fn set_position(&self, x: i32, y: i32) -> Result<&Self> {
        self.handle()?.set_position(x, y)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .position = Some((x, y));
        Ok(self)
    }

    pub fn set_min_size(&self, width: i32, height: i32) -> Result<&Self> {
        self.handle()?.set_min_size(width, height)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .min_size = Some((width, height));
        Ok(self)
    }

    pub fn set_max_size(&self, width: i32, height: i32) -> Result<&Self> {
        self.handle()?.set_max_size(width, height)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .max_size = Some((width, height));
        Ok(self)
    }

    pub fn set_theme(&self, theme: Theme) -> Result<&Self> {
        self.handle()?.set_theme(theme)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .theme = theme;
        Ok(self)
    }

    pub fn set_backdrop(&self, backdrop: Backdrop) -> Result<&Self> {
        self.handle()?.set_backdrop(backdrop)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .backdrop = backdrop;
        Ok(self)
    }

    pub fn set_frame_style(&self, style: &str) -> Result<&Self> {
        self.handle()?.set_frame_style(style)?;
        Ok(self)
    }

    pub fn set_resizable(&self, enabled: bool) -> Result<&Self> {
        self.handle()?.set_resizable(enabled)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .resizable = enabled;
        Ok(self)
    }

    pub fn set_visible(&self, visible: bool) -> Result<&Self> {
        self.handle()?.set_visible(visible)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .visible = visible;
        Ok(self)
    }

    pub fn set_always_on_top(&self, enabled: bool) -> Result<&Self> {
        self.handle()?.set_always_on_top(enabled)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .always_on_top = enabled;
        Ok(self)
    }

    pub fn set_fullscreen(&self, enabled: bool) -> Result<&Self> {
        self.handle()?.set_fullscreen(enabled)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .fullscreen = enabled;
        Ok(self)
    }

    pub fn set_content_protection(&self, enabled: bool) -> Result<&Self> {
        self.handle()?.set_content_protection(enabled)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .content_protection = enabled;
        Ok(self)
    }

    pub fn set_skip_taskbar(&self, enabled: bool) -> Result<&Self> {
        self.handle()?.set_skip_taskbar(enabled)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .skip_taskbar = enabled;
        Ok(self)
    }

    pub fn set_no_activate(&self, enabled: bool) -> Result<&Self> {
        self.handle()?.set_no_activate(enabled)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .no_activate = enabled;
        Ok(self)
    }

    pub fn set_background_color(&self, color: &str) -> Result<&Self> {
        self.handle()?.set_background_color(color)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .background_color = Some(color.into());
        Ok(self)
    }

    pub fn set_border_color(&self, color: Option<&str>) -> Result<&Self> {
        self.handle()?.set_border_color(color)?;
        Ok(self)
    }

    pub fn set_titlebar_components(
        &self,
        back: bool,
        refresh: bool,
        icon: bool,
        minimize: bool,
        maximize: bool,
    ) -> Result<&Self> {
        self.handle()?
            .set_titlebar_components(back, refresh, icon, minimize, maximize)?;
        self.inner
            .config
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .titlebar_components = Some((back, refresh, icon));
        Ok(self)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_titlebar_style(
        &self,
        height: i32,
        background: Option<&str>,
        foreground: Option<&str>,
        button_background: Option<&str>,
        button_hover_background: Option<&str>,
        button_hover_foreground: Option<&str>,
    ) -> Result<&Self> {
        self.handle()?.set_titlebar_style(
            height,
            background,
            foreground,
            button_background,
            button_hover_background,
            button_hover_foreground,
        )?;
        Ok(self)
    }

    pub fn set_titlebar_overlay(&self, height: i32, color: &str, hover: &str) -> Result<&Self> {
        self.set_titlebar_style(height, None, Some(color), None, Some(hover), None)
    }

    pub fn focus(&self) -> Result<&Self> {
        self.handle()?.focus()?;
        Ok(self)
    }

    pub fn minimize(&self) -> Result<&Self> {
        self.handle()?.minimize()?;
        Ok(self)
    }

    pub fn maximize(&self) -> Result<&Self> {
        self.handle()?.toggle_maximize()?;
        Ok(self)
    }

    pub fn hide(&self) -> Result<&Self> {
        self.set_visible(false)
    }

    pub fn close(&self) -> Result<()> {
        self.handle()?.close()
    }

    pub fn destroy(&self) -> Result<()> {
        self.close()
    }

    pub fn state(&self) -> Result<ObjectState> {
        self.handle()?.state()
    }

    pub fn wait_ready(&self, timeout: Duration) -> Result<ObjectState> {
        let window = self.handle()?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let state = window.state()?;
            if state.state == 4 || matches!(state.state, 5..=9) {
                return Ok(state);
            }
            if std::time::Instant::now() >= deadline {
                return Err(Error::message("Timed out waiting for the window to become ready"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn webviews(&self) -> Result<Vec<WebView>> {
        self.handle()?.webviews()
    }

    pub fn default_webview(&self) -> Result<WebView> {
        self.handle()?.webview()
    }

    pub fn add_webview(
        &self,
        url: &str,
        settings: &WebViewSettings,
        bounds: Option<[&str; 4]>,
    ) -> Result<WebView> {
        self.handle()?
            .add_webview(url, settings, bounds.unwrap_or(["0", "0", "100%", "100%"]))
    }

    pub fn attach_webview(
        &self,
        url: &str,
        settings: &WebViewSettings,
        bounds: Option<[&str; 4]>,
    ) -> Result<WebView> {
        self.handle()?.attach_webview(url, settings, bounds)
    }

    pub fn set_default_webview(&self, view: &WebView) -> Result<&Self> {
        self.handle()?.set_default_webview(view)?;
        Ok(self)
    }

    pub fn watch(
        &self,
        handler: impl Fn(crate::Event) + Send + Sync + 'static,
    ) -> Result<EventSubscription> {
        self.handle()?.watch(handler)
    }
}

fn executable_id() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.file_stem()?.to_str().map(str::to_owned))
        .unwrap_or_else(|| "jadeview-app".into())
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '-'
            }
        })
        .take(60)
        .collect()
}
