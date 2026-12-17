use jadeview::{Error, JadeUIApp, WebViewSettings, Window};
use std::time::Duration;

fn main() -> jadeview::Result<()> {
    run(std::env::args_os().any(|arg| arg == "--smoke"))
}

fn run(smoke: bool) -> jadeview::Result<()> {
    let app = JadeUIApp::new("jadeview-layout-example").initialize()?;
    let result = layout(&app, smoke);
    let closed = if smoke {
        result
            .as_ref()
            .ok()
            .map(Window::close)
            .transpose()
            .map(|_| ())
    } else {
        Ok(())
    };
    if smoke || result.is_err() {
        app.quit();
    }
    let shutdown = app.run();
    result.and(closed).and(shutdown)
}

fn layout(app: &JadeUIApp, smoke: bool) -> jadeview::Result<Window> {
    let context = app.context()?;
    let window = Window::new("JadeView: two views")
        .with_webview(false)
        .size(960, 540)
        .visible(!smoke)
        .show()?;
    let timeout = Duration::from_secs(15);
    if !window.wait_ready(timeout)?.is_ready() {
        return Err(Error::message("The native window could not be created"));
    }

    let settings = WebViewSettings::default();
    let left = window.add_webview("about:blank", &settings, Some(["0", "0", "50%", "100%"]))?;
    if !left.wait_ready(timeout)?.is_ready() {
        return Err(Error::message("The first view could not be created"));
    }
    window.set_default_webview(&left)?;

    let right = context.create_webview("about:blank", &settings)?;
    if right.parent_window_id() != 0 {
        return Err(Error::message("The logical view was not detached"));
    }
    if smoke
        && (window
            .attach_webview(&right, Some(["50%", "0", "50%\0", "100%"]))
            .is_ok()
            || right.parent_window_id() != 0)
    {
        return Err(Error::message(
            "Invalid bounds changed the logical view's parent",
        ));
    }
    let mount = window.attach_webview(&right, Some(["50%", "0", "50%", "100%"]))?;
    mount.wait_timeout(timeout)?;

    let view_count = window.webviews()?.len();
    let left_bounds = left.bounds()?;
    let right_bounds = right.bounds()?;
    let window_bounds = window.bounds()?;
    if right.parent_window_id() != window.id().unwrap()
        || !right.state()?.is_ready()
        || window.default_webview()?.id() != left.id()
        || view_count != 2
        || left_bounds.physical.width == 0
        || right_bounds.physical.x <= left_bounds.physical.x
        || window_bounds.width == 0
        || window.is_visible()? == smoke
        || window.attach_webview(&right, None).is_ok()
    {
        return Err(Error::message(
            "Unexpected view relationship or layout after mounting",
        ));
    }
    if smoke {
        println!(
            "OK: window {}, views {} and {}, attach request {}, left {:?}, right {:?}",
            window.id().unwrap(),
            left.id(),
            right.id(),
            mount.id(),
            left_bounds.physical,
            right_bounds.physical,
        );
    } else {
        left.evaluate("document.body.textContent = 'Created and mounted in one call.'")?
            .wait()?;
        right
            .evaluate("document.body.textContent = 'Created first, then mounted.'")?
            .wait()?;
    }
    Ok(window)
}

// Cargo's regular Windows test run exercises the actual runtime through the
// same runnable example. This test harness has a single test and is isolated
// from the unit-test process, including when the runtime cannot be started.
#[cfg(all(test, target_os = "windows"))]
#[test]
fn staged_webview_native_smoke() -> jadeview::Result<()> {
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        let _ = send.send(run(true));
    });
    let result = receive
        .recv_timeout(Duration::from_secs(120))
        .map_err(|error| {
            Error::message(format!("Native WebView example did not complete: {error}"))
        })?;
    worker
        .join()
        .map_err(|_| Error::message("Native WebView example panicked"))?;
    result
}
