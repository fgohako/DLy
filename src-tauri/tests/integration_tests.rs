use dly_lib::db::{AppSettings, BinaryStateRow, Database, JobRow, LibraryItemRow};
use dly_lib::engine::{parse_progress_line, ProgressTick};
use dly_lib::error::DlyError;
use dly_lib::paths::{
    clamp_filename_for_dir, match_domain_rule, render_filename_template, resolve_output_dir,
    sanitize_filename, to_ytdlp_output_template, truncate_utf8_safe, unique_output_path,
    DomainRule, FilenameTokens, FolderOrganization, MediaKind,
};
use dly_lib::updater::{
    atomic_swap_with_rollback, decode_manifest_bytes, download_and_verify_to_file,
    download_and_verify_to_file_with_progress, extract_from_zip, extract_github_digest,
    parse_sha256_manifest, resolve_binary, target_asset_specs_for_platform, BinaryInstallLocks,
    BinaryProgressEmitter, BinaryProgressEvent, BinarySource, BinaryUsageTracker, ManagedTool,
};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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
            bytes_downloaded: None,
            bytes_total: None,
        }
    );

    let full = parse_progress_line("dly: 50.0%| 2.00MiB/s|00:10|1048576|2097152").unwrap();
    assert_eq!(full.bytes_downloaded, Some(1_048_576));
    assert_eq!(full.bytes_total, Some(2_097_152));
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
        assert_eq!(db.schema_version().unwrap(), 2);
        assert_eq!(db.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        assert!(db.busy_timeout_ms().unwrap() >= 5000);

        for table in [
            "jobs",
            "library_items",
            "settings",
            "binary_state",
            "gallery_groups",
            "collections",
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
            priority: 0,
            options_json: None,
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
            is_favorite: false,
            tags: Vec::new(),
            collection_id: None,
            notes: None,
        })
        .unwrap();
    }

    // Reopen across restart: schema idempotent, all records intact.
    let reopened = Database::open(&db_file).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 2);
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

#[test]
fn decodes_utf16le_utf16be_and_utf8_bom_manifests() {
    let valid_hex = "cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf";
    let text = format!(
        "Algorithm : SHA256\r\nHash : {}\r\nPath : C:\\deno\\deno-x86_64-pc-windows-msvc.zip\r\n",
        valid_hex.to_uppercase()
    );

    // UTF-16LE with BOM (Windows PowerShell `Get-FileHash` format)
    let mut utf16le = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        utf16le.extend_from_slice(&u.to_le_bytes());
    }
    let decoded_le = decode_manifest_bytes(&utf16le);
    assert_eq!(
        parse_sha256_manifest(&decoded_le, "deno-x86_64-pc-windows-msvc.zip").as_deref(),
        Some(valid_hex)
    );

    // UTF-16BE with BOM
    let mut utf16be = vec![0xFE, 0xFF];
    for u in text.encode_utf16() {
        utf16be.extend_from_slice(&u.to_be_bytes());
    }
    let decoded_be = decode_manifest_bytes(&utf16be);
    assert_eq!(
        parse_sha256_manifest(&decoded_be, "deno-x86_64-pc-windows-msvc.zip").as_deref(),
        Some(valid_hex)
    );

    // UTF-8 with BOM
    let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
    utf8_bom
        .extend_from_slice(format!("{valid_hex}  deno-x86_64-pc-windows-msvc.zip\n").as_bytes());
    let decoded_utf8 = decode_manifest_bytes(&utf8_bom);
    assert_eq!(
        parse_sha256_manifest(&decoded_utf8, "deno-x86_64-pc-windows-msvc.zip").as_deref(),
        Some(valid_hex)
    );
}

#[test]
fn target_asset_specs_cover_all_desktop_platforms_and_fallbacks() {
    for (os, arch) in [
        ("windows", "x86_64"),
        ("windows", "aarch64"),
        ("windows", "x86"),
        ("linux", "x86_64"),
        ("linux", "aarch64"),
        ("macos", "x86_64"),
        ("macos", "aarch64"),
    ] {
        let yt = target_asset_specs_for_platform(ManagedTool::YtDlp, os, arch).unwrap();
        assert!(!yt.is_empty(), "yt-dlp missing for {os}/{arch}");
        let gdl = target_asset_specs_for_platform(ManagedTool::GalleryDl, os, arch).unwrap();
        assert!(
            gdl.len() >= 2,
            "gallery-dl should have Codeberg + GitHub mirror for {os}/{arch}"
        );
        let ff = target_asset_specs_for_platform(ManagedTool::Ffmpeg, os, arch).unwrap();
        assert!(!ff.is_empty(), "ffmpeg missing for {os}/{arch}");
        if os == "windows" {
            assert!(
                ff.iter().any(|s| s.asset_name.contains("-gpl-shared.zip")),
                "windows ffmpeg should include shared fallback for {arch}"
            );
        }
        if !(os == "windows" && arch == "x86") {
            let deno = target_asset_specs_for_platform(ManagedTool::Deno, os, arch).unwrap();
            assert!(!deno.is_empty(), "deno missing for {os}/{arch}");
        }
    }
}

#[tokio::test]
async fn binary_install_locks_serialize_same_tool() {
    let locks = Arc::new(BinaryInstallLocks::new());
    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    let l1 = locks.lock_for(ManagedTool::YtDlp);
    let l2 = locks.lock_for(ManagedTool::YtDlp);
    assert!(Arc::ptr_eq(&l1, &l2));

    let l_other = locks.lock_for(ManagedTool::Ffmpeg);
    assert!(!Arc::ptr_eq(&l1, &l_other));

    let locks_a = Arc::clone(&locks);
    let order_a = Arc::clone(&order);
    let t1 = tokio::spawn(async move {
        let m = locks_a.lock_for(ManagedTool::YtDlp);
        let _g = m.lock().await;
        order_a.lock().unwrap().push("start-1");
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        order_a.lock().unwrap().push("end-1");
    });

    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    let locks_b = Arc::clone(&locks);
    let order_b = Arc::clone(&order);
    let t2 = tokio::spawn(async move {
        let m = locks_b.lock_for(ManagedTool::YtDlp);
        let _g = m.lock().await;
        order_b.lock().unwrap().push("start-2");
        order_b.lock().unwrap().push("end-2");
    });

    t1.await.unwrap();
    t2.await.unwrap();
    assert_eq!(
        *order.lock().unwrap(),
        vec!["start-1", "end-1", "start-2", "end-2"]
    );
}

#[tokio::test]
async fn streaming_download_emits_binary_progress_events() {
    let payload: Vec<u8> = vec![42u8; 4096];
    let expected_hex = hex::encode(Sha256::digest(&payload));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await.unwrap();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(&payload).await.unwrap();
    });

    let events: Arc<Mutex<Vec<BinaryProgressEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_clone = Arc::clone(&events);
    let emitter: BinaryProgressEmitter = Arc::new(move |evt| {
        ev_clone.lock().unwrap().push(evt);
    });

    let dir = tempdir().unwrap();
    let dest = dir.path().join("bin.exe");
    let client = reqwest::Client::new();
    let actual = download_and_verify_to_file_with_progress(
        &client,
        &format!("http://{addr}/bin.exe"),
        "deno",
        "bin.exe",
        &expected_hex,
        &dest,
        Some(&emitter),
    )
    .await
    .unwrap();
    assert_eq!(actual, expected_hex);
    server.await.unwrap();

    let captured = events.lock().unwrap();
    assert!(captured
        .iter()
        .any(|e| e.stage == "downloading" && e.bytes_total == Some(4096)));
    assert!(captured
        .iter()
        .any(|e| e.stage == "verifying" && e.bytes_downloaded == 4096));
}

#[test]
fn filename_templates_date_folder_and_domain_rules() {
    let tokens = FilenameTokens {
        title: "My:Demo",
        site: "youtube",
        uploader: "ChannelX",
        id: "xyz99",
        date: "2026-12-20",
        ext: "mp4",
        resolution: "1080p",
    };
    assert_eq!(
        render_filename_template("{uploader} - {title} [{id}]", &tokens),
        "ChannelX - My_Demo [xyz99]"
    );
    let yt_tmpl = to_ytdlp_output_template("{uploader} - {title} [{id}]");
    assert!(yt_tmpl.contains("%(uploader,channel|unknown).60s"));
    assert!(yt_tmpl.ends_with(".%(ext)s"));

    let base = PathBuf::from("/tmp/DLyRoot");
    let dated = resolve_output_dir(
        &base,
        FolderOrganization::ByDate,
        MediaKind::Video,
        None,
        None,
    );
    let folder = dated.file_name().unwrap().to_str().unwrap();
    assert_eq!(folder.len(), 7);
    assert_eq!(folder.chars().nth(4), Some('-'));

    let rules = vec![
        DomainRule {
            domain: "youtube.com".to_string(),
            subfolder: Some("YouTube".to_string()),
            preset: Some("mp4".to_string()),
        },
        DomainRule {
            domain: "soundcloud.com".to_string(),
            subfolder: Some("Music".to_string()),
            preset: Some("mp3".to_string()),
        },
    ];
    assert_eq!(
        match_domain_rule(&rules, "music.youtube.com").and_then(|r| r.subfolder.as_deref()),
        Some("YouTube")
    );
    assert!(match_domain_rule(&rules, "example.org").is_none());
}

#[test]
fn sqlite_v2_favorites_tags_collections_duplicates_breakdown_and_priority() {
    let db = Database::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), 2);

    let coll = db.create_collection("Archive", Some("#14b8a6")).unwrap();
    db.insert_library_item(&LibraryItemRow {
        id: "a1".to_string(),
        job_id: None,
        gallery_group_id: None,
        title: "Clip One".to_string(),
        source_url: "https://example.com/clip-1".to_string(),
        site: Some("example.com".to_string()),
        media_kind: "video".to_string(),
        file_path: "/tmp/clip1.mp4".to_string(),
        file_ext: Some("mp4".to_string()),
        file_size: Some(1000),
        width: Some(1920),
        height: Some(1080),
        duration_secs: Some(10.0),
        thumbnail_path: None,
        file_missing: false,
        created_at: "2026-12-20T00:00:00Z".to_string(),
        is_favorite: false,
        tags: vec![],
        collection_id: None,
        notes: None,
    })
    .unwrap();
    db.insert_library_item(&LibraryItemRow {
        id: "a2".to_string(),
        job_id: None,
        gallery_group_id: None,
        title: "Track One".to_string(),
        source_url: "https://example.com/track-1".to_string(),
        site: Some("example.com".to_string()),
        media_kind: "audio".to_string(),
        file_path: "/tmp/track1.mp3".to_string(),
        file_ext: Some("mp3".to_string()),
        file_size: Some(500),
        width: None,
        height: None,
        duration_secs: Some(180.0),
        thumbnail_path: None,
        file_missing: false,
        created_at: "2026-12-20T00:01:00Z".to_string(),
        is_favorite: false,
        tags: vec![],
        collection_id: None,
        notes: None,
    })
    .unwrap();

    assert!(db.toggle_library_favorite("a1").unwrap());
    db.set_library_item_tags("a1", &["Tutorial".to_string(), "Rust".to_string()])
        .unwrap();
    db.set_library_item_collection("a1", Some(&coll.id))
        .unwrap();

    let favs = db
        .query_library_items_filtered(None, None, None, true, Some("rust"), Some(&coll.id))
        .unwrap();
    assert_eq!(favs.len(), 1);
    assert_eq!(favs[0].id, "a1");
    assert!(favs[0].is_favorite);
    assert_eq!(favs[0].tags, vec!["tutorial", "rust"]);

    let dup = db
        .find_duplicate_by_url("https://example.com/clip-1/")
        .unwrap()
        .unwrap();
    assert_eq!(dup.id, "a1");

    let stats = db.get_storage_breakdown().unwrap();
    assert_eq!(stats.total_bytes, 1500);
    assert_eq!(stats.total_count, 2);
    assert_eq!(stats.video_bytes, 1000);
    assert_eq!(stats.audio_bytes, 500);

    let colls = db.list_collections().unwrap();
    assert_eq!(colls.len(), 1);
    assert_eq!(colls[0].item_count, 1);

    // Job priority ordering
    for (id, prio) in [("j-low", 0), ("j-high", 10)] {
        db.insert_job(&JobRow {
            id: id.to_string(),
            url: format!("https://example.com/{id}"),
            title: None,
            site: Some("example.com".to_string()),
            media_kind: "video".to_string(),
            engine_tier: Some("direct".to_string()),
            format_id: None,
            convert_to: None,
            output_dir: "/tmp".to_string(),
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
            created_at: "2026-12-20T00:00:00Z".to_string(),
            updated_at: "2026-12-20T00:00:00Z".to_string(),
            priority: prio,
            options_json: None,
        })
        .unwrap();
    }
    let ordered = db.list_jobs().unwrap();
    assert_eq!(ordered[0].id, "j-high");
    assert_eq!(ordered[1].id, "j-low");
}

#[test]
fn sqlite_migrates_v1_database_non_destructively_to_v2() {
    let dir = tempdir().unwrap();
    let db_file = dir.path().join("legacy_v1.db");
    {
        let conn = rusqlite::Connection::open(&db_file).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL);
            CREATE TABLE binary_state (tool TEXT PRIMARY KEY, version TEXT, sha256 TEXT, source_url TEXT, installed_at TEXT, last_checked_at TEXT, latest_version TEXT, latest_sha256 TEXT, update_available INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE gallery_groups (id TEXT PRIMARY KEY, title TEXT NOT NULL, source_url TEXT NOT NULL, site TEXT, folder_path TEXT, item_count INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
            CREATE TABLE jobs (id TEXT PRIMARY KEY, url TEXT NOT NULL, title TEXT, site TEXT, media_kind TEXT NOT NULL DEFAULT 'video', engine_tier TEXT, format_id TEXT, convert_to TEXT, output_dir TEXT NOT NULL, output_path TEXT, gallery_group_id TEXT, headers_json TEXT, auth_mode TEXT, status TEXT NOT NULL DEFAULT 'queued', percent REAL NOT NULL DEFAULT 0.0, speed TEXT, eta TEXT, bytes_downloaded INTEGER NOT NULL DEFAULT 0, bytes_total INTEGER, error_code TEXT, error_message TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
            CREATE TABLE library_items (id TEXT PRIMARY KEY, job_id TEXT, gallery_group_id TEXT, title TEXT NOT NULL, source_url TEXT NOT NULL, site TEXT, media_kind TEXT NOT NULL, file_path TEXT NOT NULL UNIQUE, file_ext TEXT, file_size INTEGER, width INTEGER, height INTEGER, duration_secs REAL, thumbnail_path TEXT, file_missing INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
            INSERT INTO library_items (id, title, source_url, media_kind, file_path, created_at) VALUES ('old-1', 'Legacy Video', 'https://example.com/old', 'video', '/tmp/old.mp4', '2025-01-01T00:00:00Z');
            PRAGMA user_version = 1;
            ",
        ).unwrap();
    }
    let migrated = Database::open(&db_file).unwrap();
    assert_eq!(migrated.schema_version().unwrap(), 2);
    let items = migrated.list_library_items().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "old-1");
    assert_eq!(items[0].title, "Legacy Video");
    assert!(!items[0].is_favorite);
    assert!(items[0].tags.is_empty());
}
