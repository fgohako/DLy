pub mod auth;
pub mod db;
pub mod engine;
pub mod error;
pub mod extractors;
pub mod manifests;
pub mod media;
pub mod native;
pub mod paths;
pub mod process;
pub mod queue;
pub mod updater;

use db::{AppSettings, BinaryStateRow, CollectionRow, Database, JobRow, LibraryItemRow, StorageBreakdown};
use engine::{validate_http_url, InspectResult, RequestAuth};
use error::DlyError;
use extractors::{AutoInstallHandle, RouterContext};
use manifests::{BrowserTargetStatus, InstallReport};
use native::{
    ipc_endpoint_path, native_message_to_enqueue, start_ipc_server, IpcHandler, NativeAction,
    NativeMessage, NativeResponse,
};
use paths::{default_dly_download_root, managed_bin_dir, resolve_app_data_dir};
use queue::{DownloadQueue, EnqueueRequest, JobEvent, JobLogEvent, LogEmitter, ProgressEmitter, QueueManager};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};
use tokio::sync::watch;
use updater::{
    BinaryInstallLocks, BinaryProgressEmitter, BinaryProgressEvent, BinaryStatus,
    BinaryUsageTracker, BootstrapReport, ManagedTool,
};

pub struct AppState {
    pub db: Arc<Database>,
    pub app_data_dir: PathBuf,
    pub binary_usage: Arc<BinaryUsageTracker>,
    pub install_locks: Arc<BinaryInstallLocks>,
    pub binary_emitter: Option<BinaryProgressEmitter>,
    pub http: reqwest::Client,
    pub queue: Arc<QueueManager>,
    pub pending_inspect_urls: Arc<Mutex<Vec<String>>>,
}

impl AppState {
    pub fn bootstrap_with_emitter(
        emitter: ProgressEmitter,
        initial_inspect_urls: Vec<String>,
    ) -> Result<(Self, AppSettings), String> {
        Self::bootstrap_with_emitters(emitter, None, initial_inspect_urls)
    }

    pub fn bootstrap_with_emitters(
        emitter: ProgressEmitter,
        binary_emitter: Option<BinaryProgressEmitter>,
        initial_inspect_urls: Vec<String>,
    ) -> Result<(Self, AppSettings), String> {
        Self::bootstrap_full(emitter, binary_emitter, None, initial_inspect_urls)
    }

    pub fn bootstrap_full(
        emitter: ProgressEmitter,
        binary_emitter: Option<BinaryProgressEmitter>,
        log_emitter: Option<LogEmitter>,
        initial_inspect_urls: Vec<String>,
    ) -> Result<(Self, AppSettings), String> {
        let app_data_dir = resolve_app_data_dir().map_err(|e| e.to_string())?;
        auth::cleanup_stale_cookie_files(&app_data_dir);

        let db_file = paths::db_path(&app_data_dir);
        let db = Arc::new(Database::open(&db_file).map_err(|e| e.to_string())?);
        let default_dl = Self::default_download_dir_str()?;
        let settings = db.load_settings(&default_dl).map_err(|e| e.to_string())?;
        let http = updater::build_http_client().map_err(|e| e.to_string())?;
        let binary_usage = Arc::new(BinaryUsageTracker::new());
        let install_locks = Arc::new(BinaryInstallLocks::new());
        let queue = QueueManager::new_full(
            Arc::clone(&db),
            app_data_dir.clone(),
            http.clone(),
            Arc::clone(&binary_usage),
            Arc::clone(&install_locks),
            binary_emitter.clone(),
            settings.max_concurrent,
            emitter,
            log_emitter,
        );
        let _ = queue.recover_interrupted_jobs();

        Ok((
            Self {
                db,
                app_data_dir,
                binary_usage,
                install_locks,
                binary_emitter,
                http,
                queue,
                pending_inspect_urls: Arc::new(Mutex::new(initial_inspect_urls)),
            },
            settings,
        ))
    }

    fn default_download_dir_str() -> Result<String, String> {
        default_dly_download_root()
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(|e| e.to_string())
    }
}

fn fmt_err(err: DlyError) -> String {
    format!("[{}] {}", err.code(), err)
}

#[tauri::command]
fn default_download_dir() -> Result<String, String> {
    AppState::default_download_dir_str()
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, AppState>) -> Result<AppSettings, String> {
    let default_dl = AppState::default_download_dir_str()?;
    state.db.load_settings(&default_dl).map_err(fmt_err)
}

#[tauri::command]
fn save_settings(
    state: tauri::State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state.db.save_settings(&settings).map_err(fmt_err)?;
    state.queue.update_concurrency(settings.max_concurrent);
    Ok(settings)
}

#[tauri::command]
async fn get_binary_statuses(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BinaryStatus>, String> {
    let default_dl = AppState::default_download_dir_str()?;
    let settings = state.db.load_settings(&default_dl).map_err(fmt_err)?;
    updater::collect_binary_statuses(&state.app_data_dir, &settings, &state.db)
        .await
        .map_err(fmt_err)
}

#[tauri::command]
async fn check_binary_updates(
    state: tauri::State<'_, AppState>,
    force: bool,
) -> Result<Vec<BinaryStateRow>, String> {
    updater::check_binary_updates(&state.db, &state.http, force)
        .await
        .map_err(fmt_err)
}

#[tauri::command]
async fn install_or_update_binary(
    state: tauri::State<'_, AppState>,
    tool: String,
    force_deno: Option<bool>,
) -> Result<BinaryStatus, String> {
    let parsed_tool = ManagedTool::parse(&tool).map_err(fmt_err)?;
    let default_dl = AppState::default_download_dir_str()?;
    let settings = state.db.load_settings(&default_dl).map_err(fmt_err)?;
    updater::install_or_update_tool_with_progress(
        parsed_tool,
        &state.app_data_dir,
        &settings,
        &state.db,
        &state.binary_usage,
        &state.install_locks,
        &state.http,
        force_deno.unwrap_or(false),
        state.binary_emitter.as_ref(),
    )
    .await
    .map_err(fmt_err)
}

#[tauri::command]
async fn install_missing_binaries(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BinaryStatus>, String> {
    let default_dl = AppState::default_download_dir_str()?;
    let settings = state.db.load_settings(&default_dl).map_err(fmt_err)?;
    let report = updater::install_missing_tools_parallel(
        &state.app_data_dir,
        &settings,
        &state.db,
        &state.binary_usage,
        &state.install_locks,
        &state.http,
        state.binary_emitter.as_ref(),
    )
    .await
    .map_err(fmt_err)?;
    Ok(report.statuses)
}

#[tauri::command]
async fn bootstrap_missing_binaries(
    state: tauri::State<'_, AppState>,
) -> Result<BootstrapReport, String> {
    let default_dl = AppState::default_download_dir_str()?;
    let settings = state.db.load_settings(&default_dl).map_err(fmt_err)?;
    updater::install_missing_tools_parallel(
        &state.app_data_dir,
        &settings,
        &state.db,
        &state.binary_usage,
        &state.install_locks,
        &state.http,
        state.binary_emitter.as_ref(),
    )
    .await
    .map_err(fmt_err)
}

#[tauri::command]
async fn inspect_url(
    state: tauri::State<'_, AppState>,
    url: String,
    headers: Option<HashMap<String, String>>,
    cookie_file: Option<String>,
    cookies_from_browser: Option<String>,
    single_video_only: Option<bool>,
) -> Result<InspectResult, String> {
    let default_dl = AppState::default_download_dir_str()?;
    let settings = state.db.load_settings(&default_dl).map_err(fmt_err)?;

    let auth = RequestAuth {
        cookie_file: cookie_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        cookies_from_browser: cookies_from_browser
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        cookie_header: None,
    };

    let ctx = RouterContext {
        http: state.http.clone(),
        bin_dir: managed_bin_dir(&state.app_data_dir),
        settings,
        binary_usage: state.binary_usage.clone(),
        max_gallery_items: 200,
        auto_install: Some(AutoInstallHandle {
            app_data_dir: state.app_data_dir.clone(),
            db: Arc::clone(&state.db),
            install_locks: Arc::clone(&state.install_locks),
            binary_emitter: state.binary_emitter.clone(),
        }),
    };

    extractors::inspect_url_with_mode(
        &ctx,
        &url,
        &headers.unwrap_or_default(),
        &auth,
        single_video_only,
    )
    .await
    .map_err(fmt_err)
}

#[tauri::command]
fn enqueue_download(
    state: tauri::State<'_, AppState>,
    request: EnqueueRequest,
) -> Result<JobRow, String> {
    state.queue.enqueue(request).map_err(fmt_err)
}

#[tauri::command]
fn enqueue_batch(
    state: tauri::State<'_, AppState>,
    requests: Vec<EnqueueRequest>,
) -> Result<Vec<JobRow>, String> {
    state.queue.enqueue_batch(requests).map_err(fmt_err)
}

#[tauri::command]
fn list_jobs(state: tauri::State<'_, AppState>) -> Result<Vec<JobRow>, String> {
    state.db.list_jobs().map_err(fmt_err)
}

#[tauri::command]
async fn pause_job(state: tauri::State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.queue.pause_job(&job_id).await.map_err(fmt_err)
}

#[tauri::command]
async fn cancel_job(state: tauri::State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.queue.cancel_job(&job_id).await.map_err(fmt_err)
}

#[tauri::command]
fn retry_job(state: tauri::State<'_, AppState>, job_id: String) -> Result<JobRow, String> {
    state.queue.retry_job(&job_id).map_err(fmt_err)
}

#[tauri::command]
fn clear_finished_jobs(state: tauri::State<'_, AppState>) -> Result<usize, String> {
    state.queue.clear_finished_jobs().map_err(fmt_err)
}

#[tauri::command]
fn delete_job(state: tauri::State<'_, AppState>, job_id: String) -> Result<bool, String> {
    state.db.delete_job(&job_id).map_err(fmt_err)
}

#[tauri::command]
async fn pause_all_jobs(state: tauri::State<'_, AppState>) -> Result<usize, String> {
    state.queue.pause_all_jobs().await.map_err(fmt_err)
}

#[tauri::command]
fn resume_all_jobs(state: tauri::State<'_, AppState>) -> Result<Vec<JobRow>, String> {
    state.queue.resume_all_jobs().map_err(fmt_err)
}

#[tauri::command]
fn retry_all_failed(state: tauri::State<'_, AppState>) -> Result<Vec<JobRow>, String> {
    state.queue.retry_all_failed().map_err(fmt_err)
}

#[tauri::command]
fn move_job_to_top(state: tauri::State<'_, AppState>, job_id: String) -> Result<JobRow, String> {
    state.queue.move_job_to_top(&job_id).map_err(fmt_err)
}

#[tauri::command]
fn get_job_logs(state: tauri::State<'_, AppState>, job_id: String) -> Vec<String> {
    state.queue.get_job_logs(&job_id)
}

#[tauri::command]
fn check_duplicate_url(
    state: tauri::State<'_, AppState>,
    url: String,
) -> Result<Option<LibraryItemRow>, String> {
    state.db.find_duplicate_by_url(&url).map_err(fmt_err)
}

#[tauri::command]
fn list_library_items(
    state: tauri::State<'_, AppState>,
    kind: Option<String>,
    search: Option<String>,
    sort: Option<String>,
    favorites_only: Option<bool>,
    tag: Option<String>,
    collection_id: Option<String>,
) -> Result<Vec<LibraryItemRow>, String> {
    state
        .db
        .query_library_items_filtered(
            kind.as_deref(),
            search.as_deref(),
            sort.as_deref(),
            favorites_only.unwrap_or(false),
            tag.as_deref(),
            collection_id.as_deref(),
        )
        .map_err(fmt_err)
}

#[tauri::command]
fn toggle_library_favorite(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    state.db.toggle_library_favorite(&id).map_err(fmt_err)
}

#[tauri::command]
fn set_library_item_tags(
    state: tauri::State<'_, AppState>,
    id: String,
    tags: Vec<String>,
) -> Result<(), String> {
    state.db.set_library_item_tags(&id, &tags).map_err(fmt_err)
}

#[tauri::command]
fn set_library_item_collection(
    state: tauri::State<'_, AppState>,
    id: String,
    collection_id: Option<String>,
) -> Result<(), String> {
    state
        .db
        .set_library_item_collection(&id, collection_id.as_deref())
        .map_err(fmt_err)
}

#[tauri::command]
fn set_library_item_notes(
    state: tauri::State<'_, AppState>,
    id: String,
    notes: Option<String>,
) -> Result<(), String> {
    state
        .db
        .set_library_item_notes(&id, notes.as_deref())
        .map_err(fmt_err)
}

#[tauri::command]
fn bulk_tag_library_items(
    state: tauri::State<'_, AppState>,
    ids: Vec<String>,
    tag: String,
) -> Result<usize, String> {
    let clean_tag = tag.trim().to_ascii_lowercase();
    if clean_tag.is_empty() {
        return Ok(0);
    }
    let mut updated = 0usize;
    for id in ids {
        if let Some(mut item) = state.db.get_library_item(&id).map_err(fmt_err)? {
            if !item.tags.contains(&clean_tag) {
                item.tags.push(clean_tag.clone());
                state
                    .db
                    .set_library_item_tags(&id, &item.tags)
                    .map_err(fmt_err)?;
                updated += 1;
            }
        }
    }
    Ok(updated)
}

#[tauri::command]
fn bulk_delete_library_items(
    state: tauri::State<'_, AppState>,
    ids: Vec<String>,
    delete_files: bool,
) -> Result<usize, String> {
    let mut count = 0usize;
    for id in ids {
        if delete_library_item(state.clone(), id, delete_files)? {
            count += 1;
        }
    }
    Ok(count)
}

#[tauri::command]
fn list_collections(state: tauri::State<'_, AppState>) -> Result<Vec<CollectionRow>, String> {
    state.db.list_collections().map_err(fmt_err)
}

#[tauri::command]
fn create_collection(
    state: tauri::State<'_, AppState>,
    name: String,
    color: Option<String>,
) -> Result<CollectionRow, String> {
    state
        .db
        .create_collection(&name, color.as_deref())
        .map_err(fmt_err)
}

#[tauri::command]
fn delete_collection(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    state.db.delete_collection(&id).map_err(fmt_err)
}

#[tauri::command]
fn get_storage_breakdown(state: tauri::State<'_, AppState>) -> Result<StorageBreakdown, String> {
    state.db.get_storage_breakdown().map_err(fmt_err)
}

#[tauri::command]
async fn capture_video_frame(
    state: tauri::State<'_, AppState>,
    id: String,
    timestamp_secs: f64,
) -> Result<String, String> {
    let item = state
        .db
        .get_library_item(&id)
        .map_err(fmt_err)?
        .ok_or_else(|| String::from("Library item not found"))?;
    let default_dl = AppState::default_download_dir_str()?;
    let settings = state.db.load_settings(&default_dl).map_err(fmt_err)?;
    let bin_dir = managed_bin_dir(&state.app_data_dir);
    let ffmpeg = updater::resolve_binary(
        ManagedTool::Ffmpeg,
        updater::custom_path_for_tool(&settings, ManagedTool::Ffmpeg),
        &bin_dir,
    );
    let src = Path::new(&item.file_path);
    let parent = src.parent().unwrap_or_else(|| Path::new("."));
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("frame");
    let frame_stem = format!("{stem}_frame_{}s", timestamp_secs.max(0.0).round() as u64);
    let out = paths::unique_output_path(parent, &frame_stem, Some("png"));
    let saved = media::capture_video_frame(src, timestamp_secs, &out, ffmpeg.path.as_deref())
        .await
        .map_err(fmt_err)?;
    Ok(saved.to_string_lossy().into_owned())
}

#[tauri::command]
fn export_library_manifest(
    state: tauri::State<'_, AppState>,
    format: String,
    output_path: Option<String>,
) -> Result<String, String> {
    let items = state.db.list_library_items().map_err(fmt_err)?;
    let content = if format.eq_ignore_ascii_case("csv") {
        let mut out = String::from("id,title,site,media_kind,file_ext,file_size,is_favorite,tags,file_path,source_url,created_at\n");
        for i in &items {
            let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            out.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{}\n",
                esc(&i.id),
                esc(&i.title),
                esc(i.site.as_deref().unwrap_or("")),
                esc(&i.media_kind),
                esc(i.file_ext.as_deref().unwrap_or("")),
                i.file_size.unwrap_or(0),
                i.is_favorite,
                esc(&i.tags.join(";")),
                esc(&i.file_path),
                esc(&i.source_url),
                esc(&i.created_at),
            ));
        }
        out
    } else {
        serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
    };

    if let Some(target) = output_path.filter(|p| !p.trim().is_empty()) {
        std::fs::write(&target, &content).map_err(|e| e.to_string())?;
        return Ok(target);
    }
    Ok(content)
}

#[tauri::command]
fn delete_library_item(
    state: tauri::State<'_, AppState>,
    id: String,
    delete_file: bool,
) -> Result<bool, String> {
    let existing = state.db.get_library_item(&id).map_err(fmt_err)?;
    let deleted = state.db.delete_library_item(&id).map_err(fmt_err)?;
    if deleted {
        if let Some(item) = existing {
            if let Some(thumb) = item.thumbnail_path {
                let _ = std::fs::remove_file(thumb);
            }
            if delete_file {
                let p = Path::new(&item.file_path);
                if p.is_file() {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
    Ok(deleted)
}

#[tauri::command]
fn refresh_library_missing_status(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<LibraryItemRow>, String> {
    let items = state.db.list_library_items().map_err(fmt_err)?;
    for item in &items {
        let missing = !Path::new(&item.file_path).exists();
        if missing != item.file_missing {
            state
                .db
                .set_library_item_missing(&item.id, missing)
                .map_err(fmt_err)?;
        }
    }
    state.db.list_library_items().map_err(fmt_err)
}

#[tauri::command]
fn prune_missing_library_items(state: tauri::State<'_, AppState>) -> Result<usize, String> {
    let _ = refresh_library_missing_status(state.clone())?;
    let thumbs = state.db.prune_missing_library_items().map_err(fmt_err)?;
    let count = thumbs.len();
    for thumb in thumbs.into_iter().flatten() {
        let _ = std::fs::remove_file(thumb);
    }
    Ok(count)
}

#[tauri::command]
fn list_browser_integrations(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BrowserTargetStatus>, String> {
    let home_dir =
        dirs::home_dir().ok_or_else(|| "Could not resolve home directory".to_string())?;
    Ok(manifests::detect_browsers_in(
        &home_dir,
        &state.app_data_dir,
    ))
}

#[tauri::command]
fn install_browser_integrations(
    state: tauri::State<'_, AppState>,
    chromium_extension_id: Option<String>,
    install_deep_link: Option<bool>,
) -> Result<InstallReport, String> {
    let home_dir =
        dirs::home_dir().ok_or_else(|| "Could not resolve home directory".to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    manifests::install_all_in(
        &home_dir,
        &state.app_data_dir,
        &exe,
        chromium_extension_id.as_deref(),
        install_deep_link.unwrap_or(true),
        true,
    )
    .map_err(fmt_err)
}

#[tauri::command]
fn uninstall_browser_integrations(
    state: tauri::State<'_, AppState>,
) -> Result<InstallReport, String> {
    let home_dir =
        dirs::home_dir().ok_or_else(|| "Could not resolve home directory".to_string())?;
    manifests::uninstall_all_in(&home_dir, &state.app_data_dir, true).map_err(fmt_err)
}

#[tauri::command]
fn take_pending_inspect_urls(state: tauri::State<'_, AppState>) -> Vec<String> {
    let mut guard = state
        .pending_inspect_urls
        .lock()
        .expect("pending inspect mutex poisoned");
    std::mem::take(&mut *guard)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    run_with_initial_urls(Vec::new());
}

pub fn run_with_initial_urls(initial_inspect_urls: Vec<String>) {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let emitter: ProgressEmitter = Arc::new(move |event: JobEvent| {
                let _ = handle.emit("download://progress", &event);
            });
            let bin_handle = app.handle().clone();
            let binary_emitter: BinaryProgressEmitter =
                Arc::new(move |event: BinaryProgressEvent| {
                    let _ = bin_handle.emit("dly://binary-progress", &event);
                });
            let log_handle = app.handle().clone();
            let log_emitter: LogEmitter = Arc::new(move |event: JobLogEvent| {
                let _ = log_handle.emit("dly://job-log", &event);
            });
            let (app_state, settings) = AppState::bootstrap_full(
                emitter,
                Some(Arc::clone(&binary_emitter)),
                Some(log_emitter),
                initial_inspect_urls,
            )
            .map_err(std::io::Error::other)?;

            // Auto-bootstrap missing binaries in parallel background tasks on launch.
            let boot_dir = app_state.app_data_dir.clone();
            let boot_settings = settings.clone();
            let boot_db = Arc::clone(&app_state.db);
            let boot_usage = Arc::clone(&app_state.binary_usage);
            let boot_locks = Arc::clone(&app_state.install_locks);
            let boot_http = app_state.http.clone();
            let boot_emitter = Some(Arc::clone(&binary_emitter));
            let boot_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(report) = updater::install_missing_tools_parallel(
                    &boot_dir,
                    &boot_settings,
                    &boot_db,
                    &boot_usage,
                    &boot_locks,
                    &boot_http,
                    boot_emitter.as_ref(),
                )
                .await
                {
                    let _ = boot_handle.emit("dly://binary-statuses", &report);
                }
            });

            let ipc_endpoint = ipc_endpoint_path(&app_state.app_data_dir);
            let ipc_db = Arc::clone(&app_state.db);
            let ipc_queue = Arc::clone(&app_state.queue);
            let ipc_pending = Arc::clone(&app_state.pending_inspect_urls);
            let ipc_handle = app.handle().clone();

            app.manage(app_state);
            app.manage(DownloadQueue::new(settings.max_concurrent));

            let handler: IpcHandler = Arc::new(move |msg: NativeMessage| {
                let db = Arc::clone(&ipc_db);
                let queue = Arc::clone(&ipc_queue);
                let pending = Arc::clone(&ipc_pending);
                let app_handle = ipc_handle.clone();

                Box::pin(async move {
                    match msg.action {
                        NativeAction::Ping | NativeAction::Status => NativeResponse {
                            ok: true,
                            mode: String::from("gui"),
                            job_id: None,
                            message: Some(String::from("DLy GUI active")),
                            error: None,
                            version: Some(env!("CARGO_PKG_VERSION").to_string()),
                        },
                        NativeAction::Download => {
                            let default_dl = AppState::default_download_dir_str()
                                .unwrap_or_else(|_| String::from("Downloads"));
                            let loaded_settings = match db.load_settings(&default_dl) {
                                Ok(s) => s,
                                Err(e) => return NativeResponse::err("gui", e),
                            };
                            let req = match native_message_to_enqueue(&msg, &loaded_settings) {
                                Ok(r) => r,
                                Err(e) => return NativeResponse::err("gui", e),
                            };
                            match queue.enqueue(req) {
                                Ok(job) => NativeResponse {
                                    ok: true,
                                    mode: String::from("gui"),
                                    job_id: Some(job.id),
                                    message: Some(String::from("Queued in running DLy window")),
                                    error: None,
                                    version: None,
                                },
                                Err(e) => NativeResponse::err("gui", e),
                            }
                        }
                        NativeAction::Inspect => {
                            let Some(raw) = msg.url.as_deref() else {
                                return NativeResponse::err("gui", "Missing inspect URL");
                            };
                            let validated = match validate_http_url(raw) {
                                Ok(u) => u.to_string(),
                                Err(e) => return NativeResponse::err("gui", e),
                            };
                            pending
                                .lock()
                                .expect("pending inspect mutex poisoned")
                                .push(validated.clone());
                            let _ = app_handle.emit("dly://inspect-url", &validated);
                            if let Some(win) = app_handle.get_webview_window("main") {
                                let _ = win.unminimize();
                                let _ = win.set_focus();
                            }
                            NativeResponse {
                                ok: true,
                                mode: String::from("gui"),
                                job_id: None,
                                message: Some(String::from("Opened URL in DLy")),
                                error: None,
                                version: None,
                            }
                        }
                    }
                })
            });

            let (_shutdown_tx, shutdown_rx) = watch::channel(false);
            tauri::async_runtime::spawn(async move {
                let _ = start_ipc_server(ipc_endpoint, handler, shutdown_rx).await;
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            default_download_dir,
            get_settings,
            save_settings,
            get_binary_statuses,
            check_binary_updates,
            install_or_update_binary,
            install_missing_binaries,
            bootstrap_missing_binaries,
            inspect_url,
            enqueue_download,
            enqueue_batch,
            list_jobs,
            pause_job,
            cancel_job,
            retry_job,
            clear_finished_jobs,
            delete_job,
            pause_all_jobs,
            resume_all_jobs,
            retry_all_failed,
            move_job_to_top,
            get_job_logs,
            check_duplicate_url,
            list_library_items,
            toggle_library_favorite,
            set_library_item_tags,
            set_library_item_collection,
            set_library_item_notes,
            bulk_tag_library_items,
            bulk_delete_library_items,
            list_collections,
            create_collection,
            delete_collection,
            get_storage_breakdown,
            capture_video_frame,
            export_library_manifest,
            delete_library_item,
            refresh_library_missing_status,
            prune_missing_library_items,
            list_browser_integrations,
            install_browser_integrations,
            uninstall_browser_integrations,
            take_pending_inspect_urls,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DLy");
}
