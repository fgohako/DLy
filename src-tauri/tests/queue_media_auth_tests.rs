use dly_lib::auth::{auth_tmp_dir, cleanup_stale_cookie_files, EphemeralCookieFile};
use dly_lib::db::{AppSettings, Database};
use dly_lib::engine::EngineTier;
use dly_lib::media::{convert_media_file, generate_thumbnail, probe_media_info, ConversionTarget};
use dly_lib::paths::MediaKind;
use dly_lib::process::{configure_background_command, kill_process_tree};
use dly_lib::queue::{EnqueueRequest, JobEvent, QueueManager};
use dly_lib::updater::BinaryUsageTracker;
use image::{ImageBuffer, Rgba};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::watch;

fn sample_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = ImageBuffer::from_fn(width, height, |x, y| {
        Rgba([(x % 255) as u8, (y % 255) as u8, 180, 255])
    });
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
    cursor.into_inner()
}

#[test]
fn ephemeral_cookie_file_permissions_netscape_format_and_drop_scrub() {
    let dir = tempdir().unwrap();
    let app_data = dir.path();

    let cookie_path: PathBuf;
    {
        let eph = EphemeralCookieFile::from_cookie_header(
            app_data,
            "example.com\t\n",
            "session=abc123; theme=dark\r\n",
            true,
        )
        .unwrap();
        cookie_path = eph.path().to_path_buf();
        assert!(cookie_path.is_file());

        let dbg = format!("{eph:?}");
        assert!(!dbg.contains("abc123"));
        assert!(dbg.contains("REDACTED"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cookie_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let content = fs::read_to_string(&cookie_path).unwrap();
        assert!(content.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(content.contains("example.com\tFALSE\t/\tTRUE\t0\tsession\tabc123\n"));
        assert!(content.contains("example.com\tFALSE\t/\tTRUE\t0\ttheme\tdark\n"));
    }

    assert!(!cookie_path.exists());

    // Startup cleanup removes stale cookie-*.txt files.
    let stale_dir = auth_tmp_dir(app_data);
    fs::create_dir_all(&stale_dir).unwrap();
    let stale_file = stale_dir.join("cookie-stale.txt");
    fs::write(&stale_file, b"secret=value").unwrap();
    cleanup_stale_cookie_files(app_data);
    assert!(!stale_file.exists());
}

#[tokio::test]
async fn image_conversion_and_thumbnail_generation() {
    let dir = tempdir().unwrap();
    let src_png = dir.path().join("wide.png");
    fs::write(&src_png, sample_png_bytes(800, 600)).unwrap();

    let thumbs_dir = dir.path().join("thumbs");
    let thumb = generate_thumbnail(&src_png, MediaKind::Image, &thumbs_dir, "item-1", None)
        .await
        .unwrap()
        .unwrap();
    assert!(thumb.is_file());
    let thumb_bytes = fs::read(&thumb).unwrap();
    assert!(thumb_bytes.starts_with(&[0xFF, 0xD8, 0xFF]));

    let probe = probe_media_info(&src_png, MediaKind::Image, None).await;
    assert_eq!(probe.width, Some(800));
    assert_eq!(probe.height, Some(600));

    let (_tx, rx) = watch::channel(false);
    let jpg_path = convert_media_file(&src_png, ConversionTarget::Jpg, None, |_| {}, rx)
        .await
        .unwrap();
    assert_eq!(jpg_path.extension().and_then(|e| e.to_str()), Some("jpg"));
    assert!(jpg_path.is_file());
    assert!(!src_png.exists());
    assert!(fs::read(&jpg_path)
        .unwrap()
        .starts_with(&[0xFF, 0xD8, 0xFF]));
}

#[tokio::test]
async fn ffmpeg_gif_conversion_audio_extract_and_video_thumbnail() {
    let ffmpeg = which::which("ffmpeg").expect("ffmpeg must be installed on dev host");
    let ffprobe = which::which("ffprobe").ok();
    let dir = tempdir().unwrap();

    // Generate a tiny 0.4s synthetic MP4 with video + audio (also exercises `< 1s` `-ss 0` thumbnail fallback).
    let sample_mp4 = dir.path().join("clip.mp4");
    let status = Command::new(&ffmpeg)
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=teal:s=320x240:d=0.4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.4",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&sample_mp4)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .unwrap();
    assert!(status.success());

    let probe = probe_media_info(&sample_mp4, MediaKind::Video, ffprobe.as_deref()).await;
    assert_eq!(probe.width, Some(320));
    assert_eq!(probe.height, Some(240));
    assert!(probe.duration_secs.is_some());

    let thumbs_dir = dir.path().join("thumbs");
    let thumb = generate_thumbnail(
        &sample_mp4,
        MediaKind::Video,
        &thumbs_dir,
        "vid-1",
        Some(&ffmpeg),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(fs::read(&thumb).unwrap().starts_with(&[0xFF, 0xD8, 0xFF]));

    // Copy MP4 so we can test both GIF conversion and M4A extraction independently.
    let copy_for_audio = dir.path().join("clip_audio_src.mp4");
    fs::copy(&sample_mp4, &copy_for_audio).unwrap();

    let (_tx1, rx1) = watch::channel(false);
    let gif_path = convert_media_file(
        &sample_mp4,
        ConversionTarget::Gif,
        Some(&ffmpeg),
        |_| {},
        rx1,
    )
    .await
    .unwrap();
    assert_eq!(gif_path.extension().and_then(|e| e.to_str()), Some("gif"));
    assert!(fs::read(&gif_path).unwrap().starts_with(b"GIF89a"));

    let (_tx2, rx2) = watch::channel(false);
    let m4a_path = convert_media_file(
        &copy_for_audio,
        ConversionTarget::M4a,
        Some(&ffmpeg),
        |_| {},
        rx2,
    )
    .await
    .unwrap();
    assert_eq!(m4a_path.extension().and_then(|e| e.to_str()), Some("m4a"));
    assert!(fs::metadata(&m4a_path).unwrap().len() > 0);
}

#[cfg(unix)]
#[tokio::test]
async fn process_tree_kill_stops_spawned_group() {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "sleep 30 & wait"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let mut child = cmd.spawn().unwrap();
    let pid = child.id().unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;

    let started = Instant::now();
    kill_process_tree(pid).await;
    let status = tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .expect("child process group should exit quickly")
        .unwrap();
    assert!(!status.success());
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn queue_manager_concurrency_progress_library_and_cookie_scrub() {
    let png_bytes = sample_png_bytes(640, 480);
    let png_srv = png_bytes.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await.unwrap();
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                png_srv.len()
            );
            sock.write_all(hdr.as_bytes()).await.unwrap();
            sock.write_all(&png_srv).await.unwrap();
        }
    });

    let dir = tempdir().unwrap();
    let app_data = dir.path().join("appdata");
    let dl_root = dir.path().join("downloads");
    let db = Arc::new(Database::open(&app_data.join("dly.db")).unwrap());
    let mut settings = AppSettings::with_default_dir(dl_root.to_string_lossy().into_owned());
    settings.max_concurrent = 2;
    db.save_settings(&settings).unwrap();

    let events: Arc<Mutex<Vec<JobEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = Arc::clone(&events);
    let qm = QueueManager::new(
        Arc::clone(&db),
        app_data.clone(),
        reqwest::Client::new(),
        Arc::new(BinaryUsageTracker::new()),
        2,
        Arc::new(move |ev| {
            events_cb.lock().unwrap().push(ev);
        }),
    );

    // 1. Batch enqueue 2 direct downloads with ephemeral cookie header.
    let jobs = qm
        .enqueue_batch(vec![
            EnqueueRequest {
                url: format!("http://{addr}/photo1.png"),
                title: Some("First Photo".to_string()),
                media_kind: Some(MediaKind::Image),
                engine_tier: Some(EngineTier::Direct),
                cookie_header: Some("sid=supersecret123".to_string()),
                ..Default::default()
            },
            EnqueueRequest {
                url: format!("http://{addr}/photo2.png"),
                title: Some("Second Photo".to_string()),
                media_kind: Some(MediaKind::Image),
                engine_tier: Some(EngineTier::Direct),
                convert_to: Some(ConversionTarget::Jpg),
                ..Default::default()
            },
        ])
        .unwrap();
    assert_eq!(jobs.len(), 2);

    // Wait up to 5s for both jobs to finish.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let all = db.list_jobs().unwrap();
        if all.iter().filter(|j| j.status == "completed").count() == 2 {
            break;
        }
        assert!(Instant::now() < deadline, "jobs did not complete in time");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // 2. Run inline job (Phase 4 headless path).
    let inline_items = qm
        .run_job_inline(EnqueueRequest {
            url: format!("http://{addr}/photo3.png"),
            title: Some("Inline Photo".to_string()),
            media_kind: Some(MediaKind::Image),
            engine_tier: Some(EngineTier::Direct),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(inline_items.len(), 1);
    assert!(PathBuf::from(&inline_items[0].file_path).is_file());
    assert!(inline_items[0]
        .thumbnail_path
        .as_ref()
        .is_some_and(|p| PathBuf::from(p).is_file()));

    // 3. Verify library persistence, search/sort query, zero ephemeral cookie residue, and no leaked secret.
    let lib = db
        .query_library_items(Some("image"), Some("second"), Some("date_desc"))
        .unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].file_ext.as_deref(), Some("jpg"));
    assert_eq!(lib[0].width, Some(640));

    let tmp_auth = auth_tmp_dir(&app_data);
    if tmp_auth.exists() {
        assert_eq!(fs::read_dir(&tmp_auth).unwrap().count(), 0);
    }

    for j in db.list_jobs().unwrap() {
        let serialized = serde_json::to_string(&j).unwrap();
        assert!(!serialized.contains("supersecret123"));
    }
    assert!(!events.lock().unwrap().is_empty());

    // 4. Clear finished jobs removes completed rows cleanly.
    let cleared = qm.clear_finished_jobs().unwrap();
    assert_eq!(cleared, 3);
    assert!(db.list_jobs().unwrap().is_empty());

    server.await.unwrap();
}
