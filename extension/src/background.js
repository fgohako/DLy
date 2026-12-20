import {
  buildDeepLinkUrl,
  buildNativePayload,
  classifyStreamUrl,
  dedupeMediaItems,
  formatCookieHeader,
  isHttpUrl,
  MAX_STREAMS_PER_TAB,
  NATIVE_HOST_NAME,
  originPatternForUrl,
} from "./shared.js";

const api = globalThis.browser ?? globalThis.chrome;
const tabStreams = new Map();

function storageGet(keys) {
  return new Promise((resolve) => {
    if (!api?.storage?.local) {
      resolve({});
      return;
    }
    try {
      const maybePromise = api.storage.local.get(keys, (res) => {
        resolve(res || {});
      });
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise.then((res) => resolve(res || {})).catch(() => resolve({}));
      }
    } catch {
      resolve({});
    }
  });
}

function sendNativeMessage(payload) {
  return new Promise((resolve, reject) => {
    if (!api?.runtime?.sendNativeMessage) {
      reject(new Error("Native Messaging API is unavailable in this browser context."));
      return;
    }
    try {
      const maybePromise = api.runtime.sendNativeMessage(
        NATIVE_HOST_NAME,
        payload,
        (response) => {
          const err = api.runtime.lastError;
          if (err) {
            reject(new Error(err.message || "Native host connection failed"));
            return;
          }
          resolve(response);
        },
      );
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise.then(resolve, reject);
      }
    } catch (err) {
      reject(err);
    }
  });
}

function permissionsContains(query) {
  return new Promise((resolve) => {
    if (!api?.permissions?.contains) {
      resolve(false);
      return;
    }
    try {
      const maybePromise = api.permissions.contains(query, (ok) => resolve(Boolean(ok)));
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise.then((ok) => resolve(Boolean(ok))).catch(() => resolve(false));
      }
    } catch {
      resolve(false);
    }
  });
}

function cookiesGetAll(url) {
  return new Promise((resolve) => {
    if (!api?.cookies?.getAll) {
      resolve([]);
      return;
    }
    try {
      const maybePromise = api.cookies.getAll({ url }, (list) => {
        resolve(Array.isArray(list) ? list : []);
      });
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise
          .then((list) => resolve(Array.isArray(list) ? list : []))
          .catch(() => resolve([]));
      }
    } catch {
      resolve([]);
    }
  });
}

function executeOnTab(tabId, func) {
  return new Promise((resolve, reject) => {
    if (!api?.scripting?.executeScript) {
      reject(new Error("Scripting API is unavailable."));
      return;
    }
    try {
      const maybePromise = api.scripting.executeScript(
        { target: { tabId }, func },
        (results) => {
          const err = api.runtime.lastError;
          if (err) {
            reject(new Error(err.message || "Active tab scan failed"));
            return;
          }
          resolve(results || []);
        },
      );
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise.then(resolve, reject);
      }
    } catch (err) {
      reject(err);
    }
  });
}

async function getCookieOptInPref() {
  const stored = await storageGet(["includeCookies"]);
  return Boolean(stored.includeCookies);
}

/** Collects scoped domain cookies ONLY when explicitly enabled and permissioned. */
async function collectScopedCookies(targetUrl, includeCookies) {
  if (!includeCookies || !isHttpUrl(targetUrl)) return undefined;
  const originPattern = originPatternForUrl(targetUrl);
  if (!originPattern) return undefined;

  const granted = await permissionsContains({
    permissions: ["cookies"],
    origins: [originPattern],
  });
  if (!granted) return undefined;

  const cookies = await cookiesGetAll(targetUrl);
  return formatCookieHeader(cookies);
}

function updateBadge(tabId) {
  if (!api?.action || tabId < 0) return;
  const count = tabStreams.get(tabId)?.length ?? 0;
  const text = count > 0 ? String(Math.min(count, 99)) : "";
  try {
    api.action.setBadgeText({ tabId, text });
    if (count > 0 && api.action.setBadgeBackgroundColor) {
      api.action.setBadgeBackgroundColor({ tabId, color: "#E85D04" });
    }
  } catch {
    // Ignore errors when tab has already closed
  }
}

function recordDetectedStream(tabId, url, contentType) {
  if (typeof tabId !== "number" || tabId < 0) return;
  const classified = classifyStreamUrl(url, contentType);
  if (!classified) return;

  const existing = tabStreams.get(tabId) ?? [];
  if (existing.some((item) => item.url === url)) return;

  const next = dedupeMediaItems(
    [
      {
        url,
        title: url.split("/").pop()?.split("?")[0] || classified.label,
        mediaKind: classified.mediaKind,
        ext: classified.ext,
        isManifest: classified.isManifest,
        label: classified.label,
      },
      ...existing,
    ],
    MAX_STREAMS_PER_TAB,
  );
  tabStreams.set(tabId, next);
  updateBadge(tabId);
}

async function dispatchToDly(input) {
  const cookieHeader = await collectScopedCookies(input.url, Boolean(input.includeCookies));
  const payload = buildNativePayload({
    ...input,
    cookieHeader,
  });

  try {
    const response = await sendNativeMessage(payload);
    return {
      ok: Boolean(response?.ok ?? true),
      response,
    };
  } catch (err) {
    // Never encode cookies inside dly:// deep link URLs.
    let deepLink = null;
    try {
      deepLink = buildDeepLinkUrl(input);
    } catch {
      deepLink = null;
    }
    return {
      ok: false,
      error: err instanceof Error ? err.message : String(err),
      deepLink,
    };
  }
}

/** Runs on demand ONLY inside active tab when user clicks "Scan Page Media". */
function scanActiveTabDom() {
  const results = [];
  const seen = new Set();

  function add(url, title, mediaKind) {
    if (!url || seen.has(url)) return;
    if (!url.startsWith("http://") && !url.startsWith("https://")) return;
    seen.add(url);
    results.push({ url, title: (title || "").trim(), mediaKind });
  }

  for (const meta of document.querySelectorAll(
    'meta[property="og:video"], meta[property="og:video:url"], meta[property="og:image"], meta[name="twitter:image"]',
  )) {
    const content = meta.getAttribute("content");
    const prop = (meta.getAttribute("property") || meta.getAttribute("name") || "").toLowerCase();
    add(content, document.title, prop.includes("video") ? "video" : "image");
  }

  for (const video of document.querySelectorAll("video")) {
    add(video.currentSrc || video.src, video.title || document.title, "video");
    for (const source of video.querySelectorAll("source[src]")) {
      add(source.src, video.title || document.title, "video");
    }
  }

  for (const audio of document.querySelectorAll("audio")) {
    add(audio.currentSrc || audio.src, audio.title || document.title, "audio");
    for (const source of audio.querySelectorAll("source[src]")) {
      add(source.src, audio.title || document.title, "audio");
    }
  }

  for (const img of document.querySelectorAll("img")) {
    const w = img.naturalWidth || img.width || 0;
    const h = img.naturalHeight || img.height || 0;
    if ((w > 0 && w < 64) || (h > 0 && h < 64)) continue;
    const src = img.currentSrc || img.src;
    if (!src || src.toLowerCase().endsWith(".svg")) continue;
    const isGif = src.toLowerCase().split("?")[0].endsWith(".gif");
    add(src, img.alt || document.title, isGif ? "gif" : "image");
  }

  return results.slice(0, 60);
}

function registerContextMenus() {
  if (!api?.contextMenus) return;
  api.contextMenus.removeAll(() => {
    const items = [
      { id: "dly-download-page", title: "Download page with DLy", contexts: ["page"] },
      { id: "dly-inspect-page", title: "Inspect / pick media in DLy", contexts: ["page"] },
      { id: "dly-download-link", title: "Download link with DLy", contexts: ["link"] },
      {
        id: "dly-download-media",
        title: "Download media with DLy",
        contexts: ["image", "video", "audio"],
      },
      {
        id: "dly-download-gif",
        title: "Save as GIF with DLy",
        contexts: ["video", "image"],
      },
      {
        id: "dly-download-mp3",
        title: "Extract Audio (MP3) with DLy",
        contexts: ["page", "link", "video", "audio"],
      },
    ];
    for (const item of items) {
      api.contextMenus.create(item, () => {
        void api.runtime.lastError;
      });
    }
  });
}

api?.runtime?.onInstalled?.addListener(() => {
  registerContextMenus();
});

api?.runtime?.onStartup?.addListener(() => {
  registerContextMenus();
});

api?.contextMenus?.onClicked?.addListener(async (info, tab) => {
  const pageUrl = tab?.url && isHttpUrl(tab.url) ? tab.url : undefined;
  const targetUrl = info.srcUrl || info.linkUrl || info.pageUrl || pageUrl;
  if (!targetUrl || !isHttpUrl(targetUrl)) return;

  const includeCookies = await getCookieOptInPref();
  const isInspect = info.menuItemId === "dly-inspect-page";
  const convertTo =
    info.menuItemId === "dly-download-gif"
      ? "gif"
      : info.menuItemId === "dly-download-mp3"
        ? "mp3"
        : "native";
  const mediaKind =
    info.mediaType === "video" || info.mediaType === "audio" || info.mediaType === "image"
      ? info.mediaType
      : undefined;

  const outcome = await dispatchToDly({
    action: isInspect ? "inspect" : "download",
    url: targetUrl,
    title: tab?.title,
    mediaKind,
    convertTo,
    referer: pageUrl,
    includeCookies,
  });

  if (!outcome.ok && outcome.deepLink && api?.tabs?.update && tab?.id !== undefined) {
    // Open safe dly:// fallback only if native host is unavailable and no cookies are exposed
    api.tabs.create?.({ url: outcome.deepLink, active: false });
  }
});

api?.webRequest?.onHeadersReceived?.addListener(
  (details) => {
    const ctHeader = details.responseHeaders?.find(
      (h) => h.name && h.name.toLowerCase() === "content-type",
    );
    recordDetectedStream(details.tabId, details.url, ctHeader?.value || "");
  },
  {
    urls: ["http://*/*", "https://*/*"],
    types: ["media", "xmlhttprequest", "other", "object", "image"],
  },
  ["responseHeaders"],
);

api?.webRequest?.onBeforeRequest?.addListener(
  (details) => {
    if (details.url.includes(".m3u8") || details.url.includes(".mpd")) {
      recordDetectedStream(details.tabId, details.url, "");
    }
  },
  {
    urls: ["http://*/*", "https://*/*"],
    types: ["xmlhttprequest", "other", "media"],
  },
);

api?.tabs?.onRemoved?.addListener((tabId) => {
  tabStreams.delete(tabId);
});

api?.tabs?.onUpdated?.addListener((tabId, changeInfo) => {
  if (changeInfo.url && changeInfo.status === "loading") {
    tabStreams.delete(tabId);
    updateBadge(tabId);
  }
});

api?.runtime?.onMessage?.addListener((msg, _sender, sendResponse) => {
  (async () => {
    switch (msg?.type) {
      case "PING_HOST": {
        try {
          const resp = await sendNativeMessage({ action: "ping" });
          sendResponse({ ok: true, response: resp });
        } catch (err) {
          sendResponse({
            ok: false,
            error: err instanceof Error ? err.message : String(err),
          });
        }
        break;
      }

      case "GET_TAB_STREAMS": {
        const items = tabStreams.get(msg.tabId) ?? [];
        sendResponse({ ok: true, streams: items });
        break;
      }

      case "CLEAR_TAB_STREAMS": {
        if (typeof msg.tabId === "number") {
          tabStreams.delete(msg.tabId);
          updateBadge(msg.tabId);
        }
        sendResponse({ ok: true });
        break;
      }

      case "SCAN_ACTIVE_TAB": {
        if (typeof msg.tabId !== "number") {
          sendResponse({ ok: false, error: "No active tab id" });
          break;
        }
        try {
          const injected = await executeOnTab(msg.tabId, scanActiveTabDom);
          const raw = Array.isArray(injected?.[0]?.result) ? injected[0].result : [];
          sendResponse({ ok: true, items: dedupeMediaItems(raw, 60) });
        } catch (err) {
          sendResponse({
            ok: false,
            error: err instanceof Error ? err.message : String(err),
          });
        }
        break;
      }

      case "DISPATCH_ACTION": {
        const items = Array.isArray(msg.items) ? msg.items : [msg.item];
        const results = [];
        for (const item of items) {
          if (!item || !isHttpUrl(item.url)) continue;
          const res = await dispatchToDly({
            action: msg.action === "inspect" ? "inspect" : "download",
            url: item.url,
            title: item.title,
            mediaKind: item.mediaKind,
            convertTo: msg.convertTo || "native",
            referer: msg.referer,
            includeCookies: Boolean(msg.includeCookies),
          });
          results.push(res);
        }
        const okCount = results.filter((r) => r.ok).length;
        const firstFailure = results.find((r) => !r.ok);
        sendResponse({
          ok: okCount > 0,
          okCount,
          total: results.length,
          error: firstFailure?.error,
          deepLink: firstFailure?.deepLink,
        });
        break;
      }

      default:
        sendResponse({ ok: false, error: "Unknown message type" });
    }
  })();

  return true;
});
