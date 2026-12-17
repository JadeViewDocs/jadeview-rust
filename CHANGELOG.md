## 0.2.0

- Create WebViews in one step with `add_webview`, or create a detached view with
  `app.context()?.create_webview` and mount it with `attach_webview`.
  The latter reports native completion through a typed request.
- Native-only windows no longer require a frontend directory. IPC still follows
  the configured origin and view ownership.
- Read window bounds, visibility, focus, fullscreen, minimized/maximized state
  and effective theme; read a WebView's applied layout in logical and physical
  coordinates.
- Existing `attach_webview(url, settings, bounds)` calls must migrate to
  `add_webview`. Select a default explicitly with `set_default_webview` after
  the view is ready. See the migration example in the README.
