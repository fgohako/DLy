use crate::engine::{
    classify_error_text, extract_site_host, is_auth_required_error, is_playlist_like_url,
    is_single_watch_url, is_transient_stream_403, parse_progress_line, sanitize_request_headers,
    ChapterInfo, EngineTier, FormatOption, InspectItem, InspectResult, ProgressUpdate, RequestAuth,
    SubtitleTrack,
};
use crate::error::{DlyError, DlyResult};
use crate::paths::{sanitize_extension, to_ytdlp_output_template, unique_output_path, MediaKind};
use crate::process::{configure_background_command, kill_process_tree};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtDlpDownloadOptions {
    pub format_id: Option<String>,
    pub filename_template: Option<String>,
    pub resume: bool,
    pub single_video_only: bool,
    pub clip_start: Option<String>,
    pub clip_end: Option<String>,
    pub sponsorblock_remove: Option<String>,
    pub split_chapters: bool,
    pub subtitle_langs: Option<String>,
    pub embed_subs: bool,
    pub embed_metadata: bool,
    pub embed_thumbnail: bool,
    pub limit_rate: Option<String>,
    pub job_tag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct JsRuntimeSpec {
    pub kind: String,
    pub path: PathBuf,
}

async fn read_lossy_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    buf.clear();
    let n = reader.read_until(b'\n', buf).await?;
    if n == 0 {
        return Ok(None);
    }
    let line = String::from_utf8_lossy(buf)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    Ok(Some(line))
}

fn is_unsupported_js_runtimes_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    (lower.contains("no such option") || lower.contains("unrecognized arguments"))
        && lower.contains("--js-runtimes")
}

#[derive(Debug, Deserialize)]
struct YtDlpRawRoot {
    #[serde(rename = "_type")]
    kind: Option<String>,
    id: Option<String>,
    title: Option<String>,
    url: Option<String>,
    webpage_url: Option<String>,
    original_url: Option<String>,
    extractor_key: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    width: Option<u32>,
    height: Option<u32>,
    ext: Option<String>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
    #[serde(default)]
    formats: Vec<YtDlpRawFormat>,
    #[serde(default)]
    entries: Vec<Option<YtDlpRawRoot>>,
    uploader: Option<String>,
    channel: Option<String>,
    upload_date: Option<String>,
    description: Option<String>,
    #[serde(default)]
    chapters: Vec<YtDlpRawChapter>,
    #[serde(default)]
    subtitles: HashMap<String, serde_json::Value>,
    #[serde(default)]
    automatic_captions: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct YtDlpRawChapter {
    title: Option<String>,
    start_time: Option<f64>,
    end_time: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct YtDlpRawFormat {
    format_id: Option<String>,
    ext: Option<String>,
    resolution: Option<String>,
    height: Option<u32>,
    fps: Option<f64>,
    vcodec: Option<String>,
    acodec: Option<String>,
    tbr: Option<f64>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
}

fn is_codec_present(codec: Option<&str>) -> bool {
    codec
        .map(str::trim)
        .is_some_and(|c| !c.is_empty() && !c.eq_ignore_ascii_case("none"))
}

fn is_gif_like_source(url: &str, extractor: Option<&str>) -> bool {
    let lower_url = url.to_ascii_lowercase();
    let lower_ext = extractor.unwrap_or("").to_ascii_lowercase();
    lower_url.ends_with(".gifv")
        || lower_url.contains("tenor.com")
        || lower_url.contains("giphy.com")
        || lower_url.contains("redgifs.com")
        || lower_ext.contains("tenor")
        || lower_ext.contains("giphy")
        || lower_ext.contains("redgifs")
}

fn build_format_options(raw_formats: &[YtDlpRawFormat]) -> Vec<FormatOption> {
    let mut seen = HashSet::new();
    let mut sortable: Vec<(bool, u32, u64, FormatOption)> = Vec::new();

    for f in raw_formats {
        let Some(id) = f
            .format_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let has_video = is_codec_present(f.vcodec.as_deref());
        let has_audio = is_codec_present(f.acodec.as_deref());
        if !has_video && !has_audio {
            continue;
        }

        let ext = f
            .ext
            .as_deref()
            .and_then(sanitize_extension)
            .unwrap_or_else(|| String::from("mp4"));
        let resolution = f
            .height
            .map(|h| format!("{h}p"))
            .or_else(|| f.resolution.clone().filter(|r| r != "audio only"));
        let label = if has_video {
            let res_tag = resolution.as_deref().unwrap_or("video");
            let audio_tag = if has_audio { "" } else { " (no audio)" };
            format!("{res_tag} {}{audio_tag}", ext.to_ascii_uppercase())
        } else {
            format!("Audio {}", ext.to_ascii_uppercase())
        };

        let height_rank = f.height.unwrap_or(0);
        let tbr_rank = f.tbr.unwrap_or(0.0).max(0.0) as u64;

        sortable.push((
            has_video && has_audio,
            height_rank,
            tbr_rank,
            FormatOption {
                format_id: id.to_string(),
                ext,
                resolution,
                fps: f.fps,
                vcodec: f.vcodec.clone().filter(|c| c != "none"),
                acodec: f.acodec.clone().filter(|c| c != "none"),
                filesize_approx: f.filesize.or(f.filesize_approx),
                has_video,
                has_audio,
                label,
            },
        ));
    }

    sortable.sort_by(|a, b| {
        b.3.has_video
            .cmp(&a.3.has_video)
            .then_with(|| b.0.cmp(&a.0))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });

    sortable.into_iter().map(|(_, _, _, opt)| opt).collect()
}

fn infer_ytdlp_kind(
    formats: &[FormatOption],
    ext: Option<&str>,
    url: &str,
    extractor: Option<&str>,
) -> MediaKind {
    if !formats.is_empty() && formats.iter().all(|f| !f.has_video && f.has_audio) {
        return MediaKind::Audio;
    }
    if ext.is_some_and(|e| e.eq_ignore_ascii_case("gif")) || is_gif_like_source(url, extractor) {
        return MediaKind::Gif;
    }
    if ext.is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "mp3" | "m4a" | "opus" | "ogg" | "flac" | "wav"
        )
    }) {
        return MediaKind::Audio;
    }
    MediaKind::Video
}

pub fn parse_ytdlp_json(raw: &str, source_url: &str) -> DlyResult<InspectResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DlyError::UnsupportedUrl(format!(
            "yt-dlp returned empty metadata for {source_url}"
        )));
    }

    let root: YtDlpRawRoot = serde_json::from_str(trimmed)?;
    let parsed_source = url::Url::parse(source_url).ok();
    let site = parsed_source
        .as_ref()
        .map(extract_site_host)
        .or_else(|| root.extractor_key.clone())
        .unwrap_or_else(|| String::from("yt-dlp"));

    let is_playlist = root.kind.as_deref() == Some("playlist") || !root.entries.is_empty();

    if is_playlist {
        let mut items = Vec::new();
        for (idx, maybe_entry) in root.entries.into_iter().enumerate() {
            let Some(entry) = maybe_entry else {
                continue;
            };
            let entry_url = entry
                .webpage_url
                .or(entry.url)
                .or(entry.original_url)
                .map(|s| s.trim().to_string())
                .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                .unwrap_or_else(|| source_url.to_string());
            let formats = build_format_options(&entry.formats);
            let ext = entry.ext.as_deref().and_then(sanitize_extension);
            let kind = infer_ytdlp_kind(
                &formats,
                ext.as_deref(),
                &entry_url,
                entry.extractor_key.as_deref(),
            );
            items.push(InspectItem {
                id: entry.id.unwrap_or_else(|| format!("entry-{}", idx + 1)),
                index: items.len() + 1,
                title: entry
                    .title
                    .unwrap_or_else(|| format!("Item {}", items.len() + 1)),
                url: entry_url,
                thumbnail: entry.thumbnail,
                media_kind: kind,
                ext,
                width: entry.width,
                height: entry.height,
                duration_secs: entry.duration,
                filesize_approx: entry.filesize.or(entry.filesize_approx),
                is_selected: true,
                formats,
                headers: HashMap::new(),
            });
        }

        if items.is_empty() {
            return Err(DlyError::UnsupportedUrl(format!(
                "No downloadable entries found in playlist {source_url}"
            )));
        }

        let title = root
            .title
            .unwrap_or_else(|| format!("Playlist ({} items)", items.len()));

        return Ok(InspectResult {
            source_url: source_url.to_string(),
            site,
            title,
            tier: EngineTier::YtDlp,
            is_collection: items.len() > 1,
            thumbnail: root.thumbnail.or_else(|| items[0].thumbnail.clone()),
            duration_secs: root.duration,
            formats: Vec::new(),
            items,
            warnings: Vec::new(),
            chapters: Vec::new(),
            subtitles: Vec::new(),
            uploader: root.uploader.or(root.channel),
            upload_date: root.upload_date,
            description: root.description.map(|d| d.chars().take(600).collect()),
            is_playlist_url: true,
            auth_required_hint: false,
        });
    }

    let formats = build_format_options(&root.formats);
    let chapters: Vec<ChapterInfo> = root
        .chapters
        .into_iter()
        .filter_map(|c| {
            let start = c.start_time?;
            let end = c.end_time.unwrap_or(start);
            Some(ChapterInfo {
                title: c.title.unwrap_or_else(|| String::from("Chapter")),
                start_time: start,
                end_time: end,
            })
        })
        .collect();

    let mut subtitles: Vec<SubtitleTrack> = Vec::new();
    let mut seen_langs = HashSet::new();
    let mut sub_keys: Vec<String> = root.subtitles.keys().cloned().collect();
    sub_keys.sort();
    for lang in sub_keys {
        if lang == "live_chat" {
            continue;
        }
        if seen_langs.insert(lang.clone()) {
            let name = root
                .subtitles
                .get(&lang)
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|obj| obj.get("name"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            subtitles.push(SubtitleTrack {
                lang,
                name,
                is_auto: false,
            });
        }
    }
    let mut auto_keys: Vec<String> = root.automatic_captions.keys().cloned().collect();
    auto_keys.sort();
    for lang in auto_keys {
        if lang == "live_chat" {
            continue;
        }
        if seen_langs.insert(lang.clone()) {
            subtitles.push(SubtitleTrack {
                lang,
                name: None,
                is_auto: true,
            });
        }
    }
    let ext = root.ext.as_deref().and_then(sanitize_extension);
    let item_url = root
        .webpage_url
        .or(root.original_url)
        .unwrap_or_else(|| source_url.to_string());
    let kind = infer_ytdlp_kind(
        &formats,
        ext.as_deref(),
        &item_url,
        root.extractor_key.as_deref(),
    );
    let title = root.title.unwrap_or_else(|| String::from("Media"));

    let item = InspectItem {
        id: root.id.unwrap_or_else(|| String::from("ytdlp-0")),
        index: 1,
        title: title.clone(),
        url: item_url,
        thumbnail: root.thumbnail.clone(),
        media_kind: kind,
        ext,
        width: root.width,
        height: root.height,
        duration_secs: root.duration,
        filesize_approx: root.filesize.or(root.filesize_approx),
        is_selected: true,
        formats: formats.clone(),
        headers: HashMap::new(),
    };

    Ok(InspectResult {
        source_url: source_url.to_string(),
        site,
        title,
        tier: EngineTier::YtDlp,
        is_collection: false,
        thumbnail: root.thumbnail,
        duration_secs: root.duration,
        formats,
        items: vec![item],
        warnings: Vec::new(),
        chapters,
        subtitles,
        uploader: root.uploader.or(root.channel),
        upload_date: root.upload_date,
        description: root.description.map(|d| d.chars().take(600).collect()),
        is_playlist_url: is_playlist_like_url(source_url),
        auth_required_hint: false,
    })
}

pub fn build_common_args(
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
) -> Vec<String> {
    let mut args = vec![String::from("--newline"), String::from("--no-warnings")];

    if let Some(ffmpeg) = ffmpeg_path {
        if let Some(dir) = ffmpeg.parent() {
            args.push(String::from("--ffmpeg-location"));
            args.push(dir.to_string_lossy().into_owned());
        }
    }

    if let Some(rt) = js_runtime {
        args.push(String::from("--js-runtimes"));
        let path_str = rt.path.to_string_lossy().replace('\\', "/");
        args.push(format!("{}:{path_str}", rt.kind));
    }

    if let Some(cookie_file) = &auth.cookie_file {
        args.push(String::from("--cookies"));
        args.push(cookie_file.to_string_lossy().into_owned());
    } else if let Some(browser) = auth
        .cookies_from_browser
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push(String::from("--cookies-from-browser"));
        args.push(browser.to_string());
    }

    for (k, v) in sanitize_request_headers(headers) {
        args.push(String::from("--add-header"));
        args.push(format!("{k}:{v}"));
    }

    args
}

#[allow(clippy::too_many_arguments)]
async fn run_inspect_ytdlp_once(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    timeout_secs: u64,
    single_video_only: Option<bool>,
    extra_extractor_args: Option<&str>,
) -> Result<InspectResult, (Option<String>, DlyError)> {
    let mut cmd = Command::new(ytdlp_path);
    cmd.args(build_common_args(ffmpeg_path, js_runtime, headers, auth));
    if let Some(ext_args) = extra_extractor_args {
        cmd.args(["--extractor-args", ext_args]);
    }
    let treat_as_single = single_video_only.unwrap_or_else(|| is_single_watch_url(url));
    cmd.arg("-J");
    if treat_as_single {
        cmd.arg("--no-playlist");
    } else if is_playlist_like_url(url) {
        cmd.arg("--flat-playlist");
    } else {
        cmd.arg("--no-playlist");
    }
    cmd.args(["--", url])
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(timeout_secs.max(5)), cmd.output())
        .await
        .map_err(|_| {
            (
                None,
                DlyError::Extraction("yt-dlp inspection timed out".to_string()),
            )
        })?
        .map_err(|e| (None, DlyError::Io(e)))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let err = classify_error_text(&stderr, url);
        return Err((Some(stderr), err));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_ytdlp_json(&stdout, url).map_err(|e| (None, e))
}

#[allow(clippy::too_many_arguments)]
pub async fn inspect_ytdlp(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    timeout_secs: u64,
) -> DlyResult<InspectResult> {
    inspect_ytdlp_with_mode(
        ytdlp_path,
        ffmpeg_path,
        js_runtime,
        url,
        headers,
        auth,
        timeout_secs,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn inspect_ytdlp_with_mode(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    timeout_secs: u64,
    single_video_only: Option<bool>,
) -> DlyResult<InspectResult> {
    let first = run_inspect_ytdlp_once(
        ytdlp_path,
        ffmpeg_path,
        js_runtime,
        url,
        headers,
        auth,
        timeout_secs,
        single_video_only,
        None,
    )
    .await;

    let (first_stderr, first_err) = match first {
        Ok(res) => return Ok(res),
        Err(pair) => pair,
    };

    let mut active_rt = js_runtime;
    let mut last_stderr = first_stderr;
    let mut last_err = first_err;

    // Fallback (b): older yt-dlp without --js-runtimes support
    if let Some(ref stderr) = last_stderr {
        if active_rt.is_some() && is_unsupported_js_runtimes_error(stderr) {
            active_rt = None;
            match run_inspect_ytdlp_once(
                ytdlp_path,
                ffmpeg_path,
                None,
                url,
                headers,
                auth,
                timeout_secs,
                single_video_only,
                None,
            )
            .await
            {
                Ok(res) => return Ok(res),
                Err((s, e)) => {
                    last_stderr = s;
                    last_err = e;
                }
            }
        }
    }

    // Fallback (c): YouTube player_client fallback on HTTP 403 / SABR / challenge errors
    if let Some(ref stderr) = last_stderr {
        if (url.contains("youtube.com") || url.contains("youtu.be"))
            && is_transient_stream_403(stderr)
            && !is_auth_required_error(stderr)
        {
            match run_inspect_ytdlp_once(
                ytdlp_path,
                ffmpeg_path,
                active_rt,
                url,
                headers,
                auth,
                timeout_secs,
                single_video_only,
                Some("youtube:player_client=default,mweb"),
            )
            .await
            {
                Ok(res) => return Ok(res),
                Err((_, e)) => return Err(e),
            }
        }
    }

    Err(last_err)
}

#[allow(clippy::too_many_arguments)]
async fn run_download_ytdlp_once<P, C, L>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    output_dir: &Path,
    opts: &YtDlpDownloadOptions,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    extra_extractor_args: Option<&str>,
    on_pid: &mut P,
    on_progress: &C,
    on_log: &L,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<Vec<PathBuf>, (Option<String>, DlyError)>
where
    P: FnMut(u32) + Send,
    C: Fn(ProgressUpdate) + Send + Sync,
    L: Fn(String) + Send + Sync,
{
    if *cancel_rx.borrow() {
        return Err((None, DlyError::Cancelled));
    }

    tokio::fs::create_dir_all(output_dir)
        .await
        .map_err(|e| (None, DlyError::Io(e)))?;

    let stage_name = opts
        .job_tag
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            format!(
                ".dly-stage-{}",
                s.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                    .collect::<String>()
            )
        })
        .unwrap_or_else(|| format!(".dly-stage-{}", uuid::Uuid::new_v4()));
    let stage_dir = output_dir.join(stage_name);
    tokio::fs::create_dir_all(&stage_dir)
        .await
        .map_err(|e| (None, DlyError::Io(e)))?;

    let out_tmpl = opts
        .filename_template
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(to_ytdlp_output_template)
        .unwrap_or_else(|| String::from("%(title).120s [%(id)s].%(ext)s"));

    let mut args = build_common_args(ffmpeg_path, js_runtime, headers, auth);
    if let Some(ext_args) = extra_extractor_args {
        args.push(String::from("--extractor-args"));
        args.push(ext_args.to_string());
    }
    args.extend([
        String::from("--no-simulate"),
        String::from("--progress"),
        String::from("--progress-template"),
        String::from("dly:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes,progress.total_bytes_estimate)s"),
        String::from("--print"),
        String::from("before_dl:dly-pre:%(filepath)s"),
        String::from("--print"),
        String::from("after_move:dly-out:%(filepath)s"),
        String::from("-P"),
        stage_dir.to_string_lossy().into_owned(),
        String::from("-o"),
        out_tmpl,
        String::from("--windows-filenames"),
    ]);

    if opts.single_video_only || is_single_watch_url(url) {
        args.push(String::from("--no-playlist"));
    }
    if opts.resume {
        args.push(String::from("--continue"));
    }
    if let Some(rate) = opts
        .limit_rate
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push(String::from("--limit-rate"));
        args.push(rate.to_string());
    }
    if let (Some(start), Some(end)) = (
        opts.clip_start
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        opts.clip_end
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        args.push(String::from("--download-sections"));
        args.push(format!("*{start}-{end}"));
        if ffmpeg_path.is_some() {
            args.push(String::from("--force-keyframes-at-cuts"));
        }
    }
    if let Some(sb) = opts
        .sponsorblock_remove
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push(String::from("--sponsorblock-remove"));
        args.push(sb.to_string());
    }
    if opts.split_chapters {
        args.push(String::from("--split-chapters"));
    }
    if let Some(langs) = opts
        .subtitle_langs
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.extend([
            String::from("--write-subs"),
            String::from("--write-auto-subs"),
            String::from("--sub-langs"),
            langs.to_string(),
            String::from("--convert-subs"),
            String::from("srt"),
        ]);
        if opts.embed_subs {
            args.push(String::from("--embed-subs"));
        }
    }
    if opts.embed_metadata && ffmpeg_path.is_some() {
        args.push(String::from("--embed-metadata"));
    }
    if opts.embed_thumbnail && ffmpeg_path.is_some() {
        args.push(String::from("--embed-thumbnail"));
    }

    if let Some(fmt) = opts
        .format_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push(String::from("-f"));
        args.push(fmt.to_string());
    } else {
        args.push(String::from("-f"));
        args.push(if ffmpeg_path.is_some() {
            String::from("bv*+ba/b")
        } else {
            String::from("b/best")
        });
    }

    args.push(String::from("--"));
    args.push(url.to_string());

    let mut cmd = Command::new(ytdlp_path);
    cmd.args(args)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| (None, DlyError::Io(e)))?;
    let child_pid = child.id();
    if let Some(pid) = child_pid {
        on_pid(pid);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let (err_tx, mut err_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let stderr_handle = tokio::spawn(async move {
        let mut collected = String::new();
        if let Some(err_stream) = stderr {
            let mut reader = BufReader::new(err_stream);
            let mut buf = Vec::new();
            while let Ok(Some(line)) = read_lossy_line(&mut reader, &mut buf).await {
                let _ = err_tx.send(line.clone());
                if collected.len() < 4096 {
                    collected.push_str(&line);
                    collected.push('\n');
                }
            }
        }
        collected
    });

    let mut printed_paths: Vec<PathBuf> = Vec::new();
    let mut pre_paths: Vec<PathBuf> = Vec::new();
    let mut stdout_reader = stdout.map(BufReader::new);
    let mut stdout_buf = Vec::new();

    loop {
        while let Ok(err_line) = err_rx.try_recv() {
            on_log(format!("[stderr] {err_line}"));
        }
        if *cancel_rx.borrow() {
            if let Some(pid) = child_pid {
                kill_process_tree(pid).await;
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err((None, DlyError::Cancelled));
        }

        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    if let Some(pid) = child_pid {
                        kill_process_tree(pid).await;
                    }
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err((None, DlyError::Cancelled));
                }
            }
            line_res = async {
                match &mut stdout_reader {
                    Some(reader) => read_lossy_line(reader, &mut stdout_buf).await,
                    None => Ok(None),
                }
            } => {
                match line_res.map_err(|e| (None, DlyError::Io(e)))? {
                    Some(line) => {
                        if let Some(raw_out) = line.trim().strip_prefix("dly-out:") {
                            let path = PathBuf::from(raw_out.trim());
                            if !path.as_os_str().is_empty() && !printed_paths.contains(&path) {
                                printed_paths.push(path);
                            }
                        } else if let Some(raw_pre) = line.trim().strip_prefix("dly-pre:") {
                            let path = PathBuf::from(raw_pre.trim());
                            if !path.as_os_str().is_empty() && !pre_paths.contains(&path) {
                                pre_paths.push(path);
                            }
                        } else if let Some(tick) = parse_progress_line(&line) {
                            on_progress(ProgressUpdate {
                                percent: tick.percent.clamp(0.0, 100.0),
                                speed: tick.speed,
                                eta: tick.eta,
                                bytes_downloaded: tick.bytes_downloaded.unwrap_or(0),
                                bytes_total: tick.bytes_total,
                                stage: Some(String::from("downloading")),
                            });
                        } else if !line.trim().is_empty() {
                            on_log(line);
                        }
                    }
                    None => break,
                }
            }
        }
    }

    let status = child.wait().await.map_err(|e| (None, DlyError::Io(e)))?;
    let stderr_text = stderr_handle.await.unwrap_or_default();
    while let Ok(err_line) = err_rx.try_recv() {
        on_log(format!("[stderr] {err_line}"));
    }

    if !status.success() {
        let err = classify_error_text(&stderr_text, url);
        return Err((Some(stderr_text), err));
    }

    let mut stage_files: Vec<PathBuf> = printed_paths
        .into_iter()
        .chain(pre_paths)
        .filter(|p| p.is_file())
        .collect();
    if stage_files.is_empty() {
        stage_files = collect_stage_files(&stage_dir);
    } else {
        // Also capture any extra split-chapter or sidecar files in the isolated stage dir.
        for extra in collect_stage_files(&stage_dir) {
            if !stage_files.contains(&extra) {
                stage_files.push(extra);
            }
        }
    }

    if stage_files.is_empty() {
        let _ = tokio::fs::remove_dir_all(&stage_dir).await;
        return Err((
            Some(stderr_text),
            DlyError::Extraction(format!(
                "yt-dlp exited successfully but no file found in {}",
                stage_dir.display()
            )),
        ));
    }

    let mut final_paths = Vec::new();
    let mut sidecar_paths = Vec::new();
    for src in stage_files {
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let is_sidecar = matches!(ext.as_deref(), Some("srt" | "vtt" | "ass" | "lrc"));
        let stem = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("download");
        let dest = unique_output_path(output_dir, stem, ext.as_deref());
        if tokio::fs::rename(&src, &dest).await.is_ok() {
            if is_sidecar {
                sidecar_paths.push(dest);
            } else {
                final_paths.push(dest);
            }
        }
    }
    let _ = tokio::fs::remove_dir_all(&stage_dir).await;

    if final_paths.is_empty() {
        final_paths = sidecar_paths;
    }

    Ok(final_paths)
}

#[allow(clippy::too_many_arguments)]
pub async fn download_ytdlp<P, C>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    output_dir: &Path,
    format_id: Option<&str>,
    filename_template: Option<&str>,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    on_pid: P,
    on_progress: C,
    cancel_rx: watch::Receiver<bool>,
) -> DlyResult<PathBuf>
where
    P: FnMut(u32) + Send,
    C: Fn(ProgressUpdate) + Send + Sync,
{
    let opts = YtDlpDownloadOptions {
        format_id: format_id.map(str::to_string),
        filename_template: filename_template.map(str::to_string),
        ..Default::default()
    };
    let paths = download_ytdlp_multi(
        ytdlp_path,
        ffmpeg_path,
        js_runtime,
        url,
        output_dir,
        &opts,
        headers,
        auth,
        on_pid,
        on_progress,
        |_| {},
        cancel_rx,
    )
    .await?;
    paths
        .into_iter()
        .next()
        .ok_or_else(|| DlyError::Extraction(format!("yt-dlp produced no output for {url}")))
}

#[allow(clippy::too_many_arguments)]
pub async fn download_ytdlp_multi<P, C, L>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    output_dir: &Path,
    opts: &YtDlpDownloadOptions,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    mut on_pid: P,
    on_progress: C,
    on_log: L,
    cancel_rx: watch::Receiver<bool>,
) -> DlyResult<Vec<PathBuf>>
where
    P: FnMut(u32) + Send,
    C: Fn(ProgressUpdate) + Send + Sync,
    L: Fn(String) + Send + Sync,
{
    let first = run_download_ytdlp_once(
        ytdlp_path,
        ffmpeg_path,
        js_runtime,
        url,
        output_dir,
        opts,
        headers,
        auth,
        None,
        &mut on_pid,
        &on_progress,
        &on_log,
        cancel_rx.clone(),
    )
    .await;

    let (first_stderr, first_err) = match first {
        Ok(paths) => return Ok(paths),
        Err(pair) => pair,
    };

    let mut active_rt = js_runtime;
    let mut last_stderr = first_stderr;
    let mut last_err = first_err;

    if let Some(ref stderr) = last_stderr {
        if active_rt.is_some() && is_unsupported_js_runtimes_error(stderr) {
            on_log("[dly] retrying without --js-runtimes for older yt-dlp".to_string());
            active_rt = None;
            match run_download_ytdlp_once(
                ytdlp_path,
                ffmpeg_path,
                None,
                url,
                output_dir,
                opts,
                headers,
                auth,
                None,
                &mut on_pid,
                &on_progress,
                &on_log,
                cancel_rx.clone(),
            )
            .await
            {
                Ok(paths) => return Ok(paths),
                Err((s, e)) => {
                    last_stderr = s;
                    last_err = e;
                }
            }
        }
    }

    if let Some(ref stderr) = last_stderr {
        if (url.contains("youtube.com") || url.contains("youtu.be"))
            && is_transient_stream_403(stderr)
            && !is_auth_required_error(stderr)
        {
            on_log("[dly] retrying with YouTube fallback player client (default,mweb)".to_string());
            return run_download_ytdlp_once(
                ytdlp_path,
                ffmpeg_path,
                active_rt,
                url,
                output_dir,
                opts,
                headers,
                auth,
                Some("youtube:player_client=default,mweb"),
                &mut on_pid,
                &on_progress,
                &on_log,
                cancel_rx,
            )
            .await
            .map_err(|(_, retry_err)| retry_err);
        }
    }

    Err(last_err)
}

fn collect_stage_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if matches!(ext.as_deref(), Some("part" | "ytdl" | "temp")) {
            continue;
        }
        files.push(path);
    }
    files.sort();
    files
}
