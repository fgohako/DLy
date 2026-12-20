use crate::engine::{
    extract_site_host, filename_from_url, infer_media_kind, sanitize_request_headers, EngineTier,
    InspectItem, InspectResult, RequestAuth,
};
use crate::error::{DlyError, DlyResult};
use crate::paths::MediaKind;
use futures_util::StreamExt;
use reqwest::header::{HeaderName, HeaderValue, CONTENT_TYPE, COOKIE};
use scraper::{Html, Selector};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const MAX_HTML_BYTES: usize = 5 * 1024 * 1024;

pub fn pick_largest_srcset_url(srcset: &str) -> Option<String> {
    let mut best: Option<(f64, String)> = None;
    for candidate in srcset.split(',') {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(url_part) = parts.next() else {
            continue;
        };
        let weight = parts
            .next()
            .and_then(|desc| {
                if let Some(w) = desc.strip_suffix('w') {
                    w.parse::<f64>().ok()
                } else if let Some(x) = desc.strip_suffix('x') {
                    x.parse::<f64>().ok().map(|v| v * 1000.0)
                } else {
                    None
                }
            })
            .unwrap_or(1.0);

        if best.as_ref().is_none_or(|(b, _)| weight > *b) {
            best = Some((weight, url_part.to_string()));
        }
    }
    best.map(|(_, u)| u)
}

fn is_tiny_or_ui_asset(
    url: &str,
    width: Option<u32>,
    height: Option<u32>,
    kind: MediaKind,
) -> bool {
    let lower = url.to_ascii_lowercase();
    const BLOCKED_SUBSTRINGS: &[&str] = &[
        "favicon",
        "apple-touch-icon",
        "mask-icon",
        "/icons/",
        "sprite",
        "spacer",
        "1x1",
        "pixel.gif",
        "blank.gif",
        ".ico",
    ];
    if BLOCKED_SUBSTRINGS.iter().any(|kw| lower.contains(kw)) {
        return true;
    }

    let min_dim = if kind == MediaKind::Gif { 48 } else { 100 };
    width.is_some_and(|w| w > 0 && w < min_dim) || height.is_some_and(|h| h > 0 && h < min_dim)
}

fn parse_dim(val: Option<&str>) -> Option<u32> {
    val?.trim()
        .trim_end_matches("px")
        .parse::<u32>()
        .ok()
        .filter(|&d| d > 0)
}

pub fn is_captcha_interstitial(status_code: u16, html: &str) -> bool {
    if !matches!(status_code, 403 | 429 | 503) {
        return false;
    }
    let lower = html.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "cf-turnstile",
        "challenge-platform",
        "just a moment",
        "g-recaptcha",
        "h-captcha",
        "verify you are human",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

pub fn scrape_html_media(html: &str, base_url: &url::Url) -> InspectResult {
    let doc = Html::parse_document(html);

    let title = select_meta_content(&doc, "meta[property='og:title']")
        .or_else(|| select_text(&doc, "title"))
        .unwrap_or_else(|| extract_site_host(base_url));

    let mut seen_urls = HashSet::new();
    let mut items = Vec::new();

    let mut push_candidate =
        |raw_url: &str, forced_kind: Option<MediaKind>, width: Option<u32>, height: Option<u32>| {
            let trimmed = raw_url.trim();
            if trimmed.is_empty() || trimmed.starts_with("data:") || trimmed.starts_with("blob:") {
                return;
            }
            let Ok(resolved) = base_url.join(trimmed) else {
                return;
            };
            if !matches!(resolved.scheme(), "http" | "https") {
                return;
            }
            let url_str = resolved.to_string();
            let (stem, ext) = filename_from_url(&resolved);
            let kind = forced_kind
                .or_else(|| infer_media_kind(None, ext.as_deref()))
                .unwrap_or(MediaKind::Image);

            if is_tiny_or_ui_asset(&url_str, width, height, kind) {
                return;
            }
            if !seen_urls.insert(url_str.clone()) {
                return;
            }

            let idx = items.len() + 1;
            let thumbnail = if matches!(kind, MediaKind::Image | MediaKind::Gif) {
                Some(url_str.clone())
            } else {
                None
            };

            items.push(InspectItem {
                id: format!("html-{idx}"),
                index: idx,
                title: if stem == "download" {
                    format!("{title} #{idx}")
                } else {
                    stem
                },
                url: url_str,
                thumbnail,
                media_kind: kind,
                ext,
                width,
                height,
                duration_secs: None,
                filesize_approx: None,
                is_selected: true,
                formats: Vec::new(),
                headers: HashMap::new(),
            });
        };

    // Priority 1: OpenGraph / Twitter video & image metadata.
    for sel in [
        "meta[property='og:video']",
        "meta[property='og:video:secure_url']",
        "meta[name='twitter:player:stream']",
    ] {
        if let Some(u) = select_meta_content(&doc, sel) {
            push_candidate(&u, Some(MediaKind::Video), None, None);
        }
    }
    for sel in [
        "meta[property='og:image']",
        "meta[property='og:image:secure_url']",
        "meta[name='twitter:image']",
    ] {
        if let Some(u) = select_meta_content(&doc, sel) {
            push_candidate(&u, None, None, None);
        }
    }

    // Priority 2: <video> and <audio> elements.
    if let Ok(sel) = Selector::parse("video[src], video source[src]") {
        for el in doc.select(&sel) {
            if let Some(src) = el.value().attr("src") {
                push_candidate(src, Some(MediaKind::Video), None, None);
            }
        }
    }
    if let Ok(sel) = Selector::parse("audio[src], audio source[src]") {
        for el in doc.select(&sel) {
            if let Some(src) = el.value().attr("src") {
                push_candidate(src, Some(MediaKind::Audio), None, None);
            }
        }
    }

    // Priority 3: <picture> sources and <img> tags.
    if let Ok(sel) = Selector::parse("picture source[srcset]") {
        for el in doc.select(&sel) {
            if let Some(srcset) = el.value().attr("srcset") {
                if let Some(best) = pick_largest_srcset_url(srcset) {
                    push_candidate(&best, None, None, None);
                }
            }
        }
    }
    if let Ok(sel) = Selector::parse("img") {
        for el in doc.select(&sel) {
            let attrs = el.value();
            let width = parse_dim(attrs.attr("width"));
            let height = parse_dim(attrs.attr("height"));
            let chosen = attrs
                .attr("srcset")
                .and_then(pick_largest_srcset_url)
                .or_else(|| attrs.attr("data-src").map(str::to_string))
                .or_else(|| attrs.attr("src").map(str::to_string));
            if let Some(src) = chosen {
                push_candidate(&src, None, width, height);
            }
        }
    }

    let site = extract_site_host(base_url);
    InspectResult {
        source_url: base_url.to_string(),
        site,
        title,
        tier: EngineTier::HtmlScrape,
        is_collection: items.len() > 1,
        thumbnail: items.first().and_then(|i| i.thumbnail.clone()),
        duration_secs: None,
        formats: Vec::new(),
        items,
        warnings: Vec::new(),
        chapters: Vec::new(),
        subtitles: Vec::new(),
        uploader: None,
        upload_date: None,
        description: None,
        is_playlist_url: false,
        auth_required_hint: false,
    }
}

fn select_meta_content(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    doc.select(&sel)
        .next()?
        .value()
        .attr("content")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn select_text(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    let text = doc.select(&sel).next()?.text().collect::<String>();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub async fn fetch_and_scrape_html(
    client: &reqwest::Client,
    url: &url::Url,
    headers: &HashMap<String, String>,
    auth: &RequestAuth,
) -> DlyResult<InspectResult> {
    let mut builder = client.get(url.clone()).timeout(Duration::from_secs(15));
    for (k, v) in sanitize_request_headers(headers) {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            builder = builder.header(name, val);
        }
    }
    if let Some(cookie) = auth
        .cookie_header
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(val) = HeaderValue::from_str(cookie) {
            builder = builder.header(COOKIE, val);
        }
    }

    let response = builder.send().await?;
    let status = response.status();
    let status_u16 = status.as_u16();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_ascii_lowercase);

    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res?;
        let remaining = MAX_HTML_BYTES.saturating_sub(bytes.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        bytes.extend_from_slice(&chunk[..take]);
        if bytes.len() >= MAX_HTML_BYTES {
            break;
        }
    }

    let body = String::from_utf8_lossy(&bytes);
    if is_captcha_interstitial(status_u16, &body) {
        return Err(DlyError::CaptchaRequired(format!(
            "Target {url} returned an anti-bot/CAPTCHA interstitial (HTTP {status_u16})"
        )));
    }
    if !status.is_success() {
        return Err(DlyError::UnsupportedUrl(format!(
            "HTTP {status_u16} fetching {url}"
        )));
    }

    if let Some(ct) = content_type.as_deref() {
        if !ct.contains("html") && !ct.contains("xhtml") {
            return Err(DlyError::UnsupportedUrl(format!(
                "Non-HTML content type '{ct}' at {url}"
            )));
        }
    }

    Ok(scrape_html_media(&body, url))
}
