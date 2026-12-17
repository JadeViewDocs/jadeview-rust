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

如需命令行工具，可从 crates.io 安装：

```powershell
cargo install jadeview --locked --config 'build.rustflags = ["-C", "target-feature=+crt-static", "-C", "link-arg=/MANIFEST:EMBED"]'
cargo jadeview init my-app
cd my-app
cargo run
```

已有项目可添加依赖：

```toml
[dependencies]
jadeview = "0.2"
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

`app.context()?` 可取得当前应用的 `Context`，用于先创建视图再挂载等操作；单窗口应用可直接使用 `Window`。

前端通过 JadeView Web SDK 的 `jade.invoke("app", data)` 调用 Rust，通过 `jade.on("app.message", callback)` 接收推送。宿主回调只接受当前应用创建的 WebView 及其配置的来源。请为需要 IPC 的窗口使用自己控制的页面。

## 在窗口里放两个视图

常用的一步写法是 `window.add_webview(url, &settings, bounds)`。
如果要先拿到视图再决定何时挂载，用 `Context::create_webview` 返回
的原始句柄（也可以克隆它），然后调用 `window.attach_webview(&view, bounds)`。
布局参数 `None` 用默认布局；显式布局为 `[x, y, width, height]`。

```rust
use jadeview::{Error, JadeUIApp, WebViewSettings, Window};
use std::time::Duration;

fn main() -> jadeview::Result<()> {
    let app = JadeUIApp::new("view-layout").initialize()?;
    let context = app.context()?;
    let window = Window::new("双视图").with_webview(false).show()?;
    let timeout = Duration::from_secs(10);
    if !window.wait_ready(timeout)?.is_ready() {
        return Err(Error::message("窗口创建失败"));
    }

    let settings = WebViewSettings::default();
    let left = window.add_webview(
        "about:blank", &settings, Some(["0", "0", "50%", "100%"]),
    )?;
    if !left.wait_ready(timeout)?.is_ready() {
        return Err(Error::message("左侧视图创建失败"));
    }
    window.set_default_webview(&left)?;

    let right = context.create_webview("about:blank", &settings)?;
    window.attach_webview(&right, Some(["50%", "0", "50%", "100%"]))?
        .wait()?;
    println!("{:?}", right.bounds()?.physical);
    app.run()
}
```

运行 `cargo run --example webview_layout` 可查看完整示例。
挂载成功后仍然使用同一个视图句柄；关窗时其已挂载视图由运行时销毁。
不再使用尚未挂载的视图时，可调用 `view.destroy()`。挂载失败先查视图状态，
仍是未挂载的已配置视图才重试，已失败或销毁则重新创建。只在应用代码或后台
线程等待请求，不要阻塞原生界面回调；挂载成功不等于网页已加载完。

**从 0.1.x 迁移：**旧的 `attach_webview(url, &settings, bounds)` 改用
`add_webview(url, &settings, bounds)`；若需要设为默认视图，等视图就绪后调用
`set_default_webview(&view)`。如果直接使用 `WindowHandle`，原来的布局数组传作
`Some([...])`。纯窗口不再要求配置前端目录，也不会因此放开外部页面的 IPC。

用 `window.bounds()` 查询窗口的物理像素坐标和大小，使用
`is_visible()`、`is_focused()`、`is_minimized()`、
`is_maximized()`、`is_fullscreen()` 和 `effective_theme()`
查询状态；`view.bounds()` 会同时返回布局表达式、逻辑坐标和物理坐标。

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
