use crate::error::{DlyError, DlyResult};
use crate::native::NATIVE_HOST_NAME;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

pub const FIREFOX_EXTENSION_ID: &str = "dly@dly.app";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowserFamily {
    Chromium,
    Firefox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTargetStatus {
    pub id: String,
    pub name: String,
    pub family: BrowserFamily,
    pub detected: bool,
    pub installed: bool,
    pub manifest_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    pub shim_path: String,
    pub installed_browsers: Vec<String>,
    pub skipped_browsers: Vec<String>,
    pub deep_link_installed: bool,
    pub warnings: Vec<String>,
}

pub fn is_valid_chromium_extension_id(id: &str) -> bool {
    let trimmed = id.trim();
    trimmed.len() == 32 && trimmed.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

pub fn native_host_shim_path(app_data_dir: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        "dly-native-host.bat"
    } else {
        "dly-native-host.sh"
    };
    app_data_dir.join("bin").join(name)
}

pub fn write_native_host_shim(app_data_dir: &Path, exe_path: &Path) -> DlyResult<PathBuf> {
    let shim_path = native_host_shim_path(app_data_dir);
    if let Some(parent) = shim_path.parent() {
        fs::create_dir_all(parent)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let escaped = exe_path.to_string_lossy().replace('\'', "'\"'\"'");
        let script = format!("#!/bin/sh\nexec '{escaped}' --native-host \"$@\"\n");
        fs::write(&shim_path, script)?;
        fs::set_permissions(&shim_path, fs::Permissions::from_mode(0o755))?;
    }

    #[cfg(windows)]
    {
        let script = format!(
            "@echo off\r\n\"{}\" --native-host %*\r\n",
            exe_path.to_string_lossy()
        );
        fs::write(&shim_path, script)?;
    }

    Ok(shim_path)
}

pub fn build_chromium_manifest_json(shim_path: &Path, extension_id: &str) -> serde_json::Value {
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "DLy Native Messaging Host",
        "path": shim_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{}/", extension_id.trim())]
    })
}

pub fn build_firefox_manifest_json(shim_path: &Path) -> serde_json::Value {
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "DLy Native Messaging Host",
        "path": shim_path.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": [FIREFOX_EXTENSION_ID]
    })
}

struct BrowserSpec {
    id: &'static str,
    name: &'static str,
    family: BrowserFamily,
    detect_dir: PathBuf,
    manifest_path: PathBuf,
    #[cfg(windows)]
    reg_key: &'static str,
}

fn browser_specs(home_dir: &Path, app_data_dir: &Path) -> Vec<BrowserSpec> {
    #[cfg(unix)]
    {
        let _ = app_data_dir;
        let cfg = home_dir.join(".config");
        let file = format!("{NATIVE_HOST_NAME}.json");
        vec![
            BrowserSpec {
                id: "chrome",
                name: "Google Chrome",
                family: BrowserFamily::Chromium,
                detect_dir: cfg.join("google-chrome"),
                manifest_path: cfg
                    .join("google-chrome")
                    .join("NativeMessagingHosts")
                    .join(&file),
            },
            BrowserSpec {
                id: "chromium",
                name: "Chromium",
                family: BrowserFamily::Chromium,
                detect_dir: cfg.join("chromium"),
                manifest_path: cfg
                    .join("chromium")
                    .join("NativeMessagingHosts")
                    .join(&file),
            },
            BrowserSpec {
                id: "brave",
                name: "Brave",
                family: BrowserFamily::Chromium,
                detect_dir: cfg.join("BraveSoftware/Brave-Browser"),
                manifest_path: cfg
                    .join("BraveSoftware/Brave-Browser")
                    .join("NativeMessagingHosts")
                    .join(&file),
            },
            BrowserSpec {
                id: "edge",
                name: "Microsoft Edge",
                family: BrowserFamily::Chromium,
                detect_dir: cfg.join("microsoft-edge"),
                manifest_path: cfg
                    .join("microsoft-edge")
                    .join("NativeMessagingHosts")
                    .join(&file),
            },
            BrowserSpec {
                id: "vivaldi",
                name: "Vivaldi",
                family: BrowserFamily::Chromium,
                detect_dir: cfg.join("vivaldi"),
                manifest_path: cfg.join("vivaldi").join("NativeMessagingHosts").join(&file),
            },
            BrowserSpec {
                id: "firefox",
                name: "Firefox",
                family: BrowserFamily::Firefox,
                detect_dir: home_dir.join(".mozilla"),
                manifest_path: home_dir.join(".mozilla/native-messaging-hosts").join(&file),
            },
            BrowserSpec {
                id: "librewolf",
                name: "LibreWolf",
                family: BrowserFamily::Firefox,
                detect_dir: home_dir.join(".librewolf"),
                manifest_path: home_dir
                    .join(".librewolf/native-messaging-hosts")
                    .join(&file),
            },
            BrowserSpec {
                id: "zen",
                name: "Zen Browser",
                family: BrowserFamily::Firefox,
                detect_dir: home_dir.join(".zen"),
                manifest_path: home_dir.join(".zen/native-messaging-hosts").join(&file),
            },
        ]
    }

    #[cfg(windows)]
    {
        let _ = home_dir;
        let local_app = dirs::data_local_dir().unwrap_or_else(|| app_data_dir.to_path_buf());
        let nm_dir = app_data_dir.join("native-messaging");
        let chromium_manifest = nm_dir
            .join("chromium")
            .join(format!("{NATIVE_HOST_NAME}.json"));
        let firefox_manifest = nm_dir
            .join("firefox")
            .join(format!("{NATIVE_HOST_NAME}.json"));
        vec![
            BrowserSpec {
                id: "chrome",
                name: "Google Chrome",
                family: BrowserFamily::Chromium,
                detect_dir: local_app.join("Google\\Chrome\\User Data"),
                manifest_path: chromium_manifest.clone(),
                reg_key: r"HKCU\Software\Google\Chrome\NativeMessagingHosts\app.dly.downloader",
            },
            BrowserSpec {
                id: "edge",
                name: "Microsoft Edge",
                family: BrowserFamily::Chromium,
                detect_dir: local_app.join("Microsoft\\Edge\\User Data"),
                manifest_path: chromium_manifest.clone(),
                reg_key: r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\app.dly.downloader",
            },
            BrowserSpec {
                id: "brave",
                name: "Brave",
                family: BrowserFamily::Chromium,
                detect_dir: local_app.join("BraveSoftware\\Brave-Browser\\User Data"),
                manifest_path: chromium_manifest,
                reg_key: r"HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\app.dly.downloader",
            },
            BrowserSpec {
                id: "firefox",
                name: "Firefox",
                family: BrowserFamily::Firefox,
                detect_dir: dirs::data_dir()
                    .unwrap_or_else(|| app_data_dir.to_path_buf())
                    .join("Mozilla\\Firefox"),
                manifest_path: firefox_manifest,
                reg_key: r"HKCU\Software\Mozilla\NativeMessagingHosts\app.dly.downloader",
            },
        ]
    }
}

pub fn detect_browsers_in(home_dir: &Path, app_data_dir: &Path) -> Vec<BrowserTargetStatus> {
    browser_specs(home_dir, app_data_dir)
        .into_iter()
        .map(|spec| BrowserTargetStatus {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            family: spec.family,
            detected: spec.detect_dir.exists(),
            installed: spec.manifest_path.is_file(),
            manifest_path: spec.manifest_path.to_string_lossy().into_owned(),
        })
        .collect()
}

pub fn desktop_handler_path(home_dir: &Path) -> PathBuf {
    home_dir.join(".local/share/applications/dly-url-handler.desktop")
}

#[cfg(windows)]
fn run_reg(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .status()
        .is_ok_and(|s| s.success())
}

pub fn install_all_in(
    home_dir: &Path,
    app_data_dir: &Path,
    exe_path: &Path,
    chromium_ext_id: Option<&str>,
    install_deep_link: bool,
    register_os_tools: bool,
) -> DlyResult<InstallReport> {
    let clean_ext_id = chromium_ext_id.map(str::trim).filter(|s| !s.is_empty());
    if let Some(id) = clean_ext_id {
        if !is_valid_chromium_extension_id(id) {
            return Err(DlyError::InvalidInput(
                "Chromium extension ID must be 32 lowercase letters (a-p)".to_string(),
            ));
        }
    }

    let shim_path = write_native_host_shim(app_data_dir, exe_path)?;
    let firefox_json = serde_json::to_string_pretty(&build_firefox_manifest_json(&shim_path))?;
    let chromium_json = clean_ext_id
        .map(|id| serde_json::to_string_pretty(&build_chromium_manifest_json(&shim_path, id)))
        .transpose()?;

    let mut installed_browsers = Vec::new();
    let mut skipped_browsers = Vec::new();
    let mut warnings = Vec::new();

    for spec in browser_specs(home_dir, app_data_dir) {
        if !spec.detect_dir.exists() {
            skipped_browsers.push(spec.name.to_string());
            continue;
        }

        match spec.family {
            BrowserFamily::Firefox => {
                if let Some(parent) = spec.manifest_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&spec.manifest_path, &firefox_json)?;
                #[cfg(windows)]
                if register_os_tools {
                    let _ = run_reg(&[
                        "add",
                        spec.reg_key,
                        "/ve",
                        "/t",
                        "REG_SZ",
                        "/d",
                        &spec.manifest_path.to_string_lossy(),
                        "/f",
                    ]);
                }
                installed_browsers.push(spec.name.to_string());
            }
            BrowserFamily::Chromium => {
                if let Some(payload) = &chromium_json {
                    if let Some(parent) = spec.manifest_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&spec.manifest_path, payload)?;
                    #[cfg(windows)]
                    if register_os_tools {
                        let _ = run_reg(&[
                            "add",
                            spec.reg_key,
                            "/ve",
                            "/t",
                            "REG_SZ",
                            "/d",
                            &spec.manifest_path.to_string_lossy(),
                            "/f",
                        ]);
                    }
                    installed_browsers.push(spec.name.to_string());
                } else {
                    skipped_browsers.push(spec.name.to_string());
                }
            }
        }
    }

    if chromium_json.is_none()
        && browser_specs(home_dir, app_data_dir)
            .iter()
            .any(|s| s.family == BrowserFamily::Chromium && s.detect_dir.exists())
    {
        warnings.push(
            "Provide the 32-char Chromium extension ID to register Chrome/Chromium/Brave/Edge/Vivaldi manifests."
                .to_string(),
        );
    }

    let mut deep_link_installed = false;
    if install_deep_link {
        #[cfg(unix)]
        {
            let desktop_file = desktop_handler_path(home_dir);
            if let Some(parent) = desktop_file.parent() {
                fs::create_dir_all(parent)?;
            }
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=DLy URL Handler\nExec=\"{}\" %u\nTerminal=false\nNoDisplay=true\nMimeType=x-scheme-handler/dly;\n",
                exe_path.to_string_lossy()
            );
            fs::write(&desktop_file, content)?;
            if register_os_tools {
                if let Ok(xdg_mime) = which::which("xdg-mime") {
                    let _ = std::process::Command::new(xdg_mime)
                        .args(["default", "dly-url-handler.desktop", "x-scheme-handler/dly"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
            }
            deep_link_installed = true;
        }

        #[cfg(windows)]
        {
            if register_os_tools {
                let cmd_val = format!("\"{}\" \"%1\"", exe_path.to_string_lossy());
                let ok1 = run_reg(&[
                    "add",
                    r"HKCU\Software\Classes\dly",
                    "/ve",
                    "/t",
                    "REG_SZ",
                    "/d",
                    "URL:DLy Protocol",
                    "/f",
                ]);
                let ok2 = run_reg(&[
                    "add",
                    r"HKCU\Software\Classes\dly",
                    "/v",
                    "URL Protocol",
                    "/t",
                    "REG_SZ",
                    "/d",
                    "",
                    "/f",
                ]);
                let ok3 = run_reg(&[
                    "add",
                    r"HKCU\Software\Classes\dly\shell\open\command",
                    "/ve",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &cmd_val,
                    "/f",
                ]);
                deep_link_installed = ok1 && ok2 && ok3;
            } else {
                deep_link_installed = true;
            }
        }
    }

    Ok(InstallReport {
        shim_path: shim_path.to_string_lossy().into_owned(),
        installed_browsers,
        skipped_browsers,
        deep_link_installed,
        warnings,
    })
}

pub fn uninstall_all_in(
    home_dir: &Path,
    app_data_dir: &Path,
    register_os_tools: bool,
) -> DlyResult<InstallReport> {
    let mut removed = Vec::new();
    for spec in browser_specs(home_dir, app_data_dir) {
        if spec.manifest_path.is_file() {
            let _ = fs::remove_file(&spec.manifest_path);
            removed.push(spec.name.to_string());
        }
        #[cfg(windows)]
        if register_os_tools {
            let _ = run_reg(&["delete", spec.reg_key, "/f"]);
        }
    }

    let shim = native_host_shim_path(app_data_dir);
    if shim.is_file() {
        let _ = fs::remove_file(&shim);
    }

    #[cfg(unix)]
    {
        let _ = register_os_tools;
        let desktop_file = desktop_handler_path(home_dir);
        if desktop_file.is_file() {
            let _ = fs::remove_file(desktop_file);
        }
    }

    #[cfg(windows)]
    if register_os_tools {
        let _ = run_reg(&["delete", r"HKCU\Software\Classes\dly", "/f"]);
    }

    Ok(InstallReport {
        shim_path: shim.to_string_lossy().into_owned(),
        installed_browsers: removed,
        skipped_browsers: Vec::new(),
        deep_link_installed: false,
        warnings: Vec::new(),
    })
}
