import { useCallback, useEffect, useMemo, useState, type DragEvent } from "react";
import { DownloadQueue } from "./components/DownloadQueue";
import {
  BrandApertureIcon,
  CloseIcon,
  GalleryIcon,
  InboxIcon,
  MoonIcon,
  QueueIcon,
  SettingsIcon,
  SunIcon,
} from "./components/Icons";
import { LibraryGallery } from "./components/LibraryGallery";
import { LightboxModal } from "./components/LightboxModal";
import { MediaPickerGrid } from "./components/MediaPickerGrid";
import { SettingsModal } from "./components/SettingsModal";
import { UrlBar, type SessionAuthOverride } from "./components/UrlBar";
import { useDownloadEvents, useInspectUrlEvents } from "./hooks/useDownloadEvents";
import {
  extractUrlsFromText,
  isActiveJobStatus,
  parseBackendError,
} from "./lib/format";
import {
  cancelJob,
  checkBinaryUpdates,
  clearFinishedJobs,
  deleteJob,
  deleteLibraryItem,
  enqueueBatch,
  getBinaryStatuses,
  getSettings,
  inspectUrl,
  isTauriRuntime,
  listBrowserIntegrations,
  listJobs,
  listLibraryItems,
  pauseJob,
  pruneMissingLibraryItems,
  refreshLibraryMissingStatus,
  retryJob,
  saveSettings,
  takePendingInspectUrls,
} from "./lib/ipc";
import type {
  AppSettings,
  BinaryStatus,
  BrowserTargetStatus,
  ConversionTarget,
  DownloadProgressEvent,
  EnqueueRequest,
  InspectResult,
  JobRow,
  LibraryItemRow,
  LibrarySortOption,
} from "./types/download";

type ActiveView = "intake" | "queue" | "library";
type ThemeMode = "dark" | "light";

interface ToastMessage {
  id: number;
  kind: "success" | "error" | "info";
  text: string;
}

const FALLBACK_SETTINGS: AppSettings = {
  downloadDir: "",
  folderOrganization: "byMediaType",
  maxConcurrent: 3,
  customYtdlpPath: null,
  customGalleryDlPath: null,
  customFfmpegPath: null,
  customDenoPath: null,
  defaultConvertGif: false,
  cookieMode: "none",
  cookieBrowser: null,
  cookieFilePath: null,
  extensionAllowCookies: true,
  autoCheckUpdates: true,
  notifyOnHeadlessComplete: true,
};

function readInitialTheme(): ThemeMode {
  if (typeof window === "undefined") return "dark";
  const stored = window.localStorage.getItem("dly.theme");
  return stored === "light" ? "light" : "dark";
}

export function App() {
  const [theme, setTheme] = useState<ThemeMode>(readInitialTheme);
  const [view, setView] = useState<ActiveView>("intake");
  const [urlInput, setUrlInput] = useState("");
  const [lastAuth, setLastAuth] = useState<SessionAuthOverride>({});

  const [settings, setSettings] = useState<AppSettings>(FALLBACK_SETTINGS);
  const [binaries, setBinaries] = useState<BinaryStatus[]>([]);
  const [browsers, setBrowsers] = useState<BrowserTargetStatus[]>([]);
  const [settingsOpen, setSettingsOpen] = useState(false);

  const [inspecting, setInspecting] = useState(false);
  const [inspectError, setInspectError] = useState<string | null>(null);
  const [inspectResult, setInspectResult] = useState<InspectResult | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [selectedFormatId, setSelectedFormatId] = useState("");
  const [convertTo, setConvertTo] = useState<ConversionTarget>("native");
  const [galleryFolder, setGalleryFolder] = useState("");
  const [queueing, setQueueing] = useState(false);

  const [jobs, setJobs] = useState<JobRow[]>([]);

  const [libraryItems, setLibraryItems] = useState<LibraryItemRow[]>([]);
  const [libraryKind, setLibraryKind] = useState("all");
  const [librarySearch, setLibrarySearch] = useState("");
  const [librarySort, setLibrarySort] = useState<LibrarySortOption>("date_desc");
  const [refreshingLibrary, setRefreshingLibrary] = useState(false);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);

  const [draggingOver, setDraggingOver] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const notify = useCallback((kind: ToastMessage["kind"], text: string) => {
    const id = Date.now() + Math.floor(Math.random() * 1000);
    setToasts((prev) => [...prev.slice(-3), { id, kind, text }]);
    window.setTimeout(
      () => {
        setToasts((prev) => prev.filter((item) => item.id !== id));
      },
      kind === "error" ? 10000 : 4400,
    );
  }, []);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("dly.theme", theme);
  }, [theme]);

  const reloadJobs = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setJobs(await listJobs());
    } catch {
      // Non-fatal in background refresh
    }
  }, []);

  const reloadLibrary = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const items = await listLibraryItems({
        kind: libraryKind,
        search: librarySearch,
        sort: librarySort,
      });
      setLibraryItems(items);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }, [libraryKind, librarySearch, librarySort, notify]);

  const reloadBinaries = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setBinaries(await getBinaryStatuses());
    } catch {
      // Non-fatal
    }
  }, []);

  const reloadBrowsers = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setBrowsers(await listBrowserIntegrations());
    } catch {
      // Non-fatal
    }
  }, []);

  const runInspect = useCallback(
    async (targetUrl: string, auth: SessionAuthOverride = {}) => {
      const cleanUrl = targetUrl.trim();
      if (!cleanUrl) return;
      setUrlInput(cleanUrl);
      setView("intake");
      setInspectError(null);
      setLastAuth(auth);

      if (!isTauriRuntime()) {
        setInspectError("Inspect requires running DLy as the Tauri desktop app.");
        return;
      }

      setInspecting(true);
      try {
        const res = await inspectUrl({
          url: cleanUrl,
          cookieFile: auth.cookieFile,
          cookiesFromBrowser: auth.cookiesFromBrowser,
        });
        setInspectResult(res);
        const preselected = res.items.filter((i) => i.isSelected).map((i) => i.id);
        setSelectedIds(
          new Set(preselected.length > 0 ? preselected : res.items.map((i) => i.id)),
        );
        setSelectedFormatId("");
        setConvertTo("native");
        setGalleryFolder(
          res.isCollection || res.items.length > 1 ? res.title || res.site : "",
        );
      } catch (err) {
        const parsed = parseBackendError(err);
        setInspectError(`${parsed.code}: ${parsed.message}`);
      } finally {
        setInspecting(false);
      }
    },
    [],
  );

  // Initial desktop bootstrap
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;

    async function init() {
      try {
        const [loadedSettings, loadedJobs, loadedBins, loadedBrowsers, pendingUrls] =
          await Promise.all([
            getSettings(),
            listJobs(),
            getBinaryStatuses(),
            listBrowserIntegrations(),
            takePendingInspectUrls(),
          ]);
        if (!active) return;
        setSettings(loadedSettings);
        setJobs(loadedJobs);
        setBinaries(loadedBins);
        setBrowsers(loadedBrowsers);

        if (loadedSettings.autoCheckUpdates) {
          checkBinaryUpdates(false)
            .then(() => {
              if (active) reloadBinaries();
            })
            .catch(() => {});
        }

        if (pendingUrls.length > 0) {
          await runInspect(pendingUrls[0]);
        }
      } catch (err) {
        if (!active) return;
        const parsed = parseBackendError(err);
        notify("error", `${parsed.code}: ${parsed.message}`);
      }
    }

    init();
    return () => {
      active = false;
    };
  }, [notify, reloadBinaries, runInspect]);

  // Debounced library query when filter/search/sort change
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const timer = window.setTimeout(() => {
      reloadLibrary();
    }, 120);
    return () => window.clearTimeout(timer);
  }, [reloadLibrary]);

  // Live backend progress updates
  const handleProgress = useCallback(
    (evt: DownloadProgressEvent) => {
      setJobs((prev) => {
        const idx = prev.findIndex((j) => j.id === evt.jobId);
        if (idx === -1) {
          reloadJobs();
          return prev;
        }
        const next = [...prev];
        const current = next[idx];
        next[idx] = {
          ...current,
          status: evt.status,
          percent: evt.percent,
          speed: evt.speed ?? current.speed,
          eta: evt.eta ?? current.eta,
          outputPath: evt.outputPath ?? current.outputPath,
          title: evt.title ?? current.title,
          bytesDownloaded: evt.bytesDownloaded ?? current.bytesDownloaded,
          bytesTotal: evt.bytesTotal ?? current.bytesTotal,
          errorCode: evt.errorCode ?? (evt.status === "completed" ? null : current.errorCode),
          errorMessage:
            evt.error ?? (evt.status === "completed" ? null : current.errorMessage),
        };
        return next;
      });

      if (evt.status === "completed") {
        reloadLibrary();
      }
    },
    [reloadJobs, reloadLibrary],
  );

  useDownloadEvents(handleProgress);
  useInspectUrlEvents((incomingUrl) => {
    runInspect(incomingUrl);
  });

  async function handleQuickSave(urls: string[], auth: SessionAuthOverride) {
    if (urls.length === 0) return;
    if (!isTauriRuntime()) {
      notify("error", "Quick Save requires the DLy desktop runtime.");
      return;
    }

    setQueueing(true);
    try {
      const requests: EnqueueRequest[] = urls.map((u) => ({
        url: u,
        cookieFile: auth.cookieFile,
        cookiesFromBrowser: auth.cookiesFromBrowser,
      }));
      const created = await enqueueBatch(requests);
      setJobs((prev) => [...created, ...prev]);
      setView("queue");
      notify(
        "success",
        created.length === 1
          ? "Queued 1 download"
          : `Queued ${created.length} downloads`,
      );
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setQueueing(false);
    }
  }

  async function handleDownloadSelected() {
    if (!inspectResult) return;
    const chosen = inspectResult.items.filter((item) => selectedIds.has(item.id));
    if (chosen.length === 0) return;
    if (!isTauriRuntime()) {
      notify("error", "Downloading requires the DLy desktop runtime.");
      return;
    }

    setQueueing(true);
    try {
      const isCollection = chosen.length > 1 || inspectResult.isCollection;
      const galleryGroupId = isCollection ? `grp-${Date.now()}` : undefined;
      const folder = isCollection
        ? galleryFolder.trim() || inspectResult.title || inspectResult.site
        : undefined;

      const hasFfmpeg = binaries.some(
        (b) => b.id === "ffmpeg" && b.source !== "missing",
      );
      const pickedFormat = selectedFormatId
        ? inspectResult.formats.find((f) => f.formatId === selectedFormatId)
        : undefined;
      const effectiveFormatId =
        selectedFormatId &&
        pickedFormat &&
        pickedFormat.hasVideo &&
        !pickedFormat.hasAudio &&
        hasFfmpeg
          ? `${selectedFormatId}+bestaudio/${selectedFormatId}`
          : selectedFormatId || undefined;

      const requests: EnqueueRequest[] = chosen.map((item) => ({
        url: item.url,
        title: item.title || inspectResult.title,
        mediaKind: item.mediaKind,
        engineTier:
          inspectResult.tier === "htmlScrape" ? "direct" : inspectResult.tier,
        formatId: effectiveFormatId,
        convertTo: convertTo === "native" ? undefined : convertTo,
        galleryFolder: folder,
        galleryGroupId,
        headers:
          Object.keys(item.headers).length > 0 ? item.headers : undefined,
        cookieFile: lastAuth.cookieFile,
        cookiesFromBrowser: lastAuth.cookiesFromBrowser,
      }));

      const created = await enqueueBatch(requests);
      setJobs((prev) => [...created, ...prev]);
      setView("queue");
      notify(
        "success",
        created.length === 1
          ? `Queued "${created[0].title || created[0].url}"`
          : `Queued ${created.length} selected items`,
      );
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setQueueing(false);
    }
  }

  async function handlePause(jobId: string) {
    try {
      await pauseJob(jobId);
      await reloadJobs();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleCancel(jobId: string) {
    try {
      await cancelJob(jobId);
      await reloadJobs();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleRetry(jobId: string) {
    try {
      await retryJob(jobId);
      await reloadJobs();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleDeleteJob(jobId: string) {
    try {
      await deleteJob(jobId);
      setJobs((prev) => prev.filter((j) => j.id !== jobId));
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleClearFinished() {
    try {
      const removed = await clearFinishedJobs();
      await reloadJobs();
      notify("info", `Cleared ${removed} finished job${removed === 1 ? "" : "s"}`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleDeleteLibraryItem(id: string, deleteFile: boolean) {
    try {
      await deleteLibraryItem(id, deleteFile);
      setLibraryItems((prev) => {
        const next = prev.filter((item) => item.id !== id);
        if (lightboxIndex !== null) {
          if (next.length === 0) {
            setLightboxIndex(null);
          } else if (lightboxIndex >= next.length) {
            setLightboxIndex(next.length - 1);
          }
        }
        return next;
      });
      notify("info", deleteFile ? "Deleted file and library entry" : "Removed from library");
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleRefreshMissing() {
    setRefreshingLibrary(true);
    try {
      await refreshLibraryMissingStatus();
      await reloadLibrary();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setRefreshingLibrary(false);
    }
  }

  async function handlePruneMissing() {
    try {
      const removed = await pruneMissingLibraryItems();
      await reloadLibrary();
      notify("info", `Removed ${removed} missing record${removed === 1 ? "" : "s"}`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleSaveSettings(next: AppSettings) {
    const saved = await saveSettings(next);
    setSettings(saved);
    await reloadBinaries();
  }

  function handleDragOver(e: DragEvent<HTMLDivElement>) {
    e.preventDefault();
    if (!draggingOver) setDraggingOver(true);
  }

  function handleDragLeave(e: DragEvent<HTMLDivElement>) {
    if (e.currentTarget === e.target) {
      setDraggingOver(false);
    }
  }

  function handleDrop(e: DragEvent<HTMLDivElement>) {
    e.preventDefault();
    setDraggingOver(false);
    const raw =
      e.dataTransfer.getData("text/uri-list") ||
      e.dataTransfer.getData("text/plain") ||
      "";
    const urls = extractUrlsFromText(raw);
    if (urls.length === 0) return;
    if (urls.length === 1) {
      runInspect(urls[0]);
    } else {
      setUrlInput(urls.join(" "));
      setView("intake");
      notify("info", `Detected ${urls.length} dropped links. Press Quick Save to queue them.`);
    }
  }

  const activeJobsCount = useMemo(
    () => jobs.filter((j) => isActiveJobStatus(j.status) || j.status === "paused").length,
    [jobs],
  );

  const attentionCount = useMemo(
    () =>
      binaries.filter(
        (b) => (b.source === "missing" && !b.satisfiesVia) || b.updateAvailable,
      ).length,
    [binaries],
  );

  return (
    <div
      className="app-shell"
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      <aside className="app-sidebar" aria-label="Primary navigation">
        <div>
          <div className="brand-row">
            <span className="brand-mark">
              <BrandApertureIcon size={17} />
            </span>
            <div>
              <div className="brand-name">DLy</div>
              <div className="brand-sub">Media Archiver</div>
            </div>
          </div>

          <nav className="nav-list">
            <button
              type="button"
              className={`nav-item ${view === "intake" ? "is-active" : ""}`}
              onClick={() => setView("intake")}
            >
              <span className="nav-item-label">
                <InboxIcon size={16} />
                <span>Inspect</span>
              </span>
              {inspectResult && (
                <span className="nav-badge is-accent">{inspectResult.items.length}</span>
              )}
            </button>

            <button
              type="button"
              className={`nav-item ${view === "queue" ? "is-active" : ""}`}
              onClick={() => setView("queue")}
            >
              <span className="nav-item-label">
                <QueueIcon size={16} />
                <span>Queue</span>
              </span>
              {jobs.length > 0 && (
                <span className={`nav-badge ${activeJobsCount > 0 ? "is-accent" : ""}`}>
                  {activeJobsCount > 0 ? activeJobsCount : jobs.length}
                </span>
              )}
            </button>

            <button
              type="button"
              className={`nav-item ${view === "library" ? "is-active" : ""}`}
              onClick={() => setView("library")}
            >
              <span className="nav-item-label">
                <GalleryIcon size={16} />
                <span>Library</span>
              </span>
              {libraryItems.length > 0 && (
                <span className="nav-badge">{libraryItems.length}</span>
              )}
            </button>
          </nav>
        </div>

        <div className="sidebar-footer">
          <div className="sidebar-action-row">
            <button
              type="button"
              className="btn"
              onClick={() => setSettingsOpen(true)}
              style={{ justifyContent: "space-between" }}
            >
              <span className="nav-item-label">
                <SettingsIcon size={15} />
                <span>Settings</span>
              </span>
              {attentionCount > 0 && (
                <span className="nav-badge is-accent">{attentionCount}</span>
              )}
            </button>

            <button
              type="button"
              className="icon-btn"
              title={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
              aria-label={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
              onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
            >
              {theme === "dark" ? <SunIcon size={15} /> : <MoonIcon size={15} />}
            </button>
          </div>
        </div>
      </aside>

      <main className="app-main">
        <UrlBar
          url={urlInput}
          onUrlChange={setUrlInput}
          onInspect={(u, auth) => runInspect(u, auth)}
          onQuickSave={handleQuickSave}
          inspecting={inspecting}
          saving={queueing}
          defaultCookiesFromBrowser={
            settings.cookieMode === "browser"
              ? settings.cookieBrowser ?? undefined
              : undefined
          }
          defaultCookieFile={
            settings.cookieMode === "file"
              ? settings.cookieFilePath ?? undefined
              : undefined
          }
        />

        <div className="main-scroll">
          {view === "intake" && (
            <>
              {inspectError && (
                <div className="error-banner" role="alert">
                  <span>{inspectError}</span>
                  <button
                    type="button"
                    className="btn btn-sm btn-ghost"
                    onClick={() => setInspectError(null)}
                  >
                    Dismiss
                  </button>
                </div>
              )}

              {inspectResult ? (
                <MediaPickerGrid
                  result={inspectResult}
                  selectedIds={selectedIds}
                  onToggleItem={(id) =>
                    setSelectedIds((prev) => {
                      const next = new Set(prev);
                      if (next.has(id)) next.delete(id);
                      else next.add(id);
                      return next;
                    })
                  }
                  onSelectVisible={(ids) =>
                    setSelectedIds((prev) => {
                      const next = new Set(prev);
                      ids.forEach((id) => next.add(id));
                      return next;
                    })
                  }
                  onDeselectVisible={(ids) =>
                    setSelectedIds((prev) => {
                      const next = new Set(prev);
                      ids.forEach((id) => next.delete(id));
                      return next;
                    })
                  }
                  selectedFormatId={selectedFormatId}
                  onFormatChange={setSelectedFormatId}
                  convertTo={convertTo}
                  onConvertToChange={setConvertTo}
                  galleryFolder={galleryFolder}
                  onGalleryFolderChange={setGalleryFolder}
                  onDownloadSelected={handleDownloadSelected}
                  downloading={queueing}
                />
              ) : (
                <div className="empty-state">
                  <span className="empty-icon">
                    <InboxIcon size={22} />
                  </span>
                  <h2 className="empty-title">Inspect any public media link or webpage</h2>
                  <p className="empty-desc">
                    Paste a URL or drag links into this window to preview streams, galleries,
                    and images before downloading, or use Quick Save for instant native capture.
                  </p>
                </div>
              )}
            </>
          )}

          {view === "queue" && (
            <DownloadQueue
              jobs={jobs}
              onPause={handlePause}
              onCancel={handleCancel}
              onRetry={handleRetry}
              onDelete={handleDeleteJob}
              onClearFinished={handleClearFinished}
            />
          )}

          {view === "library" && (
            <LibraryGallery
              items={libraryItems}
              kindFilter={libraryKind}
              onKindFilterChange={setLibraryKind}
              search={librarySearch}
              onSearchChange={setLibrarySearch}
              sort={librarySort}
              onSortChange={setLibrarySort}
              onOpenLightbox={(idx) => setLightboxIndex(idx)}
              onDeleteItem={handleDeleteLibraryItem}
              onRefreshMissing={handleRefreshMissing}
              onPruneMissing={handlePruneMissing}
              refreshing={refreshingLibrary}
            />
          )}
        </div>
      </main>

      {lightboxIndex !== null && (
        <LightboxModal
          items={libraryItems}
          activeIndex={lightboxIndex}
          onClose={() => setLightboxIndex(null)}
          onNavigate={setLightboxIndex}
          onDeleteItem={handleDeleteLibraryItem}
          onCopyUrl={(sourceUrl) => {
            navigator.clipboard
              ?.writeText(sourceUrl)
              .then(() => notify("info", "Copied source URL"))
              .catch(() => notify("error", "Clipboard write denied"));
          }}
        />
      )}

      <SettingsModal
        open={settingsOpen}
        settings={settings}
        binaries={binaries}
        browsers={browsers}
        onClose={() => setSettingsOpen(false)}
        onSaveSettings={handleSaveSettings}
        onRefreshBinaries={reloadBinaries}
        onRefreshBrowsers={reloadBrowsers}
        onNotify={notify}
      />

      {draggingOver && (
        <div className="drop-overlay" aria-hidden="true">
          <strong>Drop link to inspect or queue</strong>
          <span>Supports videos, images, GIFs, galleries, and webpages</span>
        </div>
      )}

      {toasts.length > 0 && (
        <div className="toast-stack" role="status" aria-live="polite">
          {toasts.map((toast) => (
            <div key={toast.id} className={`toast-item is-${toast.kind}`}>
              <span>{toast.text}</span>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                aria-label="Dismiss notification"
                onClick={() =>
                  setToasts((prev) => prev.filter((item) => item.id !== toast.id))
                }
              >
                <CloseIcon size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
