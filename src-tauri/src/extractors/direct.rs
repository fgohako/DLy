use crate::engine::{
    ext_from_content_type, extract_site_host, filename_from_url, format_eta, format_speed,
    infer_media_kind, is_streaming_manifest, parse_content_disposition_filename,
    sanitize_request_headers, split_stem_ext, DownloadOutcome, EngineTier, InspectItem,
    InspectResult, ProgressUpdate, RequestAuth,
};
use crate::error::{DlyError, DlyResult};
use crate::paths::{clamp_filename_for_dir, unique_output_path, MediaKind, SAFE_MAX_PATH_CHARS};
use futures_util::StreamExt;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH,
    CONTENT_RANGE, CONTENT_TYPE, COOKIE, RANGE,
};
use reqwest::StatusCode;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::{watch, Mutex};

#[derive(Debug, Clone)]
pub struct DirectProbe {
    pub url: url::Url,
    pub media_kind: MediaKind,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub accepts_ranges: bool,
    pub stem: String,
    pub ext: Option<String>,
}

pub struct DirectDownloadRequest {
    pub url: url::Url,
    pub output_dir: PathBuf,
    pub stem_hint: Option<String>,
    pub ext_hint: Option<String>,
    pub media_kind: MediaKind,
    pub headers: HashMap<String, String>,
    pub cookie_header: Option<String>,
    pub resume: bool,
    pub target_override: Option<PathBuf>,
    pub connections: usize,
    pub speed_limit_bps: Option<u64>,
    pub min_segment_bytes: Option<u64>,
}

const DEFAULT_MIN_SEGMENT_BYTES: u64 = 512 * 1024;

struct RateLimiter {
    limit_bps: u64,
    next_allowed: Mutex<Instant>,
}

impl RateLimiter {
    fn new(limit_bps: u64) -> Self {
        Self {
            limit_bps: limit_bps.max(1),
            next_allowed: Mutex::new(Instant::now()),
        }
    }

    async fn consume(&self, bytes: usize) {
        if bytes == 0 || self.limit_bps == 0 {
            return;
        }
        let duration = Duration::from_secs_f64(bytes as f64 / self.limit_bps as f64);
        let sleep_until = {
            let mut next = self.next_allowed.lock().await;
            let now = Instant::now();
            let start = if *next > now { *next } else { now };
            let target = start + duration;
            *next = target;
            target
        };
        let now = Instant::now();
        if sleep_until > now {
            tokio::time::sleep(sleep_until - now).await;
        }
    }
}

fn apply_headers(
    mut builder: reqwest::RequestBuilder,
    headers: &HashMap<String, String>,
    cookie_header: Option<&str>,
) -> reqwest::RequestBuilder {
    for (k, v) in sanitize_request_headers(headers) {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            builder = builder.header(name, val);
        }
    }
    if let Some(cookie) = cookie_header.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(val) = HeaderValue::from_str(cookie) {
            builder = builder.header(COOKIE, val);
        }
    }
    builder
}

fn parse_total_from_content_range(headers: &HeaderMap) -> Option<u64> {
    let raw = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let total_part = raw.rsplit('/').next()?.trim();
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok()
}

fn parse_content_length(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn is_cf_challenge(status: StatusCode, headers: &HeaderMap) -> bool {
    if !matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return false;
    }
    headers
        .get("cf-mitigated")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("challenge"))
}

pub async fn probe_direct_media(
    client: &reqwest::Client,
    url: &url::Url,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
) -> DlyResult<Option<DirectProbe>> {
    if is_streaming_manifest(url, None) {
        return Ok(None);
    }

    let cookie = auth.cookie_header.as_deref();
    let head_req = apply_headers(
        client.head(url.clone()).timeout(Duration::from_secs(10)),
        headers,
        cookie,
    );

    let mut resp_headers: Option<(StatusCode, HeaderMap)> = None;
    let mut need_range_fallback = false;

    match head_req.send().await {
        Ok(res) => {
            let status = res.status();
            let hdrs = res.headers().clone();
            if is_cf_challenge(status, &hdrs) {
                return Err(DlyError::CaptchaRequired(format!(
                    "Target {url} returned a Cloudflare challenge"
                )));
            }
            if status.is_success() {
                if hdrs.get(CONTENT_TYPE).is_some() {
                    resp_headers = Some((status, hdrs));
                } else {
                    need_range_fallback = true;
                }
            } else if matches!(
                status,
                StatusCode::FORBIDDEN
                    | StatusCode::METHOD_NOT_ALLOWED
                    | StatusCode::NOT_IMPLEMENTED
            ) {
                need_range_fallback = true;
            } else {
                return Ok(None);
            }
        }
        Err(_) => {
            need_range_fallback = true;
        }
    }

    if need_range_fallback {
        let range_req = apply_headers(
            client
                .get(url.clone())
                .header(RANGE, "bytes=0-0")
                .timeout(Duration::from_secs(10)),
            headers,
            cookie,
        );
        let Ok(res) = range_req.send().await else {
            return Ok(None);
        };
        let status = res.status();
        let hdrs = res.headers().clone();
        if is_cf_challenge(status, &hdrs) {
            return Err(DlyError::CaptchaRequired(format!(
                "Target {url} returned a Cloudflare challenge"
            )));
        }
        if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
            return Ok(None);
        }
        resp_headers = Some((status, hdrs));
    }

    let Some((status, hdrs)) = resp_headers else {
        return Ok(None);
    };

    let content_type = hdrs
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or(s).trim().to_ascii_lowercase());

    if is_streaming_manifest(url, content_type.as_deref()) {
        return Ok(None);
    }

    // Ignore text/markup/API payloads even if URL ends with a media-looking path segment.
    if let Some(ct) = content_type.as_deref() {
        if ct.starts_with("text/")
            || ct == "application/json"
            || ct == "application/xml"
            || ct == "application/xhtml+xml"
        {
            return Ok(None);
        }
    }

    let (url_stem, url_ext) = filename_from_url(url);
    let cd_name = hdrs
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition_filename);

    let (stem, mut ext) = match cd_name {
        Some(name) => split_stem_ext(&name),
        None => (url_stem, url_ext),
    };

    if ext.is_none() {
        ext = content_type
            .as_deref()
            .and_then(ext_from_content_type)
            .map(str::to_string);
    }

    let Some(media_kind) = infer_media_kind(content_type.as_deref(), ext.as_deref()) else {
        return Ok(None);
    };

    let content_length = if status == StatusCode::PARTIAL_CONTENT {
        parse_total_from_content_range(&hdrs).or_else(|| parse_content_length(&hdrs))
    } else {
        parse_content_length(&hdrs)
    };

    let accepts_ranges = status == StatusCode::PARTIAL_CONTENT
        || hdrs
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));

    Ok(Some(DirectProbe {
        url: url.clone(),
        media_kind,
        content_type,
        content_length,
        accepts_ranges,
        stem,
        ext,
    }))
}

pub fn probe_to_inspect_result(
    probe: &DirectProbe,
    headers: &HashMap<String, String>,
) -> InspectResult {
    let url_str = probe.url.to_string();
    let thumbnail = if matches!(probe.media_kind, MediaKind::Image | MediaKind::Gif) {
        Some(url_str.clone())
    } else {
        None
    };

    InspectResult {
        source_url: url_str.clone(),
        site: extract_site_host(&probe.url),
        title: probe.stem.clone(),
        tier: EngineTier::Direct,
        is_collection: false,
        thumbnail: thumbnail.clone(),
        duration_secs: None,
        formats: Vec::new(),
        items: vec![InspectItem {
            id: "direct-0".to_string(),
            index: 1,
            title: probe.stem.clone(),
            url: url_str,
            thumbnail,
            media_kind: probe.media_kind,
            ext: probe.ext.clone(),
            width: None,
            height: None,
            duration_secs: None,
            filesize_approx: probe.content_length,
            is_selected: true,
            formats: Vec::new(),
            headers: headers.clone(),
        }],
        warnings: Vec::new(),
        chapters: Vec::new(),
        subtitles: Vec::new(),
        uploader: None,
        upload_date: None,
        description: None,
        is_playlist_url: false,
        auth_required_hint: false,
    }
}

fn part_path_for(final_path: &Path) -> PathBuf {
    let mut os = final_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

pub async fn download_direct<F>(
    client: &reqwest::Client,
    req: DirectDownloadRequest,
    cancel_rx: watch::Receiver<bool>,
    on_progress: F,
) -> DlyResult<DownloadOutcome>
where
    F: Fn(ProgressUpdate) + Send + Sync,
{
    if *cancel_rx.borrow() {
        return Err(DlyError::Cancelled);
    }

    tokio::fs::create_dir_all(&req.output_dir).await?;

    let (url_stem, url_ext) = filename_from_url(&req.url);
    let raw_stem = req
        .stem_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&url_stem);
    let raw_ext = req.ext_hint.as_deref().or(url_ext.as_deref());

    let (clamped_stem, clamped_ext) =
        clamp_filename_for_dir(&req.output_dir, raw_stem, raw_ext, SAFE_MAX_PATH_CHARS);
    let final_path = match &req.target_override {
        Some(path) => path.clone(),
        None => unique_output_path(&req.output_dir, &clamped_stem, clamped_ext.as_deref()),
    };
    let part_path = part_path_for(&final_path);

    let existing_bytes = if req.resume && part_path.exists() {
        tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0)
    } else {
        0
    };

    let connections = req.connections.clamp(1, 16);
    let min_seg = req.min_segment_bytes.unwrap_or(DEFAULT_MIN_SEGMENT_BYTES);
    let limiter = req
        .speed_limit_bps
        .filter(|&b| b > 0)
        .map(|b| Arc::new(RateLimiter::new(b)));

    // Multi-segment concurrent HTTP Range download for fresh video/audio (or explicitly requested) downloads.
    let should_try_segmented = connections > 1
        && existing_bytes == 0
        && (matches!(req.media_kind, MediaKind::Video | MediaKind::Audio)
            || req.min_segment_bytes.is_some());
    if should_try_segmented {
        let probe_auth = RequestAuth {
            cookie_header: req.cookie_header.clone(),
            ..Default::default()
        };
        if let Ok(Some(probe)) =
            probe_direct_media(client, &req.url, &req.headers, &probe_auth).await
        {
            if probe.accepts_ranges {
                if let Some(total) = probe.content_length.filter(|&t| t >= min_seg) {
                    match download_direct_segmented(
                        client,
                        &req,
                        &final_path,
                        &part_path,
                        total,
                        connections,
                        limiter.clone(),
                        cancel_rx.clone(),
                        &on_progress,
                    )
                    .await
                    {
                        Ok(()) => {
                            let resolved_final =
                                if req.target_override.is_none() && final_path.exists() {
                                    unique_output_path(
                                        &req.output_dir,
                                        &clamped_stem,
                                        clamped_ext.as_deref(),
                                    )
                                } else {
                                    final_path
                                };
                            tokio::fs::rename(&part_path, &resolved_final).await?;
                            on_progress(ProgressUpdate {
                                percent: 100.0,
                                speed: None,
                                eta: Some("00:00".to_string()),
                                bytes_downloaded: total,
                                bytes_total: Some(total),
                                stage: Some("completed".to_string()),
                            });
                            return Ok(DownloadOutcome {
                                output_path: resolved_final,
                                file_size: total,
                                media_kind: req.media_kind,
                                ext: clamped_ext,
                                title: clamped_stem,
                            });
                        }
                        Err(DlyError::Cancelled) => return Err(DlyError::Cancelled),
                        Err(_) => {
                            // Fall back seamlessly to single-stream download.
                            cleanup_segment_files(&part_path, connections).await;
                        }
                    }
                }
            }
        }
    }

    let mut builder = apply_headers(
        client.get(req.url.clone()),
        &req.headers,
        req.cookie_header.as_deref(),
    );
    if existing_bytes > 0 {
        builder = builder.header(RANGE, format!("bytes={existing_bytes}-"));
    }

    let response = builder.send().await?;
    let status = response.status();

    if status == StatusCode::RANGE_NOT_SATISFIABLE && existing_bytes > 0 {
        if let Some(total) = parse_total_from_content_range(response.headers()) {
            if total == existing_bytes {
                let target = if final_path.exists() {
                    unique_output_path(&req.output_dir, &clamped_stem, clamped_ext.as_deref())
                } else {
                    final_path.clone()
                };
                tokio::fs::rename(&part_path, &target).await?;
                on_progress(ProgressUpdate {
                    percent: 100.0,
                    speed: None,
                    eta: Some("00:00".to_string()),
                    bytes_downloaded: existing_bytes,
                    bytes_total: Some(total),
                    stage: Some("completed".to_string()),
                });
                return Ok(DownloadOutcome {
                    output_path: target,
                    file_size: existing_bytes,
                    media_kind: req.media_kind,
                    ext: clamped_ext,
                    title: clamped_stem,
                });
            }
        }
    }

    let response = response.error_for_status()?;
    let resp_headers = response.headers().clone();

    let (mut downloaded, total_bytes, append_mode) =
        if status == StatusCode::PARTIAL_CONTENT && existing_bytes > 0 {
            let total = parse_total_from_content_range(&resp_headers).or_else(|| {
                parse_content_length(&resp_headers).map(|rem| existing_bytes.saturating_add(rem))
            });
            (existing_bytes, total, true)
        } else {
            let total = parse_content_length(&resp_headers);
            (0u64, total, false)
        };

    let mut file = if append_mode {
        tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part_path)
            .await?
    } else {
        tokio::fs::File::create(&part_path).await?
    };

    let mut stream = response.bytes_stream();
    let started = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_millis(200);
    let start_offset = downloaded;

    while let Some(chunk_res) = stream.next().await {
        if *cancel_rx.borrow() {
            drop(file);
            return Err(DlyError::Cancelled);
        }

        let chunk = chunk_res?;
        if let Some(rl) = &limiter {
            rl.consume(chunk.len()).await;
        }
        file.write_all(&chunk).await?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        if last_emit.elapsed() >= Duration::from_millis(100) {
            last_emit = Instant::now();
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            let session_bytes = downloaded.saturating_sub(start_offset) as f64;
            let bps = session_bytes / elapsed;
            let percent = total_bytes
                .filter(|t| *t > 0)
                .map_or(0.0, |t| ((downloaded as f64 / t as f64) * 100.0).min(100.0));
            let eta = total_bytes.and_then(|t| {
                if bps > 1.0 && t > downloaded {
                    Some(format_eta(((t - downloaded) as f64 / bps) as u64))
                } else {
                    None
                }
            });
            on_progress(ProgressUpdate {
                percent,
                speed: Some(format_speed(bps)),
                eta,
                bytes_downloaded: downloaded,
                bytes_total: total_bytes,
                stage: Some("downloading".to_string()),
            });
        }
    }

    if *cancel_rx.borrow() {
        drop(file);
        return Err(DlyError::Cancelled);
    }

    file.flush().await?;
    drop(file);

    let resolved_final = if req.target_override.is_none() && final_path.exists() {
        unique_output_path(&req.output_dir, &clamped_stem, clamped_ext.as_deref())
    } else {
        final_path
    };
    tokio::fs::rename(&part_path, &resolved_final).await?;

    on_progress(ProgressUpdate {
        percent: 100.0,
        speed: None,
        eta: Some("00:00".to_string()),
        bytes_downloaded: downloaded,
        bytes_total: total_bytes.or(Some(downloaded)),
        stage: Some("completed".to_string()),
    });

    Ok(DownloadOutcome {
        output_path: resolved_final,
        file_size: downloaded,
        media_kind: req.media_kind,
        ext: clamped_ext,
        title: clamped_stem,
    })
}

fn segment_path(part_path: &Path, idx: usize) -> PathBuf {
    let mut os = part_path.as_os_str().to_os_string();
    os.push(format!(".seg{idx:02}"));
    PathBuf::from(os)
}

async fn cleanup_segment_files(part_path: &Path, count: usize) {
    for idx in 0..count {
        let _ = tokio::fs::remove_file(segment_path(part_path, idx)).await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_direct_segmented<F>(
    client: &reqwest::Client,
    req: &DirectDownloadRequest,
    _final_path: &Path,
    part_path: &Path,
    total_bytes: u64,
    connections: usize,
    limiter: Option<Arc<RateLimiter>>,
    cancel_rx: watch::Receiver<bool>,
    on_progress: &F,
) -> DlyResult<()>
where
    F: Fn(ProgressUpdate) + Send + Sync,
{
    let n = connections.min(total_bytes.max(1) as usize).max(1);
    let chunk_size = total_bytes.div_ceil(n as u64);
    let downloaded = Arc::new(AtomicU64::new(0));
    let started = Instant::now();

    let mut handles = Vec::with_capacity(n);
    for idx in 0..n {
        let start = idx as u64 * chunk_size;
        if start >= total_bytes {
            break;
        }
        let end = (start + chunk_size - 1).min(total_bytes - 1);
        let seg_file_path = segment_path(part_path, idx);
        let c = client.clone();
        let url = req.url.clone();
        let headers = req.headers.clone();
        let cookie = req.cookie_header.clone();
        let dl = Arc::clone(&downloaded);
        let rl = limiter.clone();
        let cancel = cancel_rx.clone();

        handles.push(tokio::spawn(async move {
            if *cancel.borrow() {
                return Err(DlyError::Cancelled);
            }
            let builder = apply_headers(
                c.get(url).header(RANGE, format!("bytes={start}-{end}")),
                &headers,
                cookie.as_deref(),
            );
            let resp = builder.send().await?;
            if resp.status() != StatusCode::PARTIAL_CONTENT {
                return Err(DlyError::Extraction(format!(
                    "server rejected Range request with status {}",
                    resp.status()
                )));
            }
            let mut file = tokio::fs::File::create(&seg_file_path).await?;
            let mut stream = resp.bytes_stream();
            while let Some(chunk_res) = stream.next().await {
                if *cancel.borrow() {
                    drop(file);
                    return Err(DlyError::Cancelled);
                }
                let chunk = chunk_res?;
                if let Some(limiter) = &rl {
                    limiter.consume(chunk.len()).await;
                }
                file.write_all(&chunk).await?;
                dl.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            }
            file.flush().await?;
            Ok::<PathBuf, DlyError>(seg_file_path)
        }));
    }

    let seg_count = handles.len();
    let mut last_emit = Instant::now() - Duration::from_millis(200);
    let mut finished_paths = Vec::with_capacity(seg_count);

    for handle in handles {
        while !handle.is_finished() {
            if *cancel_rx.borrow() {
                cleanup_segment_files(part_path, seg_count).await;
                return Err(DlyError::Cancelled);
            }
            if last_emit.elapsed() >= Duration::from_millis(100) {
                last_emit = Instant::now();
                let cur = downloaded.load(Ordering::Relaxed);
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let bps = cur as f64 / elapsed;
                let pct = ((cur as f64 / total_bytes as f64) * 100.0).min(100.0);
                let eta = if bps > 1.0 && total_bytes > cur {
                    Some(format_eta(((total_bytes - cur) as f64 / bps) as u64))
                } else {
                    None
                };
                on_progress(ProgressUpdate {
                    percent: pct,
                    speed: Some(format_speed(bps)),
                    eta,
                    bytes_downloaded: cur,
                    bytes_total: Some(total_bytes),
                    stage: Some("downloading".to_string()),
                });
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        match handle.await {
            Ok(Ok(path)) => finished_paths.push(path),
            Ok(Err(err)) => {
                cleanup_segment_files(part_path, seg_count).await;
                return Err(err);
            }
            Err(join_err) => {
                cleanup_segment_files(part_path, seg_count).await;
                return Err(DlyError::Extraction(format!(
                    "segment worker failed: {join_err}"
                )));
            }
        }
    }

    // Concatenate segments in order into `part_path`.
    let mut out = tokio::fs::File::create(part_path).await?;
    for seg_path in &finished_paths {
        let mut src = tokio::fs::File::open(seg_path).await?;
        tokio::io::copy(&mut src, &mut out).await?;
    }
    out.flush().await?;
    drop(out);
    cleanup_segment_files(part_path, seg_count).await;
    Ok(())
}
