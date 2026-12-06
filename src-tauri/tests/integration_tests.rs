use dly_lib::db::{AppSettings, BinaryStateRow, Database, JobRow, LibraryItemRow};
use dly_lib::engine::{parse_progress_line, ProgressTick};
use dly_lib::error::DlyError;
use dly_lib::paths::{
    clamp_filename_for_dir, resolve_output_dir, sanitize_filename, truncate_utf8_safe,
    unique_output_path, FolderOrganization, MediaKind,
};
use dly_lib::updater::{
    atomic_swap_with_rollback, download_and_verify_to_file, extract_from_zip,
    extract_github_digest, parse_sha256_manifest, resolve_binary, BinarySource, BinaryUsageTracker,
    ManagedTool,
};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zip::write::SimpleFileOptions;

#[test]
fn parses_ytdlp_progress_line() {
    let parsed = parse_progress_line("dly: 42.5%| 5.20MiB/s|00:18").unwrap();
    assert_eq!(
        parsed,
        ProgressTick {
            percent: 42.5,
            speed: Some("5.20MiB/s".to_string()),
            eta: Some("00:18".to_string()),
        }
    );
}

#[test]
fn sanitizes_windows_and_linux_filenames() {
    assert_eq!(
        sanitize_filename("My:Video?Title*2026."),
        "My_Video_Title_2026"
    );
    assert_eq!(sanitize_filename("CON.mp4"), "_CON.mp4");
}

#[test]
fn routes_folders_by_org_and_blocks_gallery_traversal() {
    let base = PathBuf::from("/tmp/DLyRoot");
    assert_eq!(
        resolve_output_dir(
            &base,
            FolderOrganization::ByMediaType,
            MediaKind::Video,
            None,
            None
        ),
        base.join("Videos")
    );
    assert_eq!(
        resolve_output_dir(
            &base,
            FolderOrganization::ByMediaType,
            MediaKind::Image,
            None,
            None
        ),
        base.join("Images")
    );
    assert_eq!(
        resolve_output_dir(
            &base,
            FolderOrganization::ByMediaType,
            MediaKind::Gif,
            None,
            None
        ),
        base.join("GIFs")
    );
    assert_eq!(
        resolve_output_dir(
            &base,
            FolderOrganization::ByMediaType,
            MediaKind::Audio,
            None,
            None
        ),
        base.join("Audio")
    );
    assert_eq!(
        resolve_output_dir(
            &base,
            FolderOrganization::Flat,
            MediaKind::Image,
            None,
            None
        ),
        base
    );
    assert_eq!(
        resolve_output_dir(
            &base,
            FolderOrganization::BySite,
            MediaKind::Image,
            Some("instagram.com"),
            Some("../secret:album?")
        ),
        base.join("instagram.com").join("__secret_album_")
    );
}

#[test]
fn truncates_utf8_safely_and_guards_reserved_after_truncation() {
    let emojis = "🎬🎥🔥alpha_beta_gamma_delta";
    let truncated = truncate_utf8_safe(emojis, 6, 15);
    assert!(truncated.chars().count() <= 6);
    assert!(truncated.len() <= 15);
    assert!(!truncated.is_empty());

    // `"CON_very_long_name"` truncated to 3 chars would become `"CON"`, which must be guarded.
    assert_eq!(truncate_utf8_safe("CON_very_long_name", 3, 20), "_CO");
    assert_eq!(truncate_utf8_safe("CON_very_long_name", 3, 20).len(), 3);
}

#[test]
fn clamps_long_paths_and_generates_unique_collision_names() {
    let dir = tempdir().unwrap();
    let long_stem = "a".repeat(300);
    let (stem, ext) = clamp_filename_for_dir(dir.path(), &long_stem, Some(".MP4"), 240);
    assert_eq!(ext.as_deref(), Some("mp4"));
    let full_len = dir.path().to_string_lossy().chars().count() + 1 + stem.chars().count() + 4;
    assert!(full_len <= 240);

    let p0 = unique_output_path(dir.path(), "clip", Some("mp4"));
    assert_eq!(p0.file_name().unwrap(), "clip.mp4");
    fs::write(&p0, b"1").unwrap();

    let p1 = unique_output_path(dir.path(), "clip", Some("mp4"));
    assert_eq!(p1.file_name().unwrap(), "clip (1).mp4");
    fs::write(&p1, b"2").unwrap();

    let p2 = unique_output_path(dir.path(), "clip", Some("mp4"));
    assert_eq!(p2.file_name().unwrap(), "clip (2).mp4");
}

#[test]
fn sqlite_wal_persistence_and_no_cookie_columns() {
    let dir = tempdir().unwrap();
    let db_file = dir.path().join("nested").join("dly.db");

    {
        let db = Database::open(&db_file).unwrap();
        assert_eq!(db.schema_version().unwrap(), 1);
        assert_eq!(db.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        assert!(db.busy_timeout_ms().unwrap() >= 5000);

        for table in [
            "jobs",
            "library_items",
            "settings",
            "binary_state",
            "gallery_groups",
        ] {
            let cols = db.table_columns(table).unwrap();
            assert!(
                !cols
                    .iter()
                    .any(|c| c.to_ascii_lowercase().contains("cookie")),
                "table {table} must never contain cookie columns"
            );
        }

        let mut settings = AppSettings::with_default_dir("/tmp/dly-out");
        settings.max_concurrent = 4;
        settings.folder_organization = FolderOrganization::BySite;
        db.save_settings(&settings).unwrap();

        let mut bad_concurrency = settings.clone();
        bad_concurrency.max_concurrent = 0;
        assert!(matches!(
            db.save_settings(&bad_concurrency),
            Err(DlyError::InvalidSetting(_))
        ));

        let mut bad_cookie = settings.clone();
        bad_cookie.cookie_mode = "insecure".to_string();
        assert!(matches!(
            db.save_settings(&bad_cookie),
            Err(DlyError::InvalidSetting(_))
        ));

        db.upsert_binary_state(&BinaryStateRow {
            tool: "yt-dlp".to_string(),
            version: Some("2026.12.06".to_string()),
            sha256: Some("a".repeat(64)),
            source_url: Some("https://example.com/yt-dlp".to_string()),
            installed_at: Some("2026-12-06T00:00:00Z".to_string()),
            last_checked_at: Some("2026-12-06T00:00:00Z".to_string()),
            latest_version: Some("2026.12.06".to_string()),
            latest_sha256: Some("a".repeat(64)),
            update_available: false,
        })
        .unwrap();

        db.insert_job(&JobRow {
            id: "job-1".to_string(),
            url: "https://example.com/video.mp4".to_string(),
            title: Some("Sample".to_string()),
            site: Some("example.com".to_string()),
            media_kind: "video".to_string(),
            engine_tier: Some("direct".to_string()),
            format_id: None,
            convert_to: None,
            output_dir: "/tmp/dly-out/Videos".to_string(),
            output_path: None,
            gallery_group_id: None,
            headers_json: None,
            auth_mode: None,
            status: "queued".to_string(),
            percent: 0.0,
            speed: None,
            eta: None,
            bytes_downloaded: 0,
            bytes_total: None,
            error_code: None,
            error_message: None,
            created_at: "2026-12-06T00:00:00Z".to_string(),
            updated_at: "2026-12-06T00:00:00Z".to_string(),
        })
        .unwrap();

        db.insert_library_item(&LibraryItemRow {
            id: "lib-1".to_string(),
            job_id: Some("job-1".to_string()),
            gallery_group_id: None,
            title: "Sample".to_string(),
            source_url: "https://example.com/video.mp4".to_string(),
            site: Some("example.com".to_string()),
            media_kind: "video".to_string(),
            file_path: "/tmp/dly-out/Videos/Sample.mp4".to_string(),
            file_ext: Some("mp4".to_string()),
            file_size: Some(1234),
            width: Some(1920),
            height: Some(1080),
            duration_secs: Some(12.5),
            thumbnail_path: None,
            file_missing: false,
            created_at: "2026-12-06T00:00:00Z".to_string(),
        })
        .unwrap();
    }

    // Reopen across restart: schema idempotent, all records intact.
    let reopened = Database::open(&db_file).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 1);
    let loaded = reopened.load_settings("/fallback").unwrap();
    assert_eq!(loaded.download_dir, "/tmp/dly-out");
    assert_eq!(loaded.max_concurrent, 4);
    assert_eq!(loaded.folder_organization, FolderOrganization::BySite);
    assert!(reopened.get_binary_state("yt-dlp").unwrap().is_some());
    assert_eq!(reopened.list_jobs().unwrap().len(), 1);
    assert_eq!(reopened.list_library_items().unwrap().len(), 1);
}

#[test]
fn binary_resolution_precedence_and_usage_tracker() {
    let dir = tempdir().unwrap();
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();

    let custom_file = dir.path().join("custom-ytdlp");
    fs::write(&custom_file, b"custom").unwrap();
    let managed_file = bin_dir.join(ManagedTool::YtDlp.executable_name());
    fs::write(&managed_file, b"managed").unwrap();

    let r1 = resolve_binary(
        ManagedTool::YtDlp,
        Some(custom_file.to_str().unwrap()),
        &bin_dir,
    );
    assert_eq!(r1.source, BinarySource::Custom);
    assert_eq!(r1.path.as_deref(), Some(custom_file.as_path()));

    let r2 = resolve_binary(ManagedTool::YtDlp, Some("/nonexistent/ytdlp"), &bin_dir);
    assert_eq!(r2.source, BinarySource::Managed);
    assert_eq!(r2.path.as_deref(), Some(managed_file.as_path()));

    let tracker = BinaryUsageTracker::new();
    assert!(!tracker.is_busy(ManagedTool::Ffmpeg));
    {
        let _guard = tracker.acquire(ManagedTool::Ffmpeg);
        assert!(tracker.is_busy(ManagedTool::Ffmpeg));
    }
    assert!(!tracker.is_busy(ManagedTool::Ffmpeg));
}

#[test]
fn checksum_parsers_atomic_swap_and_zip_slip_guard() {
    let valid_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let manifest = format!("# comment\nnot-hex yt-dlp_linux\n{valid_hex}  *./yt-dlp_linux\n");
    assert_eq!(
        parse_sha256_manifest(&manifest, "yt-dlp_linux").as_deref(),
        Some(valid_hex)
    );
    assert_eq!(
        parse_sha256_manifest(&format!("{valid_hex}\n"), "deno.zip").as_deref(),
        Some(valid_hex)
    );
    assert!(parse_sha256_manifest("short-hex yt-dlp_linux", "yt-dlp_linux").is_none());

    assert_eq!(
        extract_github_digest(Some(&format!("sha256:{}", valid_hex.to_uppercase()))).as_deref(),
        Some(valid_hex)
    );
    assert!(extract_github_digest(Some("sha256:bad")).is_none());

    // Atomic swap: fresh install + upgrade replacement.
    let dir = tempdir().unwrap();
    let target = dir.path().join("bin").join("tool");
    let staged1 = dir.path().join("staged1");
    fs::write(&staged1, b"v1").unwrap();
    atomic_swap_with_rollback(&staged1, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"v1");

    let staged2 = dir.path().join("staged2");
    fs::write(&staged2, b"v2").unwrap();
    atomic_swap_with_rollback(&staged2, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"v2");
    assert!(!target.with_extension("dly-bak").exists());

    // Rollback check: missing staged source preserves existing target intact.
    let missing_staged = dir.path().join("does-not-exist");
    assert!(atomic_swap_with_rollback(&missing_staged, &target).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"v2");

    // Zip extraction ignores traversal entries and extracts exact basename.
    let zip_path = dir.path().join("test.zip");
    {
        let f = File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("../../evil.txt", opts).unwrap();
        zw.write_all(b"evil").unwrap();
        zw.start_file("ffmpeg-dir/bin/ffmpeg", opts).unwrap();
        zw.write_all(b"good-ffmpeg").unwrap();
        zw.finish().unwrap();
    }
    let out_dir = dir.path().join("extracted");
    let extracted = extract_from_zip(&zip_path, &["ffmpeg"], &out_dir).unwrap();
    assert_eq!(extracted.len(), 1);
    assert_eq!(extracted[0].0, "ffmpeg");
    assert_eq!(fs::read(out_dir.join("ffmpeg")).unwrap(), b"good-ffmpeg");
    assert!(!dir.path().join("evil.txt").exists());
}

#[tokio::test]
async fn streaming_download_verifies_sha256_and_fails_closed() {
    let payload = b"hello-dly-binary-payload-12345";
    let expected_hex = hex::encode(Sha256::digest(payload));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await.unwrap();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(payload).await.unwrap();
        }
    });

    let client = reqwest::Client::new();
    let url = format!("http://{addr}/asset.bin");
    let dir = tempdir().unwrap();

    // 1. Valid SHA256 succeeds.
    let good_dest = dir.path().join("good.bin");
    let actual = download_and_verify_to_file(
        &client,
        &url,
        "yt-dlp",
        "asset.bin",
        &expected_hex,
        &good_dest,
    )
    .await
    .unwrap();
    assert_eq!(actual, expected_hex);
    assert_eq!(fs::read(&good_dest).unwrap(), payload);

    // 2. Wrong SHA256 fails closed and deletes temp file.
    let bad_dest = dir.path().join("bad.bin");
    let wrong_hex = "f".repeat(64);
    let err =
        download_and_verify_to_file(&client, &url, "yt-dlp", "asset.bin", &wrong_hex, &bad_dest)
            .await
            .unwrap_err();
    assert_eq!(err.code(), "CHECKSUM_MISMATCH");
    assert!(!bad_dest.exists());

    // 3. Invalid/missing expected digest fails closed before download.
    let err_missing =
        download_and_verify_to_file(&client, &url, "yt-dlp", "asset.bin", "bad", &bad_dest)
            .await
            .unwrap_err();
    assert_eq!(err_missing.code(), "CHECKSUM_MISSING");

    server.await.unwrap();
}

#[test]
fn parses_powershell_and_bsd_sha256_manifests() {
    use dly_lib::updater::parse_sha256_manifest;

    let ps_manifest = "\r\nAlgorithm : SHA256\r\nHash      : CBA84B26E0DF5AE7F74FC66B86A95B866872A86292EBD84FA1E959927EDD93BF\r\nPath      : C:\\a\\deno\\deno-x86_64-pc-windows-msvc.zip\r\n";
    assert_eq!(
        parse_sha256_manifest(ps_manifest, "deno-x86_64-pc-windows-msvc.zip").as_deref(),
        Some("cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf")
    );

    let bsd_manifest = "SHA256 (yt-dlp_linux) = BABEAAD74DE6D6457EA026B3934FFF8DE57E0D65A353D93895957AF07C427046\n";
    assert_eq!(
        parse_sha256_manifest(bsd_manifest, "yt-dlp_linux").as_deref(),
        Some("babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046")
    );
}
