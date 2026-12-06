use crate::engine::{
    classify_error_text, extract_site_host, parse_progress_line, sanitize_request_headers,
    EngineTier, FormatOption, InspectItem, InspectResult, ProgressUpdate, RequestAuth,
};
use crate::error::{DlyError, DlyResult};
use crate::paths::{sanitize_extension, MediaKind};
use crate::process::{configure_background_command, kill_process_tree};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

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
        });
    }

    let formats = build_format_options(&root.formats);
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
        args.push(format!("{}:{}", rt.kind, rt.path.to_string_lossy()));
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

async fn run_inspect_ytdlp_once(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    timeout_secs: u64,
) -> Result<InspectResult, (Option<String>, DlyError)> {
    let mut cmd = Command::new(ytdlp_path);
    cmd.args(build_common_args(ffmpeg_path, js_runtime, headers, auth))
        .args(["-J", "--flat-playlist", "--", url])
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

pub async fn inspect_ytdlp(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    timeout_secs: u64,
) -> DlyResult<InspectResult> {
    match run_inspect_ytdlp_once(
        ytdlp_path,
        ffmpeg_path,
        js_runtime,
        url,
        headers,
        auth,
        timeout_secs,
    )
    .await
    {
        Ok(res) => Ok(res),
        Err((Some(stderr), _err))
            if js_runtime.is_some() && is_unsupported_js_runtimes_error(&stderr) =>
        {
            run_inspect_ytdlp_once(
                ytdlp_path,
                ffmpeg_path,
                None,
                url,
                headers,
                auth,
                timeout_secs,
            )
            .await
            .map_err(|(_, retry_err)| retry_err)
        }
        Err((_, err)) => Err(err),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_download_ytdlp_once<P, C>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    js_runtime: Option<&JsRuntimeSpec>,
    url: &str,
    output_dir: &Path,
    format_id: Option<&str>,
    filename_template: Option<&str>,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    on_pid: &mut P,
    on_progress: &C,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<PathBuf, (Option<String>, DlyError)>
where
    P: FnMut(u32) + Send,
    C: Fn(ProgressUpdate) + Send + Sync,
{
    if *cancel_rx.borrow() {
        return Err((None, DlyError::Cancelled));
    }

    tokio::fs::create_dir_all(output_dir)
        .await
        .map_err(|e| (None, DlyError::Io(e)))?;

    let mut args = build_common_args(ffmpeg_path, js_runtime, headers, auth);
    args.extend([
        String::from("--no-simulate"),
        String::from("--progress"),
        String::from("--progress-template"),
        String::from("dly:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s"),
        String::from("--print"),
        String::from("after_move:dly-out:%(filepath)s"),
        String::from("-P"),
        output_dir.to_string_lossy().into_owned(),
        String::from("-o"),
        filename_template
            .unwrap_or("%(title).120s [%(id)s].%(ext)s")
            .to_string(),
        String::from("--windows-filenames"),
        String::from("--no-overwrites"),
    ]);

    if let Some(fmt) = format_id.map(str::trim).filter(|s| !s.is_empty()) {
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

    let stderr_handle = tokio::spawn(async move {
        let mut collected = String::new();
        if let Some(err_stream) = stderr {
            let mut reader = BufReader::new(err_stream);
            let mut buf = Vec::new();
            while let Ok(Some(line)) = read_lossy_line(&mut reader, &mut buf).await {
                if collected.len() < 4096 {
                    collected.push_str(&line);
                    collected.push('\n');
                }
            }
        }
        collected
    });

    let mut printed_path: Option<PathBuf> = None;
    let mut stdout_reader = stdout.map(BufReader::new);
    let mut stdout_buf = Vec::new();

    loop {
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
                            if !path.as_os_str().is_empty() {
                                printed_path = Some(path);
                            }
                        } else if let Some(tick) = parse_progress_line(&line) {
                            on_progress(ProgressUpdate {
                                percent: tick.percent.clamp(0.0, 100.0),
                                speed: tick.speed,
                                eta: tick.eta,
                                bytes_downloaded: 0,
                                bytes_total: None,
                                stage: Some(String::from("downloading")),
                            });
                        }
                    }
                    None => break,
                }
            }
        }
    }

    let status = child.wait().await.map_err(|e| (None, DlyError::Io(e)))?;
    let stderr_text = stderr_handle.await.unwrap_or_default();

    if !status.success() {
        let err = classify_error_text(&stderr_text, url);
        return Err((Some(stderr_text), err));
    }

    if let Some(path) = printed_path.filter(|p| p.is_file()) {
        return Ok(path);
    }

    find_newest_file(output_dir).ok_or_else(|| {
        (
            Some(stderr_text),
            DlyError::Extraction(format!(
                "yt-dlp exited successfully but no file found in {}",
                output_dir.display()
            )),
        )
    })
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
    mut on_pid: P,
    on_progress: C,
    cancel_rx: watch::Receiver<bool>,
) -> DlyResult<PathBuf>
where
    P: FnMut(u32) + Send,
    C: Fn(ProgressUpdate) + Send + Sync,
{
    match run_download_ytdlp_once(
        ytdlp_path,
        ffmpeg_path,
        js_runtime,
        url,
        output_dir,
        format_id,
        filename_template,
        headers,
        auth,
        &mut on_pid,
        &on_progress,
        cancel_rx.clone(),
    )
    .await
    {
        Ok(path) => Ok(path),
        Err((Some(stderr), _err))
            if js_runtime.is_some() && is_unsupported_js_runtimes_error(&stderr) =>
        {
            run_download_ytdlp_once(
                ytdlp_path,
                ffmpeg_path,
                None,
                url,
                output_dir,
                format_id,
                filename_template,
                headers,
                auth,
                &mut on_pid,
                &on_progress,
                cancel_rx,
            )
            .await
            .map_err(|(_, retry_err)| retry_err)
        }
        Err((_, err)) => Err(err),
    }
}

fn find_newest_file(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) == Some("part") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(mtime) = meta.modified() {
                if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                    best = Some((mtime, path));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}
