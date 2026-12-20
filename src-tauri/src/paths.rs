use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub const SAFE_MAX_PATH_CHARS: usize = 240;
pub const MAX_FILENAME_BYTES: usize = 220;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Video,
    Image,
    Gif,
    Audio,
}

impl MediaKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Image => "image",
            Self::Gif => "gif",
            Self::Audio => "audio",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "image" | "images" | "photo" => Self::Image,
            "gif" | "gifs" => Self::Gif,
            "audio" => Self::Audio,
            _ => Self::Video,
        }
    }

    pub fn subfolder_name(&self) -> &'static str {
        match self {
            Self::Video => "Videos",
            Self::Image => "Images",
            Self::Gif => "GIFs",
            Self::Audio => "Audio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FolderOrganization {
    #[default]
    ByMediaType,
    Flat,
    BySite,
    ByDate,
}

impl FolderOrganization {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ByMediaType => "byMediaType",
            Self::Flat => "flat",
            Self::BySite => "bySite",
            Self::ByDate => "byDate",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "flat" => Self::Flat,
            "bysite" | "by_site" | "by-site" => Self::BySite,
            "bydate" | "by_date" | "by-date" => Self::ByDate,
            _ => Self::ByMediaType,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FilenameTokens<'a> {
    pub title: &'a str,
    pub site: &'a str,
    pub uploader: &'a str,
    pub id: &'a str,
    pub date: &'a str,
    pub ext: &'a str,
    pub resolution: &'a str,
}

pub fn render_filename_template(template: &str, tokens: &FilenameTokens<'_>) -> String {
    let base = if template.trim().is_empty() {
        "{title} [{id}]"
    } else {
        template.trim()
    };
    let rendered = base
        .replace("{title}", tokens.title)
        .replace("{site}", tokens.site)
        .replace("{uploader}", tokens.uploader)
        .replace("{id}", tokens.id)
        .replace("{date}", tokens.date)
        .replace("{ext}", tokens.ext)
        .replace("{resolution}", tokens.resolution);
    sanitize_filename(&rendered)
}

pub fn to_ytdlp_output_template(template: &str) -> String {
    let raw = if template.trim().is_empty() {
        "{title} [{id}]"
    } else {
        template.trim()
    };
    let mut out = raw
        .replace("{title}", "%(title).120s")
        .replace("{site}", "%(extractor_key)s")
        .replace("{uploader}", "%(uploader,channel|unknown).60s")
        .replace("{id}", "%(id)s")
        .replace("{date}", "%(upload_date>%Y-%m-%d,epoch>%Y-%m-%d)s")
        .replace("{resolution}", "%(resolution,height|best)s")
        .replace(".{ext}", "")
        .replace("{ext}", "");
    out = out.trim().trim_end_matches('.').to_string();
    if out.is_empty() {
        out = String::from("%(title).120s [%(id)s]");
    }
    if !out.ends_with(".%(ext)s") {
        out.push_str(".%(ext)s");
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainRule {
    pub domain: String,
    pub subfolder: Option<String>,
    pub preset: Option<String>,
}

pub fn match_domain_rule<'a>(rules: &'a [DomainRule], site_host: &str) -> Option<&'a DomainRule> {
    let host = site_host
        .trim()
        .to_ascii_lowercase()
        .trim_start_matches("www.")
        .to_string();
    if host.is_empty() {
        return None;
    }
    rules.iter().find(|r| {
        let dom = r
            .domain
            .trim()
            .to_ascii_lowercase()
            .trim_start_matches("www.")
            .to_string();
        !dom.is_empty() && (host == dom || host.ends_with(&format!(".{dom}")))
    })
}

/// Resolves the OS-native Downloads directory (`~/Downloads` via XDG on Linux, KnownFolder on Windows).
pub fn resolve_download_dir() -> io::Result<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Could not resolve Downloads folder",
        )
    })
}

/// Resolves the default DLy download root (`<Downloads>/DLy`).
pub fn default_dly_download_root() -> io::Result<PathBuf> {
    Ok(resolve_download_dir()?.join("DLy"))
}

/// Resolves DLy's app-local data directory (`<data_local_dir>/dly`).
pub fn resolve_app_data_dir() -> io::Result<PathBuf> {
    dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .map(|base| base.join("dly"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not resolve app local data folder",
            )
        })
}

pub fn managed_bin_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("bin")
}

pub fn thumbnails_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("thumbnails")
}

pub fn db_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("dly.db")
}

fn guard_windows_reserved(name: &str) -> String {
    let trimmed = name.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return String::from("download");
    }

    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if WINDOWS_RESERVED_NAMES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(stem))
    {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// Strips characters illegal on Windows 10/11 or POSIX filesystems and guards reserved device names.
pub fn sanitize_filename(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();

    guard_windows_reserved(&cleaned)
}

/// Sanitizes an optional file extension to lowercase ASCII alphanumerics (max 12 chars).
pub fn sanitize_extension(ext: &str) -> Option<String> {
    let cleaned: String = ext
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect::<String>()
        .to_ascii_lowercase();

    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn utf8_prefix_end_byte(s: &str, max_chars: usize, max_bytes: usize) -> usize {
    let mut end_byte = 0;
    for (char_count, (idx, ch)) in s.char_indices().enumerate() {
        let next_byte = idx + ch.len_utf8();
        if char_count >= max_chars || next_byte > max_bytes {
            break;
        }
        end_byte = next_byte;
    }
    end_byte
}

/// Truncates `s` safely on UTF-8 char boundaries within both char and byte limits,
/// trimming trailing Windows-illegal dots/spaces and re-guarding reserved device names.
pub fn truncate_utf8_safe(s: &str, max_chars: usize, max_bytes: usize) -> String {
    let limit_chars = max_chars.max(1);
    let limit_bytes = max_bytes.max(1);

    let end_byte = utf8_prefix_end_byte(s, limit_chars, limit_bytes);
    let mut result = guard_windows_reserved(&s[..end_byte]);
    // Adding `_` for a reserved device name adds 1 byte/char; re-trim only if it exceeded limits.
    if result.len() > limit_bytes || result.chars().count() > limit_chars {
        let safe_end = utf8_prefix_end_byte(&result, limit_chars, limit_bytes);
        result.truncate(safe_end);
        let trimmed = result.trim().trim_end_matches(['.', ' ']);
        if trimmed.is_empty() {
            return String::from("download");
        }
        return trimmed.to_string();
    }

    result
}

/// Resolves the destination directory according to `FolderOrganization`, `MediaKind`, optional site host,
/// and optional per-gallery subfolder.
pub fn resolve_output_dir(
    base_dir: &Path,
    org: FolderOrganization,
    kind: MediaKind,
    site_host: Option<&str>,
    gallery_folder: Option<&str>,
) -> PathBuf {
    let mut dir = match org {
        FolderOrganization::ByMediaType => base_dir.join(kind.subfolder_name()),
        FolderOrganization::Flat => base_dir.to_path_buf(),
        FolderOrganization::BySite => {
            let site = site_host
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("direct");
            let safe_site = truncate_utf8_safe(&sanitize_filename(site), 64, 96);
            base_dir.join(safe_site)
        }
        FolderOrganization::ByDate => {
            let ym = chrono::Utc::now().format("%Y-%m").to_string();
            base_dir.join(ym)
        }
    };

    if let Some(raw_gallery) = gallery_folder.map(str::trim).filter(|s| !s.is_empty()) {
        // Guard against path traversal attempts such as `..` or `../foo`.
        let stripped = raw_gallery.replace("..", "_");
        let safe_gallery = truncate_utf8_safe(&sanitize_filename(&stripped), 80, 120);
        if !safe_gallery.is_empty() && safe_gallery != "." && safe_gallery != ".." {
            dir = dir.join(safe_gallery);
        }
    }

    dir
}

/// Sanitizes and clamps a filename stem + optional extension so the resulting path stays within
/// `max_path_chars` (leaving headroom for `" (999).part"`) and `MAX_FILENAME_BYTES`.
pub fn clamp_filename_for_dir(
    dir: &Path,
    raw_stem: &str,
    raw_ext: Option<&str>,
    max_path_chars: usize,
) -> (String, Option<String>) {
    let clean_ext = raw_ext.and_then(sanitize_extension);
    let ext_chars = clean_ext.as_ref().map_or(0, |e| e.len() + 1);
    let ext_bytes = ext_chars;

    let dir_chars = dir.to_string_lossy().chars().count();
    let reserve_chars = 12; // ` (999).part`
    let char_budget = max_path_chars
        .saturating_sub(dir_chars + 1 + ext_chars + reserve_chars)
        .max(8);
    let byte_budget = MAX_FILENAME_BYTES.saturating_sub(ext_bytes + 16).max(8);

    let sanitized_stem = sanitize_filename(raw_stem);
    let clamped_stem = truncate_utf8_safe(&sanitized_stem, char_budget, byte_budget);
    (clamped_stem, clean_ext)
}

/// Builds a non-colliding output path inside `dir`, appending ` (1)`, ` (2)`, ... if the target exists.
pub fn unique_output_path(dir: &Path, raw_stem: &str, raw_ext: Option<&str>) -> PathBuf {
    let (stem, ext) = clamp_filename_for_dir(dir, raw_stem, raw_ext, SAFE_MAX_PATH_CHARS);
    let build_name = |suffix: Option<u32>| -> String {
        let base = match suffix {
            Some(n) => format!("{stem} ({n})"),
            None => stem.clone(),
        };
        match &ext {
            Some(e) => format!("{base}.{e}"),
            None => base,
        }
    };

    let first = dir.join(build_name(None));
    if !first.exists() {
        return first;
    }

    for n in 1..=u32::MAX {
        let candidate = dir.join(build_name(Some(n)));
        if !candidate.exists() {
            return candidate;
        }
    }

    first
}
