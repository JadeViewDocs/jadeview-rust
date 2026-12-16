# JadeView Rust SDK

[English](https://github.com/JadeViewDocs/jadeview-rust#readme) · [JadeView 官网](https://jade.run/) · [Rust API 参考](https://docs.rs/jadeview)

一个窗口即可启动。省略网址时，默认打开项目的 web/index.html。

```rust
fn main() -> jadeview::Result<()> {
    jadeview::Window::new("我的应用")
        .url("https://example.com")
        .size(960, 640)
        .run()
}
```

## 快速开始

需要 Windows、Rust 1.85 或更新版本、MSVC Build Tools 和 Windows SDK。运行应用还需要 WebView2 Runtime。

首次在 crates.io 发行后，可安装命令行工具：

```powershell
cargo install jadeview --locked --config 'build.rustflags = ["-C", "target-feature=+crt-static", "-C", "link-arg=/MANIFEST:EMBED"]'
cargo jadeview init my-app
cd my-app
cargo run
```

已有项目可添加依赖：

```toml
[dependencies]
jadeview = "0.1.0"
```

并在应用项目的 `.cargo/config.toml` 启用静态 MSVC CRT：

```toml
[target.'cfg(all(windows, target_env = "msvc"))']
rustflags = ["-C", "target-feature=+crt-static", "-C", "link-arg=/MANIFEST:EMBED"]
```

开发 SDK 本身：克隆本仓库并运行 `cargo test --locked`。SDK 不依赖 Playground。

## 应用 API

`JadeUIApp` 负责初始化和消息循环，`Window` 同时负责创建与窗口操作。

```rust
use jadeview::{JadeUIApp, Window};
use serde_json::json;

fn main() -> jadeview::Result<()> {
    let app = JadeUIApp::new("my-app")
        .frontend("dist")
        .devtools(true)
        .on_ipc("app", |view, payload| {
            view.emit("app.message", &json!({ "text": "Hello from Rust" }))?;
            Ok(json!({ "echo": payload }))
        })
        .initialize()?;

    Window::new("我的应用")
        .size(1000, 700)
        .theme(jadeview::Theme::System)
        .show()?;

    app.run()
}
```

初始化之后可以直接使用全局对象：

```rust
let window = Window::new("示例").size(780, 610).show()?;
let view = window.default_webview()?;

Menu::popup(&json!([
    { "id": "open", "label": "打开…", "accelerator": "Ctrl+O" },
    { "type": "separator" },
    { "id": "quit", "label": "退出", "danger": true }
]), window.id().unwrap())?;

Notification::show("标题", "正文")?;
Storage::set("app.yaml", "key", &json!("value"))?;
Clipboard::write_text("Hello")?;
let displays = System::displays()?;
```

`Window` 提供 `set_title`、`set_size`、`set_position`、`set_theme`、`set_backdrop`、`set_titlebar_components`、`set_titlebar_style`、`set_border_color`、`set_frame_style`、`set_resizable`、`set_always_on_top`、`set_content_protection`、`set_fullscreen`、`show`、`hide`、`close`、`focus`、`minimize`、`maximize`、`wait_ready`、`webviews`、`default_webview`、`add_webview`、`attach_webview` 和 `watch`。

`WebView` 提供 `navigate`、`reload`、`evaluate`、`go_back`、`go_forward`、`set_bounds`、`set_visible`、`focus`、`destroy`、`recreate`、`set_zoom`、`open_devtools`、`set_context_menu`、`emit`、`wait_ready` 和 `watch`。异步调用返回 `Request`，可调用 `.wait()` 等待结果。

`Menu`、`Notification`、`Storage`、`System`、`Clipboard` 和 `Tray` 与 Python SDK 一样是全局静态对象。菜单模板使用 JSON，字段与 Python 版一致：`id`、`label`、`type`、`children`、`checked`、`disabled`、`danger`、`accelerator`、`icon_path`、`icon_codepoint` 和 `role`。

`Context` 与 `WindowHandle` 保留为底层逃生通道；大多数应用只需要 `JadeUIApp`、`Window` 和上面的全局对象。

前端通过 JadeView Web SDK 的 `jade.invoke("app", data)` 调用 Rust，通过 `jade.on("app.message", callback)` 接收推送。宿主回调只接受当前应用创建的 WebView 及其配置的来源。请为需要 IPC 的窗口使用自己控制的页面。

## 静态库与修订号

默认自动下载并缓存官方发行包。测试本机自编译的库时，可在构建前用 `JADEVIEW_STATIC_LIB` 指定它的绝对路径，不需要把库拷贝进此仓库。

SDK 对应 [JadeView v3.3.2](https://github.com/JadeViewDocs/JadeView/releases/tag/v3.3.2) 和 ABI 0x00030004。Cargo 构建时根据目标架构自动下载官方静态 .lib，校验 GitHub 的 ZIP SHA-256 和包内 BUILD-INFO.json 的 .lib SHA-256，再链接进 EXE。发行时分发 EXE 和应用资源即可。系统仍须安装 WebView2 Runtime。

后续构建使用本机缓存，每 24 小时检查一次同一标签的新构建号。匹配的新版静态库会在下一次构建时进入 EXE。下载失败时优先使用已校验的缓存。cargo jadeview update 可以立即检查并重编当前项目，cargo jadeview doctor 会显示工具实际链接的 JadeView 版本。

当前官方静态包提供 Windows MSVC x64、x86 与 ARM64。开发机需要相应的 MSVC Build Tools 和 Windows SDK。

| 环境变量 | 用途 |
| --- | --- |
| JADEVIEW_STATIC_LIB | 指定本地的 JadeView 静态 LIB |
| JADEVIEW_BUILD | 固定修订号，例如 26L01 |
| JADEVIEW_OFFLINE=1 | 只使用指定的本地 LIB 或已有缓存 |
| JADEVIEW_CACHE_DIR | 指定独立缓存目录 |
| JADEVIEW_REFRESH=1 | 当前构建即时检查远端修订号 |
| JADEVIEW_GITHUB_TOKEN | 可选 GitHub API 令牌，只用于请求发行元数据 |

JadeView 静态库的分发条款以官方发行仓库为准。

## 维护者发行流程

1. 在 Windows MSVC 上执行 `cargo publish --dry-run --locked --target x86_64-pc-windows-msvc`。
2. 从维护者自己的 crates.io 账号完成首次发行：`cargo publish --locked --target x86_64-pc-windows-msvc`。首次发行需要账号授权。
3. 在 [jadeview 的管理页面](https://crates.io/crates/jadeview/settings)添加 [Trusted Publisher](https://crates.io/docs/trusted-publishing)：仓库所有者填 `JadeViewDocs`，仓库填 `jadeview-rust`，工作流填 `publish.yml`，Environment 填 `crates-io`。
4. 后续更新 Cargo.toml 和 Cargo.lock，推送与 SDK 版本一致的标签（例如 `v0.1.1`）。GitHub Actions 会检查标签、运行 Windows 测试，再使用短时凭据发包。不需要把 crates.io 长期令牌保存在 GitHub。
