#[path = "build/adapter.rs"]
mod adapter;
#[path = "build/artifact.rs"]
mod artifact;

use std::{env, fs, path::PathBuf};

const SYSTEM_LIBRARIES: &[&str] = &[
    "advapi32",
    "bcrypt",
    "comctl32",
    "coremessaging",
    "crypt32",
    "d2d1",
    "d3d11",
    "dcomp",
    "dwmapi",
    "dwrite",
    "gdi32",
    "gdiplus",
    "imm32",
    "msimg32",
    "ntdll",
    "ole32",
    "oleaut32",
    "opengl32",
    "shell32",
    "shlwapi",
    "uiautomationcore",
    "user32",
    "uxtheme",
    "winhttp",
    "winmm",
    "winspool",
    "ws2_32",
    "userenv",
    "kernel32",
    "version",
    "secur32",
    "iphlpapi",
    "ncrypt",
    "runtimeobject",
    "windowsapp",
    "wintrust",
    "propsys",
];

fn main() {
    if let Err(error) = run() {
        eprintln!("JadeView SDK: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=DOCS_RS");
    if env::var_os("DOCS_RS").is_some() {
        // docs.rs runs in a network sandbox and doesn't need to link the native library.
        println!("cargo:rustc-env=JADEVIEW_LINKED_RELEASE=");
        return Ok(());
    }

    for name in [
        "JADEVIEW_BUILD",
        "JADEVIEW_CACHE_DIR",
        "JADEVIEW_STATIC_LIB",
        "JADEVIEW_OFFLINE",
        "JADEVIEW_REFRESH",
        "JADEVIEW_GITHUB_TOKEN",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    for file in [
        "build.rs",
        "build/adapter.rs",
        "build/artifact.rs",
        "build/manifest.c",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let target = artifact::Target::parse(&env::var("TARGET")?)?;
    if !env::var("CARGO_CFG_TARGET_FEATURE")?
        .split(',')
        .any(|feature| feature == "crt-static")
    {
        return Err("the JadeView static library uses the static MSVC CRT. Set rustflags = [\"-C\", \"target-feature=+crt-static\"] in your workspace .cargo/config.toml for Windows MSVC".into());
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    if let Some(path) = env::var_os("JADEVIEW_STATIC_LIB") {
        println!("cargo:rerun-if-changed={}", PathBuf::from(path).display());
    } else if env::var_os("JADEVIEW_BUILD").is_none() && !artifact::flag("JADEVIEW_OFFLINE") {
        // Cargo has no clock-based invalidation. This deliberately rechecks the cache on
        // each build; the downloader contacts GitHub at most once per successful TTL.
        println!(
            "cargo:rerun-if-changed={}",
            out.join(".check-for-revision").display()
        );
    }
    let artifact = artifact::resolve(target)?;
    let receipt = out.join("jadeview-link.sha256");
    let library = out.join("JadeViewRust.lib");
    let adapter_id = format!("msvc-personality-v1:{}", artifact.sha256);
    if !library.is_file() || fs::read_to_string(&receipt).as_deref().ok() != Some(&adapter_id) {
        let mut bytes = fs::read(&artifact.path)?;
        adapter::isolate_personality(&mut bytes)?;
        artifact::atomic_write(&library, &bytes)?;
        artifact::atomic_write(&receipt, adapter_id.as_bytes())?;
    }
    println!(
        "cargo:rustc-env=JADEVIEW_LINKED_RELEASE={}",
        artifact.version.as_deref().unwrap_or("")
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    cc::Build::new()
        .file("build/manifest.c")
        .static_crt(true)
        .compile("jadeview_manifest");
    println!("cargo:rustc-link-lib=static:-bundle=JadeViewRust");
    for lib in SYSTEM_LIBRARIES {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
    Ok(())
}
