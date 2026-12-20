use crate::error::{DlyError, DlyResult};
use crate::paths::{sanitize_extension, sanitize_filename, MediaKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressTick {
    pub percent: f64,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub bytes_downloaded: Option<u64>,
    pub bytes_total: Option<u64>,
}

fn strip_ansi_csi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// Parses a structured `yt-dlp --progress-template "dly:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes,progress.total_bytes_estimate)s"` line.
/// Also accepts legacy 3-field progress lines.
pub fn parse_progress_line(line: &str) -> Option<ProgressTick> {
    let stripped = strip_ansi_csi(line);
    let raw = stripped.trim().strip_prefix("dly:")?;
    let mut parts = raw.splitn(5, '|');

    let percent_raw = parts.next()?.trim().trim_end_matches('%').trim();
    let percent = percent_raw.parse::<f64>().ok()?;
    let speed = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "NA" && *s != "None")
        .map(String::from);
    let eta = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "NA" && *s != "None")
        .map(String::from);
    let parse_opt_u64 = |s: Option<&str>| -> Option<u64> {
        let t = s?.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("none") {
            return None;
        }
        t.parse::<u64>().ok().or_else(|| {
            t.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v as u64)
        })
    };
    let bytes_downloaded = parse_opt_u64(parts.next());
    let bytes_total = parse_opt_u64(parts.next());

    Some(ProgressTick {
        percent,
        speed,
        eta,
        bytes_downloaded,
        bytes_total,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineTier {
    Direct,
    YtDlp,
    GalleryDl,
    HtmlScrape,
}

impl EngineTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::YtDlp => "yt-dlp",
            Self::GalleryDl => "gallery-dl",
            Self::HtmlScrape => "html-scrape",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatOption {
    pub format_id: String,
    pub ext: String,
    pub resolution: Option<String>,
    pub fps: Option<f64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub filesize_approx: Option<u64>,
    pub has_video: bool,
    pub has_audio: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectItem {
    pub id: String,
    pub index: usize,
    pub title: String,
    pub url: String,
    pub thumbnail: Option<String>,
    pub media_kind: MediaKind,
    pub ext: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_secs: Option<f64>,
    pub filesize_approx: Option<u64>,
    pub is_selected: bool,
    pub formats: Vec<FormatOption>,
    pub headers: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterInfo {
    pub title: String,
    pub start_time: f64,
    pub end_time: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrack {
    pub lang: String,
    pub name: Option<String>,
    pub is_auto: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectResult {
    pub source_url: String,
    pub site: String,
    pub title: String,
    pub tier: EngineTier,
    pub is_collection: bool,
    pub thumbnail: Option<String>,
    pub duration_secs: Option<f64>,
    pub formats: Vec<FormatOption>,
    pub items: Vec<InspectItem>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub chapters: Vec<ChapterInfo>,
    #[serde(default)]
    pub subtitles: Vec<SubtitleTrack>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub upload_date: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_playlist_url: bool,
    #[serde(default)]
    pub auth_required_hint: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct RequestAuth {
    pub cookie_file: Option<PathBuf>,
    pub cookies_from_browser: Option<String>,
    pub cookie_header: Option<String>,
}

impl fmt::Debug for RequestAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestAuth")
            .field("cookie_file", &self.cookie_file)
            .field("cookies_from_browser", &self.cookies_from_browser)
            .field(
                "cookie_header",
                &self.cookie_header.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressUpdate {
    pub percent: f64,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub bytes_downloaded: u64,
    pub bytes_total: Option<u64>,
    pub stage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadOutcome {
    pub output_path: PathBuf,
    pub file_size: u64,
    pub media_kind: MediaKind,
    pub ext: Option<String>,
    pub title: String,
}

/// Validates user-supplied URLs strictly to `http` or `https` and guards against CLI flag injection.
pub fn validate_http_url(raw: &str) -> DlyResult<url::Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DlyError::InvalidInput("URL must not be empty".to_string()));
    }
    if trimmed.starts_with('-') {
        return Err(DlyError::InvalidInput(
            "URL cannot start with '-'".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(DlyError::InvalidInput(
            "URL contains invalid control characters".to_string(),
        ));
    }

    let parsed = url::Url::parse(trimmed)
        .map_err(|e| DlyError::InvalidInput(format!("invalid URL: {e}")))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(DlyError::UnsupportedUrl(format!(
                "unsupported URL scheme '{other}' (only http/https supported)"
            )));
        }
    }

    if parsed.host_str().is_none() {
        return Err(DlyError::InvalidInput(
            "URL must include a host".to_string(),
        ));
    }

    Ok(parsed)
}

pub fn extract_site_host(url: &url::Url) -> String {
    let host = url.host_str().unwrap_or("unknown").to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

pub fn is_streaming_manifest(url: &url::Url, content_type: Option<&str>) -> bool {
    let path_lower = url.path().to_ascii_lowercase();
    if path_lower.ends_with(".m3u8") || path_lower.ends_with(".mpd") {
        return true;
    }

    if let Some(ct) = content_type {
        let mime = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if matches!(
            mime.as_str(),
            "application/vnd.apple.mpegurl" | "application/x-mpegurl" | "application/dash+xml"
        ) {
            return true;
        }
    }

    false
}

pub fn infer_media_kind(content_type: Option<&str>, ext: Option<&str>) -> Option<MediaKind> {
    if let Some(ct) = content_type {
        let mime = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if mime == "image/gif" {
            return Some(MediaKind::Gif);
        }
        if mime.starts_with("image/") {
            return Some(MediaKind::Image);
        }
        if mime.starts_with("video/") {
            return Some(MediaKind::Video);
        }
        if mime.starts_with("audio/") {
            return Some(MediaKind::Audio);
        }
    }

    let clean_ext = ext.and_then(sanitize_extension)?;
    match clean_ext.as_str() {
        "gif" => Some(MediaKind::Gif),
        "png" | "jpg" | "jpeg" | "webp" | "avif" | "svg" | "bmp" | "tiff" | "tif" | "heic"
        | "heif" | "jxl" => Some(MediaKind::Image),
        "mp4" | "webm" | "mkv" | "mov" | "avi" | "m4v" | "flv" | "ts" | "gifv" => {
            Some(MediaKind::Video)
        }
        "mp3" | "m4a" | "opus" | "ogg" | "flac" | "wav" | "aac" | "weba" => Some(MediaKind::Audio),
        _ => None,
    }
}

pub fn ext_from_content_type(content_type: &str) -> Option<&'static str> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/avif" => Some("avif"),
        "image/svg+xml" => Some("svg"),
        "image/bmp" => Some("bmp"),
        "image/tiff" => Some("tiff"),
        "image/heic" => Some("heic"),
        "image/jxl" => Some("jxl"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/x-matroska" => Some("mkv"),
        "video/quicktime" => Some("mov"),
        "video/x-msvideo" => Some("avi"),
        "video/mp2t" => Some("ts"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" => Some("m4a"),
        "audio/opus" => Some("opus"),
        "audio/ogg" => Some("ogg"),
        "audio/flac" => Some("flac"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "audio/aac" => Some("aac"),
        "audio/webm" => Some("weba"),
        _ => None,
    }
}

pub fn filename_from_url(url: &url::Url) -> (String, Option<String>) {
    let last_seg = url
        .path_segments()
        .and_then(|mut s| s.rfind(|seg| !seg.is_empty()))
        .unwrap_or("download");
    let decoded = percent_decode(last_seg);
    split_stem_ext(&decoded)
}

pub fn split_stem_ext(filename: &str) -> (String, Option<String>) {
    let base = Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename);
    if let Some((stem, ext)) = base.rsplit_once('.') {
        if !stem.is_empty() {
            if let Some(clean_ext) = sanitize_extension(ext) {
                return (sanitize_filename(stem), Some(clean_ext));
            }
        }
    }
    (sanitize_filename(base), None)
}

pub fn parse_content_disposition_filename(header: &str) -> Option<String> {
    let mut rfc5987_name: Option<String> = None;
    let mut fallback_name: Option<String> = None;

    for raw_part in header.split(';') {
        let part = raw_part.trim();
        let lower = part.to_ascii_lowercase();
        if lower.starts_with("filename*=") {
            let val = part[10..].trim().trim_matches('"');
            let encoded = if let Some((_, rest)) = val.split_once("''") {
                rest
            } else {
                val
            };
            let decoded = percent_decode(encoded);
            let safe_base = strip_path_components(&decoded);
            if !safe_base.is_empty() {
                rfc5987_name = Some(safe_base);
            }
        } else if lower.starts_with("filename=") {
            let val = part[9..].trim().trim_matches('"').trim_matches('\'');
            let decoded = percent_decode(val);
            let safe_base = strip_path_components(&decoded);
            if !safe_base.is_empty() {
                fallback_name = Some(safe_base);
            }
        }
    }

    rfc5987_name.or(fallback_name)
}

fn strip_path_components(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    if last.is_empty() || last == "." || last == ".." {
        String::new()
    } else {
        last.to_string()
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn classify_error_text(stderr: &str, url: &str) -> DlyError {
    let lower = stderr.to_ascii_lowercase();

    const DRM_KEYWORDS: &[&str] = &[
        "widevine",
        "playready",
        "fairplay",
        "drm protected",
        "drm-protected",
        "known to use drm",
        "encrypted media",
        "encrypted media extensions",
    ];
    if DRM_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return DlyError::DrmProtected(format!(
            "Media at {url} uses DRM encryption and cannot be downloaded"
        ));
    }

    const CAPTCHA_KEYWORDS: &[&str] = &[
        "captcha",
        "turnstile",
        "cloudflare",
        "just a moment",
        "verify you are human",
        "are you a robot",
        "bot detection",
        "sign in to confirm you're not a bot",
        "sign in to confirm you\u{2019}re not a bot",
    ];
    if CAPTCHA_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return DlyError::CaptchaRequired(format!(
            "Target {url} requires manual verification or CAPTCHA (automated bypass disabled)"
        ));
    }

    if lower.contains("unsupported url") || lower.contains("no suitable extractor") {
        return DlyError::UnsupportedUrl(format!("No supported extractor for {url}"));
    }

    let trimmed = stderr.trim();
    let snippet: String = if trimmed.is_empty() {
        format!("Extraction failed for {url}")
    } else {
        trimmed.chars().take(400).collect()
    };
    DlyError::Extraction(snippet)
}

pub fn is_auth_required_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    const AUTH_KEYWORDS: &[&str] = &[
        "sign in",
        "log in",
        "login required",
        "private video",
        "members-only",
        "members only",
        "age-restricted",
        "confirm your age",
        "cookies-from-browser",
        "use --cookies",
        "authentication required",
        "401 unauthorized",
        "not logged in",
    ];
    AUTH_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

pub fn is_transient_stream_403(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("http error 403")
        || lower.contains("403: forbidden")
        || lower.contains("unable to download video data")
        || lower.contains("sabr streaming")
        || lower.contains("requested format is not available")
        || lower.contains("signature extraction failed")
        || lower.contains("n challenge")
}

pub fn is_single_watch_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url.trim()) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    let is_yt = host.contains("youtube.com") || host == "youtu.be" || host.ends_with(".youtu.be");
    if is_yt {
        if host.contains("youtu.be") {
            return path.len() > 1;
        }
        if path == "/watch" && parsed.query_pairs().any(|(k, _)| k == "v") {
            return true;
        }
        if path.starts_with("/shorts/") || path.starts_with("/live/") || path.starts_with("/embed/")
        {
            return true;
        }
    }
    false
}

pub fn is_playlist_like_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url.trim()) else {
        return false;
    };
    let path = parsed.path().to_ascii_lowercase();
    if path.contains("/playlist") || path.contains("/album/") || path.contains("/sets/") {
        return true;
    }
    parsed.query_pairs().any(|(k, _)| k == "list")
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return String::from("0 B/s");
    }
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    if bytes_per_sec >= GIB {
        format!("{:.2} GiB/s", bytes_per_sec / GIB)
    } else if bytes_per_sec >= MIB {
        format!("{:.2} MiB/s", bytes_per_sec / MIB)
    } else if bytes_per_sec >= KIB {
        format!("{:.1} KiB/s", bytes_per_sec / KIB)
    } else {
        format!("{:.0} B/s", bytes_per_sec)
    }
}

pub fn format_eta(secs: u64) -> String {
    let hrs = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem = secs % 60;
    if hrs > 0 {
        format!("{hrs:02}:{mins:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

pub fn sanitize_request_headers(headers: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut clean = Vec::new();
    for (k, v) in headers {
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }
        if key.chars().any(|c| c.is_control() || c == ':') || val.chars().any(|c| c.is_control()) {
            continue;
        }
        let lower = key.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host" | "content-length" | "transfer-encoding" | "cookie"
        ) {
            continue;
        }
        clean.push((key.to_string(), val.to_string()));
    }
    clean
}
