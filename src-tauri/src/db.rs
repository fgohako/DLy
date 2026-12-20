use crate::error::{DlyError, DlyResult};
use crate::paths::FolderOrganization;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;

pub const CURRENT_SCHEMA_VERSION: i64 = 2;

fn default_direct_connections() -> usize {
    4
}

fn default_filename_template() -> String {
    String::from("{title} [{id}]")
}

fn default_domain_rules_json() -> String {
    String::from("[]")
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub download_dir: String,
    pub folder_organization: FolderOrganization,
    pub max_concurrent: usize,
    pub custom_ytdlp_path: Option<String>,
    pub custom_gallery_dl_path: Option<String>,
    pub custom_ffmpeg_path: Option<String>,
    pub custom_deno_path: Option<String>,
    pub default_convert_gif: bool,
    pub cookie_mode: String,
    pub cookie_browser: Option<String>,
    pub cookie_file_path: Option<String>,
    pub extension_allow_cookies: bool,
    pub auto_check_updates: bool,
    pub notify_on_headless_complete: bool,
    #[serde(default)]
    pub speed_limit_kbps: Option<u64>,
    #[serde(default = "default_direct_connections")]
    pub direct_connections: usize,
    #[serde(default = "default_filename_template")]
    pub filename_template: String,
    #[serde(default = "default_domain_rules_json")]
    pub domain_rules_json: String,
    #[serde(default = "default_true")]
    pub clipboard_monitor: bool,
    #[serde(default = "default_true")]
    pub default_embed_metadata: bool,
    #[serde(default = "default_true")]
    pub default_embed_thumbnail: bool,
    #[serde(default)]
    pub default_sponsorblock: Option<String>,
}

impl AppSettings {
    pub fn with_default_dir(download_dir: impl Into<String>) -> Self {
        Self {
            download_dir: download_dir.into(),
            folder_organization: FolderOrganization::ByMediaType,
            max_concurrent: 3,
            custom_ytdlp_path: None,
            custom_gallery_dl_path: None,
            custom_ffmpeg_path: None,
            custom_deno_path: None,
            default_convert_gif: false,
            cookie_mode: String::from("none"),
            cookie_browser: None,
            cookie_file_path: None,
            extension_allow_cookies: false,
            auto_check_updates: true,
            notify_on_headless_complete: true,
            speed_limit_kbps: None,
            direct_connections: 4,
            filename_template: default_filename_template(),
            domain_rules_json: default_domain_rules_json(),
            clipboard_monitor: true,
            default_embed_metadata: true,
            default_embed_thumbnail: true,
            default_sponsorblock: None,
        }
    }

    pub fn validate(&self) -> DlyResult<()> {
        if self.download_dir.trim().is_empty() {
            return Err(DlyError::InvalidSetting(
                "downloadDir must not be empty".to_string(),
            ));
        }
        if !(1..=10).contains(&self.max_concurrent) {
            return Err(DlyError::InvalidSetting(format!(
                "maxConcurrent must be between 1 and 10 (got {})",
                self.max_concurrent
            )));
        }
        if !matches!(self.cookie_mode.as_str(), "none" | "file" | "browser") {
            return Err(DlyError::InvalidSetting(format!(
                "cookieMode must be 'none', 'file', or 'browser' (got '{}')",
                self.cookie_mode
            )));
        }
        if !(1..=16).contains(&self.direct_connections) {
            return Err(DlyError::InvalidSetting(format!(
                "directConnections must be between 1 and 16 (got {})",
                self.direct_connections
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryStateRow {
    pub tool: String,
    pub version: Option<String>,
    pub sha256: Option<String>,
    pub source_url: Option<String>,
    pub installed_at: Option<String>,
    pub last_checked_at: Option<String>,
    pub latest_version: Option<String>,
    pub latest_sha256: Option<String>,
    pub update_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryGroupRow {
    pub id: String,
    pub title: String,
    pub source_url: String,
    pub site: Option<String>,
    pub folder_path: Option<String>,
    pub item_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRow {
    pub id: String,
    pub url: String,
    pub title: Option<String>,
    pub site: Option<String>,
    pub media_kind: String,
    pub engine_tier: Option<String>,
    pub format_id: Option<String>,
    pub convert_to: Option<String>,
    pub output_dir: String,
    pub output_path: Option<String>,
    pub gallery_group_id: Option<String>,
    pub headers_json: Option<String>,
    pub auth_mode: Option<String>,
    pub status: String,
    pub percent: f64,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub bytes_downloaded: i64,
    pub bytes_total: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub options_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItemRow {
    pub id: String,
    pub job_id: Option<String>,
    pub gallery_group_id: Option<String>,
    pub title: String,
    pub source_url: String,
    pub site: Option<String>,
    pub media_kind: String,
    pub file_path: String,
    pub file_ext: Option<String>,
    pub file_size: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_secs: Option<f64>,
    pub thumbnail_path: Option<String>,
    pub file_missing: bool,
    pub created_at: String,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub collection_id: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRow {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub item_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageBreakdown {
    pub total_bytes: i64,
    pub total_count: i64,
    pub video_bytes: i64,
    pub video_count: i64,
    pub audio_bytes: i64,
    pub audio_count: i64,
    pub image_bytes: i64,
    pub image_count: i64,
    pub gif_bytes: i64,
    pub gif_count: i64,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> DlyResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> DlyResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(mut conn: Connection) -> DlyResult<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;
            PRAGMA synchronous = NORMAL;
            ",
        )?;
        Self::migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn migrate(conn: &mut Connection) -> DlyResult<()> {
        let version: i64 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        if version < 1 {
            let tx = conn.transaction()?;
            tx.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS binary_state (
                    tool TEXT PRIMARY KEY,
                    version TEXT,
                    sha256 TEXT,
                    source_url TEXT,
                    installed_at TEXT,
                    last_checked_at TEXT,
                    latest_version TEXT,
                    latest_sha256 TEXT,
                    update_available INTEGER NOT NULL DEFAULT 0
                );

                CREATE TABLE IF NOT EXISTS gallery_groups (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    source_url TEXT NOT NULL,
                    site TEXT,
                    folder_path TEXT,
                    item_count INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS jobs (
                    id TEXT PRIMARY KEY,
                    url TEXT NOT NULL,
                    title TEXT,
                    site TEXT,
                    media_kind TEXT NOT NULL DEFAULT 'video',
                    engine_tier TEXT,
                    format_id TEXT,
                    convert_to TEXT,
                    output_dir TEXT NOT NULL,
                    output_path TEXT,
                    gallery_group_id TEXT REFERENCES gallery_groups(id) ON DELETE SET NULL,
                    headers_json TEXT,
                    auth_mode TEXT,
                    status TEXT NOT NULL DEFAULT 'queued',
                    percent REAL NOT NULL DEFAULT 0.0,
                    speed TEXT,
                    eta TEXT,
                    bytes_downloaded INTEGER NOT NULL DEFAULT 0,
                    bytes_total INTEGER,
                    error_code TEXT,
                    error_message TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS library_items (
                    id TEXT PRIMARY KEY,
                    job_id TEXT REFERENCES jobs(id) ON DELETE SET NULL,
                    gallery_group_id TEXT REFERENCES gallery_groups(id) ON DELETE SET NULL,
                    title TEXT NOT NULL,
                    source_url TEXT NOT NULL,
                    site TEXT,
                    media_kind TEXT NOT NULL,
                    file_path TEXT NOT NULL UNIQUE,
                    file_ext TEXT,
                    file_size INTEGER,
                    width INTEGER,
                    height INTEGER,
                    duration_secs REAL,
                    thumbnail_path TEXT,
                    file_missing INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_jobs_status_created
                    ON jobs(status, created_at DESC);
                CREATE INDEX IF NOT EXISTS idx_library_kind_created
                    ON library_items(media_kind, created_at DESC);
                CREATE INDEX IF NOT EXISTS idx_library_gallery_group
                    ON library_items(gallery_group_id);

                PRAGMA user_version = 1;
                ",
            )?;
            tx.commit()?;
        }
        if version < 2 {
            let tx = conn.transaction()?;
            tx.execute_batch(
                "
                ALTER TABLE library_items ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE library_items ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]';
                ALTER TABLE library_items ADD COLUMN collection_id TEXT;
                ALTER TABLE library_items ADD COLUMN notes TEXT;
                ALTER TABLE jobs ADD COLUMN priority INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE jobs ADD COLUMN options_json TEXT;

                CREATE TABLE IF NOT EXISTS collections (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL UNIQUE,
                    color TEXT,
                    created_at TEXT NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_library_source_url
                    ON library_items(source_url);
                CREATE INDEX IF NOT EXISTS idx_library_favorite
                    ON library_items(is_favorite);
                CREATE INDEX IF NOT EXISTS idx_library_collection
                    ON library_items(collection_id);
                CREATE INDEX IF NOT EXISTS idx_jobs_priority
                    ON jobs(priority DESC, created_at DESC);

                PRAGMA user_version = 2;
                ",
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> DlyResult<i64> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?)
    }

    pub fn journal_mode(&self) -> DlyResult<String> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?)
    }

    pub fn busy_timeout_ms(&self) -> DlyResult<i64> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn.query_row("PRAGMA busy_timeout;", [], |row| row.get(0))?)
    }

    pub fn table_columns(&self, table: &str) -> DlyResult<Vec<String>> {
        if !matches!(
            table,
            "settings"
                | "binary_state"
                | "gallery_groups"
                | "jobs"
                | "library_items"
                | "collections"
        ) {
            return Err(DlyError::InvalidInput(format!("unknown table: {table}")));
        }
        let conn = self.conn.lock().expect("database mutex poisoned");
        let sql = format!("PRAGMA table_info({table});");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut cols = Vec::new();
        for col in rows {
            cols.push(col?);
        }
        Ok(cols)
    }

    pub fn get_setting(&self, key: &str) -> DlyResult<Option<String>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1;",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> DlyResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;",
            params![key, value, now],
        )?;
        Ok(())
    }

    pub fn load_settings(&self, default_download_dir: &str) -> DlyResult<AppSettings> {
        let mut s = AppSettings::with_default_dir(default_download_dir);
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare("SELECT key, value FROM settings;")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        for row in rows {
            let (k, v) = row?;
            match k.as_str() {
                "downloadDir" if !v.trim().is_empty() => s.download_dir = v,
                "folderOrganization" => s.folder_organization = FolderOrganization::parse(&v),
                "maxConcurrent" => {
                    if let Ok(n) = v.parse::<usize>() {
                        s.max_concurrent = n.clamp(1, 10);
                    }
                }
                "customYtdlpPath" => s.custom_ytdlp_path = non_empty_opt(v),
                "customGalleryDlPath" => s.custom_gallery_dl_path = non_empty_opt(v),
                "customFfmpegPath" => s.custom_ffmpeg_path = non_empty_opt(v),
                "customDenoPath" => s.custom_deno_path = non_empty_opt(v),
                "defaultConvertGif" => s.default_convert_gif = v == "true",
                "cookieMode" if matches!(v.as_str(), "none" | "file" | "browser") => {
                    s.cookie_mode = v;
                }
                "cookieBrowser" => s.cookie_browser = non_empty_opt(v),
                "cookieFilePath" => s.cookie_file_path = non_empty_opt(v),
                "extensionAllowCookies" => s.extension_allow_cookies = v == "true",
                "autoCheckUpdates" => s.auto_check_updates = v == "true",
                "notifyOnHeadlessComplete" => s.notify_on_headless_complete = v == "true",
                "speedLimitKbps" => s.speed_limit_kbps = v.parse::<u64>().ok().filter(|&n| n > 0),
                "directConnections" => {
                    if let Ok(n) = v.parse::<usize>() {
                        s.direct_connections = n.clamp(1, 16);
                    }
                }
                "filenameTemplate" if !v.trim().is_empty() => s.filename_template = v,
                "domainRulesJson" if !v.trim().is_empty() => s.domain_rules_json = v,
                "clipboardMonitor" => s.clipboard_monitor = v == "true",
                "defaultEmbedMetadata" => s.default_embed_metadata = v == "true",
                "defaultEmbedThumbnail" => s.default_embed_thumbnail = v == "true",
                "defaultSponsorblock" => s.default_sponsorblock = non_empty_opt(v),
                _ => {}
            }
        }
        Ok(s)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> DlyResult<()> {
        settings.validate()?;
        let now = Utc::now().to_rfc3339();
        let pairs: [(&str, String); 22] = [
            ("downloadDir", settings.download_dir.trim().to_string()),
            (
                "folderOrganization",
                settings.folder_organization.as_str().to_string(),
            ),
            ("maxConcurrent", settings.max_concurrent.to_string()),
            (
                "customYtdlpPath",
                opt_to_str(settings.custom_ytdlp_path.as_deref()),
            ),
            (
                "customGalleryDlPath",
                opt_to_str(settings.custom_gallery_dl_path.as_deref()),
            ),
            (
                "customFfmpegPath",
                opt_to_str(settings.custom_ffmpeg_path.as_deref()),
            ),
            (
                "customDenoPath",
                opt_to_str(settings.custom_deno_path.as_deref()),
            ),
            (
                "defaultConvertGif",
                settings.default_convert_gif.to_string(),
            ),
            ("cookieMode", settings.cookie_mode.clone()),
            (
                "cookieBrowser",
                opt_to_str(settings.cookie_browser.as_deref()),
            ),
            (
                "cookieFilePath",
                opt_to_str(settings.cookie_file_path.as_deref()),
            ),
            (
                "extensionAllowCookies",
                settings.extension_allow_cookies.to_string(),
            ),
            ("autoCheckUpdates", settings.auto_check_updates.to_string()),
            (
                "notifyOnHeadlessComplete",
                settings.notify_on_headless_complete.to_string(),
            ),
            (
                "speedLimitKbps",
                settings
                    .speed_limit_kbps
                    .filter(|&n| n > 0)
                    .map(|n| n.to_string())
                    .unwrap_or_default(),
            ),
            ("directConnections", settings.direct_connections.to_string()),
            (
                "filenameTemplate",
                if settings.filename_template.trim().is_empty() {
                    default_filename_template()
                } else {
                    settings.filename_template.trim().to_string()
                },
            ),
            (
                "domainRulesJson",
                if settings.domain_rules_json.trim().is_empty() {
                    default_domain_rules_json()
                } else {
                    settings.domain_rules_json.clone()
                },
            ),
            ("clipboardMonitor", settings.clipboard_monitor.to_string()),
            (
                "defaultEmbedMetadata",
                settings.default_embed_metadata.to_string(),
            ),
            (
                "defaultEmbedThumbnail",
                settings.default_embed_thumbnail.to_string(),
            ),
            (
                "defaultSponsorblock",
                opt_to_str(settings.default_sponsorblock.as_deref()),
            ),
        ];

        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        for (key, value) in pairs {
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;",
                params![key, value, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_binary_state(&self, tool: &str) -> DlyResult<Option<BinaryStateRow>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT tool, version, sha256, source_url, installed_at, last_checked_at,
                        latest_version, latest_sha256, update_available
                 FROM binary_state WHERE tool = ?1;",
                params![tool],
                |row| {
                    Ok(BinaryStateRow {
                        tool: row.get(0)?,
                        version: row.get(1)?,
                        sha256: row.get(2)?,
                        source_url: row.get(3)?,
                        installed_at: row.get(4)?,
                        last_checked_at: row.get(5)?,
                        latest_version: row.get(6)?,
                        latest_sha256: row.get(7)?,
                        update_available: row.get::<_, i64>(8)? != 0,
                    })
                },
            )
            .optional()?)
    }

    pub fn upsert_binary_state(&self, row: &BinaryStateRow) -> DlyResult<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO binary_state (
                tool, version, sha256, source_url, installed_at,
                last_checked_at, latest_version, latest_sha256, update_available
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(tool) DO UPDATE SET
                version = excluded.version,
                sha256 = excluded.sha256,
                source_url = excluded.source_url,
                installed_at = excluded.installed_at,
                last_checked_at = excluded.last_checked_at,
                latest_version = excluded.latest_version,
                latest_sha256 = excluded.latest_sha256,
                update_available = excluded.update_available;",
            params![
                row.tool,
                row.version,
                row.sha256,
                row.source_url,
                row.installed_at,
                row.last_checked_at,
                row.latest_version,
                row.latest_sha256,
                i64::from(row.update_available),
            ],
        )?;
        Ok(())
    }

    pub fn insert_gallery_group(&self, group: &GalleryGroupRow) -> DlyResult<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO gallery_groups (id, title, source_url, site, folder_path, item_count, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7);",
            params![
                group.id,
                group.title,
                group.source_url,
                group.site,
                group.folder_path,
                group.item_count,
                group.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn insert_job(&self, job: &JobRow) -> DlyResult<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO jobs (
                id, url, title, site, media_kind, engine_tier, format_id, convert_to,
                output_dir, output_path, gallery_group_id, headers_json, auth_mode,
                status, percent, speed, eta, bytes_downloaded, bytes_total,
                error_code, error_message, created_at, updated_at, priority, options_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25);",
            params![
                job.id,
                job.url,
                job.title,
                job.site,
                job.media_kind,
                job.engine_tier,
                job.format_id,
                job.convert_to,
                job.output_dir,
                job.output_path,
                job.gallery_group_id,
                job.headers_json,
                job.auth_mode,
                job.status,
                job.percent,
                job.speed,
                job.eta,
                job.bytes_downloaded,
                job.bytes_total,
                job.error_code,
                job.error_message,
                job.created_at,
                job.updated_at,
                job.priority,
                job.options_json,
            ],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_job_status(
        &self,
        id: &str,
        status: &str,
        percent: f64,
        speed: Option<&str>,
        eta: Option<&str>,
        output_path: Option<&str>,
        error_code: Option<&str>,
        error_message: Option<&str>,
    ) -> DlyResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE jobs
             SET status = ?2,
                 percent = ?3,
                 speed = COALESCE(?4, speed),
                 eta = COALESCE(?5, eta),
                 output_path = COALESCE(?6, output_path),
                 error_code = ?7,
                 error_message = ?8,
                 updated_at = ?9
             WHERE id = ?1;",
            params![
                id,
                status,
                percent,
                speed,
                eta,
                output_path,
                error_code,
                error_message,
                now
            ],
        )?;
        Ok(())
    }

    pub fn get_job(&self, id: &str) -> DlyResult<Option<JobRow>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT id, url, title, site, media_kind, engine_tier, format_id, convert_to,
                        output_dir, output_path, gallery_group_id, headers_json, auth_mode,
                        status, percent, speed, eta, bytes_downloaded, bytes_total,
                        error_code, error_message, created_at, updated_at, priority, options_json
                 FROM jobs WHERE id = ?1;",
                params![id],
                row_to_job,
            )
            .optional()?)
    }

    pub fn list_jobs(&self) -> DlyResult<Vec<JobRow>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, url, title, site, media_kind, engine_tier, format_id, convert_to,
                    output_dir, output_path, gallery_group_id, headers_json, auth_mode,
                    status, percent, speed, eta, bytes_downloaded, bytes_total,
                    error_code, error_message, created_at, updated_at, priority, options_json
             FROM jobs ORDER BY priority DESC, created_at DESC;",
        )?;
        let rows = stmt.query_map([], row_to_job)?;
        let mut items = Vec::new();
        for item in rows {
            items.push(item?);
        }
        Ok(items)
    }

    pub fn set_job_priority(&self, id: &str, priority: i64) -> DlyResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE jobs SET priority = ?2, updated_at = ?3 WHERE id = ?1;",
            params![id, priority, now],
        )?;
        Ok(())
    }

    pub fn max_job_priority(&self) -> DlyResult<i64> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(
            conn.query_row("SELECT COALESCE(MAX(priority), 0) FROM jobs;", [], |r| {
                r.get(0)
            })?,
        )
    }

    pub fn insert_library_item(&self, item: &LibraryItemRow) -> DlyResult<()> {
        let tags_json = serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".to_string());
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO library_items (
                id, job_id, gallery_group_id, title, source_url, site, media_kind,
                file_path, file_ext, file_size, width, height, duration_secs,
                thumbnail_path, file_missing, created_at, is_favorite, tags_json, collection_id, notes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20);",
            params![
                item.id,
                item.job_id,
                item.gallery_group_id,
                item.title,
                item.source_url,
                item.site,
                item.media_kind,
                item.file_path,
                item.file_ext,
                item.file_size,
                item.width,
                item.height,
                item.duration_secs,
                item.thumbnail_path,
                i64::from(item.file_missing),
                item.created_at,
                i64::from(item.is_favorite),
                tags_json,
                item.collection_id,
                item.notes,
            ],
        )?;
        Ok(())
    }

    pub fn upsert_library_item(&self, item: &LibraryItemRow) -> DlyResult<()> {
        let tags_json = serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".to_string());
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO library_items (
                id, job_id, gallery_group_id, title, source_url, site, media_kind,
                file_path, file_ext, file_size, width, height, duration_secs,
                thumbnail_path, file_missing, created_at, is_favorite, tags_json, collection_id, notes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
             ON CONFLICT(file_path) DO UPDATE SET
                job_id = excluded.job_id,
                gallery_group_id = excluded.gallery_group_id,
                title = excluded.title,
                source_url = excluded.source_url,
                site = excluded.site,
                media_kind = excluded.media_kind,
                file_ext = excluded.file_ext,
                file_size = excluded.file_size,
                width = excluded.width,
                height = excluded.height,
                duration_secs = excluded.duration_secs,
                thumbnail_path = COALESCE(excluded.thumbnail_path, library_items.thumbnail_path),
                file_missing = excluded.file_missing;",
            params![
                item.id,
                item.job_id,
                item.gallery_group_id,
                item.title,
                item.source_url,
                item.site,
                item.media_kind,
                item.file_path,
                item.file_ext,
                item.file_size,
                item.width,
                item.height,
                item.duration_secs,
                item.thumbnail_path,
                i64::from(item.file_missing),
                item.created_at,
                i64::from(item.is_favorite),
                tags_json,
                item.collection_id,
                item.notes,
            ],
        )?;
        Ok(())
    }

    pub fn reset_interrupted_jobs(&self) -> DlyResult<usize> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute(
            "UPDATE jobs
             SET status = 'paused',
                 speed = NULL,
                 eta = NULL,
                 error_code = NULL,
                 error_message = 'Interrupted before completion',
                 updated_at = ?1
             WHERE status IN ('downloading', 'converting', 'merging', 'queued');",
            params![now],
        )?;
        Ok(affected)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_job_progress(
        &self,
        id: &str,
        status: &str,
        percent: f64,
        speed: Option<&str>,
        eta: Option<&str>,
        bytes_downloaded: i64,
        bytes_total: Option<i64>,
    ) -> DlyResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE jobs
             SET status = ?2,
                 percent = ?3,
                 speed = ?4,
                 eta = ?5,
                 bytes_downloaded = CASE WHEN ?6 > 0 THEN ?6 ELSE bytes_downloaded END,
                 bytes_total = COALESCE(?7, bytes_total),
                 updated_at = ?8
             WHERE id = ?1;",
            params![
                id,
                status,
                percent,
                speed,
                eta,
                bytes_downloaded,
                bytes_total,
                now
            ],
        )?;
        Ok(())
    }

    pub fn update_job_metadata(
        &self,
        id: &str,
        title: Option<&str>,
        site: Option<&str>,
        media_kind: &str,
        engine_tier: Option<&str>,
        output_dir: &str,
    ) -> DlyResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE jobs
             SET title = COALESCE(?2, title),
                 site = COALESCE(?3, site),
                 media_kind = ?4,
                 engine_tier = COALESCE(?5, engine_tier),
                 output_dir = ?6,
                 updated_at = ?7
             WHERE id = ?1;",
            params![id, title, site, media_kind, engine_tier, output_dir, now],
        )?;
        Ok(())
    }

    pub fn clear_finished_jobs(&self) -> DlyResult<usize> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute(
            "DELETE FROM jobs WHERE status IN ('completed', 'cancelled');",
            [],
        )?;
        Ok(affected)
    }

    pub fn delete_job(&self, id: &str) -> DlyResult<bool> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute("DELETE FROM jobs WHERE id = ?1;", params![id])?;
        Ok(affected > 0)
    }

    pub fn get_library_item(&self, id: &str) -> DlyResult<Option<LibraryItemRow>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT id, job_id, gallery_group_id, title, source_url, site, media_kind,
                        file_path, file_ext, file_size, width, height, duration_secs,
                        thumbnail_path, file_missing, created_at,
                        is_favorite, tags_json, collection_id, notes
                 FROM library_items WHERE id = ?1;",
                params![id],
                row_to_library_item,
            )
            .optional()?)
    }

    pub fn list_library_items(&self) -> DlyResult<Vec<LibraryItemRow>> {
        self.query_library_items_filtered(None, None, None, false, None, None)
    }

    pub fn query_library_items(
        &self,
        kind_filter: Option<&str>,
        search: Option<&str>,
        sort: Option<&str>,
    ) -> DlyResult<Vec<LibraryItemRow>> {
        self.query_library_items_filtered(kind_filter, search, sort, false, None, None)
    }

    pub fn query_library_items_filtered(
        &self,
        kind_filter: Option<&str>,
        search: Option<&str>,
        sort: Option<&str>,
        favorites_only: bool,
        tag_filter: Option<&str>,
        collection_id: Option<&str>,
    ) -> DlyResult<Vec<LibraryItemRow>> {
        let kind_norm = kind_filter
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(str::to_ascii_lowercase);
        let search_pat = search
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", s.to_ascii_lowercase()));
        let tag_pat = tag_filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%\"{}\"%", s.to_ascii_lowercase()));
        let coll_norm = collection_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(str::to_string);
        let fav_flag: Option<i64> = if favorites_only { Some(1) } else { None };
        let order_by = match sort.unwrap_or("date_desc") {
            "date_asc" => "created_at ASC",
            "size_desc" => "COALESCE(file_size, 0) DESC, created_at DESC",
            "size_asc" => "COALESCE(file_size, 0) ASC, created_at DESC",
            "title_asc" => "LOWER(title) ASC, created_at DESC",
            _ => "created_at DESC",
        };

        let sql = format!(
            "SELECT id, job_id, gallery_group_id, title, source_url, site, media_kind,
                    file_path, file_ext, file_size, width, height, duration_secs,
                    thumbnail_path, file_missing, created_at,
                    is_favorite, tags_json, collection_id, notes
             FROM library_items
             WHERE (?1 IS NULL OR LOWER(media_kind) = ?1)
               AND (?2 IS NULL OR LOWER(title) LIKE ?2 OR LOWER(source_url) LIKE ?2 OR LOWER(COALESCE(site, '')) LIKE ?2 OR LOWER(COALESCE(tags_json, '')) LIKE ?2)
               AND (?3 IS NULL OR is_favorite = ?3)
               AND (?4 IS NULL OR LOWER(COALESCE(tags_json, '[]')) LIKE ?4)
               AND (?5 IS NULL OR collection_id = ?5)
             ORDER BY {order_by};"
        );

        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![kind_norm, search_pat, fav_flag, tag_pat, coll_norm],
            row_to_library_item,
        )?;
        let mut items = Vec::new();
        for item in rows {
            items.push(item?);
        }
        Ok(items)
    }

    pub fn toggle_library_favorite(&self, id: &str) -> DlyResult<bool> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let current: i64 = conn.query_row(
            "SELECT is_favorite FROM library_items WHERE id = ?1;",
            params![id],
            |r| r.get(0),
        )?;
        let next = if current == 0 { 1 } else { 0 };
        conn.execute(
            "UPDATE library_items SET is_favorite = ?2 WHERE id = ?1;",
            params![id, next],
        )?;
        Ok(next != 0)
    }

    pub fn set_library_item_tags(&self, id: &str, tags: &[String]) -> DlyResult<()> {
        let mut cleaned: Vec<String> = Vec::new();
        for t in tags {
            let norm = t.trim().to_ascii_lowercase();
            if !norm.is_empty() && !cleaned.contains(&norm) {
                cleaned.push(norm);
            }
        }
        let json = serde_json::to_string(&cleaned).unwrap_or_else(|_| "[]".to_string());
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE library_items SET tags_json = ?2 WHERE id = ?1;",
            params![id, json],
        )?;
        Ok(())
    }

    pub fn set_library_item_collection(
        &self,
        id: &str,
        collection_id: Option<&str>,
    ) -> DlyResult<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE library_items SET collection_id = ?2 WHERE id = ?1;",
            params![id, collection_id.map(str::trim).filter(|s| !s.is_empty())],
        )?;
        Ok(())
    }

    pub fn set_library_item_notes(&self, id: &str, notes: Option<&str>) -> DlyResult<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE library_items SET notes = ?2 WHERE id = ?1;",
            params![id, notes.map(str::trim).filter(|s| !s.is_empty())],
        )?;
        Ok(())
    }

    pub fn list_collections(&self) -> DlyResult<Vec<CollectionRow>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT c.id, c.name, c.color, COUNT(l.id) AS item_count, c.created_at
             FROM collections c
             LEFT JOIN library_items l ON l.collection_id = c.id
             GROUP BY c.id
             ORDER BY LOWER(c.name) ASC;",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(CollectionRow {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                item_count: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn create_collection(&self, name: &str, color: Option<&str>) -> DlyResult<CollectionRow> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(DlyError::InvalidInput(
                "collection name must not be empty".to_string(),
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let col = color.map(str::trim).filter(|s| !s.is_empty());
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO collections (id, name, color, created_at) VALUES (?1, ?2, ?3, ?4);",
            params![id, clean, col, now],
        )?;
        Ok(CollectionRow {
            id,
            name: clean.to_string(),
            color: col.map(str::to_string),
            item_count: 0,
            created_at: now,
        })
    }

    pub fn delete_collection(&self, id: &str) -> DlyResult<bool> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE library_items SET collection_id = NULL WHERE collection_id = ?1;",
            params![id],
        )?;
        let affected = conn.execute("DELETE FROM collections WHERE id = ?1;", params![id])?;
        Ok(affected > 0)
    }

    pub fn find_duplicate_by_url(&self, url: &str) -> DlyResult<Option<LibraryItemRow>> {
        let clean = url.trim().trim_end_matches('/');
        let with_slash = format!("{clean}/");
        let conn = self.conn.lock().expect("database mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT id, job_id, gallery_group_id, title, source_url, site, media_kind,
                        file_path, file_ext, file_size, width, height, duration_secs,
                        thumbnail_path, file_missing, created_at,
                        is_favorite, tags_json, collection_id, notes
                 FROM library_items
                 WHERE (source_url = ?1 OR source_url = ?2) AND file_missing = 0
                 ORDER BY created_at DESC
                 LIMIT 1;",
                params![clean, with_slash],
                row_to_library_item,
            )
            .optional()?)
    }

    pub fn get_storage_breakdown(&self) -> DlyResult<StorageBreakdown> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT LOWER(media_kind), COUNT(*), COALESCE(SUM(COALESCE(file_size, 0)), 0)
             FROM library_items
             WHERE file_missing = 0
             GROUP BY LOWER(media_kind);",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut b = StorageBreakdown::default();
        for row in rows {
            let (kind, count, bytes) = row?;
            b.total_count += count;
            b.total_bytes += bytes;
            match kind.as_str() {
                "video" => {
                    b.video_count += count;
                    b.video_bytes += bytes;
                }
                "audio" => {
                    b.audio_count += count;
                    b.audio_bytes += bytes;
                }
                "image" => {
                    b.image_count += count;
                    b.image_bytes += bytes;
                }
                "gif" => {
                    b.gif_count += count;
                    b.gif_bytes += bytes;
                }
                _ => {}
            }
        }
        Ok(b)
    }

    pub fn set_library_item_missing(&self, id: &str, missing: bool) -> DlyResult<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "UPDATE library_items SET file_missing = ?2 WHERE id = ?1;",
            params![id, i64::from(missing)],
        )?;
        Ok(())
    }

    pub fn prune_missing_library_items(&self) -> DlyResult<Vec<Option<String>>> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        let thumbs = {
            let mut stmt =
                tx.prepare("SELECT thumbnail_path FROM library_items WHERE file_missing = 1;")?;
            let rows = stmt.query_map([], |r| r.get::<_, Option<String>>(0))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        tx.execute("DELETE FROM library_items WHERE file_missing = 1;", [])?;
        tx.commit()?;
        Ok(thumbs)
    }

    pub fn delete_library_item(&self, id: &str) -> DlyResult<bool> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let affected = conn.execute("DELETE FROM library_items WHERE id = ?1;", params![id])?;
        Ok(affected > 0)
    }
}

fn row_to_library_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<LibraryItemRow> {
    let tags_raw: String = row.get(17)?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
    Ok(LibraryItemRow {
        id: row.get(0)?,
        job_id: row.get(1)?,
        gallery_group_id: row.get(2)?,
        title: row.get(3)?,
        source_url: row.get(4)?,
        site: row.get(5)?,
        media_kind: row.get(6)?,
        file_path: row.get(7)?,
        file_ext: row.get(8)?,
        file_size: row.get(9)?,
        width: row.get(10)?,
        height: row.get(11)?,
        duration_secs: row.get(12)?,
        thumbnail_path: row.get(13)?,
        file_missing: row.get::<_, i64>(14)? != 0,
        created_at: row.get(15)?,
        is_favorite: row.get::<_, i64>(16)? != 0,
        tags,
        collection_id: row.get(18)?,
        notes: row.get(19)?,
    })
}

fn row_to_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<JobRow> {
    Ok(JobRow {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        site: row.get(3)?,
        media_kind: row.get(4)?,
        engine_tier: row.get(5)?,
        format_id: row.get(6)?,
        convert_to: row.get(7)?,
        output_dir: row.get(8)?,
        output_path: row.get(9)?,
        gallery_group_id: row.get(10)?,
        headers_json: row.get(11)?,
        auth_mode: row.get(12)?,
        status: row.get(13)?,
        percent: row.get(14)?,
        speed: row.get(15)?,
        eta: row.get(16)?,
        bytes_downloaded: row.get(17)?,
        bytes_total: row.get(18)?,
        error_code: row.get(19)?,
        error_message: row.get(20)?,
        created_at: row.get(21)?,
        updated_at: row.get(22)?,
        priority: row.get(23)?,
        options_json: row.get(24)?,
    })
}

fn non_empty_opt(s: String) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn opt_to_str(opt: Option<&str>) -> String {
    opt.map(str::trim).unwrap_or_default().to_string()
}
