# JadeView Rust SDK

[简体中文](https://github.com/JadeViewDocs/jadeview-rust/blob/main/README.zh-CN.md) · [JadeView website](https://jade.run/) · [Rust API reference](https://docs.rs/jadeview)

Build Windows desktop apps in Rust with JadeView and WebView2. The SDK provides a native window API, web-to-Rust messaging, menus, and a Cargo command to scaffold new apps. It statically links the JadeView runtime, so you don't need to ship a separate JadeView DLL.

```rust
fn main() -> jadeview::Result<()> {
    jadeview::Window::new("My app")
        .url("https://example.com")
        .size(960, 640)
        .run()
}
```

## Get started

You'll need Rust 1.85 or later, MSVC Build Tools, and the Windows SDK. The app needs the WebView2 Runtime at launch. The SDK supports Windows MSVC on x64, x86, and ARM64.

To install the optional scaffold command:

```powershell
cargo install jadeview --locked --config 'build.rustflags = ["-C", "target-feature=+crt-static", "-C", "link-arg=/MANIFEST:EMBED"]'
cargo jadeview init my-app
cd my-app
cargo run
```

For an existing project, add the SDK:

```toml
[dependencies]
jadeview = "0.2"
```

Set the static MSVC runtime in the app's `.cargo/config.toml`. The scaffold adds this for you:

```toml
[target.'cfg(all(windows, target_env = "msvc"))']
rustflags = ["-C", "target-feature=+crt-static", "-C", "link-arg=/MANIFEST:EMBED"]
```

## SDK overview

| Use | API |
| --- | --- |
| Create windows and manage their title bars, sizes, and appearance | `Window` |
| Initialize an application, run its event loop, and handle messages from its pages | `JadeUIApp` |
| Navigate, evaluate JavaScript, and manage an embedded view | `WebView` |
| Show menus and notifications, manage the tray, or access storage and clipboard | `Menu`, `Notification`, `Tray`, `Storage`, `Clipboard`, `System` |

Use trusted pages you control when enabling app IPC.

## Add and attach views

Use `window.add_webview(url, &settings, bounds)` to create a view in one
step. When you need its handle before mounting it, call
`app.context()?.create_webview(url, &settings)` and use
`window.attach_webview(&view, bounds)`. `None` uses the default layout;
explicit bounds are `[x, y, width, height]` expressions.

```rust
use jadeview::{Error, JadeUIApp, WebViewSettings, Window};
use std::time::Duration;

fn main() -> jadeview::Result<()> {
    let app = JadeUIApp::new("view-layout").initialize()?;
    let context = app.context()?;
    let window = Window::new("Two views").with_webview(false).show()?;
    let timeout = Duration::from_secs(10);
    if !window.wait_ready(timeout)?.is_ready() {
        return Err(Error::message("The window failed to open"));
    }

    let settings = WebViewSettings::default();
    let left = window.add_webview(
        "about:blank", &settings, Some(["0", "0", "50%", "100%"]),
    )?;
    if !left.wait_ready(timeout)?.is_ready() {
        return Err(Error::message("The left view could not be created"));
    }
    window.set_default_webview(&left)?;

    let right = context.create_webview("about:blank", &settings)?;
    window.attach_webview(&right, Some(["50%", "0", "50%", "100%"]))?
        .wait()?;
    println!("{:?}", right.bounds()?.physical);
    app.run()
}
```

To run an example with both calls, use `cargo run --example webview_layout`.
The same detached handle is used after a successful mount; it is not replaced
with a new view. Closing the window destroys its attached views. To discard
a view you never mount, call `view.destroy()`. If mounting fails, check its
state before retrying: retry an unmounted configured view, or create a new
one if it failed or was destroyed. Wait from application or worker code,
not from a native UI callback. Mounting success does not mean the page has
finished loading.

**Migrating from 0.1.x:** replace `attach_webview(url, &settings, bounds)`
with `add_webview(url, &settings, bounds)`. If that call used to select the
default view, now explicitly call `set_default_webview(&view)` after the
view is ready. On a `WindowHandle`, wrap an explicit bounds array in
`Some([...])`. A bare window can open without a bundled frontend; that does
not grant external pages IPC access.

Read `window.bounds()` in physical pixels and use
`window.is_visible()`, `is_focused()`, `is_minimized()`,
`is_maximized()`, `is_fullscreen()` and `effective_theme()`
for current window state. `view.bounds()` reports applied CSS-like
expressions, logical coordinates and physical coordinates.

## Native library and build revisions

The SDK targets [JadeView 3.3.2](https://github.com/JadeViewDocs/JadeView/releases/tag/v3.3.2). Cargo downloads the official static library for your target and verifies the SHA-256 hashes of both the archive and the library. It caches the library and checks for a newer build of the **same runtime version** on subsequent builds, at most once every 24 hours after a successful check. If a check fails, it can keep using the verified cached library.

| Setting | Effect |
| --- | --- |
| `JADEVIEW_STATIC_LIB` | Use an explicit local static library. |
| `JADEVIEW_BUILD` | Pin a runtime build revision, for example `26L01`. |
| `JADEVIEW_OFFLINE=1` | Use an explicit local library or an already verified cache entry. |
| `JADEVIEW_CACHE_DIR` | Use a different cache directory. |
| `JADEVIEW_REFRESH=1` | Check for a newer build now. |
| `JADEVIEW_GITHUB_TOKEN` | Optional token for GitHub release metadata requests. |

`cargo jadeview doctor` shows the linked runtime version. `cargo jadeview update` checks for a new runtime build and rebuilds the current app.

## License

The Rust SDK is MIT-licensed. The JadeView native library is distributed under the terms of its official release.
