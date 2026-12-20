use crate::auth;
use crate::db::{AppSettings, Database};
use crate::engine::validate_http_url;
use crate::error::{DlyError, DlyResult};
use crate::media::ConversionTarget;
use crate::paths::{db_path, default_dly_download_root, MediaKind};
use crate::queue::{EnqueueRequest, QueueManager};
use crate::updater::BinaryUsageTracker;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::watch;

pub const NATIVE_HOST_NAME: &str = "app.dly.downloader";
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeAction {
    Ping,
    Download,
    Inspect,
    Status,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMessage {
    pub action: NativeAction,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub media_kind: Option<MediaKind>,
    #[serde(default)]
    pub format_id: Option<String>,
    #[serde(default)]
    pub convert_to: Option<ConversionTarget>,
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
    #[serde(default)]
    pub cookie_header: Option<String>,
}

impl fmt::Debug for NativeMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeMessage")
            .field("action", &self.action)
            .field("url", &self.url)
            .field("title", &self.title)
            .field("media_kind", &self.media_kind)
            .field("format_id", &self.format_id)
            .field("convert_to", &self.convert_to)
            .field(
                "cookie_header",
                &self.cookie_header.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeResponse {
    pub ok: bool,
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl NativeResponse {
    pub fn err(mode: &str, err: impl fmt::Display) -> Self {
        Self {
            ok: false,
            mode: mode.to_string(),
            job_id: None,
            message: None,
            error: Some(err.to_string()),
            version: None,
        }
    }
}

pub fn read_frame_sync<R: Read>(reader: &mut R) -> DlyResult<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(DlyError::Io(e)),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(DlyError::InvalidInput(format!(
            "Invalid native message frame length: {len}"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(buf))
}

pub fn write_frame_sync<W: Write>(writer: &mut W, payload: &[u8]) -> DlyResult<()> {
    if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
        return Err(DlyError::InvalidInput(format!(
            "Invalid outgoing native frame length: {}",
            payload.len()
        )));
    }
    let len = (payload.len() as u32).to_le_bytes();
    writer.write_all(&len)?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

pub async fn read_frame_async<R: AsyncRead + Unpin>(reader: &mut R) -> DlyResult<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(DlyError::Io(e)),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(DlyError::InvalidInput(format!(
            "Invalid async frame length: {len}"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

pub async fn write_frame_async<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> DlyResult<()> {
    if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
        return Err(DlyError::InvalidInput(format!(
            "Invalid outgoing async frame length: {}",
            payload.len()
        )));
    }
    let len = (payload.len() as u32).to_le_bytes();
    writer.write_all(&len).await?;
    writer.write_all(payload).await?;
    writer.flush().await?;
    Ok(())
}

/// Parses `dly://download?url=...&title=...&convert=...` or `dly://inspect?url=...`.
pub fn parse_dly_deep_link(raw: &str) -> DlyResult<NativeMessage> {
    let trimmed = raw.trim();
    let parsed = url::Url::parse(trimmed)
        .map_err(|e| DlyError::InvalidInput(format!("Invalid deep link: {e}")))?;
    if parsed.scheme() != "dly" {
        return Err(DlyError::InvalidInput(
            "Deep link scheme must be 'dly://'".to_string(),
        ));
    }

    let action = match parsed.host_str().unwrap_or("") {
        "download" => NativeAction::Download,
        "inspect" => NativeAction::Inspect,
        other => {
            return Err(DlyError::InvalidInput(format!(
                "Unsupported dly:// action '{other}'"
            )));
        }
    };

    let mut target_url: Option<String> = None;
    let mut title: Option<String> = None;
    let mut convert_to: Option<ConversionTarget> = None;

    for (k, v) in parsed.query_pairs() {
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match k.as_ref() {
            "url" => target_url = Some(val.to_string()),
            "title" => title = Some(val.to_string()),
            "convert" => convert_to = Some(ConversionTarget::parse(Some(val))),
            _ => {}
        }
    }

    let raw_target = target_url
        .ok_or_else(|| DlyError::InvalidInput("Deep link missing 'url' parameter".to_string()))?;
    let validated = validate_http_url(&raw_target)?;

    Ok(NativeMessage {
        action,
        url: Some(validated.to_string()),
        title,
        media_kind: None,
        format_id: None,
        convert_to,
        headers: None,
        cookie_header: None,
    })
}

pub fn ipc_endpoint_path(app_data_dir: &Path) -> PathBuf {
    #[cfg(unix)]
    {
        app_data_dir.join("dly-ipc.sock")
    }
    #[cfg(windows)]
    {
        let _ = app_data_dir;
        let user = std::env::var("USERNAME").unwrap_or_else(|_| String::from("user"));
        let safe: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        PathBuf::from(format!(r"\\.\pipe\dly-downloader-ipc-{safe}"))
    }
}

pub async fn send_ipc_message(endpoint: &Path, msg: &NativeMessage) -> DlyResult<NativeResponse> {
    let payload = serde_json::to_vec(msg)?;

    #[cfg(unix)]
    {
        let fut = async {
            let mut stream = tokio::net::UnixStream::connect(endpoint).await?;
            write_frame_async(&mut stream, &payload).await?;
            let resp_bytes = read_frame_async(&mut stream).await?.ok_or_else(|| {
                DlyError::Extraction("GUI IPC closed without response".to_string())
            })?;
            let resp: NativeResponse = serde_json::from_slice(&resp_bytes)?;
            Ok::<_, DlyError>(resp)
        };
        tokio::time::timeout(Duration::from_millis(1500), fut)
            .await
            .map_err(|_| DlyError::Extraction("GUI IPC timed out".to_string()))?
    }

    #[cfg(windows)]
    {
        let fut = async {
            let mut client =
                tokio::net::windows::named_pipe::ClientOptions::new().open(endpoint)?;
            write_frame_async(&mut client, &payload).await?;
            let resp_bytes = read_frame_async(&mut client).await?.ok_or_else(|| {
                DlyError::Extraction("GUI IPC closed without response".to_string())
            })?;
            let resp: NativeResponse = serde_json::from_slice(&resp_bytes)?;
            Ok::<_, DlyError>(resp)
        };
        tokio::time::timeout(Duration::from_millis(1500), fut)
            .await
            .map_err(|_| DlyError::Extraction("GUI IPC timed out".to_string()))?
    }
}

pub type IpcHandler = Arc<
    dyn Fn(NativeMessage) -> Pin<Box<dyn Future<Output = NativeResponse> + Send>> + Send + Sync,
>;

async fn handle_ipc_connection<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    handler: IpcHandler,
) {
    let Ok(Some(bytes)) = read_frame_async(&mut stream).await else {
        return;
    };
    let response = match serde_json::from_slice::<NativeMessage>(&bytes) {
        Ok(msg) => handler(msg).await,
        Err(err) => NativeResponse::err("gui", err),
    };
    if let Ok(encoded) = serde_json::to_vec(&response) {
        let _ = write_frame_async(&mut stream, &encoded).await;
    }
}

pub async fn start_ipc_server(
    endpoint: PathBuf,
    handler: IpcHandler,
    mut shutdown_rx: watch::Receiver<bool>,
) -> DlyResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        if let Some(parent) = endpoint.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        if endpoint.exists() {
            let alive = send_ipc_message(
                &endpoint,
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
            .is_ok();
            if alive {
                return Err(DlyError::InvalidInput(
                    "Another DLy IPC server is already active".to_string(),
                ));
            }
            let _ = tokio::fs::remove_file(&endpoint).await;
        }

        let listener = tokio::net::UnixListener::bind(&endpoint)?;
        let _ = std::fs::set_permissions(&endpoint, std::fs::Permissions::from_mode(0o600));

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accept_res = listener.accept() => {
                    if let Ok((stream, _)) = accept_res {
                        let h = Arc::clone(&handler);
                        tokio::spawn(async move {
                            handle_ipc_connection(stream, h).await;
                        });
                    }
                }
            }
        }

        let _ = tokio::fs::remove_file(&endpoint).await;
        Ok(())
    }

    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ServerOptions;

        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&endpoint)?;

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                res = server.connect() => {
                    if res.is_ok() {
                        let connected = server;
                        server = ServerOptions::new().create(&endpoint)?;
                        let h = Arc::clone(&handler);
                        tokio::spawn(async move {
                            handle_ipc_connection(connected, h).await;
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

/// Converts a `NativeMessage` into an `EnqueueRequest`, stripping `cookie_header` unless opt-in
/// `settings.extension_allow_cookies` is enabled.
pub fn native_message_to_enqueue(
    msg: &NativeMessage,
    settings: &AppSettings,
) -> DlyResult<EnqueueRequest> {
    let raw_url = msg
        .url
        .as_deref()
        .ok_or_else(|| DlyError::InvalidInput("Missing download URL".to_string()))?;
    let validated = validate_http_url(raw_url)?;

    let cookie_header = if settings.extension_allow_cookies {
        msg.cookie_header.clone()
    } else {
        None
    };

    Ok(EnqueueRequest {
        url: validated.to_string(),
        title: msg.title.clone(),
        media_kind: msg.media_kind,
        engine_tier: None,
        format_id: msg.format_id.clone(),
        convert_to: msg.convert_to,
        gallery_folder: None,
        gallery_group_id: None,
        headers: msg.headers.clone(),
        cookie_file: None,
        cookies_from_browser: None,
        cookie_header,
        ..Default::default()
    })
}

pub fn spawn_detached_headless_worker(exe: &Path, msg: &NativeMessage) -> DlyResult<()> {
    let payload = serde_json::to_vec(msg)?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--headless-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setsid()` is async-signal-safe and detaches the worker into its own session.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }

    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        write_frame_sync(&mut stdin, &payload)?;
    }
    Ok(())
}

pub fn spawn_gui_inspect(exe: &Path, raw_url: &str) -> DlyResult<()> {
    let validated = validate_http_url(raw_url)?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--inspect")
        .arg(validated.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                let _ = libc::setsid();
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }

    let _child = cmd.spawn()?;
    Ok(())
}

pub fn send_os_notification(title: &str, body: &str) {
    #[cfg(target_os = "linux")]
    {
        if let Ok(bin) = which::which("notify-send") {
            let _ = std::process::Command::new(bin)
                .arg("--app-name=DLy")
                .arg("--")
                .arg(title)
                .arg(body)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let esc_title = title.replace('\'', "''");
        let esc_body = body.replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $n = New-Object System.Windows.Forms.NotifyIcon; \
             $n.Icon = [System.Drawing.SystemIcons]::Information; \
             $n.Visible = $true; \
             $n.ShowBalloonTip(4000, '{esc_title}', '{esc_body}', [System.Windows.Forms.ToolTipIcon]::Info); \
             Start-Sleep -Milliseconds 300; $n.Dispose()"
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub async fn execute_headless_download(
    app_data_dir: &Path,
    msg: NativeMessage,
    notify: bool,
) -> DlyResult<NativeResponse> {
    auth::cleanup_stale_cookie_files(app_data_dir);
    let db = Arc::new(Database::open(&db_path(app_data_dir))?);
    let default_dl = default_dly_download_root()
        .unwrap_or_else(|_| app_data_dir.join("Downloads"))
        .to_string_lossy()
        .into_owned();
    let settings = db.load_settings(&default_dl)?;
    let req = native_message_to_enqueue(&msg, &settings)?;
    let http = crate::updater::build_http_client()?;
    let usage = Arc::new(BinaryUsageTracker::new());
    let qm = QueueManager::new(
        Arc::clone(&db),
        app_data_dir.to_path_buf(),
        http,
        usage,
        settings.max_concurrent,
        Arc::new(|_| {}),
    );

    match qm.run_job_inline(req).await {
        Ok(items) => {
            let count = items.len();
            let first_title = items
                .first()
                .map(|i| i.title.as_str())
                .unwrap_or("Download");
            let job_id = items.first().and_then(|i| i.job_id.clone());
            if notify && settings.notify_on_headless_complete {
                send_os_notification(
                    "DLy — Download complete",
                    &format!(
                        "Saved {first_title} ({count} file{})",
                        if count == 1 { "" } else { "s" }
                    ),
                );
            }
            Ok(NativeResponse {
                ok: true,
                mode: String::from("headless"),
                job_id,
                message: Some(format!("Saved {count} file(s)")),
                error: None,
                version: None,
            })
        }
        Err(err) => {
            if notify && settings.notify_on_headless_complete {
                send_os_notification("DLy — Download failed", &err.to_string());
            }
            Err(err)
        }
    }
}

pub async fn run_native_host_stdio(app_data_dir: &Path, exe: &Path) -> DlyResult<()> {
    let endpoint = ipc_endpoint_path(app_data_dir);
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();

    while let Some(frame) = read_frame_sync(&mut stdin)? {
        let response = match serde_json::from_slice::<NativeMessage>(&frame) {
            Ok(msg) => handle_native_host_message(&endpoint, exe, msg).await,
            Err(err) => NativeResponse::err("host", err),
        };
        let encoded = serde_json::to_vec(&response)?;
        write_frame_sync(&mut stdout, &encoded)?;
    }

    Ok(())
}

async fn handle_native_host_message(
    endpoint: &Path,
    exe: &Path,
    msg: NativeMessage,
) -> NativeResponse {
    match msg.action {
        NativeAction::Ping | NativeAction::Status => {
            let ping = NativeMessage {
                action: NativeAction::Ping,
                url: None,
                title: None,
                media_kind: None,
                format_id: None,
                convert_to: None,
                headers: None,
                cookie_header: None,
            };
            if let Ok(resp) = send_ipc_message(endpoint, &ping).await {
                return resp;
            }
            NativeResponse {
                ok: true,
                mode: String::from("host"),
                job_id: None,
                message: Some(String::from("DLy native host ready (GUI closed)")),
                error: None,
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }
        }
        NativeAction::Download => {
            let raw_url = match msg.url.as_deref() {
                Some(u) => u,
                None => return NativeResponse::err("host", "Missing URL for download"),
            };
            if let Err(err) = validate_http_url(raw_url) {
                return NativeResponse::err("host", err);
            }
            if let Ok(resp) = send_ipc_message(endpoint, &msg).await {
                return resp;
            }
            match spawn_detached_headless_worker(exe, &msg) {
                Ok(()) => NativeResponse {
                    ok: true,
                    mode: String::from("headless"),
                    job_id: None,
                    message: Some(String::from("Download started in headless worker")),
                    error: None,
                    version: None,
                },
                Err(err) => NativeResponse::err("headless", err),
            }
        }
        NativeAction::Inspect => {
            let raw_url = match msg.url.as_deref() {
                Some(u) => u,
                None => return NativeResponse::err("host", "Missing URL for inspect"),
            };
            if let Err(err) = validate_http_url(raw_url) {
                return NativeResponse::err("host", err);
            }
            if let Ok(resp) = send_ipc_message(endpoint, &msg).await {
                return resp;
            }
            match spawn_gui_inspect(exe, raw_url) {
                Ok(()) => NativeResponse {
                    ok: true,
                    mode: String::from("gui"),
                    job_id: None,
                    message: Some(String::from("Launched DLy to inspect URL")),
                    error: None,
                    version: None,
                },
                Err(err) => NativeResponse::err("gui", err),
            }
        }
    }
}

pub async fn run_headless_worker_stdio(app_data_dir: &Path) -> DlyResult<()> {
    let frame = {
        let mut stdin = std::io::stdin().lock();
        read_frame_sync(&mut stdin)?
    }
    .ok_or_else(|| DlyError::InvalidInput("Headless worker received empty stdin".to_string()))?;

    let msg: NativeMessage = serde_json::from_slice(&frame)?;
    let _ = execute_headless_download(app_data_dir, msg, true).await?;
    Ok(())
}
