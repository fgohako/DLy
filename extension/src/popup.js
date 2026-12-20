import {
  EXTENSION_PRESETS,
  buildDeepLinkUrl,
  isHttpUrl,
  originPatternForUrl,
} from "./shared.js";

const api = globalThis.browser ?? globalThis.chrome;

const hostStatusEl = document.getElementById("hostStatus");
const themeToggleEl = document.getElementById("themeToggle");
const setupBannerEl = document.getElementById("setupBanner");
const setupHintEl = document.getElementById("setupHint");
const copyExtIdBtn = document.getElementById("copyExtIdBtn");
const fallbackDeepLinkBtn = document.getElementById("fallbackDeepLinkBtn");

const tabTitleEl = document.getElementById("tabTitle");
const tabHostEl = document.getElementById("tabHost");
const quickSaveBtn = document.getElementById("quickSaveBtn");
const inspectBtn = document.getElementById("inspectBtn");
const saveGifBtn = document.getElementById("saveGifBtn");
const presetSelectEl = document.getElementById("presetSelect");
const cookieToggleEl = document.getElementById("cookieToggle");

const streamsTabBtn = document.getElementById("streamsTabBtn");
const scanTabBtn = document.getElementById("scanTabBtn");
const streamsCountEl = document.getElementById("streamsCount");
const scanCountEl = document.getElementById("scanCount");

const streamsPanelEl = document.getElementById("streamsPanel");
const scanPanelEl = document.getElementById("scanPanel");
const streamsListEl = document.getElementById("streamsList");
const scanListEl = document.getElementById("scanList");
const scanFooterEl = document.getElementById("scanFooter");

const clearStreamsBtn = document.getElementById("clearStreamsBtn");
const scanPageBtn = document.getElementById("scanPageBtn");
const selectAllBtn = document.getElementById("selectAllBtn");
const clearSelectBtn = document.getElementById("clearSelectBtn");
const downloadSelectedBtn = document.getElementById("downloadSelectedBtn");
const feedbackBarEl = document.getElementById("feedbackBar");

let activeTab = null;
let detectedStreams = [];
let scannedItems = [];
const selectedUrls = new Set();

function applyTheme(theme) {
  document.documentElement.setAttribute("data-theme", theme);
  try {
    window.localStorage.setItem("dly.popup.theme", theme);
  } catch {
    // Ignore storage restriction
  }
}

function setFeedback(text) {
  if (feedbackBarEl) feedbackBarEl.textContent = text;
}

function sendBgMessage(msg) {
  return new Promise((resolve) => {
    if (!api?.runtime?.sendMessage) {
      resolve({ ok: false, error: "Preview mode (outside browser extension runtime)" });
      return;
    }
    try {
      const maybePromise = api.runtime.sendMessage(msg, (resp) => {
        const err = api.runtime.lastError;
        if (err) {
          resolve({ ok: false, error: err.message });
          return;
        }
        resolve(resp || { ok: false });
      });
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise.then(resolve, (e) =>
          resolve({ ok: false, error: String(e) }),
        );
      }
    } catch (err) {
      resolve({ ok: false, error: String(err) });
    }
  });
}

function queryActiveTab() {
  return new Promise((resolve) => {
    if (!api?.tabs?.query) {
      resolve(null);
      return;
    }
    try {
      const maybePromise = api.tabs.query(
        { active: true, currentWindow: true },
        (tabs) => resolve(Array.isArray(tabs) ? tabs[0] ?? null : null),
      );
      if (maybePromise && typeof maybePromise.then === "function") {
        maybePromise
          .then((tabs) => resolve(Array.isArray(tabs) ? tabs[0] ?? null : null))
          .catch(() => resolve(null));
      }
    } catch {
      resolve(null);
    }
  });
}

function setActiveSubTab(which) {
  const showStreams = which === "streams";
  streamsTabBtn.classList.toggle("is-active", showStreams);
  scanTabBtn.classList.toggle("is-active", !showStreams);
  streamsTabBtn.setAttribute("aria-selected", String(showStreams));
  scanTabBtn.setAttribute("aria-selected", String(!showStreams));
  streamsPanelEl.hidden = !showStreams;
  scanPanelEl.hidden = showStreams;
}

function renderStreams() {
  streamsCountEl.textContent = `(${detectedStreams.length})`;
  streamsListEl.replaceChildren();

  if (detectedStreams.length === 0) {
    const empty = document.createElement("div");
    empty.className = "media-empty";
    empty.textContent = "No active stream or media requests detected on this tab yet.";
    streamsListEl.appendChild(empty);
    return;
  }

  for (const stream of detectedStreams) {
    const row = document.createElement("div");
    row.className = "media-row";

    const left = document.createElement("div");
    left.className = "media-row-left";

    const text = document.createElement("div");
    text.className = "media-row-text";

    const title = document.createElement("span");
    title.className = "media-row-title";
    title.textContent = stream.title || stream.url;
    title.title = stream.url;

    const meta = document.createElement("span");
    meta.className = "media-row-meta";
    meta.textContent = stream.label || stream.mediaKind || "media";

    text.append(title, meta);
    left.appendChild(text);

    const actions = document.createElement("div");
    actions.className = "inline-controls";

    const inspectOneBtn = document.createElement("button");
    inspectOneBtn.type = "button";
    inspectOneBtn.className = "btn btn-sm";
    inspectOneBtn.textContent = "Inspect";
    inspectOneBtn.addEventListener("click", () => {
      void dispatchItems("inspect", [stream], "native");
    });

    const saveOneBtn = document.createElement("button");
    saveOneBtn.type = "button";
    saveOneBtn.className = "btn btn-sm btn-primary";
    saveOneBtn.textContent = "Save";
    saveOneBtn.addEventListener("click", () => {
      void dispatchItems("download", [stream], "native");
    });

    actions.append(inspectOneBtn, saveOneBtn);
    row.append(left, actions);
    streamsListEl.appendChild(row);
  }
}

function renderScannedItems() {
  scanCountEl.textContent = `(${scannedItems.length})`;
  scanListEl.replaceChildren();
  scanFooterEl.hidden = scannedItems.length === 0;
  downloadSelectedBtn.textContent = `Download Selected (${selectedUrls.size})`;
  downloadSelectedBtn.disabled = selectedUrls.size === 0;

  if (scannedItems.length === 0) {
    const empty = document.createElement("div");
    empty.className = "media-empty";
    empty.textContent = "Click Scan Page Media to extract videos, images, and GIFs from this tab.";
    scanListEl.appendChild(empty);
    return;
  }

  for (const item of scannedItems) {
    const row = document.createElement("label");
    row.className = "media-row";

    const left = document.createElement("div");
    left.className = "media-row-left";

    const check = document.createElement("input");
    check.type = "checkbox";
    check.checked = selectedUrls.has(item.url);
    check.addEventListener("change", () => {
      if (check.checked) selectedUrls.add(item.url);
      else selectedUrls.delete(item.url);
      downloadSelectedBtn.textContent = `Download Selected (${selectedUrls.size})`;
      downloadSelectedBtn.disabled = selectedUrls.size === 0;
    });

    const text = document.createElement("div");
    text.className = "media-row-text";

    const title = document.createElement("span");
    title.className = "media-row-title";
    title.textContent = item.title || item.url;
    title.title = item.url;

    const meta = document.createElement("span");
    meta.className = "media-row-meta";
    meta.textContent = `${item.mediaKind || "media"} · ${item.url}`;

    text.append(title, meta);
    left.append(check, text);
    row.appendChild(left);
    scanListEl.appendChild(row);
  }
}

async function dispatchItems(action, items, convertTo) {
  setFeedback("Sending to DLy...");
  const resp = await sendBgMessage({
    type: "DISPATCH_ACTION",
    action,
    items,
    convertTo,
    referer: activeTab?.url,
    includeCookies: cookieToggleEl.checked,
  });

  if (resp?.ok) {
    const modeLabel =
      action === "inspect" ? "Opened inspect picker in DLy" : `Queued ${resp.okCount} download(s)`;
    setFeedback(modeLabel);
  } else {
    setFeedback(resp?.error || "Failed to reach DLy native host");
    if (setupBannerEl) setupBannerEl.hidden = false;
  }
}

function handleTabAction(action, convertTo = "native") {
  if (!activeTab?.url || !isHttpUrl(activeTab.url)) {
    setFeedback("Open an http(s) webpage first.");
    return;
  }
  void dispatchItems(
    action,
    [{ url: activeTab.url, title: activeTab.title || activeTab.url }],
    convertTo,
  );
}

themeToggleEl.addEventListener("click", () => {
  const current = document.documentElement.getAttribute("data-theme") || "dark";
  applyTheme(current === "dark" ? "light" : "dark");
});

streamsTabBtn.addEventListener("click", () => setActiveSubTab("streams"));
scanTabBtn.addEventListener("click", () => setActiveSubTab("scan"));

quickSaveBtn.addEventListener("click", () => {
  const chosenId = presetSelectEl?.value || "best_video";
  const preset = EXTENSION_PRESETS.find((p) => p.id === chosenId) ?? EXTENSION_PRESETS[0];
  handleTabAction(preset.action, preset.convertTo);
});
inspectBtn.addEventListener("click", () => handleTabAction("inspect", "native"));
saveGifBtn.addEventListener("click", () => handleTabAction("download", "gif"));

presetSelectEl?.addEventListener("change", () => {
  const val = presetSelectEl.value;
  api?.storage?.local?.set({ defaultPreset: val });
  const preset = EXTENSION_PRESETS.find((p) => p.id === val);
  if (preset) setFeedback(`Preset: ${preset.label}`);
});

cookieToggleEl.addEventListener("change", () => {
  const checked = cookieToggleEl.checked;
  if (!checked) {
    api?.storage?.local?.set({ includeCookies: false });
    setFeedback("Session cookies disabled");
    return;
  }

  const originPattern = originPatternForUrl(activeTab?.url || "");
  if (!originPattern || !api?.permissions?.request) {
    api?.storage?.local?.set({ includeCookies: true });
    return;
  }

  // Must run directly inside user gesture handler for Chrome & Firefox permission prompt.
  try {
    const req = api.permissions.request(
      { permissions: ["cookies"], origins: [originPattern] },
      (granted) => {
        if (granted) {
          api?.storage?.local?.set({ includeCookies: true });
          setFeedback(`Cookies enabled for ${originPattern}`);
        } else {
          cookieToggleEl.checked = false;
          api?.storage?.local?.set({ includeCookies: false });
          setFeedback("Cookie permission denied");
        }
      },
    );
    if (req && typeof req.then === "function") {
      req.then((granted) => {
        if (granted) {
          api?.storage?.local?.set({ includeCookies: true });
          setFeedback(`Cookies enabled for ${originPattern}`);
        } else {
          cookieToggleEl.checked = false;
          api?.storage?.local?.set({ includeCookies: false });
          setFeedback("Cookie permission denied");
        }
      });
    }
  } catch {
    cookieToggleEl.checked = false;
  }
});

clearStreamsBtn.addEventListener("click", async () => {
  if (activeTab?.id !== undefined) {
    await sendBgMessage({ type: "CLEAR_TAB_STREAMS", tabId: activeTab.id });
  }
  detectedStreams = [];
  renderStreams();
  setFeedback("Cleared detected streams");
});

scanPageBtn.addEventListener("click", async () => {
  if (activeTab?.id === undefined) {
    setFeedback("Active tab unavailable");
    return;
  }
  scanPageBtn.disabled = true;
  setFeedback("Scanning active tab...");
  const resp = await sendBgMessage({ type: "SCAN_ACTIVE_TAB", tabId: activeTab.id });
  scanPageBtn.disabled = false;

  if (resp?.ok) {
    scannedItems = Array.isArray(resp.items) ? resp.items : [];
    selectedUrls.clear();
    for (const item of scannedItems) selectedUrls.add(item.url);
    renderScannedItems();
    setFeedback(`Found ${scannedItems.length} media item(s)`);
  } else {
    setFeedback(resp?.error || "Scan failed on this page");
  }
});

selectAllBtn.addEventListener("click", () => {
  selectedUrls.clear();
  for (const item of scannedItems) selectedUrls.add(item.url);
  renderScannedItems();
});

clearSelectBtn.addEventListener("click", () => {
  selectedUrls.clear();
  renderScannedItems();
});

downloadSelectedBtn.addEventListener("click", () => {
  const chosen = scannedItems.filter((item) => selectedUrls.has(item.url));
  if (chosen.length === 0) return;
  void dispatchItems("download", chosen, "native");
});

copyExtIdBtn?.addEventListener("click", () => {
  const id = api?.runtime?.id;
  if (!id) return;
  navigator.clipboard
    ?.writeText(id)
    .then(() => setFeedback(`Copied ID: ${id}`))
    .catch(() => setFeedback("Clipboard denied"));
});

fallbackDeepLinkBtn?.addEventListener("click", () => {
  if (!activeTab?.url || !isHttpUrl(activeTab.url)) return;
  const link = buildDeepLinkUrl({
    action: "inspect",
    url: activeTab.url,
    title: activeTab.title || undefined,
  });
  if (api?.tabs?.create) {
    api.tabs.create({ url: link, active: false });
  } else {
    window.open(link, "_blank");
  }
});

async function bootstrap() {
  try {
    const savedTheme = window.localStorage.getItem("dly.popup.theme");
    if (savedTheme === "light" || savedTheme === "dark") applyTheme(savedTheme);
  } catch {
    // Ignore
  }

  renderStreams();
  renderScannedItems();

  api?.storage?.local?.get(["includeCookies", "defaultPreset"], (stored) => {
    cookieToggleEl.checked = Boolean(stored?.includeCookies);
    if (presetSelectEl && stored?.defaultPreset) {
      presetSelectEl.value = String(stored.defaultPreset);
    }
  });

  activeTab = await queryActiveTab();
  if (activeTab?.url) {
    tabTitleEl.textContent = activeTab.title || "Current page";
    try {
      tabHostEl.textContent = new URL(activeTab.url).hostname;
    } catch {
      tabHostEl.textContent = "tab";
    }
  } else {
    tabTitleEl.textContent = "Preview / non-web tab";
    tabHostEl.textContent = "local";
  }

  const ping = await sendBgMessage({ type: "PING_HOST" });
  if (ping?.ok) {
    hostStatusEl.textContent = "DLy Ready";
    hostStatusEl.classList.add("is-ok");
    setupBannerEl.hidden = true;
  } else {
    hostStatusEl.textContent = "Unpaired";
    hostStatusEl.classList.add("is-err");
    if (api?.runtime?.id) {
      setupBannerEl.hidden = false;
      setupHintEl.textContent = `Extension ID: ${api.runtime.id}. Paste into DLy Settings -> Browser Companion if Chromium native messaging is unpaired.`;
    }
  }

  if (activeTab?.id !== undefined) {
    const streamsResp = await sendBgMessage({
      type: "GET_TAB_STREAMS",
      tabId: activeTab.id,
    });
    if (streamsResp?.ok && Array.isArray(streamsResp.streams)) {
      detectedStreams = streamsResp.streams;
      renderStreams();
    }
  }
}

void bootstrap();
