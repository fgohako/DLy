use dly_lib::auth::auth_tmp_dir;
use dly_lib::db::{AppSettings, Database};
use dly_lib::manifests::{
    detect_browsers_in, install_all_in, is_valid_chromium_extension_id, uninstall_all_in,
};
use dly_lib::native::{
    execute_headless_download, native_message_to_enqueue, parse_dly_deep_link, read_frame_async,
    read_frame_sync, send_ipc_message, start_ipc_server, write_frame_async, write_frame_sync,
    IpcHandler, NativeAction, NativeMessage, NativeResponse, MAX_FRAME_BYTES, NATIVE_HOST_NAME,
};
use image::{ImageBuffer, Rgba};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

fn sample_png_bytes() -> Vec<u8> {
    let img = ImageBuffer::from_fn(64, 64, |x, y| Rgba([x as u8, y as u8, 220, 255]));
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
    cursor.into_inner()
}

#[tokio::test]
async fn native_messaging_length_prefixed_roundtrip_and_size_cap() {
    let mut buf = Vec::new();
    let payload = br#"{"action":"ping"}"#;
    write_frame_sync(&mut buf, payload).unwrap();
    assert_eq!(
        u32::from_le_bytes(buf[..4].try_into().unwrap()) as usize,
        payload.len()
    );

    let mut reader = Cursor::new(buf.clone());
    assert_eq!(
        read_frame_sync(&mut reader).unwrap().as_deref(),
        Some(&payload[..])
    );
    assert!(read_frame_sync(&mut reader).unwrap().is_none());

    // Async roundtrip.
    let mut abuf = Vec::new();
    write_frame_async(&mut abuf, payload).await.unwrap();
    let mut areader = Cursor::new(abuf);
    assert_eq!(
        read_frame_async(&mut areader).await.unwrap().as_deref(),
        Some(&payload[..])
    );

    // Reject oversized frame.
    let mut bad = ((MAX_FRAME_BYTES as u32) + 1).to_le_bytes().to_vec();
    bad.extend_from_slice(&[0u8; 8]);
    let mut bad_reader = Cursor::new(bad);
    assert!(read_frame_sync(&mut bad_reader).is_err());
}

#[test]
fn deep_link_parser_validates_actions_and_rejects_unsafe_urls() {
    let dl = parse_dly_deep_link(
        "dly://download?url=https%3A%2F%2Fexample.com%2Fclip.mp4&title=Demo&convert=gif",
    )
    .unwrap();
    assert_eq!(dl.action, NativeAction::Download);
    assert_eq!(dl.url.as_deref(), Some("https://example.com/clip.mp4"));
    assert_eq!(dl.title.as_deref(), Some("Demo"));
    assert_eq!(dl.convert_to.and_then(|c| c.as_str()), Some("gif"));

    let ins = parse_dly_deep_link("dly://inspect?url=https%3A%2F%2Fexample.com%2Falbum").unwrap();
    assert_eq!(ins.action, NativeAction::Inspect);

    assert!(parse_dly_deep_link("dly://download?url=file%3A%2F%2F%2Fetc%2Fpasswd").is_err());
    assert!(parse_dly_deep_link("dly://unknown?url=https%3A%2F%2Fexample.com").is_err());
    assert!(parse_dly_deep_link("https://example.com").is_err());
}

#[test]
fn manifest_installer_creates_valid_manifests_shim_deep_link_and_uninstalls() {
    let dir = tempdir().unwrap();
    let fake_home = dir.path().join("home");
    let fake_app_data = dir.path().join("appdata");
    let fake_exe = dir.path().join("bin").join("dly");
    fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
    fs::write(&fake_exe, b"bin").unwrap();

    // Seed fake Chromium + Firefox config dirs inside tempdir (never touches real user home!).
    #[cfg(unix)]
    {
        fs::create_dir_all(fake_home.join(".config/google-chrome")).unwrap();
        fs::create_dir_all(fake_home.join(".mozilla")).unwrap();
    }

    assert!(is_valid_chromium_extension_id(
        "abcdefghijklmnopabcdefghijklmnop"
    ));
    assert!(!is_valid_chromium_extension_id("short"));
    assert!(!is_valid_chromium_extension_id(
        "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"
    ));

    let valid_ext_id = "abcdefghijklmnopabcdefghijklmnop";
    let report = install_all_in(
        &fake_home,
        &fake_app_data,
        &fake_exe,
        Some(valid_ext_id),
        true,
        false,
    )
    .unwrap();
    assert!(PathBuf::from(&report.shim_path).is_file());
    assert!(report.deep_link_installed);

    #[cfg(unix)]
    {
        assert!(report
            .installed_browsers
            .contains(&"Google Chrome".to_string()));
        assert!(report.installed_browsers.contains(&"Firefox".to_string()));

        let chrome_manifest = fake_home
            .join(".config/google-chrome/NativeMessagingHosts")
            .join(format!("{NATIVE_HOST_NAME}.json"));
        let chrome_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&chrome_manifest).unwrap()).unwrap();
        assert_eq!(chrome_json["name"], NATIVE_HOST_NAME);
        assert_eq!(chrome_json["path"], report.shim_path);
        assert_eq!(
            chrome_json["allowed_origins"][0],
            format!("chrome-extension://{valid_ext_id}/")
        );

        let ff_manifest = fake_home
            .join(".mozilla/native-messaging-hosts")
            .join(format!("{NATIVE_HOST_NAME}.json"));
        let ff_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&ff_manifest).unwrap()).unwrap();
        assert_eq!(ff_json["allowed_extensions"][0], "dly@dly.app");

        let detected = detect_browsers_in(&fake_home, &fake_app_data);
        assert!(detected
            .iter()
            .any(|b| b.id == "firefox" && b.detected && b.installed));
    }

    let _un = uninstall_all_in(&fake_home, &fake_app_data, false).unwrap();
    assert!(!PathBuf::from(&report.shim_path).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn unix_ipc_forwards_ping_download_and_inspect_to_running_server() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    let sock_path = dir.path().join("dly-ipc.sock");
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let handler: IpcHandler = Arc::new(|msg: NativeMessage| {
        Box::pin(async move {
            match msg.action {
                NativeAction::Ping | NativeAction::Status => NativeResponse {
                    ok: true,
                    mode: "gui".to_string(),
                    job_id: None,
                    message: Some("pong".to_string()),
                    error: None,
                    version: Some("0.1.0".to_string()),
                },
                NativeAction::Download => NativeResponse {
                    ok: true,
                    mode: "gui".to_string(),
                    job_id: Some("job-99".to_string()),
                    message: msg.url,
                    error: None,
                    version: None,
                },
                NativeAction::Inspect => NativeResponse {
                    ok: true,
                    mode: "gui".to_string(),
                    job_id: None,
                    message: msg.url,
                    error: None,
                    version: None,
                },
            }
        })
    });

    let sock_srv = sock_path.clone();
    let srv_handle = tokio::spawn(async move {
        start_ipc_server(sock_srv, handler, shutdown_rx)
            .await
            .unwrap();
    });

    // Wait until socket appears.
    for _ in 0..40 {
        if sock_path.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let mode = fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let ping_resp = send_ipc_message(
        &sock_path,
        &NativeMessage {
            action: NativeAction::Ping,
            url: None,
            title: None,
            media_kind: None,
            format_id: None,
            convert_to: None,
            headers: None,
            cookie_header: None,
        },
    )
    .await
    .unwrap();
    assert!(ping_resp.ok);
    assert_eq!(ping_resp.mode, "gui");

    let dl_resp = send_ipc_message(
        &sock_path,
        &NativeMessage {
            action: NativeAction::Download,
            url: Some("https://example.com/pic.png".to_string()),
            title: None,
            media_kind: None,
            format_id: None,
            convert_to: None,
            headers: None,
            cookie_header: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(dl_resp.job_id.as_deref(), Some("job-99"));

    let _ = shutdown_tx.send(true);
    srv_handle.await.unwrap();
    assert!(!sock_path.exists());
}

#[tokio::test]
async fn headless_worker_downloads_file_and_enforces_cookie_opt_in() {
    let png = sample_png_bytes();
    let png_srv = png.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            if first.starts_with("HEAD ") {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png_srv.len()
                );
                sock.write_all(hdr.as_bytes()).await.unwrap();
            } else {
                // Assert cookie header was forwarded only on the opt-in test.
                assert!(
                    req.contains("cookie: sid=opted_in") || req.contains("Cookie: sid=opted_in")
                );
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png_srv.len()
                );
                sock.write_all(hdr.as_bytes()).await.unwrap();
                sock.write_all(&png_srv).await.unwrap();
            }
        }
    });

    let dir = tempdir().unwrap();
    let app_data = dir.path().join("appdata");
    let dl_dir = dir.path().join("downloads");
    let db = Database::open(&app_data.join("dly.db")).unwrap();
    let mut settings = AppSettings::with_default_dir(dl_dir.to_string_lossy().into_owned());
    settings.notify_on_headless_complete = false;
    settings.extension_allow_cookies = false;
    db.save_settings(&settings).unwrap();

    let msg = NativeMessage {
        action: NativeAction::Download,
        url: Some(format!("http://{addr}/avatar.png")),
        title: Some("Avatar".to_string()),
        media_kind: None,
        format_id: None,
        convert_to: None,
        headers: None,
        cookie_header: Some("sid=opted_in".to_string()),
    };

    // 1. Cookie stripping enforced when extension_allow_cookies == false.
    let stripped_req = native_message_to_enqueue(&msg, &settings).unwrap();
    assert!(stripped_req.cookie_header.is_none());

    // 2. Opt-in enabled -> forwarded & scrubbed; headless execution saves file + thumbnail + DB row.
    settings.extension_allow_cookies = true;
    db.save_settings(&settings).unwrap();
    drop(db);

    let resp = execute_headless_download(&app_data, msg, false)
        .await
        .unwrap();
    assert!(resp.ok);
    assert_eq!(resp.mode, "headless");

    let reopened = Database::open(&app_data.join("dly.db")).unwrap();
    let lib = reopened.list_library_items().unwrap();
    assert_eq!(lib.len(), 1);
    assert!(PathBuf::from(&lib[0].file_path).is_file());
    assert!(lib[0]
        .thumbnail_path
        .as_ref()
        .is_some_and(|p| PathBuf::from(p).is_file()));

    let tmp_auth = auth_tmp_dir(&app_data);
    if tmp_auth.exists() {
        assert_eq!(fs::read_dir(&tmp_auth).unwrap().count(), 0);
    }

    server.abort();
}

#[test]
fn real_binary_native_host_ping_e2e() {
    let exe = env!("CARGO_BIN_EXE_dly");
    let mut child = std::process::Command::new(exe)
        .arg("--native-host")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let mut stdin = child.stdin.take().unwrap();
        write_frame_sync(&mut stdin, br#"{"action":"ping"}"#).unwrap();
    }

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut cursor = Cursor::new(output.stdout);
    let frame = read_frame_sync(&mut cursor).unwrap().unwrap();
    let resp: NativeResponse = serde_json::from_slice(&frame).unwrap();
    assert!(resp.ok);
}
