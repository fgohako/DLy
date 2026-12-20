use dly_lib::db::AppSettings;
use dly_lib::engine::{
    classify_error_text, parse_content_disposition_filename, validate_http_url, EngineTier,
    RequestAuth,
};
use dly_lib::error::DlyError;
use dly_lib::extractors::direct::{download_direct, probe_direct_media, DirectDownloadRequest};
use dly_lib::extractors::gallery::parse_gallery_dl_json;
use dly_lib::extractors::html::{is_captcha_interstitial, scrape_html_media};
use dly_lib::extractors::ytdlp::parse_ytdlp_json;
use dly_lib::extractors::{inspect_url, RouterContext};
use dly_lib::paths::MediaKind;
use dly_lib::updater::BinaryUsageTracker;
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

#[test]
fn validate_http_url_rejects_unsafe_schemes_and_flags() {
    assert!(validate_http_url("").is_err());
    assert!(validate_http_url("   ").is_err());
    assert!(validate_http_url("--exec=rm").is_err());
    assert!(validate_http_url("file:///etc/passwd").is_err());
    assert!(validate_http_url("javascript:alert(1)").is_err());
    assert!(validate_http_url("https://example.com/watch?v=1\n--bad").is_err());

    let ok = validate_http_url("  https://Example.COM/video.mp4  ").unwrap();
    assert_eq!(ok.scheme(), "https");
}

#[test]
fn classify_error_text_maps_drm_captcha_and_unsupported() {
    let drm = classify_error_text(
        "ERROR: [crunchyroll] This video is DRM protected (Widevine).",
        "https://example.com/v",
    );
    assert_eq!(drm.code(), "DRM_PROTECTED");

    let cap = classify_error_text(
        "ERROR: Sign in to confirm you’re not a bot. Use --cookies-from-browser",
        "https://youtube.com/watch?v=1",
    );
    assert_eq!(cap.code(), "CAPTCHA_REQUIRED");

    let cf = classify_error_text(
        "HTTP Error 403: Cloudflare Turnstile challenge",
        "https://example.com/p",
    );
    assert_eq!(cf.code(), "CAPTCHA_REQUIRED");

    let unsup = classify_error_text(
        "ERROR: Unsupported URL: https://example.com/unknown",
        "https://example.com/unknown",
    );
    assert_eq!(unsup.code(), "UNSUPPORTED_URL");
}

#[test]
fn content_disposition_parses_quoted_and_rfc5987_safely() {
    assert_eq!(
        parse_content_disposition_filename(r#"attachment; filename="../../evil/clip.mp4""#)
            .as_deref(),
        Some("clip.mp4")
    );
    assert_eq!(
        parse_content_disposition_filename(
            r#"attachment; filename="fallback.png"; filename*=UTF-8''my%20photo%20%231.png"#
        )
        .as_deref(),
        Some("my photo #1.png")
    );
}

#[tokio::test]
async fn direct_probe_head_fallback_and_manifest_skip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");

            let resp = if first_line.starts_with("HEAD /img ") {
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 4096\r\nAccept-Ranges: bytes\r\nContent-Disposition: inline; filename=\"hero.png\"\r\nConnection: close\r\n\r\n"
            } else if first_line.starts_with("HEAD /vid ") {
                "HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\n\r\n"
            } else {
                "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Range: bytes 0-0/8192\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
            };
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let client = reqwest::Client::new();
    let auth = RequestAuth::default();
    let hdrs = HashMap::new();

    // 1. Manifests always skip direct probe.
    let m3u8 = url::Url::parse(&format!("http://{addr}/stream.m3u8")).unwrap();
    assert!(probe_direct_media(&client, &m3u8, &hdrs, &auth)
        .await
        .unwrap()
        .is_none());

    // 2. Normal HEAD probe with Content-Disposition.
    let img_url = url::Url::parse(&format!("http://{addr}/img")).unwrap();
    let img_probe = probe_direct_media(&client, &img_url, &hdrs, &auth)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(img_probe.media_kind, MediaKind::Image);
    assert_eq!(img_probe.stem, "hero");
    assert_eq!(img_probe.ext.as_deref(), Some("png"));
    assert_eq!(img_probe.content_length, Some(4096));
    assert!(img_probe.accepts_ranges);

    // 3. HEAD 405 falls back to GET Range: bytes=0-0.
    let vid_url = url::Url::parse(&format!("http://{addr}/vid")).unwrap();
    let vid_probe = probe_direct_media(&client, &vid_url, &hdrs, &auth)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(vid_probe.media_kind, MediaKind::Video);
    assert_eq!(vid_probe.ext.as_deref(), Some("mp4"));
    assert_eq!(vid_probe.content_length, Some(8192));

    server.await.unwrap();
}

#[tokio::test]
async fn direct_download_fresh_resume_and_cancel() {
    let payload: Vec<u8> = (0..1024).map(|i| (i % 251) as u8).collect();
    let payload_srv = payload.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // Request 1: fresh 200 OK; Request 2: 206 Partial Content resume from 400.
        for req_idx in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);

            if req_idx == 0 {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_srv.len()
                );
                sock.write_all(hdr.as_bytes()).await.unwrap();
                sock.write_all(&payload_srv).await.unwrap();
            } else {
                assert!(req.contains("Range: bytes=400-") || req.contains("range: bytes=400-"));
                let slice = &payload_srv[400..];
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Range: bytes 400-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_srv.len() - 1,
                    payload_srv.len(),
                    slice.len()
                );
                sock.write_all(hdr.as_bytes()).await.unwrap();
                sock.write_all(slice).await.unwrap();
            }
        }
    });

    let client = reqwest::Client::new();
    let dir = tempdir().unwrap();
    let url = url::Url::parse(&format!("http://{addr}/clip.mp4")).unwrap();

    // 1. Fresh download.
    let (_tx1, rx1) = watch::channel(false);
    let outcome1 = download_direct(
        &client,
        DirectDownloadRequest {
            url: url.clone(),
            output_dir: dir.path().to_path_buf(),
            stem_hint: Some("sample".to_string()),
            ext_hint: Some("mp4".to_string()),
            media_kind: MediaKind::Video,
            headers: HashMap::new(),
            cookie_header: None,
            resume: true,
            target_override: None,
            connections: 1,
            speed_limit_bps: None,
            min_segment_bytes: None,
        },
        rx1,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(outcome1.file_size, 1024);
    assert_eq!(fs::read(&outcome1.output_path).unwrap(), payload);

    // 2. Resume from existing `.part` file (400 bytes) into a distinct target.
    let resume_target = dir.path().join("resumed.mp4");
    let resume_part = dir.path().join("resumed.mp4.part");
    fs::write(&resume_part, &payload[..400]).unwrap();

    let (_tx2, rx2) = watch::channel(false);
    let outcome2 = download_direct(
        &client,
        DirectDownloadRequest {
            url: url.clone(),
            output_dir: dir.path().to_path_buf(),
            stem_hint: Some("resumed".to_string()),
            ext_hint: Some("mp4".to_string()),
            media_kind: MediaKind::Video,
            headers: HashMap::new(),
            cookie_header: None,
            resume: true,
            target_override: Some(resume_target.clone()),
            connections: 1,
            speed_limit_bps: None,
            min_segment_bytes: None,
        },
        rx2,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(outcome2.output_path, resume_target);
    assert_eq!(fs::read(&resume_target).unwrap(), payload);
    assert!(!resume_part.exists());

    // 3. Pre-cancelled download returns Cancelled immediately.
    let (_tx3, rx3) = watch::channel(true);
    let err = download_direct(
        &client,
        DirectDownloadRequest {
            url,
            output_dir: dir.path().to_path_buf(),
            stem_hint: None,
            ext_hint: None,
            media_kind: MediaKind::Video,
            headers: HashMap::new(),
            cookie_header: None,
            resume: true,
            target_override: None,
            connections: 1,
            speed_limit_bps: None,
            min_segment_bytes: None,
        },
        rx3,
        |_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "CANCELLED");

    server.await.unwrap();
}

#[test]
fn parses_ytdlp_single_video_playlist_and_gif_hint() {
    let single_json = r#"{
        "id": "abc123",
        "title": "Demo Clip",
        "webpage_url": "https://tenor.com/view/demo-gif-123",
        "extractor_key": "Tenor",
        "ext": "mp4",
        "duration": 4.2,
        "formats": [
            {"format_id": "18", "ext": "mp4", "height": 360, "vcodec": "avc1", "acodec": "mp4a", "tbr": 400},
            {"format_id": "22", "ext": "mp4", "height": 720, "vcodec": "avc1", "acodec": "mp4a", "tbr": 1200},
            {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "tbr": 128}
        ]
    }"#;

    let single = parse_ytdlp_json(single_json, "https://tenor.com/view/demo-gif-123").unwrap();
    assert_eq!(single.tier, EngineTier::YtDlp);
    assert!(!single.is_collection);
    assert_eq!(single.formats[0].format_id, "22");
    assert_eq!(single.items[0].media_kind, MediaKind::Gif);

    let playlist_json = r#"{
        "_type": "playlist",
        "title": "My Album",
        "entries": [
            {"id": "v1", "title": "Track 1", "webpage_url": "https://example.com/1", "ext": "mp3", "formats": [{"format_id": "bestaudio", "ext": "mp3", "vcodec": "none", "acodec": "mp3"}]},
            null,
            {"id": "v2", "title": "Video 2", "webpage_url": "https://example.com/2", "ext": "mp4", "formats": [{"format_id": "hd", "ext": "mp4", "height": 1080, "vcodec": "h264", "acodec": "aac"}]}
        ]
    }"#;
    let playlist = parse_ytdlp_json(playlist_json, "https://example.com/list").unwrap();
    assert!(playlist.is_collection);
    assert_eq!(playlist.items.len(), 2);
    assert_eq!(playlist.items[0].media_kind, MediaKind::Audio);
    assert_eq!(playlist.items[1].media_kind, MediaKind::Video);
}

#[test]
fn parses_gallery_dl_json_tuples() {
    let raw = r#"[
        [2, {"category": "imgur", "title": "Cats Album"}],
        [3, "https://i.imgur.com/cat1.jpg", {"filename": "cat1", "extension": "jpg", "width": 800, "height": 600}],
        [3, "https://i.imgur.com/cat2.gif", {"filename": "cat2", "extension": "gif", "width": 500, "height": 500}]
    ]"#;

    let res = parse_gallery_dl_json(raw, "https://imgur.com/a/xyz").unwrap();
    assert_eq!(res.tier, EngineTier::GalleryDl);
    assert!(res.is_collection);
    assert_eq!(res.title, "Cats Album");
    assert_eq!(res.items.len(), 2);
    assert_eq!(res.items[0].media_kind, MediaKind::Image);
    assert_eq!(res.items[1].media_kind, MediaKind::Gif);
}

#[test]
fn html_scraper_extracts_media_picks_largest_srcset_and_filters_tiny_icons() {
    let base = url::Url::parse("https://blog.example.com/posts/1").unwrap();
    let html = r#"<!doctype html>
    <html>
      <head>
        <title>Gallery Post</title>
        <meta property="og:title" content="Nice Art">
        <meta property="og:image" content="/media/cover.jpg">
        <meta property="og:video" content="https://cdn.example.com/clip.mp4">
      </head>
      <body>
        <img src="/assets/favicon.png" width="32" height="32">
        <img src="/assets/tiny-badge.png" width="64" height="64">
        <img src="/assets/pixel.gif" width="1" height="1">
        <img src="/media/small.webp" srcset="/media/small.webp 400w, /media/large.webp 1600w" width="1600" height="900">
        <picture>
          <source srcset="/media/pic-1x.avif 1x, /media/pic-2x.avif 2x">
        </picture>
        <video><source src="/media/inline.webm"></video>
        <audio src="/media/theme.mp3"></audio>
      </body>
    </html>"#;

    let res = scrape_html_media(html, &base);
    assert_eq!(res.title, "Nice Art");
    let urls: Vec<&str> = res.items.iter().map(|i| i.url.as_str()).collect();
    assert!(urls.contains(&"https://cdn.example.com/clip.mp4"));
    assert!(urls.contains(&"https://blog.example.com/media/cover.jpg"));
    assert!(urls.contains(&"https://blog.example.com/media/large.webp"));
    assert!(urls.contains(&"https://blog.example.com/media/pic-2x.avif"));
    assert!(urls.contains(&"https://blog.example.com/media/inline.webm"));
    assert!(urls.contains(&"https://blog.example.com/media/theme.mp3"));
    assert!(!urls.iter().any(|u| u.contains("favicon")
        || u.contains("tiny-badge")
        || u.contains("pixel.gif")
        || u.contains("small.webp")));
}

#[tokio::test]
async fn html_scraper_detects_captcha_interstitial_and_router_waterfall() {
    assert!(is_captcha_interstitial(
        403,
        "<html><div class=\"cf-turnstile\"></div>Just a moment...</html>"
    ));
    assert!(!is_captcha_interstitial(200, "<html>Just a moment</html>"));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // Serve enough responses for Tier 1 + any subprocess probe + Tier 4.
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                continue;
            }
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let path = first_line.split_whitespace().nth(1).unwrap_or("/");

            let resp = if path == "/direct.png" {
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 4\r\nConnection: close\r\n\r\nPNG!"
                    .to_string()
            } else if path == "/page" {
                let body = "<html><head><title>Test</title></head><body><img src=\"/pic.jpg\" width=\"800\" height=\"600\"></body></html>";
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            } else if path == "/captcha" {
                let body =
                    "<html><body><div class=\"cf-turnstile\"></div>Just a moment...</body></html>";
                format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            } else {
                let body = "<html><body><p>No media here</p></body></html>";
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let dir = tempdir().unwrap();
    let ctx = RouterContext {
        http: reqwest::Client::new(),
        bin_dir: dir.path().join("empty-bin"),
        settings: AppSettings::with_default_dir("/tmp/dly-test"),
        binary_usage: Arc::new(BinaryUsageTracker::new()),
        max_gallery_items: 50,
        auto_install: None,
    };
    let hdrs = HashMap::new();
    let auth = RequestAuth::default();

    // 1. Tier 1 direct image.
    let direct_res = inspect_url(&ctx, &format!("http://{addr}/direct.png"), &hdrs, &auth)
        .await
        .unwrap();
    assert_eq!(direct_res.tier, EngineTier::Direct);
    assert_eq!(direct_res.items[0].media_kind, MediaKind::Image);

    // 2. Tier 4 HTML scraper fallback.
    let html_res = inspect_url(&ctx, &format!("http://{addr}/page"), &hdrs, &auth)
        .await
        .unwrap();
    assert_eq!(html_res.tier, EngineTier::HtmlScrape);
    assert_eq!(html_res.items[0].url, format!("http://{addr}/pic.jpg"));

    // 3. CAPTCHA page surfaces CaptchaRequired.
    let cap_err = inspect_url(&ctx, &format!("http://{addr}/captcha"), &hdrs, &auth)
        .await
        .unwrap_err();
    assert_eq!(cap_err.code(), "CAPTCHA_REQUIRED");

    // 4. Empty HTML returns UnsupportedUrl or BinaryMissing (depending on host PATH).
    let empty_err = inspect_url(&ctx, &format!("http://{addr}/empty"), &hdrs, &auth)
        .await
        .unwrap_err();
    assert!(
        matches!(
            empty_err,
            DlyError::UnsupportedUrl(_) | DlyError::BinaryMissing { .. }
        ),
        "unexpected error: {empty_err}"
    );

    server.abort();
}

#[test]
fn error_classifier_progress_ansi_and_flat_playlist_url_regression() {
    use dly_lib::engine::{classify_error_text, parse_progress_line};
    use dly_lib::extractors::ytdlp::parse_ytdlp_json;

    // Must not falsely flag words containing "eme" (scheme, element, requirement) as DRM.
    let scheme_err = classify_error_text(
        "ERROR: Unsupported URL scheme or missing element requirement",
        "https://example.com/item",
    );
    assert_ne!(scheme_err.code(), "DRM_PROTECTED");

    let real_drm = classify_error_text(
        "ERROR: [crunchyroll] This video uses Widevine DRM",
        "https://example.com/drm",
    );
    assert_eq!(real_drm.code(), "DRM_PROTECTED");

    // Strip ANSI escape codes around progress percentages.
    let tick = parse_progress_line("\u{1b}[0;94mdly:\u{1b}[0m 42.5%| 1.25MiB/s|00:08").unwrap();
    assert!((tick.percent - 42.5).abs() < 0.01);
    assert_eq!(tick.speed.as_deref(), Some("1.25MiB/s"));
    assert_eq!(tick.eta.as_deref(), Some("00:08"));

    // Flat playlist entry providing `url` instead of `webpage_url`.
    let playlist_json = r#"{
        "_type": "playlist",
        "title": "Sample Mix",
        "entries": [
            {"id": "v1", "title": "First", "url": "https://video.example/watch?v=1"}
        ]
    }"#;
    let parsed = parse_ytdlp_json(playlist_json, "https://video.example/playlist").unwrap();
    assert_eq!(parsed.items[0].url, "https://video.example/watch?v=1");
}

#[test]
fn parses_ytdlp_chapters_subtitles_and_metadata() {
    let raw = r#"{
        "id": "ch1",
        "title": "Deep Dive",
        "uploader": "Tech Lab",
        "upload_date": "20261112",
        "description": "Full walkthrough",
        "duration": 180.0,
        "formats": [
            {"format_id": "22", "ext": "mp4", "height": 720, "vcodec": "avc1", "acodec": "mp4a"}
        ],
        "chapters": [
            {"title": "Intro", "start_time": 0.0, "end_time": 45.0},
            {"title": "Core", "start_time": 45.0, "end_time": 180.0}
        ],
        "subtitles": {
            "en": [{"ext": "vtt", "name": "English"}],
            "live_chat": [{"ext": "json"}]
        },
        "automatic_captions": {
            "ar": [{"ext": "vtt"}],
            "en": [{"ext": "vtt"}]
        }
    }"#;
    let res = parse_ytdlp_json(raw, "https://www.youtube.com/watch?v=ch1&list=PL123").unwrap();
    assert_eq!(res.uploader.as_deref(), Some("Tech Lab"));
    assert_eq!(res.upload_date.as_deref(), Some("20261112"));
    assert_eq!(res.chapters.len(), 2);
    assert_eq!(res.chapters[0].title, "Intro");
    assert_eq!(res.subtitles.len(), 2);
    assert_eq!(res.subtitles[0].lang, "en");
    assert!(!res.subtitles[0].is_auto);
    assert_eq!(res.subtitles[1].lang, "ar");
    assert!(res.subtitles[1].is_auto);
}

#[tokio::test]
async fn direct_download_multi_segment_range_assembles_exact_bytes() {
    let payload: Vec<u8> = (0..16384).map(|i| (i % 253) as u8).collect();
    let payload_srv = Arc::new(payload.clone());
    let range_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let range_hits_srv = Arc::clone(&range_hits);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let data = Arc::clone(&payload_srv);
            let hits = Arc::clone(&range_hits_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("HEAD ") {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    return;
                }
                let mut start = 0usize;
                let mut end = data.len() - 1;
                let mut is_range = false;
                for line in req.lines() {
                    let lower = line.to_ascii_lowercase();
                    if let Some(val) = lower.strip_prefix("range: bytes=") {
                        is_range = true;
                        hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if let Some((s, e)) = val.trim().split_once('-') {
                            start = s.parse().unwrap_or(0);
                            end = if e.is_empty() {
                                data.len() - 1
                            } else {
                                e.parse().unwrap_or(data.len() - 1)
                            };
                        }
                    }
                }
                if is_range {
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len(),
                        slice.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(slice).await;
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&data).await;
                }
            });
        }
    });

    let dir = tempdir().unwrap();
    let client = reqwest::Client::new();
    let url = url::Url::parse(&format!("http://{addr}/big.mp4")).unwrap();
    let (_tx, rx) = watch::channel(false);

    let outcome = download_direct(
        &client,
        DirectDownloadRequest {
            url,
            output_dir: dir.path().to_path_buf(),
            stem_hint: Some("big".to_string()),
            ext_hint: Some("mp4".to_string()),
            media_kind: MediaKind::Video,
            headers: HashMap::new(),
            cookie_header: None,
            resume: false,
            target_override: None,
            connections: 4,
            speed_limit_bps: None,
            min_segment_bytes: Some(1024),
        },
        rx,
        |_| {},
    )
    .await
    .unwrap();

    server.abort();
    assert_eq!(outcome.file_size, 16384);
    assert_eq!(fs::read(&outcome.output_path).unwrap(), payload);
    assert!(
        range_hits.load(std::sync::atomic::Ordering::SeqCst) >= 4,
        "expected >=4 HTTP Range requests for 4-segment download"
    );
}
