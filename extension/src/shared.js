export const NATIVE_HOST_NAME = "app.dly.downloader";
export const MAX_STREAMS_PER_TAB = 40;

export const EXTENSION_PRESETS = [
  { id: "best_video", label: "Best Video", action: "download", convertTo: "native" },
  { id: "mp4_1080p", label: "MP4 1080p", action: "download", convertTo: "mp4H264", formatId: "bv*[height<=1080]+ba/b[height<=1080]/best" },
  { id: "audio_mp3", label: "Audio MP3", action: "download", convertTo: "mp3" },
  { id: "inspect", label: "Inspect in DLy", action: "inspect", convertTo: "native" },
];

export function buildPresetPayload(presetId, item, context = {}) {
  const preset =
    EXTENSION_PRESETS.find((p) => p.id === presetId) ?? EXTENSION_PRESETS[0];
  return buildNativePayload({
    action: preset.action,
    url: item.url,
    title: item.title,
    mediaKind: item.mediaKind,
    convertTo: preset.convertTo,
    formatId: preset.formatId,
    referer: context.referer,
    cookieHeader: context.cookieHeader,
  });
}

const VIDEO_EXTS = new Set(["mp4", "webm", "mov", "m4v", "mkv"]);
const AUDIO_EXTS = new Set(["mp3", "m4a", "opus", "ogg", "flac", "wav"]);
const IMAGE_EXTS = new Set(["webp", "avif", "png", "jpg", "jpeg"]);
const IGNORED_EXTS = new Set([
  "ts",
  "m4s",
  "vtt",
  "srt",
  "css",
  "js",
  "mjs",
  "json",
  "html",
  "htm",
  "ico",
  "woff",
  "woff2",
  "ttf",
  "map",
]);

export function isHttpUrl(raw) {
  if (typeof raw !== "string") return false;
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}

export function originPatternForUrl(raw) {
  if (!isHttpUrl(raw)) return null;
  try {
    const parsed = new URL(raw);
    return `${parsed.origin}/*`;
  } catch {
    return null;
  }
}

function extensionFromUrl(urlObj) {
  const pathname = urlObj.pathname.toLowerCase();
  const dotIdx = pathname.lastIndexOf(".");
  if (dotIdx === -1) return "";
  const rawExt = pathname.slice(dotIdx + 1);
  if (!rawExt || rawExt.includes("/")) return "";
  return rawExt;
}

export function classifyStreamUrl(rawUrl, contentType = "") {
  if (!isHttpUrl(rawUrl)) return null;

  const urlObj = new URL(rawUrl);
  const ext = extensionFromUrl(urlObj);
  if (IGNORED_EXTS.has(ext)) return null;

  const mime = String(contentType || "")
    .split(";")[0]
    .trim()
    .toLowerCase();

  if (
    ext === "m3u8" ||
    mime === "application/vnd.apple.mpegurl" ||
    mime === "application/x-mpegurl"
  ) {
    return {
      mediaKind: "video",
      ext: "m3u8",
      isManifest: true,
      label: "HLS stream (.m3u8)",
    };
  }

  if (ext === "mpd" || mime === "application/dash+xml") {
    return {
      mediaKind: "video",
      ext: "mpd",
      isManifest: true,
      label: "DASH stream (.mpd)",
    };
  }

  if (ext === "gif" || mime === "image/gif") {
    return {
      mediaKind: "gif",
      ext: "gif",
      isManifest: false,
      label: "GIF",
    };
  }

  if (VIDEO_EXTS.has(ext) || mime.startsWith("video/")) {
    const resolvedExt = ext || mime.split("/")[1] || "mp4";
    return {
      mediaKind: "video",
      ext: resolvedExt,
      isManifest: false,
      label: `Video (.${resolvedExt})`,
    };
  }

  if (AUDIO_EXTS.has(ext) || mime.startsWith("audio/")) {
    const resolvedExt = ext || mime.split("/")[1] || "mp3";
    return {
      mediaKind: "audio",
      ext: resolvedExt,
      isManifest: false,
      label: `Audio (.${resolvedExt})`,
    };
  }

  if (IMAGE_EXTS.has(ext)) {
    return {
      mediaKind: "image",
      ext,
      isManifest: false,
      label: `Image (.${ext})`,
    };
  }

  return null;
}

export function formatCookieHeader(cookies) {
  if (!Array.isArray(cookies) || cookies.length === 0) return undefined;
  const parts = [];
  for (const cookie of cookies) {
    if (!cookie || typeof cookie.name !== "string") continue;
    const name = cookie.name.replace(/[\r\n\0=;]/g, "").trim();
    if (!name) continue;
    const val = String(cookie.value ?? "").replace(/[\r\n\0]/g, "");
    parts.push(`${name}=${val}`);
  }
  return parts.length > 0 ? parts.join("; ") : undefined;
}

export function buildNativePayload(input) {
  const payload = {
    action: input.action,
  };

  if (input.url && isHttpUrl(input.url)) {
    payload.url = input.url.trim();
  }
  if (input.title && String(input.title).trim()) {
    payload.title = String(input.title).trim().slice(0, 200);
  }
  if (input.mediaKind) {
    payload.mediaKind = input.mediaKind;
  }
  if (input.convertTo && input.convertTo !== "native") {
    payload.convertTo = input.convertTo;
  }
  if (input.formatId && String(input.formatId).trim()) {
    payload.formatId = String(input.formatId).trim();
  }
  if (input.referer && isHttpUrl(input.referer)) {
    payload.headers = { Referer: input.referer.trim() };
  }
  if (typeof input.cookieHeader === "string" && input.cookieHeader.trim()) {
    payload.cookieHeader = input.cookieHeader.trim();
  }

  return payload;
}

export function buildDeepLinkUrl(input) {
  const host = input.action === "inspect" ? "inspect" : "download";
  if (!input.url || !isHttpUrl(input.url)) {
    throw new Error("Deep link requires an http(s) URL");
  }
  const params = new URLSearchParams();
  params.set("url", input.url.trim());
  if (input.title && String(input.title).trim()) {
    params.set("title", String(input.title).trim().slice(0, 160));
  }
  if (input.convertTo && input.convertTo !== "native") {
    params.set("convert", input.convertTo);
  }
  return `dly://${host}?${params.toString()}`;
}

export function dedupeMediaItems(items, limit = MAX_STREAMS_PER_TAB) {
  if (!Array.isArray(items)) return [];
  const byUrl = new Map();
  for (const item of items) {
    if (!item || !isHttpUrl(item.url)) continue;
    const normalized = item.url.trim();
    const existing = byUrl.get(normalized);
    if (!existing) {
      byUrl.set(normalized, { ...item, url: normalized });
    } else if (!existing.title && item.title) {
      byUrl.set(normalized, { ...existing, title: item.title });
    }
    if (byUrl.size >= limit) break;
  }
  return Array.from(byUrl.values());
}
