use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const RELEASE_TAG: &str = "v3.3.2";
const REPO: &str = "JadeViewDocs/JadeView";
const CHECK_INTERVAL: u64 = 24 * 60 * 60;
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_LIBRARY_BYTES: u64 = 128 * 1024 * 1024;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct Target {
    rust: String,
    platform: &'static str,
    entry: &'static str,
}

impl Target {
    pub fn parse(rust_target: &str) -> Result<Self> {
        let (platform, entry) = match rust_target {
            "x86_64-pc-windows-msvc" => ("win_x64", "JadeView_x64.lib"),
            "i686-pc-windows-msvc" => ("win_x86", "JadeView_x86.lib"),
            "aarch64-pc-windows-msvc" => ("win_arm64", "JadeView_arm64.lib"),
            _ => return Err(format!("the official JadeView {RELEASE_TAG} static libraries are for Windows MSVC x64, x86 and ARM64, not {rust_target}").into()),
        };
        Ok(Self {
            rust: rust_target.into(),
            platform,
            entry,
        })
    }
}

pub struct Artifact {
    pub path: PathBuf,
    pub version: Option<String>,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Manifest {
    full_version: String,
    target: String,
    static_library: bool,
    windows_crt: String,
    files: std::collections::HashMap<String, FileInfo>,
}

#[derive(Deserialize)]
struct FileInfo {
    bytes: u64,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    build: String,
    archive_sha256: String,
    library_sha256: String,
    checked_at: u64,
}

pub fn flag(var: &str) -> bool {
    env::var(var).is_ok_and(|value| value == "1")
}

pub fn resolve(target: Target) -> Result<Artifact> {
    if let Some(path) = env::var_os("JADEVIEW_STATIC_LIB") {
        let path = PathBuf::from(path).canonicalize()?;
        return Ok(Artifact {
            sha256: file_digest(&path)?,
            path,
            version: None,
        });
    }
    let pin = env::var("JADEVIEW_BUILD").ok();
    if pin
        .as_deref()
        .is_some_and(|build| build_key(build).is_none())
    {
        return Err("JADEVIEW_BUILD must be a revision such as 26L01".into());
    }
    let base = if let Some(path) = env::var_os("JADEVIEW_CACHE_DIR") {
        PathBuf::from(path)
    } else {
        dirs::cache_dir()
            .ok_or("Set JADEVIEW_CACHE_DIR to choose the static library cache")?
            .join("JadeView")
            .join("rust-sdk")
    };
    let folder = base.join("static").join(RELEASE_TAG).join(target.platform);
    fs::create_dir_all(&folder)?;
    let folder = folder.canonicalize()?;
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join("lock"))?;
    fs2::FileExt::lock_exclusive(&lock)?;
    let record = folder.join(format!("{}.json", pin.as_deref().unwrap_or("latest")));
    let current = read_cache(&record, &folder, &target, pin.as_deref()).or_else(|| {
        pin.as_deref()
            .and_then(|pin| read_cache(&folder.join("latest.json"), &folder, &target, Some(pin)))
    });
    if let Some((entry, _)) = &current {
        let pinned_record = folder.join(format!("{}.json", entry.build));
        if !pinned_record.is_file() {
            atomic_write(&pinned_record, &serde_json::to_vec(entry)?)?;
        }
    }
    if flag("JADEVIEW_OFFLINE") {
        return current.map(|(_, artifact)| artifact)
            .ok_or_else(|| "No verified JadeView static library in the offline cache. Build once online or set JADEVIEW_STATIC_LIB.".into());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let force = flag("JADEVIEW_REFRESH");
    if !force {
        if let Some((entry, _)) = &current {
            if pin.is_some() || now.saturating_sub(entry.checked_at) < CHECK_INTERVAL {
                return Ok(current.unwrap().1);
            }
        }
    }
    let updated = update_cache(
        &record,
        &folder,
        &target,
        pin.as_deref(),
        now,
        current.as_ref(),
    );
    match (updated, current, force) {
        (Err(error), Some((_, artifact)), false) => {
            println!(
                "cargo:warning=JadeView update failed; using cached {}: {error}",
                artifact.version.as_deref().unwrap_or(RELEASE_TAG)
            );
            Ok(artifact)
        }
        (result, _, _) => result,
    }
}

fn read_cache(
    record: &Path,
    folder: &Path,
    target: &Target,
    pin: Option<&str>,
) -> Option<(CacheEntry, Artifact)> {
    let entry: CacheEntry = serde_json::from_reader(fs::File::open(record).ok()?).ok()?;
    build_key(&entry.build)?;
    if pin.is_some_and(|pin| pin != entry.build)
        || !valid_digest(&entry.archive_sha256)
        || !valid_digest(&entry.library_sha256)
    {
        return None;
    }
    let path = library_path(folder, target, &entry.build, &entry.archive_sha256);
    if !file_digest(&path)
        .ok()?
        .eq_ignore_ascii_case(&entry.library_sha256)
    {
        return None;
    }
    let artifact = Artifact {
        path,
        version: Some(full_version(&entry.build)),
        sha256: entry.library_sha256.clone(),
    };
    Some((entry, artifact))
}

fn update_cache(
    record: &Path,
    folder: &Path,
    target: &Target,
    pin: Option<&str>,
    now: u64,
    current: Option<&(CacheEntry, Artifact)>,
) -> Result<Artifact> {
    let agent = ureq::AgentBuilder::new()
        .user_agent(concat!("jadeview-rust-sdk/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Duration::from_secs(6))
        .timeout(Duration::from_secs(40))
        .build();
    let endpoint = format!("https://api.github.com/repos/{REPO}/releases/tags/{RELEASE_TAG}");
    let mut request = agent
        .get(&endpoint)
        .set("Accept", "application/vnd.github+json");
    if let Ok(token) = env::var("JADEVIEW_GITHUB_TOKEN") {
        if !token.is_empty() {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
    }
    let release: Release = request.call().map_err(network)?.into_json()?;
    if release.tag_name != RELEASE_TAG || release.draft || release.prerelease {
        return Err("Expected the public JadeView stable release".into());
    }
    let (asset, build) = select_asset(&release.assets, target, pin)
        .ok_or_else(|| format!("No {} package for {RELEASE_TAG}", target.platform))?;
    let archive_sha256 = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .filter(|hash| valid_digest(hash))
        .ok_or("GitHub did not provide a release archive SHA-256")?;
    let version = full_version(build);
    if let Some((entry, artifact)) = current {
        if entry.build == build && entry.archive_sha256.eq_ignore_ascii_case(archive_sha256) {
            let entry = CacheEntry {
                build: entry.build.clone(),
                archive_sha256: entry.archive_sha256.clone(),
                library_sha256: entry.library_sha256.clone(),
                checked_at: now,
            };
            atomic_write(record, &serde_json::to_vec(&entry)?)?;
            return Ok(Artifact {
                path: artifact.path.clone(),
                version: artifact.version.clone(),
                sha256: artifact.sha256.clone(),
            });
        }
    }

    if asset.size == 0 || asset.size > MAX_ARCHIVE_BYTES {
        return Err("The JadeView release archive has an invalid size".into());
    }
    let url = format!(
        "https://github.com/{REPO}/releases/download/{RELEASE_TAG}/{}",
        asset.name
    );
    let mut download = tempfile::tempfile_in(folder)?;
    let received = io::copy(
        &mut agent
            .get(&url)
            .call()
            .map_err(network)?
            .into_reader()
            .take(asset.size + 1),
        &mut download,
    )?;
    if received != asset.size {
        return Err("The downloaded JadeView archive has an unexpected size".into());
    }
    download.seek(SeekFrom::Start(0))?;
    if !digest(&mut download)?.eq_ignore_ascii_case(archive_sha256) {
        return Err("The JadeView archive SHA-256 does not match GitHub".into());
    }
    download.seek(SeekFrom::Start(0))?;
    let mut zip = zip::ZipArchive::new(download)?;
    let manifest: Manifest =
        serde_json::from_reader(zip.by_name("BUILD-INFO.json")?.take(256 * 1024))?;
    if manifest.full_version != version
        || manifest.target != target.rust
        || !manifest.static_library
        || manifest.windows_crt != "static"
    {
        return Err(
            "The package manifest does not describe the requested static JadeView build".into(),
        );
    }
    let metadata = manifest
        .files
        .get(target.entry)
        .filter(|file| {
            file.bytes > 0 && file.bytes <= MAX_LIBRARY_BYTES && valid_digest(&file.sha256)
        })
        .ok_or("The package manifest is missing the static JadeView library")?;
    let path = library_path(folder, target, build, archive_sha256);
    let parent = path.parent().expect("library has a cache directory");
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    let unpacked = zip.by_name(target.entry)?;
    if unpacked.size() != metadata.bytes
        || io::copy(&mut unpacked.take(metadata.bytes + 1), &mut file)? != metadata.bytes
        || !file_digest(file.path())?.eq_ignore_ascii_case(&metadata.sha256)
    {
        return Err("The static library does not match BUILD-INFO.json".into());
    }
    file.as_file().sync_all()?;
    if !file_digest(&path).is_ok_and(|hash| hash.eq_ignore_ascii_case(&metadata.sha256)) {
        file.persist(&path).map_err(|error| error.error)?;
    }
    let entry = CacheEntry {
        build: build.into(),
        archive_sha256: archive_sha256.into(),
        library_sha256: metadata.sha256.clone(),
        checked_at: now,
    };
    let record_data = serde_json::to_vec(&entry)?;
    let pinned_record = folder.join(format!("{build}.json"));
    atomic_write(&pinned_record, &record_data)?;
    if pinned_record != record {
        atomic_write(record, &record_data)?;
    }
    Ok(Artifact {
        path,
        version: Some(version),
        sha256: metadata.sha256.clone(),
    })
}

fn select_asset<'a>(
    assets: &'a [Asset],
    target: &Target,
    pin: Option<&str>,
) -> Option<(&'a Asset, &'a str)> {
    let prefix = format!("JadeView_{}_{}.", target.platform, RELEASE_TAG);
    assets
        .iter()
        .filter_map(|asset| {
            let build = asset.name.strip_prefix(&prefix)?.strip_suffix(".zip")?;
            let revision = build_key(build)?;
            if pin.is_some_and(|pin| pin != build) {
                return None;
            }
            Some((revision, asset, build))
        })
        .max_by_key(|(revision, _, _)| *revision)
        .map(|(_, asset, build)| (asset, build))
}

fn build_key(build: &str) -> Option<(u8, u8, u32)> {
    let bytes = build.as_bytes();
    if !(5..=10).contains(&bytes.len())
        || !bytes[..2].iter().all(u8::is_ascii_digit)
        || !(b'A'..=b'L').contains(&bytes[2])
        || !bytes[3..].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    Some((build[..2].parse().ok()?, bytes[2], build[3..].parse().ok()?))
}

fn full_version(build: &str) -> String {
    format!("{}.{build}", &RELEASE_TAG[1..])
}

fn library_path(folder: &Path, target: &Target, build: &str, digest: &str) -> PathBuf {
    folder
        .join(format!("{build}-{}", &digest[..16]))
        .join(target.entry)
}

pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let folder = path.parent().expect("output has a parent");
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn valid_digest(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn file_digest(path: &Path) -> io::Result<String> {
    digest(&mut fs::File::open(path)?)
}

fn digest(reader: &mut impl Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    io::copy(reader, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn network(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(code, _) => {
            format!("GitHub returned HTTP {code} for JadeView {RELEASE_TAG}")
        }
        ureq::Error::Transport(error) => format!("JadeView download failed: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_latest_numeric_revision_within_the_supported_tag_and_architecture() {
        let target = Target::parse("x86_64-pc-windows-msvc").unwrap();
        let assets: Vec<_> = [
            "JadeView_win_x64_v3.3.2.26L02.zip",
            "JadeView_win_x64_v3.3.2.26L101.zip",
            "JadeView_win_x64_v3.3.2.26L99.zip",
            "JadeView_win_arm64_v3.3.2.27A99.zip",
            "JadeView_win_x64_v3.3.1.27A99.zip",
            "JadeView_win_x64_v3.3.2.27A99-beta.zip",
        ]
        .into_iter()
        .map(|name| Asset {
            name: name.into(),
            digest: None,
            size: 1,
        })
        .collect();
        assert_eq!(select_asset(&assets, &target, None).unwrap().1, "26L101");
        assert_eq!(
            select_asset(&assets, &target, Some("26L02")).unwrap().1,
            "26L02"
        );
        assert!(select_asset(&assets, &target, Some("27A99")).is_none());
    }
}
