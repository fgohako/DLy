use crate::auth::{build_auth_material, AuthMaterial};
use crate::db::{AppSettings, Database, GalleryGroupRow, JobRow, LibraryItemRow};
use crate::engine::{extract_site_host, validate_http_url, EngineTier};
use crate::error::{DlyError, DlyResult};
use crate::extractors::direct::{download_direct, DirectDownloadRequest};
use crate::extractors::gallery::download_gallery_dl;
use crate::extractors::ytdlp::{download_ytdlp_multi, JsRuntimeSpec, YtDlpDownloadOptions};
use crate::extractors::{inspect_url_with_mode, AutoInstallHandle, RouterContext};
use crate::media::{convert_media_file, generate_thumbnail, probe_media_info, ConversionTarget};
use crate::paths::{
    default_dly_download_root, managed_bin_dir, match_domain_rule, resolve_output_dir,
    sanitize_extension, thumbnails_dir, DomainRule, MediaKind,
};
use crate::process::kill_process_tree;
use crate::updater::{
    custom_path_for_tool, ensure_tool_installed, resolve_binary, resolve_ffprobe,
    BinaryInstallLocks, BinaryProgressEmitter, BinarySource, BinaryUsageTracker, ManagedTool,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use tokio::sync::{watch, Mutex, Semaphore};
use uuid::Uuid;

pub struct DownloadQueue {
    semaphore: Semaphore,
    active_pids: Mutex<HashMap<String, u32>>,
}

impl DownloadQueue {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            semaphore: Semaphore::new(max_concurrent.max(1)),
            active_pids: Mutex::new(HashMap::new()),
        }
    }

    pub fn available_permits(&self) -> usize {
        self.semaphore.available_permits()
    }

    pub async fn register_pid(&self, job_id: String, pid: u32) {
        self.active_pids.lock().await.insert(job_id, pid);
    }

    pub async fn remove_pid(&self, job_id: &str) -> Option<u32> {
        self.active_pids.lock().await.remove(job_id)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobOptions {
    pub clip_start: Option<String>,
    pub clip_end: Option<String>,
    pub sponsorblock_remove: Option<String>,
    #[serde(default)]
    pub split_chapters: bool,
    pub subtitle_langs: Option<String>,
    #[serde(default)]
    pub embed_subs: bool,
    pub embed_metadata: Option<bool>,
    pub embed_thumbnail: Option<bool>,
    pub filename_template: Option<String>,
    pub single_video_only: Option<bool>,
    pub limit_rate_kbps: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueRequest {
    pub url: String,
    pub title: Option<String>,
    pub media_kind: Option<MediaKind>,
    pub engine_tier: Option<EngineTier>,
    pub format_id: Option<String>,
    pub convert_to: Option<ConversionTarget>,
    pub gallery_folder: Option<String>,
    pub gallery_group_id: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub cookie_file: Option<String>,
    pub cookies_from_browser: Option<String>,
    pub cookie_header: Option<String>,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub clip_start: Option<String>,
    #[serde(default)]
    pub clip_end: Option<String>,
    #[serde(default)]
    pub sponsorblock_remove: Option<String>,
    #[serde(default)]
    pub split_chapters: bool,
    #[serde(default)]
    pub subtitle_langs: Option<String>,
    #[serde(default)]
    pub embed_subs: bool,
    #[serde(default)]
    pub embed_metadata: Option<bool>,
    #[serde(default)]
    pub embed_thumbnail: Option<bool>,
    #[serde(default)]
    pub filename_template: Option<String>,
    #[serde(default)]
    pub single_video_only: Option<bool>,
    #[serde(default)]
    pub limit_rate_kbps: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobLogEvent {
    pub job_id: String,
    pub line: String,
    pub timestamp: String,
}

pub type LogEmitter = Arc<dyn Fn(JobLogEvent) + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent {
    pub job_id: String,
    pub status: String,
    pub percent: f64,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub output_path: Option<String>,
    pub error: Option<String>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub media_kind: Option<String>,
    pub bytes_downloaded: i64,
    pub bytes_total: Option<i64>,
    pub thumbnail_path: Option<String>,
    pub error_code: Option<String>,
    #[serde(default)]
    pub priority: i64,
}

pub type ProgressEmitter = Arc<dyn Fn(JobEvent) + Send + Sync>;

struct ActiveJobControl {
    cancel_tx: watch::Sender<bool>,
    pid: Arc<StdMutex<Option<u32>>>,
    paused: bool,
}

pub struct QueueManager {
    db: Arc<Database>,
    app_data_dir: PathBuf,
    http: reqwest::Client,
    binary_usage: Arc<BinaryUsageTracker>,
    install_locks: Arc<BinaryInstallLocks>,
    binary_emitter: Option<BinaryProgressEmitter>,
    semaphore: RwLock<Arc<Semaphore>>,
    active: StdMutex<HashMap<String, ActiveJobControl>>,
    ephemeral_auth: StdMutex<HashMap<String, AuthMaterial>>,
    job_logs: StdMutex<HashMap<String, VecDeque<String>>>,
    emitter: ProgressEmitter,
    log_emitter: Option<LogEmitter>,
}

const MAX_JOB_LOG_LINES: usize = 150;

impl QueueManager {
    pub fn new(
        db: Arc<Database>,
        app_data_dir: PathBuf,
        http: reqwest::Client,
        binary_usage: Arc<BinaryUsageTracker>,
        max_concurrent: usize,
        emitter: ProgressEmitter,
    ) -> Arc<Self> {
        Self::new_with_bootstrapper(
            db,
            app_data_dir,
            http,
            binary_usage,
            Arc::new(BinaryInstallLocks::new()),
            None,
            max_concurrent,
            emitter,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_bootstrapper(
        db: Arc<Database>,
        app_data_dir: PathBuf,
        http: reqwest::Client,
        binary_usage: Arc<BinaryUsageTracker>,
        install_locks: Arc<BinaryInstallLocks>,
        binary_emitter: Option<BinaryProgressEmitter>,
        max_concurrent: usize,
        emitter: ProgressEmitter,
    ) -> Arc<Self> {
        Self::new_full(
            db,
            app_data_dir,
            http,
            binary_usage,
            install_locks,
            binary_emitter,
            max_concurrent,
            emitter,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_full(
        db: Arc<Database>,
        app_data_dir: PathBuf,
        http: reqwest::Client,
        binary_usage: Arc<BinaryUsageTracker>,
        install_locks: Arc<BinaryInstallLocks>,
        binary_emitter: Option<BinaryProgressEmitter>,
        max_concurrent: usize,
        emitter: ProgressEmitter,
        log_emitter: Option<LogEmitter>,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            app_data_dir,
            http,
            binary_usage,
            install_locks,
            binary_emitter,
            semaphore: RwLock::new(Arc::new(Semaphore::new(max_concurrent.clamp(1, 10)))),
            active: StdMutex::new(HashMap::new()),
            ephemeral_auth: StdMutex::new(HashMap::new()),
            job_logs: StdMutex::new(HashMap::new()),
            emitter,
            log_emitter,
        })
    }

    pub fn append_job_log(&self, job_id: &str, line: String) {
        let timestamp = Utc::now().to_rfc3339();
        {
            let mut logs = self.job_logs.lock().expect("job_logs mutex poisoned");
            let entry = logs.entry(job_id.to_string()).or_default();
            if entry.len() >= MAX_JOB_LOG_LINES {
                entry.pop_front();
            }
            entry.push_back(line.clone());
        }
        if let Some(cb) = &self.log_emitter {
            (cb)(JobLogEvent {
                job_id: job_id.to_string(),
                line,
                timestamp,
            });
        }
    }

    pub fn get_job_logs(&self, job_id: &str) -> Vec<String> {
        self.job_logs
            .lock()
            .expect("job_logs mutex poisoned")
            .get(job_id)
            .map(|d| d.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn recover_interrupted_jobs(&self) -> DlyResult<usize> {
        self.db.reset_interrupted_jobs()
    }

    pub fn update_concurrency(&self, max_concurrent: usize) {
        let mut guard = self.semaphore.write().expect("semaphore lock poisoned");
        *guard = Arc::new(Semaphore::new(max_concurrent.clamp(1, 10)));
    }

    fn load_settings(&self) -> DlyResult<AppSettings> {
        let default_dl = default_dly_download_root()
            .unwrap_or_else(|_| self.app_data_dir.join("Downloads"))
            .to_string_lossy()
            .into_owned();
        self.db.load_settings(&default_dl)
    }

    fn parse_engine_tier(raw: Option<&str>) -> Option<EngineTier> {
        match raw
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "direct" => Some(EngineTier::Direct),
            "yt-dlp" | "ytdlp" => Some(EngineTier::YtDlp),
            "gallery-dl" | "gallerydl" => Some(EngineTier::GalleryDl),
            "html-scrape" | "htmlscrape" => Some(EngineTier::HtmlScrape),
            _ => None,
        }
    }

    fn create_job_record(&self, req: &EnqueueRequest) -> DlyResult<(JobRow, AuthMaterial)> {
        let parsed_url = validate_http_url(&req.url)?;
        let site = extract_site_host(&parsed_url);
        let settings = self.load_settings()?;
        let kind = req.media_kind.unwrap_or(MediaKind::Video);
        let rules: Vec<DomainRule> =
            serde_json::from_str(&settings.domain_rules_json).unwrap_or_default();
        let matched_rule = match_domain_rule(&rules, &site);
        let effective_folder = req
            .gallery_folder
            .as_deref()
            .or_else(|| matched_rule.and_then(|r| r.subfolder.as_deref()));
        let output_dir = resolve_output_dir(
            Path::new(&settings.download_dir),
            settings.folder_organization,
            kind,
            Some(&site),
            effective_folder,
        );

        let auth = build_auth_material(
            &self.app_data_dir,
            &settings,
            Some(&parsed_url),
            req.cookie_file.as_deref(),
            req.cookies_from_browser.as_deref(),
            req.cookie_header.as_deref(),
        )?;

        let headers_json = req
            .headers
            .as_ref()
            .filter(|h| !h.is_empty())
            .and_then(|h| serde_json::to_string(h).ok());

        let convert_str = req
            .convert_to
            .and_then(|c| c.as_str())
            .or_else(|| {
                if settings.default_convert_gif && kind == MediaKind::Gif {
                    Some("gif")
                } else {
                    None
                }
            })
            .map(str::to_string);

        let job_opts = JobOptions {
            clip_start: req.clip_start.clone(),
            clip_end: req.clip_end.clone(),
            sponsorblock_remove: req.sponsorblock_remove.clone(),
            split_chapters: req.split_chapters,
            subtitle_langs: req.subtitle_langs.clone(),
            embed_subs: req.embed_subs,
            embed_metadata: req.embed_metadata,
            embed_thumbnail: req.embed_thumbnail,
            filename_template: req.filename_template.clone(),
            single_video_only: req.single_video_only,
            limit_rate_kbps: req.limit_rate_kbps,
        };
        let has_opts = job_opts.clip_start.is_some()
            || job_opts.clip_end.is_some()
            || job_opts.sponsorblock_remove.is_some()
            || job_opts.split_chapters
            || job_opts.subtitle_langs.is_some()
            || job_opts.embed_subs
            || job_opts.embed_metadata.is_some()
            || job_opts.embed_thumbnail.is_some()
            || job_opts.filename_template.is_some()
            || job_opts.single_video_only.is_some()
            || job_opts.limit_rate_kbps.is_some();
        let options_json = if has_opts {
            serde_json::to_string(&job_opts).ok()
        } else {
            None
        };

        let now = Utc::now().to_rfc3339();
        let row = JobRow {
            id: Uuid::new_v4().to_string(),
            url: parsed_url.to_string(),
            title: req.title.clone(),
            site: Some(site),
            media_kind: kind.as_str().to_string(),
            engine_tier: req.engine_tier.map(|t| t.as_str().to_string()),
            format_id: req.format_id.clone(),
            convert_to: convert_str,
            output_dir: output_dir.to_string_lossy().into_owned(),
            output_path: None,
            gallery_group_id: req.gallery_group_id.clone(),
            headers_json,
            auth_mode: auth.mode_label().map(str::to_string),
            status: String::from("queued"),
            percent: 0.0,
            speed: None,
            eta: None,
            bytes_downloaded: 0,
            bytes_total: None,
            error_code: None,
            error_message: None,
            created_at: now.clone(),
            updated_at: now,
            priority: req.priority,
            options_json,
        };

        self.db.insert_job(&row)?;
        Ok((row, auth))
    }

    fn register_control(&self, job_id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        let mut active = self.active.lock().expect("active mutex poisoned");
        active.insert(
            job_id.to_string(),
            ActiveJobControl {
                cancel_tx: tx,
                pid: Arc::new(StdMutex::new(None)),
                paused: false,
            },
        );
        rx
    }

    pub fn enqueue(self: &Arc<Self>, req: EnqueueRequest) -> DlyResult<JobRow> {
        let (row, auth) = self.create_job_record(&req)?;
        {
            let mut auth_map = self.ephemeral_auth.lock().expect("auth mutex poisoned");
            auth_map.insert(row.id.clone(), auth);
        }
        let rx = self.register_control(&row.id);
        self.emit_job_row(&row, None);

        let mgr = Arc::clone(self);
        let job_id = row.id.clone();
        tokio::spawn(async move {
            let _ = mgr.execute_job(&job_id, false, rx).await;
        });

        Ok(row)
    }

    pub fn enqueue_batch(self: &Arc<Self>, reqs: Vec<EnqueueRequest>) -> DlyResult<Vec<JobRow>> {
        let mut jobs = Vec::with_capacity(reqs.len());
        for req in reqs {
            jobs.push(self.enqueue(req)?);
        }
        Ok(jobs)
    }

    pub async fn run_job_inline(
        self: &Arc<Self>,
        req: EnqueueRequest,
    ) -> DlyResult<Vec<LibraryItemRow>> {
        let (row, auth) = self.create_job_record(&req)?;
        {
            let mut auth_map = self.ephemeral_auth.lock().expect("auth mutex poisoned");
            auth_map.insert(row.id.clone(), auth);
        }
        let rx = self.register_control(&row.id);
        self.emit_job_row(&row, None);
        self.execute_job(&row.id, false, rx).await
    }

    pub async fn pause_job(&self, job_id: &str) -> DlyResult<()> {
        let pid_opt = {
            let mut active = self.active.lock().expect("active mutex poisoned");
            if let Some(ctrl) = active.get_mut(job_id) {
                ctrl.paused = true;
                let _ = ctrl.cancel_tx.send(true);
                *ctrl.pid.lock().expect("pid lock poisoned")
            } else {
                None
            }
        };
        if let Some(pid) = pid_opt {
            kill_process_tree(pid).await;
        }
        let _ = self
            .ephemeral_auth
            .lock()
            .expect("auth mutex poisoned")
            .remove(job_id);
        Ok(())
    }

    pub async fn cancel_job(&self, job_id: &str) -> DlyResult<()> {
        let pid_opt = {
            let mut active = self.active.lock().expect("active mutex poisoned");
            if let Some(ctrl) = active.get_mut(job_id) {
                ctrl.paused = false;
                let _ = ctrl.cancel_tx.send(true);
                *ctrl.pid.lock().expect("pid lock poisoned")
            } else {
                None
            }
        };
        if let Some(pid) = pid_opt {
            kill_process_tree(pid).await;
        }
        let _ = self
            .ephemeral_auth
            .lock()
            .expect("auth mutex poisoned")
            .remove(job_id);

        // If job was not actively running (e.g., paused), update SQLite immediately.
        if pid_opt.is_none() {
            if let Some(job) = self.db.get_job(job_id)? {
                if matches!(job.status.as_str(), "queued" | "paused") {
                    self.db.update_job_status(
                        job_id,
                        "cancelled",
                        job.percent,
                        None,
                        None,
                        None,
                        None,
                        None,
                    )?;
                    if let Some(updated) = self.db.get_job(job_id)? {
                        self.emit_job_row(&updated, None);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn retry_job(self: &Arc<Self>, job_id: &str) -> DlyResult<JobRow> {
        let existing = self
            .db
            .get_job(job_id)?
            .ok_or_else(|| DlyError::InvalidInput(format!("Job '{job_id}' not found")))?;

        let resume = existing.status == "paused";
        self.db.update_job_status(
            job_id,
            "queued",
            existing.percent,
            None,
            None,
            None,
            None,
            None,
        )?;
        let updated = self
            .db
            .get_job(job_id)?
            .ok_or_else(|| DlyError::InvalidInput(format!("Job '{job_id}' not found")))?;

        let rx = self.register_control(job_id);
        self.emit_job_row(&updated, None);

        let mgr = Arc::clone(self);
        let id = job_id.to_string();
        tokio::spawn(async move {
            let _ = mgr.execute_job(&id, resume, rx).await;
        });

        Ok(updated)
    }

    pub fn clear_finished_jobs(&self) -> DlyResult<usize> {
        self.db.clear_finished_jobs()
    }

    pub async fn pause_all_jobs(&self) -> DlyResult<usize> {
        let ids: Vec<String> = self
            .active
            .lock()
            .expect("active mutex poisoned")
            .keys()
            .cloned()
            .collect();
        let count = ids.len();
        for id in ids {
            let _ = self.pause_job(&id).await;
        }
        Ok(count)
    }

    pub fn resume_all_jobs(self: &Arc<Self>) -> DlyResult<Vec<JobRow>> {
        let jobs = self.db.list_jobs()?;
        let mut resumed = Vec::new();
        for job in jobs {
            if job.status == "paused" {
                if let Ok(updated) = self.retry_job(&job.id) {
                    resumed.push(updated);
                }
            }
        }
        Ok(resumed)
    }

    pub fn retry_all_failed(self: &Arc<Self>) -> DlyResult<Vec<JobRow>> {
        let jobs = self.db.list_jobs()?;
        let mut retried = Vec::new();
        for job in jobs {
            if matches!(job.status.as_str(), "failed" | "cancelled") {
                if let Ok(updated) = self.retry_job(&job.id) {
                    retried.push(updated);
                }
            }
        }
        Ok(retried)
    }

    pub fn move_job_to_top(&self, job_id: &str) -> DlyResult<JobRow> {
        let max_p = self.db.max_job_priority()?;
        self.db.set_job_priority(job_id, max_p + 1)?;
        let updated = self
            .db
            .get_job(job_id)?
            .ok_or_else(|| DlyError::InvalidInput(format!("Job '{job_id}' not found")))?;
        self.emit_job_row(&updated, None);
        Ok(updated)
    }

    async fn execute_job(
        self: &Arc<Self>,
        job_id: &str,
        resume: bool,
        cancel_rx: watch::Receiver<bool>,
    ) -> DlyResult<Vec<LibraryItemRow>> {
        // Hold ephemeral AuthMaterial in this scope so Drop scrubs & deletes any temp cookie file on all exits.
        let held_auth = self
            .ephemeral_auth
            .lock()
            .expect("auth mutex poisoned")
            .remove(job_id);

        let sem = self
            .semaphore
            .read()
            .expect("semaphore lock poisoned")
            .clone();
        let _permit = sem.acquire_owned().await.map_err(|_| DlyError::Cancelled)?;

        let result = self
            .execute_job_inner(self, job_id, resume, held_auth.as_ref(), cancel_rx)
            .await;

        let was_paused = self
            .active
            .lock()
            .expect("active mutex poisoned")
            .remove(job_id)
            .is_some_and(|c| c.paused);

        drop(held_auth);

        match result {
            Ok(items) => Ok(items),
            Err(DlyError::Cancelled) => {
                let final_status = if was_paused { "paused" } else { "cancelled" };
                let prev_pct = self
                    .db
                    .get_job(job_id)
                    .ok()
                    .flatten()
                    .map_or(0.0, |j| j.percent);
                let _ = self.db.update_job_status(
                    job_id,
                    final_status,
                    prev_pct,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
                if let Ok(Some(job)) = self.db.get_job(job_id) {
                    self.emit_job_row(&job, None);
                }
                Err(DlyError::Cancelled)
            }
            Err(err) => {
                let code = err.code().to_string();
                let msg = err.to_string();
                let prev_pct = self
                    .db
                    .get_job(job_id)
                    .ok()
                    .flatten()
                    .map_or(0.0, |j| j.percent);
                let _ = self.db.update_job_status(
                    job_id,
                    "failed",
                    prev_pct,
                    None,
                    None,
                    None,
                    Some(&code),
                    Some(&msg),
                );
                if let Ok(Some(job)) = self.db.get_job(job_id) {
                    self.emit_job_row(&job, None);
                }
                Err(err)
            }
        }
    }

    async fn execute_job_inner(
        &self,
        mgr: &Arc<Self>,
        job_id: &str,
        resume: bool,
        held_auth: Option<&AuthMaterial>,
        cancel_rx: watch::Receiver<bool>,
    ) -> DlyResult<Vec<LibraryItemRow>> {
        if *cancel_rx.borrow() {
            return Err(DlyError::Cancelled);
        }

        let job = self
            .db
            .get_job(job_id)?
            .ok_or_else(|| DlyError::InvalidInput(format!("Job '{job_id}' missing")))?;
        let settings = self.load_settings()?;
        let parsed_url = validate_http_url(&job.url)?;
        let site = extract_site_host(&parsed_url);
        let headers: HashMap<String, String> = job
            .headers_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        let fallback_auth;
        let auth_mat = match held_auth {
            Some(a) => a,
            None => {
                fallback_auth = build_auth_material(
                    &self.app_data_dir,
                    &settings,
                    Some(&parsed_url),
                    None,
                    None,
                    None,
                )?;
                &fallback_auth
            }
        };
        let req_auth = auth_mat.as_request_auth();
        let bin_dir = managed_bin_dir(&self.app_data_dir);

        let job_opts: JobOptions = job
            .options_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        let mut tier = Self::parse_engine_tier(job.engine_tier.as_deref());
        let mut kind = MediaKind::parse(&job.media_kind);
        let mut title = job.title.clone();
        let mut download_url = parsed_url.clone();
        let mut ext_hint: Option<String> = None;

        if tier.is_none() {
            let ctx = RouterContext {
                http: self.http.clone(),
                bin_dir: bin_dir.clone(),
                settings: settings.clone(),
                binary_usage: self.binary_usage.clone(),
                max_gallery_items: 200,
                auto_install: Some(AutoInstallHandle {
                    app_data_dir: self.app_data_dir.clone(),
                    db: Arc::clone(&self.db),
                    install_locks: Arc::clone(&self.install_locks),
                    binary_emitter: self.binary_emitter.clone(),
                }),
            };
            let inspected = inspect_url_with_mode(
                &ctx,
                &job.url,
                &headers,
                &req_auth,
                job_opts.single_video_only,
            )
            .await?;
            tier = Some(inspected.tier);
            if title.is_none() {
                title = Some(inspected.title.clone());
            }
            if inspected.items.len() > 1 && job_opts.single_video_only != Some(true) {
                let grp_id = job
                    .gallery_group_id
                    .clone()
                    .unwrap_or_else(|| format!("grp-{}", Uuid::new_v4()));
                let _ = self.db.insert_gallery_group(&GalleryGroupRow {
                    id: grp_id.clone(),
                    title: inspected.title.clone(),
                    source_url: job.url.clone(),
                    site: Some(site.clone()),
                    folder_path: Some(job.output_dir.clone()),
                    item_count: inspected.items.len() as i64,
                    created_at: Utc::now().to_rfc3339(),
                });
                let child_tier = if inspected.tier == EngineTier::HtmlScrape {
                    EngineTier::Direct
                } else {
                    inspected.tier
                };
                for extra_item in inspected.items.iter().skip(1) {
                    let _ = mgr.enqueue(EnqueueRequest {
                        url: extra_item.url.clone(),
                        title: Some(extra_item.title.clone()),
                        media_kind: Some(extra_item.media_kind),
                        engine_tier: Some(child_tier),
                        gallery_folder: Some(inspected.title.clone()),
                        gallery_group_id: Some(grp_id.clone()),
                        headers: if extra_item.headers.is_empty() {
                            Some(headers.clone())
                        } else {
                            Some(extra_item.headers.clone())
                        },
                        cookie_file: None,
                        cookies_from_browser: None,
                        cookie_header: req_auth.cookie_header.clone(),
                        ..Default::default()
                    });
                }
            }
            if let Some(first) = inspected.items.first() {
                kind = first.media_kind;
                ext_hint = first.ext.clone();
                if matches!(inspected.tier, EngineTier::Direct | EngineTier::HtmlScrape) {
                    download_url = validate_http_url(&first.url)?;
                }
            }
        }

        let resolved_tier = tier.unwrap_or(EngineTier::Direct);
        let target_conv = ConversionTarget::parse(job.convert_to.as_deref());
        let final_kind = target_conv.output_media_kind(kind);

        let output_dir = if job.output_dir.trim().is_empty()
            || (job.gallery_group_id.is_none()
                && settings.folder_organization == crate::paths::FolderOrganization::ByMediaType)
        {
            resolve_output_dir(
                Path::new(&settings.download_dir),
                settings.folder_organization,
                final_kind,
                Some(&site),
                None,
            )
        } else {
            PathBuf::from(&job.output_dir)
        };
        tokio::fs::create_dir_all(&output_dir).await?;

        let output_dir_str = output_dir.to_string_lossy().into_owned();
        self.db.update_job_metadata(
            job_id,
            title.as_deref(),
            Some(&site),
            final_kind.as_str(),
            Some(resolved_tier.as_str()),
            &output_dir_str,
        )?;
        self.db
            .update_job_progress(job_id, "downloading", 0.0, None, None, 0, None)?;
        if let Some(updated) = self.db.get_job(job_id)? {
            self.emit_job_row(&updated, None);
        }

        let pid_slot = self
            .active
            .lock()
            .expect("active mutex poisoned")
            .get(job_id)
            .map(|c| Arc::clone(&c.pid))
            .unwrap_or_else(|| Arc::new(StdMutex::new(None)));

        let db_prog = Arc::clone(&self.db);
        let emitter_prog = Arc::clone(&self.emitter);
        let id_prog = job_id.to_string();
        let title_prog = title.clone();
        let url_prog = job.url.clone();
        let kind_prog = final_kind.as_str().to_string();

        let on_progress = move |tick: crate::engine::ProgressUpdate| {
            let status = tick.stage.as_deref().unwrap_or("downloading");
            let _ = db_prog.update_job_progress(
                &id_prog,
                status,
                tick.percent,
                tick.speed.as_deref(),
                tick.eta.as_deref(),
                tick.bytes_downloaded as i64,
                tick.bytes_total.map(|n| n as i64),
            );
            (emitter_prog)(JobEvent {
                job_id: id_prog.clone(),
                status: status.to_string(),
                percent: tick.percent,
                speed: tick.speed,
                eta: tick.eta,
                output_path: None,
                error: None,
                title: title_prog.clone(),
                url: Some(url_prog.clone()),
                media_kind: Some(kind_prog.clone()),
                bytes_downloaded: tick.bytes_downloaded as i64,
                bytes_total: tick.bytes_total.map(|n| n as i64),
                thumbnail_path: None,
                error_code: None,
                priority: 0,
            });
        };

        let effective_limit_kbps = job_opts.limit_rate_kbps.or(settings.speed_limit_kbps);
        let speed_limit_bps = effective_limit_kbps.filter(|&k| k > 0).map(|k| k * 1024);

        let ffmpeg_bin = resolve_binary(
            ManagedTool::Ffmpeg,
            custom_path_for_tool(&settings, ManagedTool::Ffmpeg),
            &bin_dir,
        );
        let ffprobe_bin = resolve_ffprobe(
            custom_path_for_tool(&settings, ManagedTool::Ffmpeg),
            &bin_dir,
        );

        let downloaded_paths: Vec<PathBuf> = match resolved_tier {
            EngineTier::Direct | EngineTier::HtmlScrape => {
                let outcome = download_direct(
                    &self.http,
                    DirectDownloadRequest {
                        url: download_url.clone(),
                        output_dir: output_dir.clone(),
                        stem_hint: title.clone(),
                        ext_hint,
                        media_kind: kind,
                        headers: headers.clone(),
                        cookie_header: req_auth.cookie_header.clone(),
                        resume,
                        target_override: None,
                        connections: settings.direct_connections,
                        speed_limit_bps,
                        min_segment_bytes: None,
                    },
                    cancel_rx.clone(),
                    on_progress,
                )
                .await?;
                if title.is_none() {
                    title = Some(outcome.title);
                }
                vec![outcome.output_path]
            }
            EngineTier::YtDlp => {
                let mut ytdlp_bin = resolve_binary(
                    ManagedTool::YtDlp,
                    custom_path_for_tool(&settings, ManagedTool::YtDlp),
                    &bin_dir,
                );
                if ytdlp_bin.source == BinarySource::Missing {
                    ytdlp_bin = ensure_tool_installed(
                        ManagedTool::YtDlp,
                        &self.app_data_dir,
                        &settings,
                        &self.db,
                        &self.binary_usage,
                        &self.install_locks,
                        &self.http,
                        self.binary_emitter.as_ref(),
                    )
                    .await?;
                }
                let ytdlp_path = ytdlp_bin.path.ok_or_else(|| DlyError::BinaryMissing {
                    tool: String::from("yt-dlp"),
                    reason: String::from("Could not install yt-dlp automatically"),
                })?;
                let mut ffmpeg_yt = ffmpeg_bin.clone();
                if ffmpeg_yt.source == BinarySource::Missing {
                    if let Ok(installed) = ensure_tool_installed(
                        ManagedTool::Ffmpeg,
                        &self.app_data_dir,
                        &settings,
                        &self.db,
                        &self.binary_usage,
                        &self.install_locks,
                        &self.http,
                        self.binary_emitter.as_ref(),
                    )
                    .await
                    {
                        ffmpeg_yt = installed;
                    }
                }
                let mut deno_bin = resolve_binary(
                    ManagedTool::Deno,
                    custom_path_for_tool(&settings, ManagedTool::Deno),
                    &bin_dir,
                );
                if deno_bin.source == BinarySource::Missing {
                    if let Ok(installed) = ensure_tool_installed(
                        ManagedTool::Deno,
                        &self.app_data_dir,
                        &settings,
                        &self.db,
                        &self.binary_usage,
                        &self.install_locks,
                        &self.http,
                        self.binary_emitter.as_ref(),
                    )
                    .await
                    {
                        deno_bin = installed;
                    }
                }
                let js_runtime = deno_bin.path.map(|path| JsRuntimeSpec {
                    kind: deno_bin
                        .satisfies_via
                        .unwrap_or_else(|| String::from("deno")),
                    path,
                });

                let _g_yt = self.binary_usage.acquire(ManagedTool::YtDlp);
                let _g_ff = ffmpeg_yt
                    .path
                    .as_ref()
                    .map(|_| self.binary_usage.acquire(ManagedTool::Ffmpeg));

                let limit_rate_arg = effective_limit_kbps
                    .filter(|&k| k > 0)
                    .map(|k| format!("{k}K"));
                let ytdlp_opts = YtDlpDownloadOptions {
                    format_id: job.format_id.clone(),
                    filename_template: job_opts
                        .filename_template
                        .clone()
                        .or_else(|| Some(settings.filename_template.clone())),
                    resume,
                    single_video_only: job_opts.single_video_only.unwrap_or(false),
                    clip_start: job_opts.clip_start.clone(),
                    clip_end: job_opts.clip_end.clone(),
                    sponsorblock_remove: job_opts
                        .sponsorblock_remove
                        .clone()
                        .or_else(|| settings.default_sponsorblock.clone()),
                    split_chapters: job_opts.split_chapters,
                    subtitle_langs: job_opts.subtitle_langs.clone(),
                    embed_subs: job_opts.embed_subs,
                    embed_metadata: job_opts
                        .embed_metadata
                        .unwrap_or(settings.default_embed_metadata),
                    embed_thumbnail: job_opts
                        .embed_thumbnail
                        .unwrap_or(settings.default_embed_thumbnail),
                    limit_rate: limit_rate_arg,
                    job_tag: Some(job_id.to_string()),
                };

                let pid_cb_slot = Arc::clone(&pid_slot);
                let log_mgr = Arc::clone(mgr);
                let log_job_id = job_id.to_string();
                let paths = download_ytdlp_multi(
                    &ytdlp_path,
                    ffmpeg_yt.path.as_deref(),
                    js_runtime.as_ref(),
                    &job.url,
                    &output_dir,
                    &ytdlp_opts,
                    &headers,
                    &req_auth,
                    move |pid| {
                        *pid_cb_slot.lock().expect("pid lock poisoned") = Some(pid);
                    },
                    on_progress,
                    move |line| {
                        log_mgr.append_job_log(&log_job_id, line);
                    },
                    cancel_rx.clone(),
                )
                .await?;
                *pid_slot.lock().expect("pid lock poisoned") = None;
                paths
            }
            EngineTier::GalleryDl => {
                let mut gdl_bin = resolve_binary(
                    ManagedTool::GalleryDl,
                    custom_path_for_tool(&settings, ManagedTool::GalleryDl),
                    &bin_dir,
                );
                if gdl_bin.source == BinarySource::Missing {
                    gdl_bin = ensure_tool_installed(
                        ManagedTool::GalleryDl,
                        &self.app_data_dir,
                        &settings,
                        &self.db,
                        &self.binary_usage,
                        &self.install_locks,
                        &self.http,
                        self.binary_emitter.as_ref(),
                    )
                    .await?;
                }
                let gdl_path = gdl_bin.path.ok_or_else(|| DlyError::BinaryMissing {
                    tool: String::from("gallery-dl"),
                    reason: String::from("Could not install gallery-dl automatically"),
                })?;

                let _g_gdl = self.binary_usage.acquire(ManagedTool::GalleryDl);
                let pid_cb_slot = Arc::clone(&pid_slot);
                let gdl_res = download_gallery_dl(
                    &gdl_path,
                    &job.url,
                    &output_dir,
                    None,
                    &headers,
                    &req_auth,
                    move |pid| {
                        *pid_cb_slot.lock().expect("pid lock poisoned") = Some(pid);
                    },
                    on_progress.clone(),
                    cancel_rx.clone(),
                )
                .await;
                *pid_slot.lock().expect("pid lock poisoned") = None;

                match gdl_res {
                    Ok(paths) if !paths.is_empty() => paths,
                    Ok(_) | Err(DlyError::UnsupportedUrl(_)) => {
                        let outcome = download_direct(
                            &self.http,
                            DirectDownloadRequest {
                                url: download_url.clone(),
                                output_dir: output_dir.clone(),
                                stem_hint: title.clone(),
                                ext_hint,
                                media_kind: kind,
                                headers: headers.clone(),
                                cookie_header: req_auth.cookie_header.clone(),
                                resume,
                                target_override: None,
                                connections: settings.direct_connections,
                                speed_limit_bps,
                                min_segment_bytes: None,
                            },
                            cancel_rx.clone(),
                            on_progress,
                        )
                        .await?;
                        vec![outcome.output_path]
                    }
                    Err(err) => return Err(err),
                }
            }
        };

        if downloaded_paths.is_empty() {
            return Err(DlyError::Extraction(format!(
                "No output files produced for {}",
                job.url
            )));
        }

        // Post-process conversion + media probe + thumbnail cache.
        let mut library_items = Vec::with_capacity(downloaded_paths.len());
        let thumbs_root = thumbnails_dir(&self.app_data_dir);

        let mut ffmpeg_bin = ffmpeg_bin;
        if target_conv != ConversionTarget::Native {
            if ffmpeg_bin.source == BinarySource::Missing
                && !matches!(target_conv, ConversionTarget::Png | ConversionTarget::Jpg)
            {
                if let Ok(installed) = ensure_tool_installed(
                    ManagedTool::Ffmpeg,
                    &self.app_data_dir,
                    &settings,
                    &self.db,
                    &self.binary_usage,
                    &self.install_locks,
                    &self.http,
                    self.binary_emitter.as_ref(),
                )
                .await
                {
                    ffmpeg_bin = installed;
                }
            }
            self.db
                .update_job_progress(job_id, "converting", 95.0, None, None, 0, None)?;
            if let Some(updated) = self.db.get_job(job_id)? {
                self.emit_job_row(&updated, None);
            }
        }

        for raw_file in downloaded_paths {
            let final_file = if target_conv != ConversionTarget::Native {
                let _g_ff = ffmpeg_bin
                    .path
                    .as_ref()
                    .map(|_| self.binary_usage.acquire(ManagedTool::Ffmpeg));
                let pid_cb_slot = Arc::clone(&pid_slot);
                let converted = convert_media_file(
                    &raw_file,
                    target_conv,
                    ffmpeg_bin.path.as_deref(),
                    move |pid| {
                        *pid_cb_slot.lock().expect("pid lock poisoned") = Some(pid);
                    },
                    cancel_rx.clone(),
                )
                .await?;
                *pid_slot.lock().expect("pid lock poisoned") = None;
                converted
            } else {
                raw_file
            };

            let item_id = Uuid::new_v4().to_string();
            let file_ext = final_file
                .extension()
                .and_then(|e| e.to_str())
                .and_then(sanitize_extension);
            let item_kind = target_conv.output_media_kind(
                crate::engine::infer_media_kind(None, file_ext.as_deref()).unwrap_or(final_kind),
            );
            let file_size = tokio::fs::metadata(&final_file)
                .await
                .map(|m| m.len() as i64)
                .ok();
            let probe = probe_media_info(&final_file, item_kind, ffprobe_bin.as_deref()).await;
            let _g_ff = ffmpeg_bin
                .path
                .as_ref()
                .map(|_| self.binary_usage.acquire(ManagedTool::Ffmpeg));
            let thumb = generate_thumbnail(
                &final_file,
                item_kind,
                &thumbs_root,
                &item_id,
                ffmpeg_bin.path.as_deref(),
            )
            .await
            .ok()
            .flatten();

            let item_title = final_file
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string)
                .or_else(|| title.clone())
                .unwrap_or_else(|| String::from("Download"));

            let lib_row = LibraryItemRow {
                id: item_id,
                job_id: Some(job_id.to_string()),
                gallery_group_id: job.gallery_group_id.clone(),
                title: item_title,
                source_url: job.url.clone(),
                site: Some(site.clone()),
                media_kind: item_kind.as_str().to_string(),
                file_path: final_file.to_string_lossy().into_owned(),
                file_ext,
                file_size,
                width: probe.width,
                height: probe.height,
                duration_secs: probe.duration_secs,
                thumbnail_path: thumb.map(|p| p.to_string_lossy().into_owned()),
                file_missing: false,
                created_at: Utc::now().to_rfc3339(),
                is_favorite: false,
                tags: Vec::new(),
                collection_id: None,
                notes: None,
            };
            self.db.upsert_library_item(&lib_row)?;
            library_items.push(lib_row);
        }

        let primary_path = library_items.first().map(|l| l.file_path.clone());
        let primary_thumb = library_items.first().and_then(|l| l.thumbnail_path.clone());
        let primary_size = library_items.first().and_then(|l| l.file_size).unwrap_or(0);

        self.db.update_job_progress(
            job_id,
            "completed",
            100.0,
            None,
            Some("00:00"),
            primary_size,
            Some(primary_size),
        )?;
        self.db.update_job_status(
            job_id,
            "completed",
            100.0,
            None,
            Some("00:00"),
            primary_path.as_deref(),
            None,
            None,
        )?;

        if let Some(updated) = self.db.get_job(job_id)? {
            self.emit_job_row(&updated, primary_thumb);
        }

        Ok(library_items)
    }

    fn emit_job_row(&self, job: &JobRow, thumbnail_path: Option<String>) {
        (self.emitter)(JobEvent {
            job_id: job.id.clone(),
            status: job.status.clone(),
            percent: job.percent,
            speed: job.speed.clone(),
            eta: job.eta.clone(),
            output_path: job.output_path.clone(),
            error: job.error_message.clone(),
            title: job.title.clone(),
            url: Some(job.url.clone()),
            media_kind: Some(job.media_kind.clone()),
            bytes_downloaded: job.bytes_downloaded,
            bytes_total: job.bytes_total,
            thumbnail_path,
            error_code: job.error_code.clone(),
            priority: job.priority,
        });
    }
}
