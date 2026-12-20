pub mod direct;
pub mod gallery;
pub mod html;
pub mod ytdlp;

use crate::db::{AppSettings, Database};
use crate::engine::{
    is_streaming_manifest, validate_http_url, EngineTier, InspectResult, RequestAuth,
};
use crate::error::{DlyError, DlyResult};
use crate::updater::{
    custom_path_for_tool, ensure_tool_installed, resolve_binary, BinaryInstallLocks,
    BinaryProgressEmitter, BinarySource, BinaryUsageTracker, ManagedTool, ResolvedBinary,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use ytdlp::JsRuntimeSpec;

pub struct AutoInstallHandle {
    pub app_data_dir: PathBuf,
    pub db: Arc<Database>,
    pub install_locks: Arc<BinaryInstallLocks>,
    pub binary_emitter: Option<BinaryProgressEmitter>,
}

pub struct RouterContext {
    pub http: reqwest::Client,
    pub bin_dir: PathBuf,
    pub settings: AppSettings,
    pub binary_usage: Arc<BinaryUsageTracker>,
    pub max_gallery_items: usize,
    pub auto_install: Option<AutoInstallHandle>,
}

async fn resolve_or_auto_install(
    ctx: &RouterContext,
    tool: ManagedTool,
    warnings: &mut Vec<String>,
) -> ResolvedBinary {
    let resolved = resolve_binary(
        tool,
        custom_path_for_tool(&ctx.settings, tool),
        &ctx.bin_dir,
    );
    if resolved.source != BinarySource::Missing {
        return resolved;
    }
    if let Some(ai) = &ctx.auto_install {
        match ensure_tool_installed(
            tool,
            &ai.app_data_dir,
            &ctx.settings,
            &ai.db,
            &ctx.binary_usage,
            &ai.install_locks,
            &ctx.http,
            ai.binary_emitter.as_ref(),
        )
        .await
        {
            Ok(installed) => return installed,
            Err(err) => warnings.push(format!("auto-install {} failed: {err}", tool.id())),
        }
    }
    resolved
}

pub fn is_gallery_first_host(url: &url::Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let path = url.path().to_ascii_lowercase();

    if host.starts_with("pinterest.")
        || matches!(
            host,
            "pin.it"
                | "pixiv.net"
                | "deviantart.com"
                | "artstation.com"
                | "danbooru.donmai.us"
                | "gelbooru.com"
                | "e621.net"
                | "safebooru.org"
                | "flickr.com"
                | "tumblr.com"
        )
    {
        return true;
    }

    (host == "imgur.com" && (path.starts_with("/a/") || path.starts_with("/gallery/")))
        || (host.ends_with("reddit.com") && path.contains("/gallery/"))
        || (host == "instagram.com" && path.starts_with("/p/"))
}

fn resolve_js_runtime(ctx: &RouterContext) -> Option<JsRuntimeSpec> {
    let resolved = resolve_binary(
        ManagedTool::Deno,
        custom_path_for_tool(&ctx.settings, ManagedTool::Deno),
        &ctx.bin_dir,
    );
    resolved.path.map(|path| JsRuntimeSpec {
        kind: resolved
            .satisfies_via
            .unwrap_or_else(|| String::from("deno")),
        path,
    })
}

pub async fn inspect_url(
    ctx: &RouterContext,
    raw_url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
) -> DlyResult<InspectResult> {
    inspect_url_with_mode(ctx, raw_url, headers, auth, None).await
}

pub async fn inspect_url_with_mode(
    ctx: &RouterContext,
    raw_url: &str,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
    single_video_only: Option<bool>,
) -> DlyResult<InspectResult> {
    let parsed_url = validate_http_url(raw_url)?;
    let url_str = parsed_url.as_str();
    let is_manifest = is_streaming_manifest(&parsed_url, None);

    let mut warnings: Vec<String> = Vec::new();
    let mut missing_tools: Vec<&'static str> = Vec::new();

    // Tier 1: Direct HTTP media probe (skipped for HLS/DASH manifests).
    if !is_manifest {
        match direct::probe_direct_media(&ctx.http, &parsed_url, headers, auth).await {
            Ok(Some(probe)) => {
                return Ok(direct::probe_to_inspect_result(&probe, headers));
            }
            Ok(None) => {}
            Err(err @ DlyError::CaptchaRequired(_)) => return Err(err),
            Err(err) => warnings.push(format!("Direct probe skipped: {err}")),
        }
    }

    let mut ytdlp_bin = resolve_binary(
        ManagedTool::YtDlp,
        custom_path_for_tool(&ctx.settings, ManagedTool::YtDlp),
        &ctx.bin_dir,
    );
    let mut gdl_bin = resolve_binary(
        ManagedTool::GalleryDl,
        custom_path_for_tool(&ctx.settings, ManagedTool::GalleryDl),
        &ctx.bin_dir,
    );
    let mut ffmpeg_bin = resolve_binary(
        ManagedTool::Ffmpeg,
        custom_path_for_tool(&ctx.settings, ManagedTool::Ffmpeg),
        &ctx.bin_dir,
    );
    let mut js_runtime = resolve_js_runtime(ctx);

    let order: &[EngineTier] = if is_manifest {
        &[EngineTier::YtDlp]
    } else if is_gallery_first_host(&parsed_url) {
        &[EngineTier::GalleryDl, EngineTier::YtDlp]
    } else {
        &[EngineTier::YtDlp, EngineTier::GalleryDl]
    };

    for tier in order {
        match tier {
            EngineTier::YtDlp => {
                if ytdlp_bin.source == BinarySource::Missing {
                    ytdlp_bin =
                        resolve_or_auto_install(ctx, ManagedTool::YtDlp, &mut warnings).await;
                }
                if ytdlp_bin.path.is_some() && ffmpeg_bin.source == BinarySource::Missing {
                    ffmpeg_bin =
                        resolve_or_auto_install(ctx, ManagedTool::Ffmpeg, &mut warnings).await;
                }
                if ytdlp_bin.path.is_some() && js_runtime.is_none() {
                    let deno = resolve_or_auto_install(ctx, ManagedTool::Deno, &mut warnings).await;
                    js_runtime = deno.path.map(|path| JsRuntimeSpec {
                        kind: deno.satisfies_via.unwrap_or_else(|| String::from("deno")),
                        path,
                    });
                }
                if let Some(ytdlp_path) = &ytdlp_bin.path {
                    let _g_yt = ctx.binary_usage.acquire(ManagedTool::YtDlp);
                    let _g_ff = ffmpeg_bin
                        .path
                        .as_ref()
                        .map(|_| ctx.binary_usage.acquire(ManagedTool::Ffmpeg));
                    match ytdlp::inspect_ytdlp_with_mode(
                        ytdlp_path,
                        ffmpeg_bin.path.as_deref(),
                        js_runtime.as_ref(),
                        url_str,
                        headers,
                        auth,
                        45,
                        single_video_only,
                    )
                    .await
                    {
                        Ok(mut res) if !res.items.is_empty() => {
                            res.warnings.extend(warnings);
                            return Ok(res);
                        }
                        Ok(_) => warnings.push("yt-dlp found no downloadable items".to_string()),
                        Err(err @ DlyError::DrmProtected(_))
                        | Err(err @ DlyError::CaptchaRequired(_)) => return Err(err),
                        Err(err) => warnings.push(format!("yt-dlp: {err}")),
                    }
                } else {
                    missing_tools.push("yt-dlp");
                    warnings.push("yt-dlp binary is not installed; skipped video tier".to_string());
                }
            }
            EngineTier::GalleryDl => {
                if gdl_bin.source == BinarySource::Missing {
                    gdl_bin =
                        resolve_or_auto_install(ctx, ManagedTool::GalleryDl, &mut warnings).await;
                }
                if let Some(gdl_path) = &gdl_bin.path {
                    let _g_gdl = ctx.binary_usage.acquire(ManagedTool::GalleryDl);
                    match gallery::inspect_gallery_dl(
                        gdl_path,
                        url_str,
                        headers,
                        auth,
                        ctx.max_gallery_items.max(1),
                        45,
                    )
                    .await
                    {
                        Ok(mut res) if !res.items.is_empty() => {
                            res.warnings.extend(warnings);
                            return Ok(res);
                        }
                        Ok(_) => {
                            warnings.push("gallery-dl found no downloadable items".to_string())
                        }
                        Err(err @ DlyError::DrmProtected(_))
                        | Err(err @ DlyError::CaptchaRequired(_)) => return Err(err),
                        Err(err) => warnings.push(format!("gallery-dl: {err}")),
                    }
                } else {
                    missing_tools.push("gallery-dl");
                    warnings.push(
                        "gallery-dl binary is not installed; skipped gallery tier".to_string(),
                    );
                }
            }
            _ => {}
        }
    }

    // Tier 4: Static HTML media scraper fallback.
    if !is_manifest {
        match html::fetch_and_scrape_html(&ctx.http, &parsed_url, headers, auth).await {
            Ok(mut res) if !res.items.is_empty() => {
                res.warnings.extend(warnings);
                return Ok(res);
            }
            Ok(_) => warnings.push("HTML scraper found no usable media tags".to_string()),
            Err(err @ DlyError::CaptchaRequired(_)) => return Err(err),
            Err(err) => warnings.push(format!("HTML scraper: {err}")),
        }
    }

    let details: String = warnings.join(" | ").chars().take(500).collect();

    if !missing_tools.is_empty() {
        let extra = if details.is_empty() {
            String::new()
        } else {
            format!(" ({details})")
        };
        return Err(DlyError::BinaryMissing {
            tool: missing_tools.join(", "),
            reason: format!(
                "No media extracted directly or from HTML; install {} in Settings to inspect this site{extra}",
                missing_tools.join(" / ")
            ),
        });
    }

    let reason = if details.is_empty() {
        format!("No downloadable video, audio, image, or GIF media found at {url_str}")
    } else {
        format!("No downloadable media found at {url_str} ({details})")
    };
    Err(DlyError::UnsupportedUrl(reason))
}
