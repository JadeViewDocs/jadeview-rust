use jadeview::{Error, Result, Runtime};
use std::{
    env,
    ffi::OsString,
    fs,
    io::Write,
    path::Path,
    process::{Command, ExitCode},
};

const CRT_CONFIG: &str = "[target.'cfg(all(windows, target_env = \"msvc\"))']\nrustflags = [\"-C\", \"target-feature=+crt-static\", \"-C\", \"link-arg=/MANIFEST:EMBED\"]\n";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("jadeview: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|arg| arg == "jadeview") {
        args.next();
    }
    let command = args.next().unwrap_or_else(|| OsString::from("--help"));
    match command.to_str() {
        Some("doctor") => {
            if args.next().is_some() {
                return Err(Error::message("Use cargo jadeview doctor"));
            }
            println!(
                "JadeView {} | static MSVC library",
                Runtime::linked()?.version()
            );
        }
        Some("update") => {
            let status = cargo()
                .arg("build")
                .args(args)
                .env("JADEVIEW_REFRESH", "1")
                .status()?;
            if !status.success() {
                return Err(Error::message(
                    "Cargo could not update and build the current JadeView application",
                ));
            }
        }
        Some("init") => {
            let path = args
                .next()
                .ok_or_else(|| Error::message("Use cargo jadeview init <directory>"))?;
            if args.next().is_some() {
                return Err(Error::message("Use cargo jadeview init <directory>"));
            }
            init(Path::new(&path))?;
        }
        Some("help" | "-h" | "--help") => {
            println!(
                "cargo jadeview init <directory>\ncargo jadeview doctor\ncargo jadeview update [cargo build arguments]"
            );
        }
        _ => return Err(Error::message("Unknown command. Run cargo jadeview --help")),
    }
    Ok(())
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")))
}

fn init(path: &Path) -> Result<()> {
    if path.exists() {
        return Err(Error::message(format!("{} already exists", path.display())));
    }
    let status = cargo()
        .args(["new", "--bin", "--vcs", "none"])
        .arg(path)
        .status()?;
    if !status.success() {
        return Err(Error::message("cargo new failed"));
    }

    let version = env!("CARGO_PKG_VERSION");
    let dependency = format!("jadeview = \"{version}\"");
    writeln!(
        fs::File::options()
            .append(true)
            .open(path.join("Cargo.toml"))?,
        "{dependency}"
    )?;
    fs::create_dir(path.join(".cargo"))?;
    fs::write(path.join(".cargo/config.toml"), CRT_CONFIG)?;
    fs::write(
        path.join("src/main.rs"),
        "fn main() -> jadeview::Result<()> {\n    jadeview::Window::new(\"JadeView\").size(960, 640).run()\n}\n",
    )?;
    fs::create_dir(path.join("web"))?;
    fs::write(
        path.join("web/index.html"),
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>JadeView</title></head>\n<body><h1>Hello JadeView</h1></body></html>\n",
    )?;
    println!("Created {}. Open it and run cargo run.", path.display());
    Ok(())
}
