use crate::db::{AppSettings, BinaryStateRow, Database};
use crate::error::{DlyError, DlyResult};
use crate::paths::managed_bin_dir;
use chrono::{DateTime, Duration, Utc};
use futures_util::{future::join_all, StreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};
use tokio::io::AsyncWriteExt;

pub fn build_http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("DLy/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(StdDuration::from_secs(20))
        .read_timeout(StdDuration::from_secs(90))
        .build()
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Returns the target filename for an independently updated `yt-dlp` binary inside app-local data.
pub fn managed_ytdlp_filename() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

pub fn managed_ytdlp_path(app_data_dir: PathBuf) -> PathBuf {
    app_data_dir.join("bin").join(managed_ytdlp_filename())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ManagedTool {
    YtDlp,
    GalleryDl,
    Ffmpeg,
    Deno,
}

impl ManagedTool {
    pub fn all() -> [ManagedTool; 4] {
        [
            ManagedTool::YtDlp,
            ManagedTool::GalleryDl,
            ManagedTool::Ffmpeg,
            ManagedTool::Deno,
        ]
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::GalleryDl => "gallery-dl",
            Self::Ffmpeg => "ffmpeg",
            Self::Deno => "deno",
        }
    }

    pub fn parse(raw: &str) -> DlyResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "yt-dlp" | "ytdlp" => Ok(Self::YtDlp),
            "gallery-dl" | "gallerydl" => Ok(Self::GalleryDl),
            "ffmpeg" => Ok(Self::Ffmpeg),
            "deno" => Ok(Self::Deno),
            other => Err(DlyError::InvalidInput(format!(
                "unknown managed tool: {other}"
            ))),
        }
    }

    pub fn executable_name(&self) -> &'static str {
        if cfg!(windows) {
            match self {
                Self::YtDlp => "yt-dlp.exe",
                Self::GalleryDl => "gallery-dl.exe",
                Self::Ffmpeg => "ffmpeg.exe",
                Self::Deno => "deno.exe",
            }
        } else {
            match self {
                Self::YtDlp => "yt-dlp",
                Self::GalleryDl => "gallery-dl",
                Self::Ffmpeg => "ffmpeg",
                Self::Deno => "deno",
            }
        }
    }

    pub fn required_for(&self) -> &'static str {
        match self {
            Self::YtDlp => "Video, audio & HLS/DASH stream extraction",
            Self::GalleryDl => "Image hosts, galleries & multi-image carousels",
            Self::Ffmpeg => "Muxing streams, thumbnails & GIF/media conversion",
            Self::Deno => "JavaScript runtime for yt-dlp site challenges",
        }
    }
}

pub fn ffprobe_executable_name() -> &'static str {
    if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BinarySource {
    Custom,
    Managed,
    SystemPath,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedBinary {
    pub tool: ManagedTool,
    pub source: BinarySource,
    pub path: Option<PathBuf>,
    pub satisfies_via: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryStatus {
    pub tool: ManagedTool,
    pub id: String,
    pub source: BinarySource,
    pub path: Option<String>,
    pub version: Option<String>,
    pub satisfies_via: Option<String>,
    pub installed_sha256: Option<String>,
    pub latest_version: Option<String>,
    pub latest_sha256: Option<String>,
    pub update_available: bool,
    pub last_checked_at: Option<String>,
    pub required_for: String,
    pub skip_install_reason: Option<String>,
}

fn common_binary_dirs() -> Vec<PathBuf> {
    let mut dirs_list = Vec::new();
    #[cfg(unix)]
    {
        if let Some(home) = dirs::home_dir() {
            dirs_list.push(home.join(".local/bin"));
            dirs_list.push(home.join(".deno/bin"));
            dirs_list.push(home.join(".cargo/bin"));
        }
        dirs_list.push(PathBuf::from("/usr/local/bin"));
    }
    #[cfg(windows)]
    {
        if let Some(local_app) = dirs::data_local_dir() {
            dirs_list.push(local_app.join("Microsoft\\WinGet\\Links"));
        }
        if let Some(home) = dirs::home_dir() {
            dirs_list.push(home.join("scoop\\shims"));
            dirs_list.push(home.join(".deno\\bin"));
        }
        dirs_list.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin"));
    }
    dirs_list
}

fn find_in_path_or_common(exe_name: &str) -> Option<PathBuf> {
    if let Ok(path_hit) = which::which(exe_name) {
        return Some(path_hit);
    }
    for dir in common_binary_dirs() {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Resolves an engine binary deterministically:
/// 1) Custom user-configured path -> 2) Managed app-local `bin/` -> 3) System `PATH` / common install dirs (or `node` for `Deno`).
pub fn resolve_binary(
    tool: ManagedTool,
    custom_path: Option<&str>,
    bin_dir: &Path,
) -> ResolvedBinary {
    if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        let candidate = PathBuf::from(custom);
        if candidate.is_file() {
            return ResolvedBinary {
                tool,
                source: BinarySource::Custom,
                path: Some(candidate),
                satisfies_via: None,
            };
        }
    }

    let managed = bin_dir.join(tool.executable_name());
    if managed.is_file() {
        return ResolvedBinary {
            tool,
            source: BinarySource::Managed,
            path: Some(managed),
            satisfies_via: None,
        };
    }

    if let Some(path_hit) = find_in_path_or_common(tool.executable_name()) {
        return ResolvedBinary {
            tool,
            source: BinarySource::SystemPath,
            path: Some(path_hit),
            satisfies_via: None,
        };
    }

    if tool == ManagedTool::Deno {
        let node_name = if cfg!(windows) { "node.exe" } else { "node" };
        if let Some(node_hit) = find_in_path_or_common(node_name) {
            return ResolvedBinary {
                tool,
                source: BinarySource::SystemPath,
                path: Some(node_hit),
                satisfies_via: Some(String::from("node")),
            };
        }
    }

    ResolvedBinary {
        tool,
        source: BinarySource::Missing,
        path: None,
        satisfies_via: None,
    }
}

pub fn resolve_ffprobe(custom_ffmpeg: Option<&str>, bin_dir: &Path) -> Option<PathBuf> {
    if let Some(custom) = custom_ffmpeg.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(parent) = Path::new(custom).parent() {
            let sibling = parent.join(ffprobe_executable_name());
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let managed = bin_dir.join(ffprobe_executable_name());
    if managed.is_file() {
        return Some(managed);
    }
    find_in_path_or_common(ffprobe_executable_name())
}

pub fn custom_path_for_tool(settings: &AppSettings, tool: ManagedTool) -> Option<&str> {
    match tool {
        ManagedTool::YtDlp => settings.custom_ytdlp_path.as_deref(),
        ManagedTool::GalleryDl => settings.custom_gallery_dl_path.as_deref(),
        ManagedTool::Ffmpeg => settings.custom_ffmpeg_path.as_deref(),
        ManagedTool::Deno => settings.custom_deno_path.as_deref(),
    }
}

#[derive(Default)]
pub struct BinaryUsageTracker {
    counts: Mutex<HashMap<ManagedTool, usize>>,
}

impl BinaryUsageTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn acquire(&self, tool: ManagedTool) -> BinaryUseGuard<'_> {
        let mut counts = self.counts.lock().expect("binary usage mutex poisoned");
        *counts.entry(tool).or_insert(0) += 1;
        BinaryUseGuard {
            tracker: self,
            tool,
        }
    }

    pub fn is_busy(&self, tool: ManagedTool) -> bool {
        let counts = self.counts.lock().expect("binary usage mutex poisoned");
        counts.get(&tool).copied().unwrap_or(0) > 0
    }
}

pub struct BinaryUseGuard<'a> {
    tracker: &'a BinaryUsageTracker,
    tool: ManagedTool,
}

impl Drop for BinaryUseGuard<'_> {
    fn drop(&mut self) {
        let mut counts = self
            .tracker
            .counts
            .lock()
            .expect("binary usage mutex poisoned");
        if let Some(count) = counts.get_mut(&self.tool) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.tool);
            }
        }
    }
}

#[derive(Default)]
pub struct BinaryInstallLocks {
    locks: Mutex<HashMap<ManagedTool, Arc<tokio::sync::Mutex<()>>>>,
}

impl BinaryInstallLocks {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lock_for(&self, tool: ManagedTool) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.locks.lock().expect("binary install locks poisoned");
        Arc::clone(
            map.entry(tool)
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryProgressEvent {
    pub tool: String,
    pub stage: String,
    pub percent: f64,
    pub bytes_downloaded: u64,
    pub bytes_total: Option<u64>,
    pub speed: Option<String>,
    pub error: Option<String>,
}

pub type BinaryProgressEmitter = Arc<dyn Fn(BinaryProgressEvent) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapReport {
    pub statuses: Vec<BinaryStatus>,
    pub failures: HashMap<String, String>,
}

fn emit_binary_progress(emitter: Option<&BinaryProgressEmitter>, event: BinaryProgressEvent) {
    if let Some(cb) = emitter {
        (cb)(event);
    }
}

pub fn decode_manifest_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let rest = &bytes[2..];
        let u16s: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        return String::from_utf16_lossy(&u16s)
            .trim_start_matches('\u{FEFF}')
            .to_string();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let rest = &bytes[2..];
        let u16s: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        return String::from_utf16_lossy(&u16s)
            .trim_start_matches('\u{FEFF}')
            .to_string();
    }
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(slice)
        .trim_start_matches('\u{FEFF}')
        .to_string()
}

pub fn is_valid_sha256_hex(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_sha256_manifest(manifest: &str, asset_name: &str) -> Option<String> {
    let manifest = manifest.trim_start_matches('\u{FEFF}');
    let target_base = Path::new(asset_name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(asset_name);

    let non_empty_lines: Vec<&str> = manifest
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();

    if non_empty_lines.len() == 1 && is_valid_sha256_hex(non_empty_lines[0]) {
        return Some(non_empty_lines[0].to_ascii_lowercase());
    }

    let mut ps_hash: Option<String> = None;
    let mut ps_hash_count = 0usize;
    let mut ps_path_matches = false;

    for line in &non_empty_lines {
        if let Some((key, val)) = line.split_once(':') {
            let k = key.trim().to_ascii_lowercase();
            let v = val.trim();
            if k == "hash" && is_valid_sha256_hex(v) {
                ps_hash = Some(v.to_ascii_lowercase());
                ps_hash_count += 1;
            } else if k == "path" {
                let normalized = v.replace('\\', "/");
                let entry_base = Path::new(normalized.as_str())
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                if v.ends_with(asset_name) || entry_base == target_base {
                    ps_path_matches = true;
                }
            }
            continue;
        }

        // BSD format: SHA256 (filename) = <64-hex>
        if let Some((lhs, rhs)) = line.split_once('=') {
            let hash = rhs.trim();
            if is_valid_sha256_hex(hash) {
                if let (Some(open), Some(close)) = (lhs.find('('), lhs.rfind(')')) {
                    let fname = lhs[open + 1..close].trim();
                    let entry_base = Path::new(fname)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(fname);
                    if fname == asset_name || entry_base == target_base {
                        return Some(hash.to_ascii_lowercase());
                    }
                }
            }
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if !is_valid_sha256_hex(hash) {
            continue;
        }
        let Some(rest) = parts.next() else {
            continue;
        };
        let cleaned_name = rest.trim_start_matches('*').trim_start_matches("./");
        let entry_base = Path::new(cleaned_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(cleaned_name);
        if cleaned_name == asset_name || entry_base == target_base {
            return Some(hash.to_ascii_lowercase());
        }
    }

    if let Some(hash) = ps_hash {
        if ps_path_matches || ps_hash_count == 1 {
            return Some(hash);
        }
    }

    None
}

pub fn extract_github_digest(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex = raw.strip_prefix("sha256:")?;
    if is_valid_sha256_hex(hex) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn rename_with_retry(src: &Path, dst: &Path) -> io::Result<()> {
    let backoffs_ms = [150u64, 300, 600, 1000];
    let mut attempt = 0usize;
    loop {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let retryable = err.kind() == io::ErrorKind::PermissionDenied
                    || matches!(err.raw_os_error(), Some(5 | 32));
                if !retryable || attempt >= backoffs_ms.len() {
                    return Err(err);
                }
                std::thread::sleep(StdDuration::from_millis(backoffs_ms[attempt]));
                attempt += 1;
            }
        }
    }
}

pub fn atomic_swap_with_rollback(staged: &Path, target: &Path) -> DlyResult<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(staged)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(staged, perms)?;
    }

    let backup = target.with_extension("dly-bak");
    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }

    let had_existing = target.exists();
    if had_existing {
        rename_with_retry(target, &backup)?;
    }

    match rename_with_retry(staged, target) {
        Ok(()) => {
            if had_existing {
                let _ = fs::remove_file(&backup);
            }
            Ok(())
        }
        Err(err) => {
            if had_existing && backup.exists() {
                let _ = rename_with_retry(&backup, target);
            }
            Err(DlyError::Io(err))
        }
    }
}

pub async fn download_and_verify_to_file(
    client: &reqwest::Client,
    url: &str,
    tool_name: &str,
    asset_name: &str,
    expected_sha256: &str,
    dest: &Path,
) -> DlyResult<String> {
    download_and_verify_to_file_with_progress(
        client,
        url,
        tool_name,
        asset_name,
        expected_sha256,
        dest,
        None,
    )
    .await
}

pub async fn download_and_verify_to_file_with_progress(
    client: &reqwest::Client,
    url: &str,
    tool_name: &str,
    asset_name: &str,
    expected_sha256: &str,
    dest: &Path,
    emitter: Option<&BinaryProgressEmitter>,
) -> DlyResult<String> {
    if !is_valid_sha256_hex(expected_sha256) {
        return Err(DlyError::ChecksumMissing {
            tool: tool_name.to_string(),
            asset: asset_name.to_string(),
        });
    }
    let expected = expected_sha256.trim().to_ascii_lowercase();

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let res = client.get(url).send().await?.error_for_status()?;
    let total_bytes = res.content_length().filter(|&n| n > 0);
    let mut stream = res.bytes_stream();
    let mut file = tokio::fs::File::create(dest).await?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now() - StdDuration::from_millis(200);

    emit_binary_progress(
        emitter,
        BinaryProgressEvent {
            tool: tool_name.to_string(),
            stage: String::from("downloading"),
            percent: 0.0,
            bytes_downloaded: 0,
            bytes_total: total_bytes,
            speed: None,
            error: None,
        },
    );

    while let Some(chunk_res) = stream.next().await {
        match chunk_res {
            Ok(chunk) => {
                hasher.update(&chunk);
                if let Err(err) = file.write_all(&chunk).await {
                    drop(file);
                    let _ = tokio::fs::remove_file(dest).await;
                    return Err(DlyError::Io(err));
                }
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                if last_emit.elapsed() >= StdDuration::from_millis(100) {
                    last_emit = Instant::now();
                    let elapsed = started.elapsed().as_secs_f64().max(0.001);
                    let bps = downloaded as f64 / elapsed;
                    let percent = total_bytes
                        .map_or(0.0, |t| ((downloaded as f64 / t as f64) * 100.0).min(100.0));
                    emit_binary_progress(
                        emitter,
                        BinaryProgressEvent {
                            tool: tool_name.to_string(),
                            stage: String::from("downloading"),
                            percent,
                            bytes_downloaded: downloaded,
                            bytes_total: total_bytes,
                            speed: Some(crate::engine::format_speed(bps)),
                            error: None,
                        },
                    );
                }
            }
            Err(err) => {
                drop(file);
                let _ = tokio::fs::remove_file(dest).await;
                return Err(DlyError::Http(err));
            }
        }
    }

    if let Err(err) = file.flush().await {
        drop(file);
        let _ = tokio::fs::remove_file(dest).await;
        return Err(DlyError::Io(err));
    }
    drop(file);

    emit_binary_progress(
        emitter,
        BinaryProgressEvent {
            tool: tool_name.to_string(),
            stage: String::from("verifying"),
            percent: 100.0,
            bytes_downloaded: downloaded,
            bytes_total: total_bytes.or(Some(downloaded)),
            speed: None,
            error: None,
        },
    );

    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        let _ = tokio::fs::remove_file(dest).await;
        return Err(DlyError::ChecksumMismatch {
            tool: tool_name.to_string(),
            asset: asset_name.to_string(),
            expected,
            actual,
        });
    }

    Ok(actual)
}

/// Extracts exact wanted basenames from a `.zip` archive without honoring any archive path traversal.
pub fn extract_from_zip(
    archive_path: &Path,
    wanted_basenames: &[&str],
    out_dir: &Path,
) -> DlyResult<Vec<(String, PathBuf)>> {
    extract_from_zip_matching(archive_path, wanted_basenames, false, out_dir)
}

pub fn extract_from_zip_matching(
    archive_path: &Path,
    wanted_basenames: &[&str],
    include_dlls: bool,
    out_dir: &Path,
) -> DlyResult<Vec<(String, PathBuf)>> {
    fs::create_dir_all(out_dir)?;
    let file = File::open(archive_path)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| DlyError::Archive(format!("zip open: {e}")))?;

    let mut extracted = Vec::new();
    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| DlyError::Archive(format!("zip entry {idx}: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let Some(basename) = Path::new(entry.name())
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };

        let is_dll = include_dlls && basename.to_ascii_lowercase().ends_with(".dll");
        if is_dll || wanted_basenames.iter().any(|w| *w == basename) {
            let dest = out_dir.join(&basename);
            let mut out = File::create(&dest)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            extracted.push((basename, dest));
        }
    }

    if extracted.is_empty() {
        return Err(DlyError::Archive(format!(
            "none of expected entries ({}) found in zip",
            wanted_basenames.join(", ")
        )));
    }
    Ok(extracted)
}

#[cfg(unix)]
pub fn extract_from_tar_xz(
    archive_path: &Path,
    wanted_basenames: &[&str],
    out_dir: &Path,
) -> DlyResult<Vec<(String, PathBuf)>> {
    fs::create_dir_all(out_dir)?;
    let file = File::open(archive_path)?;
    let decompressor = xz2::read::XzDecoder::new(file);
    let mut archive = tar::Archive::new(decompressor);

    let mut extracted = Vec::new();
    let entries = archive
        .entries()
        .map_err(|e| DlyError::Archive(format!("tar.xz entries: {e}")))?;
    for entry_res in entries {
        let mut entry =
            entry_res.map_err(|e| DlyError::Archive(format!("tar.xz read entry: {e}")))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let entry_path = entry
            .path()
            .map_err(|e| DlyError::Archive(format!("tar.xz path: {e}")))?;
        let Some(basename) = entry_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };

        if wanted_basenames.iter().any(|w| *w == basename) {
            let dest = out_dir.join(&basename);
            let mut out = File::create(&dest)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            extracted.push((basename, dest));
        }
    }

    if extracted.is_empty() {
        return Err(DlyError::Archive(format!(
            "none of expected entries ({}) found in tar.xz",
            wanted_basenames.join(", ")
        )));
    }
    Ok(extracted)
}

#[derive(Debug, Clone)]
pub struct RemoteReleaseInfo {
    pub tool: ManagedTool,
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Debug, Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetAssetSpec {
    pub api_url: &'static str,
    pub direct_base_url: Option<&'static str>,
    pub is_array_response: bool,
    pub asset_name: &'static str,
    pub checksum_asset: &'static str,
}

pub fn target_asset_specs_for_platform(
    tool: ManagedTool,
    os: &str,
    arch: &str,
) -> DlyResult<Vec<TargetAssetSpec>> {
    match (tool, os, arch) {
        (ManagedTool::YtDlp, "linux", "x86_64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest",
            direct_base_url: Some("https://github.com/yt-dlp/yt-dlp/releases/latest/download"),
            is_array_response: false,
            asset_name: "yt-dlp_linux",
            checksum_asset: "SHA2-256SUMS",
        }]),
        (ManagedTool::YtDlp, "linux", "aarch64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest",
            direct_base_url: Some("https://github.com/yt-dlp/yt-dlp/releases/latest/download"),
            is_array_response: false,
            asset_name: "yt-dlp_linux_aarch64",
            checksum_asset: "SHA2-256SUMS",
        }]),
        (ManagedTool::YtDlp, "macos", "x86_64") | (ManagedTool::YtDlp, "macos", "aarch64") => {
            Ok(vec![TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest",
                direct_base_url: Some("https://github.com/yt-dlp/yt-dlp/releases/latest/download"),
                is_array_response: false,
                asset_name: "yt-dlp_macos",
                checksum_asset: "SHA2-256SUMS",
            }])
        }
        (ManagedTool::YtDlp, "windows", "x86_64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest",
            direct_base_url: Some("https://github.com/yt-dlp/yt-dlp/releases/latest/download"),
            is_array_response: false,
            asset_name: "yt-dlp.exe",
            checksum_asset: "SHA2-256SUMS",
        }]),
        (ManagedTool::YtDlp, "windows", "aarch64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest",
            direct_base_url: Some("https://github.com/yt-dlp/yt-dlp/releases/latest/download"),
            is_array_response: false,
            asset_name: "yt-dlp_arm64.exe",
            checksum_asset: "SHA2-256SUMS",
        }]),
        (ManagedTool::YtDlp, "windows", "x86") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest",
            direct_base_url: Some("https://github.com/yt-dlp/yt-dlp/releases/latest/download"),
            is_array_response: false,
            asset_name: "yt-dlp_x86.exe",
            checksum_asset: "SHA2-256SUMS",
        }]),
        (ManagedTool::GalleryDl, "linux", "x86_64")
        | (ManagedTool::GalleryDl, "linux", "aarch64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://codeberg.org/api/v1/repos/mikf/gallery-dl/releases?limit=1",
                direct_base_url: None,
                is_array_response: true,
                asset_name: "gallery-dl.bin",
                checksum_asset: "SHA256SUMS",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/mikf/gallery-dl/releases/latest",
                direct_base_url: Some(
                    "https://github.com/mikf/gallery-dl/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "gallery-dl.bin",
                checksum_asset: "SHA256SUMS",
            },
        ]),
        (ManagedTool::GalleryDl, "macos", "x86_64")
        | (ManagedTool::GalleryDl, "macos", "aarch64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://codeberg.org/api/v1/repos/mikf/gallery-dl/releases?limit=1",
                direct_base_url: None,
                is_array_response: true,
                asset_name: "gallery-dl_macos",
                checksum_asset: "SHA256SUMS",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/mikf/gallery-dl/releases/latest",
                direct_base_url: Some(
                    "https://github.com/mikf/gallery-dl/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "gallery-dl_macos",
                checksum_asset: "SHA256SUMS",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/mikf/gallery-dl/releases/latest",
                direct_base_url: Some(
                    "https://github.com/mikf/gallery-dl/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "gallery-dl.bin",
                checksum_asset: "SHA256SUMS",
            },
        ]),
        (ManagedTool::GalleryDl, "windows", "x86_64")
        | (ManagedTool::GalleryDl, "windows", "aarch64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://codeberg.org/api/v1/repos/mikf/gallery-dl/releases?limit=1",
                direct_base_url: None,
                is_array_response: true,
                asset_name: "gallery-dl.exe",
                checksum_asset: "SHA256SUMS",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/mikf/gallery-dl/releases/latest",
                direct_base_url: Some(
                    "https://github.com/mikf/gallery-dl/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "gallery-dl.exe",
                checksum_asset: "SHA256SUMS",
            },
        ]),
        (ManagedTool::GalleryDl, "windows", "x86") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://codeberg.org/api/v1/repos/mikf/gallery-dl/releases?limit=1",
                direct_base_url: None,
                is_array_response: true,
                asset_name: "gallery-dl_x86.exe",
                checksum_asset: "SHA256SUMS",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/mikf/gallery-dl/releases/latest",
                direct_base_url: Some(
                    "https://github.com/mikf/gallery-dl/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "gallery-dl_x86.exe",
                checksum_asset: "SHA256SUMS",
            },
        ]),
        (ManagedTool::Ffmpeg, "linux", "x86_64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
            direct_base_url: Some(
                "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
            ),
            is_array_response: false,
            asset_name: "ffmpeg-master-latest-linux64-gpl.tar.xz",
            checksum_asset: "checksums.sha256",
        }]),
        (ManagedTool::Ffmpeg, "linux", "aarch64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
            direct_base_url: Some(
                "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
            ),
            is_array_response: false,
            asset_name: "ffmpeg-master-latest-linuxarm64-gpl.tar.xz",
            checksum_asset: "checksums.sha256",
        }]),
        (ManagedTool::Ffmpeg, "macos", "aarch64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-macosarm64-gpl.tar.xz",
                checksum_asset: "checksums.sha256",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/eugeneware/ffmpeg-static/releases/latest",
                direct_base_url: Some(
                    "https://github.com/eugeneware/ffmpeg-static/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-darwin-arm64",
                checksum_asset: "SHA256SUMS",
            },
        ]),
        (ManagedTool::Ffmpeg, "macos", "x86_64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-macos64-gpl.tar.xz",
                checksum_asset: "checksums.sha256",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/eugeneware/ffmpeg-static/releases/latest",
                direct_base_url: Some(
                    "https://github.com/eugeneware/ffmpeg-static/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-darwin-x64",
                checksum_asset: "SHA256SUMS",
            },
        ]),
        (ManagedTool::Ffmpeg, "windows", "x86_64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-win64-gpl.zip",
                checksum_asset: "checksums.sha256",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-win64-gpl-shared.zip",
                checksum_asset: "checksums.sha256",
            },
        ]),
        (ManagedTool::Ffmpeg, "windows", "x86") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-win32-gpl.zip",
                checksum_asset: "checksums.sha256",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-win32-gpl-shared.zip",
                checksum_asset: "checksums.sha256",
            },
        ]),
        (ManagedTool::Ffmpeg, "windows", "aarch64") => Ok(vec![
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-winarm64-gpl.zip",
                checksum_asset: "checksums.sha256",
            },
            TargetAssetSpec {
                api_url: "https://api.github.com/repos/yt-dlp/FFmpeg-Builds/releases/latest",
                direct_base_url: Some(
                    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download",
                ),
                is_array_response: false,
                asset_name: "ffmpeg-master-latest-winarm64-gpl-shared.zip",
                checksum_asset: "checksums.sha256",
            },
        ]),
        (ManagedTool::Deno, "linux", "x86_64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/denoland/deno/releases/latest",
            direct_base_url: Some("https://github.com/denoland/deno/releases/latest/download"),
            is_array_response: false,
            asset_name: "deno-x86_64-unknown-linux-gnu.zip",
            checksum_asset: "deno-x86_64-unknown-linux-gnu.zip.sha256sum",
        }]),
        (ManagedTool::Deno, "linux", "aarch64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/denoland/deno/releases/latest",
            direct_base_url: Some("https://github.com/denoland/deno/releases/latest/download"),
            is_array_response: false,
            asset_name: "deno-aarch64-unknown-linux-gnu.zip",
            checksum_asset: "deno-aarch64-unknown-linux-gnu.zip.sha256sum",
        }]),
        (ManagedTool::Deno, "macos", "x86_64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/denoland/deno/releases/latest",
            direct_base_url: Some("https://github.com/denoland/deno/releases/latest/download"),
            is_array_response: false,
            asset_name: "deno-x86_64-apple-darwin.zip",
            checksum_asset: "deno-x86_64-apple-darwin.zip.sha256sum",
        }]),
        (ManagedTool::Deno, "macos", "aarch64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/denoland/deno/releases/latest",
            direct_base_url: Some("https://github.com/denoland/deno/releases/latest/download"),
            is_array_response: false,
            asset_name: "deno-aarch64-apple-darwin.zip",
            checksum_asset: "deno-aarch64-apple-darwin.zip.sha256sum",
        }]),
        (ManagedTool::Deno, "windows", "x86_64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/denoland/deno/releases/latest",
            direct_base_url: Some("https://github.com/denoland/deno/releases/latest/download"),
            is_array_response: false,
            asset_name: "deno-x86_64-pc-windows-msvc.zip",
            checksum_asset: "deno-x86_64-pc-windows-msvc.zip.sha256sum",
        }]),
        (ManagedTool::Deno, "windows", "aarch64") => Ok(vec![TargetAssetSpec {
            api_url: "https://api.github.com/repos/denoland/deno/releases/latest",
            direct_base_url: Some("https://github.com/denoland/deno/releases/latest/download"),
            is_array_response: false,
            asset_name: "deno-aarch64-pc-windows-msvc.zip",
            checksum_asset: "deno-aarch64-pc-windows-msvc.zip.sha256sum",
        }]),
        _ => Err(DlyError::UnsupportedPlatform(format!(
            "{} is not supported for {os}/{arch}",
            tool.id()
        ))),
    }
}

fn target_asset_specs(tool: ManagedTool) -> DlyResult<Vec<TargetAssetSpec>> {
    target_asset_specs_for_platform(tool, std::env::consts::OS, std::env::consts::ARCH)
}

async fn fetch_via_release_api(
    client: &reqwest::Client,
    tool: ManagedTool,
    spec: &TargetAssetSpec,
) -> DlyResult<RemoteReleaseInfo> {
    let ua = concat!("DLy/", env!("CARGO_PKG_VERSION"));
    let accept = if spec.is_array_response {
        "application/json"
    } else {
        "application/vnd.github+json"
    };

    let resp = client
        .get(spec.api_url)
        .header(reqwest::header::USER_AGENT, ua)
        .header(reqwest::header::ACCEPT, accept)
        .send()
        .await?
        .error_for_status()?;

    let release: ApiRelease = if spec.is_array_response {
        let arr: Vec<ApiRelease> = resp.json().await?;
        arr.into_iter()
            .next()
            .ok_or_else(|| DlyError::Extraction(format!("empty release list for {}", tool.id())))?
    } else {
        resp.json().await?
    };

    let target_asset = release
        .assets
        .iter()
        .find(|a| a.name == spec.asset_name)
        .ok_or_else(|| DlyError::BinaryMissing {
            tool: tool.id().to_string(),
            reason: format!("release asset '{}' not found", spec.asset_name),
        })?;

    let mut verified_sha256: Option<String> = None;
    if let Some(checksum_asset) = release
        .assets
        .iter()
        .find(|a| a.name == spec.checksum_asset)
    {
        let raw_bytes = client
            .get(&checksum_asset.browser_download_url)
            .header(reqwest::header::USER_AGENT, ua)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        let text = decode_manifest_bytes(&raw_bytes);
        verified_sha256 = parse_sha256_manifest(&text, spec.asset_name);
    }

    if verified_sha256.is_none() {
        verified_sha256 = extract_github_digest(target_asset.digest.as_deref());
    }

    let sha256 = verified_sha256.ok_or_else(|| DlyError::ChecksumMissing {
        tool: tool.id().to_string(),
        asset: spec.asset_name.to_string(),
    })?;

    Ok(RemoteReleaseInfo {
        tool,
        tag: release.tag_name,
        asset_name: target_asset.name.clone(),
        download_url: target_asset.browser_download_url.clone(),
        sha256,
    })
}

async fn fetch_via_direct_download(
    client: &reqwest::Client,
    tool: ManagedTool,
    spec: &TargetAssetSpec,
    base_url: &str,
) -> DlyResult<RemoteReleaseInfo> {
    let ua = concat!("DLy/", env!("CARGO_PKG_VERSION"));
    let checksum_url = format!("{base_url}/{}", spec.checksum_asset);
    let raw_bytes = client
        .get(&checksum_url)
        .header(reqwest::header::USER_AGENT, ua)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let text = decode_manifest_bytes(&raw_bytes);

    let sha256 =
        parse_sha256_manifest(&text, spec.asset_name).ok_or_else(|| DlyError::ChecksumMissing {
            tool: tool.id().to_string(),
            asset: spec.asset_name.to_string(),
        })?;

    Ok(RemoteReleaseInfo {
        tool,
        tag: String::from("latest"),
        asset_name: spec.asset_name.to_string(),
        download_url: format!("{base_url}/{}", spec.asset_name),
        sha256,
    })
}

fn is_rate_limit_error(err: &DlyError) -> bool {
    match err {
        DlyError::Http(http_err) => matches!(
            http_err.status(),
            Some(reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::TOO_MANY_REQUESTS)
        ),
        _ => false,
    }
}

pub async fn fetch_remote_release(
    client: &reqwest::Client,
    tool: ManagedTool,
) -> DlyResult<RemoteReleaseInfo> {
    let specs = target_asset_specs(tool)?;
    let mut last_err: Option<DlyError> = None;

    for spec in &specs {
        let mut api_rate_limited = false;
        for attempt in 0..2 {
            match fetch_via_release_api(client, tool, spec).await {
                Ok(info) => return Ok(info),
                Err(err) => {
                    api_rate_limited = is_rate_limit_error(&err);
                    last_err = Some(err);
                    if api_rate_limited {
                        break;
                    }
                    if attempt == 0 {
                        tokio::time::sleep(StdDuration::from_millis(250)).await;
                    }
                }
            }
        }

        if let Some(base) = spec.direct_base_url {
            match fetch_via_direct_download(client, tool, spec, base).await {
                Ok(info) => return Ok(info),
                Err(direct_err) => {
                    if api_rate_limited || last_err.is_none() {
                        last_err = Some(direct_err);
                    }
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| {
        DlyError::Extraction(format!(
            "failed to fetch release metadata for {}",
            tool.id()
        ))
    }))
}

pub fn should_skip_update_check(last_checked_at: Option<&str>, force: bool) -> bool {
    if force {
        return false;
    }
    let Some(raw) = last_checked_at else {
        return false;
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(raw) else {
        return false;
    };
    Utc::now().signed_duration_since(parsed.with_timezone(&Utc)) < Duration::hours(24)
}

pub async fn check_binary_updates(
    db: &Database,
    client: &reqwest::Client,
    force: bool,
) -> DlyResult<Vec<BinaryStateRow>> {
    let now = Utc::now().to_rfc3339();
    let mut results = Vec::new();
    let mut first_err: Option<DlyError> = None;

    for tool in ManagedTool::all() {
        let existing = db.get_binary_state(tool.id())?;
        if let Some(row) = &existing {
            if should_skip_update_check(row.last_checked_at.as_deref(), force) {
                results.push(row.clone());
                continue;
            }
        }

        let remote = match fetch_remote_release(client, tool).await {
            Ok(r) => r,
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
                if let Some(row) = existing {
                    results.push(row);
                }
                continue;
            }
        };

        let mut next = existing.unwrap_or(BinaryStateRow {
            tool: tool.id().to_string(),
            version: None,
            sha256: None,
            source_url: None,
            installed_at: None,
            last_checked_at: None,
            latest_version: None,
            latest_sha256: None,
            update_available: false,
        });

        let has_installed = next.sha256.is_some() || next.version.is_some();
        let sha_diff = next
            .sha256
            .as_deref()
            .is_some_and(|installed| !installed.eq_ignore_ascii_case(&remote.sha256));
        let tag_diff = remote.tag != "latest"
            && next
                .version
                .as_deref()
                .is_some_and(|installed| installed != remote.tag);

        next.last_checked_at = Some(now.clone());
        next.latest_version = Some(remote.tag);
        next.latest_sha256 = Some(remote.sha256);
        next.update_available = has_installed && (sha_diff || tag_diff);

        db.upsert_binary_state(&next)?;
        results.push(next);
    }

    if results.is_empty() {
        if let Some(err) = first_err {
            return Err(err);
        }
    }

    Ok(results)
}

pub async fn probe_tool_version(path: &Path, tool: ManagedTool) -> Option<String> {
    let flag = match tool {
        ManagedTool::Ffmpeg => "-version",
        _ => "--version",
    };

    let mut cmd = tokio::process::Command::new(path);
    cmd.arg(flag)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = tokio::time::timeout(StdDuration::from_secs(12), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

pub async fn collect_binary_statuses(
    app_data_dir: &Path,
    settings: &AppSettings,
    db: &Database,
) -> DlyResult<Vec<BinaryStatus>> {
    let bin_dir = managed_bin_dir(app_data_dir);
    let mut prepared = Vec::with_capacity(4);
    for tool in ManagedTool::all() {
        let resolved = resolve_binary(tool, custom_path_for_tool(settings, tool), &bin_dir);
        let state = db.get_binary_state(tool.id())?;
        prepared.push((tool, resolved, state));
    }

    let version_futs = prepared.iter().map(|(tool, resolved, state)| {
        let path_opt = resolved.path.clone();
        let fallback_ver = state.as_ref().and_then(|s| s.version.clone());
        let t = *tool;
        async move {
            match path_opt {
                Some(p) => probe_tool_version(&p, t).await.or(fallback_ver),
                None => None,
            }
        }
    });
    let versions = join_all(version_futs).await;

    let mut out = Vec::with_capacity(4);
    for ((tool, resolved, state), version) in prepared.into_iter().zip(versions) {
        let skip_install_reason =
            if tool == ManagedTool::Deno && resolved.source == BinarySource::SystemPath {
                Some(format!(
                    "Satisfied by {} on system PATH",
                    resolved.satisfies_via.as_deref().unwrap_or("deno")
                ))
            } else {
                None
            };

        out.push(BinaryStatus {
            tool,
            id: tool.id().to_string(),
            source: resolved.source,
            path: resolved.path.map(|p| p.to_string_lossy().into_owned()),
            version,
            satisfies_via: resolved.satisfies_via,
            installed_sha256: state.as_ref().and_then(|s| s.sha256.clone()),
            latest_version: state.as_ref().and_then(|s| s.latest_version.clone()),
            latest_sha256: state.as_ref().and_then(|s| s.latest_sha256.clone()),
            update_available: state.as_ref().is_some_and(|s| s.update_available),
            last_checked_at: state.as_ref().and_then(|s| s.last_checked_at.clone()),
            required_for: tool.required_for().to_string(),
            skip_install_reason,
        });
    }

    Ok(out)
}

pub async fn install_or_update_tool(
    tool: ManagedTool,
    app_data_dir: &Path,
    settings: &AppSettings,
    db: &Database,
    usage: &BinaryUsageTracker,
    client: &reqwest::Client,
    force_deno: bool,
) -> DlyResult<BinaryStatus> {
    let local_locks = BinaryInstallLocks::new();
    install_or_update_tool_with_progress(
        tool,
        app_data_dir,
        settings,
        db,
        usage,
        &local_locks,
        client,
        force_deno,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn install_or_update_tool_with_progress(
    tool: ManagedTool,
    app_data_dir: &Path,
    settings: &AppSettings,
    db: &Database,
    usage: &BinaryUsageTracker,
    locks: &BinaryInstallLocks,
    client: &reqwest::Client,
    force_deno: bool,
    emitter: Option<&BinaryProgressEmitter>,
) -> DlyResult<BinaryStatus> {
    let tool_lock = locks.lock_for(tool);
    let _install_guard = tool_lock.lock().await;

    let result = install_or_update_tool_locked(
        tool,
        app_data_dir,
        settings,
        db,
        usage,
        client,
        force_deno,
        emitter,
    )
    .await;

    match &result {
        Ok(_) => emit_binary_progress(
            emitter,
            BinaryProgressEvent {
                tool: tool.id().to_string(),
                stage: String::from("ready"),
                percent: 100.0,
                bytes_downloaded: 0,
                bytes_total: None,
                speed: None,
                error: None,
            },
        ),
        Err(err) => emit_binary_progress(
            emitter,
            BinaryProgressEvent {
                tool: tool.id().to_string(),
                stage: String::from("error"),
                percent: 0.0,
                bytes_downloaded: 0,
                bytes_total: None,
                speed: None,
                error: Some(err.to_string()),
            },
        ),
    }

    result
}

#[allow(clippy::too_many_arguments)]
async fn install_or_update_tool_locked(
    tool: ManagedTool,
    app_data_dir: &Path,
    settings: &AppSettings,
    db: &Database,
    usage: &BinaryUsageTracker,
    client: &reqwest::Client,
    force_deno: bool,
    emitter: Option<&BinaryProgressEmitter>,
) -> DlyResult<BinaryStatus> {
    let bin_dir = managed_bin_dir(app_data_dir);
    fs::create_dir_all(&bin_dir)?;

    if tool == ManagedTool::Deno && !force_deno {
        let resolved = resolve_binary(tool, custom_path_for_tool(settings, tool), &bin_dir);
        if resolved.source == BinarySource::SystemPath {
            let statuses = collect_binary_statuses(app_data_dir, settings, db).await?;
            if let Some(status) = statuses.into_iter().find(|s| s.tool == tool) {
                return Ok(status);
            }
        }
    }

    if usage.is_busy(tool) {
        return Err(DlyError::BinaryBusy {
            tool: tool.id().to_string(),
        });
    }

    emit_binary_progress(
        emitter,
        BinaryProgressEvent {
            tool: tool.id().to_string(),
            stage: String::from("checking"),
            percent: 0.0,
            bytes_downloaded: 0,
            bytes_total: None,
            speed: None,
            error: None,
        },
    );

    let remote = fetch_remote_release(client, tool).await?;
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&bin_dir)?;
    let staged_download = staging.path().join(&remote.asset_name);

    let verified_sha = download_and_verify_to_file_with_progress(
        client,
        &remote.download_url,
        tool.id(),
        &remote.asset_name,
        &remote.sha256,
        &staged_download,
        emitter,
    )
    .await?;

    emit_binary_progress(
        emitter,
        BinaryProgressEvent {
            tool: tool.id().to_string(),
            stage: String::from("extracting"),
            percent: 100.0,
            bytes_downloaded: 0,
            bytes_total: None,
            speed: None,
            error: None,
        },
    );

    match tool {
        ManagedTool::YtDlp | ManagedTool::GalleryDl => {
            let target = bin_dir.join(tool.executable_name());
            atomic_swap_with_rollback(&staged_download, &target)?;
        }
        ManagedTool::Deno => {
            let exe = tool.executable_name();
            let extracted_dir = staging.path().join("out");
            let files = extract_from_zip(&staged_download, &[exe], &extracted_dir)?;
            let (_, src) = files
                .into_iter()
                .next()
                .ok_or_else(|| DlyError::Archive(format!("missing {exe} in archive")))?;
            atomic_swap_with_rollback(&src, &bin_dir.join(exe))?;
        }
        ManagedTool::Ffmpeg => {
            let ffmpeg_exe = tool.executable_name();
            let ffprobe_exe = ffprobe_executable_name();
            let extracted_dir = staging.path().join("out");
            let files = extract_archive_for_ffmpeg(
                &staged_download,
                &[ffmpeg_exe, ffprobe_exe],
                &extracted_dir,
            )?;
            for (name, src) in files {
                atomic_swap_with_rollback(&src, &bin_dir.join(name))?;
            }
        }
    }

    let target_bin = bin_dir.join(tool.executable_name());
    let probed_version = probe_tool_version(&target_bin, tool).await;
    let now = Utc::now().to_rfc3339();

    let row = BinaryStateRow {
        tool: tool.id().to_string(),
        version: Some(if remote.tag == "latest" {
            probed_version.unwrap_or_else(|| remote.tag.clone())
        } else {
            remote.tag.clone()
        }),
        sha256: Some(verified_sha),
        source_url: Some(remote.download_url),
        installed_at: Some(now.clone()),
        last_checked_at: Some(now),
        latest_version: Some(remote.tag),
        latest_sha256: Some(remote.sha256),
        update_available: false,
    };
    db.upsert_binary_state(&row)?;

    let statuses = collect_binary_statuses(app_data_dir, settings, db).await?;
    statuses
        .into_iter()
        .find(|s| s.tool == tool)
        .ok_or_else(|| DlyError::BinaryMissing {
            tool: tool.id().to_string(),
            reason: "installed binary not visible after swap".to_string(),
        })
}

#[allow(clippy::too_many_arguments)]
pub async fn ensure_tool_installed(
    tool: ManagedTool,
    app_data_dir: &Path,
    settings: &AppSettings,
    db: &Database,
    usage: &BinaryUsageTracker,
    locks: &BinaryInstallLocks,
    client: &reqwest::Client,
    emitter: Option<&BinaryProgressEmitter>,
) -> DlyResult<ResolvedBinary> {
    let bin_dir = managed_bin_dir(app_data_dir);
    let first = resolve_binary(tool, custom_path_for_tool(settings, tool), &bin_dir);
    if first.source != BinarySource::Missing {
        return Ok(first);
    }

    {
        let tool_lock = locks.lock_for(tool);
        let _guard = tool_lock.lock().await;
        let second = resolve_binary(tool, custom_path_for_tool(settings, tool), &bin_dir);
        if second.source != BinarySource::Missing {
            return Ok(second);
        }
        let result = install_or_update_tool_locked(
            tool,
            app_data_dir,
            settings,
            db,
            usage,
            client,
            false,
            emitter,
        )
        .await;
        match &result {
            Ok(_) => emit_binary_progress(
                emitter,
                BinaryProgressEvent {
                    tool: tool.id().to_string(),
                    stage: String::from("ready"),
                    percent: 100.0,
                    bytes_downloaded: 0,
                    bytes_total: None,
                    speed: None,
                    error: None,
                },
            ),
            Err(err) => emit_binary_progress(
                emitter,
                BinaryProgressEvent {
                    tool: tool.id().to_string(),
                    stage: String::from("error"),
                    percent: 0.0,
                    bytes_downloaded: 0,
                    bytes_total: None,
                    speed: None,
                    error: Some(err.to_string()),
                },
            ),
        }
        result?;
    }

    let resolved = resolve_binary(tool, custom_path_for_tool(settings, tool), &bin_dir);
    if resolved.source == BinarySource::Missing {
        return Err(DlyError::BinaryMissing {
            tool: tool.id().to_string(),
            reason: "installed binary not visible after bootstrap".to_string(),
        });
    }
    Ok(resolved)
}

pub async fn install_missing_tools_parallel(
    app_data_dir: &Path,
    settings: &AppSettings,
    db: &Database,
    usage: &BinaryUsageTracker,
    locks: &BinaryInstallLocks,
    client: &reqwest::Client,
    emitter: Option<&BinaryProgressEmitter>,
) -> DlyResult<BootstrapReport> {
    let bin_dir = managed_bin_dir(app_data_dir);
    let missing: Vec<ManagedTool> = ManagedTool::all()
        .into_iter()
        .filter(|&tool| {
            resolve_binary(tool, custom_path_for_tool(settings, tool), &bin_dir).source
                == BinarySource::Missing
        })
        .collect();

    let tasks = missing.into_iter().map(|tool| async move {
        let res = ensure_tool_installed(
            tool,
            app_data_dir,
            settings,
            db,
            usage,
            locks,
            client,
            emitter,
        )
        .await;
        (tool, res)
    });

    let results = join_all(tasks).await;
    let mut failures = HashMap::new();
    for (tool, res) in results {
        if let Err(err) = res {
            failures.insert(tool.id().to_string(), err.to_string());
        }
    }

    let statuses = collect_binary_statuses(app_data_dir, settings, db).await?;
    Ok(BootstrapReport { statuses, failures })
}

fn extract_archive_for_ffmpeg(
    archive_path: &Path,
    wanted_basenames: &[&str],
    out_dir: &Path,
) -> DlyResult<Vec<(String, PathBuf)>> {
    let name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name.ends_with(".zip") {
        let include_dlls = name.to_ascii_lowercase().contains("shared");
        extract_from_zip_matching(archive_path, wanted_basenames, include_dlls, out_dir)
    } else if name.ends_with(".tar.xz") {
        #[cfg(unix)]
        {
            extract_from_tar_xz(archive_path, wanted_basenames, out_dir)
        }
        #[cfg(not(unix))]
        {
            Err(DlyError::Archive(format!(
                "unsupported archive format on this OS: {name}"
            )))
        }
    } else {
        // Standalone raw executable (e.g., ffmpeg-darwin-arm64 fallback)
        fs::create_dir_all(out_dir)?;
        let exe_name = wanted_basenames
            .first()
            .copied()
            .unwrap_or_else(|| ManagedTool::Ffmpeg.executable_name());
        let dest = out_dir.join(exe_name);
        fs::copy(archive_path, &dest)?;
        Ok(vec![(exe_name.to_string(), dest)])
    }
}
