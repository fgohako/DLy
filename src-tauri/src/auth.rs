use crate::db::AppSettings;
use crate::engine::RequestAuth;
use crate::error::{DlyError, DlyResult};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub fn auth_tmp_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("tmp-auth")
}

pub struct EphemeralCookieFile {
    path: PathBuf,
}

impl fmt::Debug for EphemeralCookieFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EphemeralCookieFile")
            .field("path", &"[REDACTED_PATH]")
            .finish()
    }
}

impl EphemeralCookieFile {
    pub fn from_netscape_content(app_data_dir: &Path, content: &str) -> DlyResult<Self> {
        let dir = auth_tmp_dir(app_data_dir);
        fs::create_dir_all(&dir)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }

        let path = dir.join(format!("cookie-{}.txt", Uuid::new_v4()));

        let mut opts = OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(&path)?;
        file.write_all(content.as_bytes())?;
        file.flush()?;
        drop(file);

        #[cfg(windows)]
        restrict_windows_acl(&path);

        Ok(Self { path })
    }

    pub fn from_cookie_header(
        app_data_dir: &Path,
        domain: &str,
        cookie_header: &str,
        secure: bool,
    ) -> DlyResult<Self> {
        let clean_domain: String = domain
            .trim()
            .chars()
            .filter(|c| !c.is_control() && *c != '\t')
            .collect();
        if clean_domain.is_empty() {
            return Err(DlyError::InvalidInput(
                "Cannot build cookie file without a domain".to_string(),
            ));
        }

        let domain_flag = if clean_domain.starts_with('.') {
            "TRUE"
        } else {
            "FALSE"
        };
        let secure_flag = if secure { "TRUE" } else { "FALSE" };

        let mut netscape = String::from("# Netscape HTTP Cookie File\n");
        let mut count = 0usize;

        for pair in cookie_header.split(';') {
            let trimmed = pair.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((raw_name, raw_val)) = trimmed.split_once('=') else {
                continue;
            };
            let name = sanitize_cookie_token(raw_name);
            let val = sanitize_cookie_token(raw_val);
            if name.is_empty() {
                continue;
            }
            netscape.push_str(&format!(
                "{clean_domain}\t{domain_flag}\t/\t{secure_flag}\t0\t{name}\t{val}\n"
            ));
            count += 1;
        }

        if count == 0 {
            return Err(DlyError::InvalidInput(
                "Cookie header contained no valid name=value pairs".to_string(),
            ));
        }

        Self::from_netscape_content(app_data_dir, &netscape)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for EphemeralCookieFile {
    fn drop(&mut self) {
        scrub_and_remove_file(&self.path);
    }
}

fn sanitize_cookie_token(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '\t')
        .collect()
}

#[cfg(windows)]
fn restrict_windows_acl(path: &Path) {
    use crate::process::CREATE_NO_WINDOW;
    use std::os::windows::process::CommandExt;

    if let Ok(user) = std::env::var("USERNAME") {
        let grant = format!("{user}:F");
        let _ = std::process::Command::new("icacls")
            .arg(path)
            .args(["/inheritance:r", "/grant:r", &grant])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

pub fn scrub_and_remove_file(path: &Path) {
    if !path.exists() {
        return;
    }
    if let Ok(mut file) = OpenOptions::new().write(true).open(path) {
        if let Ok(meta) = file.metadata() {
            let len = meta.len() as usize;
            if len > 0 {
                let _ = file.seek(SeekFrom::Start(0));
                let zeros = vec![0u8; len.min(65536)];
                let mut rem = len;
                while rem > 0 {
                    let chunk = rem.min(zeros.len());
                    if file.write_all(&zeros[..chunk]).is_err() {
                        break;
                    }
                    rem -= chunk;
                }
                let _ = file.flush();
            }
        }
    }
    let _ = fs::remove_file(path);
}

pub fn cleanup_stale_cookie_files(app_data_dir: &Path) {
    let dir = auth_tmp_dir(app_data_dir);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("cookie-") && name.ends_with(".txt") {
                    scrub_and_remove_file(&path);
                }
            }
        }
    }
}

#[derive(Default)]
pub struct AuthMaterial {
    pub user_cookie_file: Option<PathBuf>,
    pub ephemeral: Option<EphemeralCookieFile>,
    pub cookies_from_browser: Option<String>,
    pub cookie_header: Option<String>,
}

impl fmt::Debug for AuthMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthMaterial")
            .field("user_cookie_file", &self.user_cookie_file)
            .field("ephemeral", &self.ephemeral)
            .field("cookies_from_browser", &self.cookies_from_browser)
            .field(
                "cookie_header",
                &self.cookie_header.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl AuthMaterial {
    pub fn mode_label(&self) -> Option<&'static str> {
        if self.ephemeral.is_some() || self.cookie_header.is_some() {
            Some("ephemeral")
        } else if self.user_cookie_file.is_some() {
            Some("file")
        } else if self.cookies_from_browser.is_some() {
            Some("browser")
        } else {
            None
        }
    }

    pub fn as_request_auth(&self) -> RequestAuth {
        RequestAuth {
            cookie_file: self
                .ephemeral
                .as_ref()
                .map(|e| e.path().to_path_buf())
                .or_else(|| self.user_cookie_file.clone()),
            cookies_from_browser: self.cookies_from_browser.clone(),
            cookie_header: self.cookie_header.clone(),
        }
    }
}

pub fn build_auth_material(
    app_data_dir: &Path,
    settings: &AppSettings,
    target_url: Option<&url::Url>,
    override_file: Option<&str>,
    override_browser: Option<&str>,
    override_cookie_header: Option<&str>,
) -> DlyResult<AuthMaterial> {
    if let Some(raw_header) = override_cookie_header
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let clean_header: String = raw_header.chars().filter(|c| !c.is_control()).collect();
        let ephemeral = if let Some(url) = target_url {
            if let Some(host) = url.host_str() {
                Some(EphemeralCookieFile::from_cookie_header(
                    app_data_dir,
                    host,
                    &clean_header,
                    url.scheme() == "https",
                )?)
            } else {
                None
            }
        } else {
            None
        };
        return Ok(AuthMaterial {
            user_cookie_file: None,
            ephemeral,
            cookies_from_browser: None,
            cookie_header: Some(clean_header),
        });
    }

    if let Some(file) = override_file.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(file);
        if !path.is_file() {
            return Err(DlyError::InvalidInput(format!(
                "Cookie file does not exist: {}",
                path.display()
            )));
        }
        return Ok(AuthMaterial {
            user_cookie_file: Some(path),
            ..Default::default()
        });
    }

    if let Some(browser) = override_browser.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(AuthMaterial {
            cookies_from_browser: Some(browser.to_string()),
            ..Default::default()
        });
    }

    match settings.cookie_mode.as_str() {
        "file" => {
            if let Some(path) = settings
                .cookie_file_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
            {
                if path.is_file() {
                    return Ok(AuthMaterial {
                        user_cookie_file: Some(path),
                        ..Default::default()
                    });
                }
            }
            Ok(AuthMaterial::default())
        }
        "browser" => Ok(AuthMaterial {
            cookies_from_browser: settings
                .cookie_browser
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            ..Default::default()
        }),
        _ => Ok(AuthMaterial::default()),
    }
}
