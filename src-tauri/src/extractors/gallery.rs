use crate::engine::{
    classify_error_text, extract_site_host, filename_from_url, infer_media_kind,
    sanitize_request_headers, EngineTier, InspectItem, InspectResult, ProgressUpdate, RequestAuth,
};
use crate::error::{DlyError, DlyResult};
use crate::paths::{sanitize_extension, MediaKind};
use crate::process::{configure_background_command, kill_process_tree};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

async fn read_lossy_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    buf.clear();
    let n = reader.read_until(b'\n', buf).await?;
    if n == 0 {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8_lossy(buf)
            .trim_end_matches(['\r', '\n'])
            .to_string(),
    ))
}

/// Parses `gallery-dl -j` JSON output (array of `[code, ...]` tuples).
pub fn parse_gallery_dl_json(raw: &str, source_url: &str) -> DlyResult<InspectResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DlyError::UnsupportedUrl(format!(
            "gallery-dl returned empty metadata for {source_url}"
        )));
    }

    let tuples: Vec<Value> = serde_json::from_str(trimmed)?;
    let parsed_source = url::Url::parse(source_url).ok();
    let mut site = parsed_source
        .as_ref()
        .map(extract_site_host)
        .unwrap_or_else(|| String::from("gallery-dl"));
    let mut collection_title: Option<String> = None;
    let mut items = Vec::new();

    for entry in tuples {
        let Some(arr) = entry.as_array() else {
            continue;
        };
        let code = arr.first().and_then(|v| v.as_i64()).unwrap_or(0);
        if code == 2 {
            if let Some(meta) = arr.get(1).and_then(|v| v.as_object()) {
                if collection_title.is_none() {
                    collection_title = pick_str(meta, &["title", "description", "post_id", "id"]);
                }
                if let Some(cat) = pick_str(meta, &["category"]) {
                    site = cat;
                }
            }
            continue;
        }
        if code != 3 {
            continue;
        }
        let Some(asset_url) = arr
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        else {
            continue;
        };

        let meta = arr.get(2).and_then(|v| v.as_object());
        let parsed_asset_url = url::Url::parse(asset_url).ok();
        let (url_stem, url_ext) = parsed_asset_url
            .as_ref()
            .map(filename_from_url)
            .unwrap_or_else(|| (String::from("item"), None));

        let ext = meta
            .and_then(|m| pick_str(m, &["extension", "ext"]))
            .and_then(|e| sanitize_extension(&e))
            .or(url_ext);
        let kind = infer_media_kind(None, ext.as_deref()).unwrap_or(MediaKind::Image);

        let title = meta
            .and_then(|m| pick_str(m, &["filename", "title", "id"]))
            .unwrap_or_else(|| url_stem.clone());
        let width = meta
            .and_then(|m| m.get("width").and_then(|v| v.as_u64()))
            .map(|n| n as u32);
        let height = meta
            .and_then(|m| m.get("height").and_then(|v| v.as_u64()))
            .map(|n| n as u32);
        let thumbnail = meta
            .and_then(|m| pick_str(m, &["thumbnail", "preview_url"]))
            .or_else(|| {
                if matches!(kind, MediaKind::Image | MediaKind::Gif) {
                    Some(asset_url.to_string())
                } else {
                    None
                }
            });

        if collection_title.is_none() {
            collection_title = meta.and_then(|m| pick_str(m, &["title", "album", "username"]));
        }

        let mut item_headers = HashMap::new();
        item_headers.insert(String::from("Referer"), source_url.to_string());

        let idx = items.len() + 1;
        items.push(InspectItem {
            id: format!("gdl-{idx}"),
            index: idx,
            title,
            url: asset_url.to_string(),
            thumbnail,
            media_kind: kind,
            ext,
            width,
            height,
            duration_secs: None,
            filesize_approx: meta.and_then(|m| m.get("filesize").and_then(|v| v.as_u64())),
            is_selected: true,
            formats: Vec::new(),
            headers: item_headers,
        });
    }

    if items.is_empty() {
        return Err(DlyError::UnsupportedUrl(format!(
            "No downloadable media items found by gallery-dl for {source_url}"
        )));
    }

    let title =
        collection_title.unwrap_or_else(|| format!("{site} gallery ({} items)", items.len()));

    Ok(InspectResult {
        source_url: source_url.to_string(),
        site,
        title,
        tier: EngineTier::GalleryDl,
        is_collection: items.len() > 1,
        thumbnail: items[0].thumbnail.clone(),
        duration_secs: None,
        formats: Vec::new(),
        items,
        warnings: Vec::new(),
        chapters: Vec::new(),
        subtitles: Vec::new(),
        uploader: None,
        upload_date: None,
        description: None,
        is_playlist_url: false,
        auth_required_hint: false,
    })
}

fn pick_str(map: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(val) = map.get(*k) {
            if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                return Some(s.to_string());
            }
            if let Some(n) = val.as_i64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

fn append_common_args(
    args: &mut Vec<String>,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
) {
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
        args.push(String::from("-o"));
        args.push(format!("headers.{k}={v}"));
    }
}

pub async fn inspect_gallery_dl(
    gdl_path: &Path,
    url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    max_items: usize,
    timeout_secs: u64,
) -> DlyResult<InspectResult> {
    let mut args = vec![
        String::from("-j"),
        String::from("--range"),
        format!("1-{}", max_items.max(1)),
    ];
    append_common_args(&mut args, headers, auth);
    args.push(String::from("--"));
    args.push(url.to_string());

    let mut cmd = Command::new(gdl_path);
    cmd.args(args)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(timeout_secs.max(5)), cmd.output())
        .await
        .map_err(|_| DlyError::Extraction("gallery-dl inspection timed out".to_string()))??;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(classify_error_text(&stderr, url));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_gallery_dl_json(&stdout, url)
}

#[allow(clippy::too_many_arguments)]
pub async fn download_gallery_dl<P, C>(
    gdl_path: &Path,
    url: &str,
    output_dir: &Path,
    range: Option<&str>,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    on_pid: P,
    on_progress: C,
    mut cancel_rx: watch::Receiver<bool>,
) -> DlyResult<Vec<PathBuf>>
where
    P: FnOnce(u32) + Send,
    C: Fn(ProgressUpdate) + Send + Sync,
{
    if *cancel_rx.borrow() {
        return Err(DlyError::Cancelled);
    }

    tokio::fs::create_dir_all(output_dir).await?;

    let mut args = vec![
        String::from("-D"),
        output_dir.to_string_lossy().into_owned(),
    ];
    if let Some(r) = range.map(str::trim).filter(|s| !s.is_empty()) {
        args.push(String::from("--range"));
        args.push(r.to_string());
    }
    append_common_args(&mut args, headers, auth);
    args.push(String::from("--"));
    args.push(url.to_string());

    let mut cmd = Command::new(gdl_path);
    cmd.args(args)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let mut child = cmd.spawn()?;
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

    let mut downloaded_paths = Vec::new();
    let mut stdout_reader = stdout.map(BufReader::new);
    let mut stdout_buf = Vec::new();

    loop {
        if *cancel_rx.borrow() {
            if let Some(pid) = child_pid {
                kill_process_tree(pid).await;
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(DlyError::Cancelled);
        }

        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    if let Some(pid) = child_pid {
                        kill_process_tree(pid).await;
                    }
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err(DlyError::Cancelled);
                }
            }
            line_res = async {
                match &mut stdout_reader {
                    Some(reader) => read_lossy_line(reader, &mut stdout_buf).await,
                    None => Ok(None),
                }
            } => {
                match line_res? {
                    Some(line) => {
                        let cleaned = line.trim().trim_start_matches("# ");
                        if !cleaned.is_empty() {
                            let candidate = PathBuf::from(cleaned);
                            if candidate.is_file() {
                                downloaded_paths.push(candidate);
                                on_progress(ProgressUpdate {
                                    percent: 0.0,
                                    speed: None,
                                    eta: None,
                                    bytes_downloaded: downloaded_paths.len() as u64,
                                    bytes_total: None,
                                    stage: Some(format!("downloaded {}", downloaded_paths.len())),
                                });
                            }
                        }
                    }
                    None => break,
                }
            }
        }
    }

    let status = child.wait().await?;
    let stderr_text = stderr_handle.await.unwrap_or_default();

    if !status.success() {
        return Err(classify_error_text(&stderr_text, url));
    }

    Ok(downloaded_paths)
}
