# Rust SDK coverage for the JadeView 3.3.2 ABI

Baseline: `jadeview` 0.1.0 imported 98 of the 177 public functions in
the Windows SDK header. The Windows SDK 3.3.2 DLL and static library
provide these functions on x64, x86 and ARM64. Coverage measures declared
FFI bindings, not the number of Rust-facing methods. Low-level deallocation
and obsolete alternative entry points are not public Rust API targets.

## 0.2.0

- [x] True existing-view attach (`add_webview_to_window`), in addition to
  `create_webview` and the one-step `add_webview`. Typed completion with the
  existing 64-bit request mechanism.
- [x] Window bounds, runtime window count, effective theme, maximized,
  minimized, visible, focused and fullscreen.
- [x] WebView layout snapshot (`get_webview_bounds`); the Rust wrapper
  always owns the returned values and frees the native result internally.

These 11 imports bring native binding coverage to 109/177. The remaining
68 audited symbols are listed by feature below.

## Remaining (grouped by the native exports)

- [ ] Native window interop / controls (7):
  `get_window_hwnd`, `get_window_id`, `set_window_level`,
  `set_window_enabled`, `set_window_progress`, `flash_window`,
  `request_redraw`. Prefer a typed window handle if interop is needed.
- [ ] WebView operation controls (4): `close_devtools`, `is_devtools_open`,
  `clear_browsing_data`, `clear_webview_permission_handler`.
- [ ] Packages and resources (15): `JadeView_load_from_bytes`,
  `JadeView_is_loaded`, `JadeView_get_app_signature`,
  `JadeView_get_signature_info`, `JadeView_unload`, `register_japk`,
  `unregister_japk`, `mount_japk`, `unmount_japk`, `get_japk_mount_root`,
  `get_japk_mount_state`, `register_loaded_japk`, `clear_window_resources`,
  `get_resource_delivery_mode`, `register_resource_ex`.
- [ ] System and input (13): `register_url_scheme`, `unregister_url_scheme`,
  `register_file_association`, `unregister_file_association`,
  `register_global_hotkey`, `unregister_global_hotkey`,
  `set_login_autostart`, `get_login_autostart`, `get_file_icon`,
  `get_cursor_position`, `jade_ntp_now`, `smart_convert_encoding`,
  `clear_data_directory`.
- [ ] Native dialogs (8): `jade_dialog_show_open_dialog`,
  `jade_dialog_show_save_dialog`, `jade_dialog_show_message_box`,
  `jade_dialog_show_open_dialog_async`, `jade_dialog_show_save_dialog_async`,
  `jade_dialog_show_message_box_async`, `jade_dialog_show_error_box`,
  `show_about_dialog`. Async dialogs return an accepted flag and a borrowed
  callback payload, not a native request ID. Verify callback ABI and
  completion on close/shutdown before adding a safe asynchronous wrapper.
- [ ] Printing (3): `jade_print`, `jade_print_dialog`,
  `jade_get_printer_list`.
- [ ] Menus and tray (2): `jade_set_application_menu`,
  `set_tray_icon_from_data`.
- [ ] Additional YAML operations (9): `yaml_set_str`, `yaml_get_str`,
  `yaml_get_all`, `yaml_has`, `yaml_delete`, `yaml_clear`,
  `yaml_delete_file`, `yaml_keys`, `yaml_len`.
- [ ] Legacy / internal (7, not public API suggestions): `run_message_loop`,
  `jadeview_exit`, `navigate_to_url`, `reload_webview_window`,
  `event_clone`, `event_free`, `jade_off_wait`. Reuse existing requests and
  owned event data rather than exposing C memory management. Blocking event
  unsubscribe needs a documented callback context contract before use.

Separate from missing imports: typed parent-window selection and typed
interception of close/navigation remain ergonomic gaps in APIs already bound.
