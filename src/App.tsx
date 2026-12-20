import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
} from "react";
import { AnimatePresence, MotionConfig, motion, useReducedMotion } from "motion/react";
import { CommandPalette } from "./components/CommandPalette";
import { DependencyBanner } from "./components/DependencyBanner";
import { DownloadQueue } from "./components/DownloadQueue";
import {
  BrandApertureIcon,
  CloseIcon,
  CommandIcon,
  GalleryIcon,
  InboxIcon,
  KeyIcon,
  MoonIcon,
  QueueIcon,
  SettingsIcon,
  SunIcon,
} from "./components/Icons";
import { LibraryGallery } from "./components/LibraryGallery";
import { LightboxModal } from "./components/LightboxModal";
import { MediaPickerGrid } from "./components/MediaPickerGrid";
import { SettingsModal, type SettingsTab } from "./components/SettingsModal";
import { UrlBar, type SessionAuthOverride } from "./components/UrlBar";
import {
  useBinaryProgressEvents,
  useClipboardUrlDetector,
  useDownloadEvents,
  useInspectUrlEvents,
  useJobLogEvents,
} from "./hooks/useDownloadEvents";
import {
  extractUrlsFromText,
  isActiveJobStatus,
  parseBackendError,
} from "./lib/format";
import {
  bootstrapMissingBinaries,
  bulkDeleteLibraryItems,
  bulkTagLibraryItems,
  cancelJob,
  captureVideoFrame,
  checkBinaryUpdates,
  clearFinishedJobs,
  createCollection,
  deleteJob,
  deleteLibraryItem,
  enqueueBatch,
  exportLibraryManifest,
  getBinaryStatuses,
  getSettings,
  getStorageBreakdown,
  inspectUrl,
  installOrUpdateBinary,
  isTauriRuntime,
  listBrowserIntegrations,
  listCollections,
  listJobs,
  listLibraryItems,
  moveJobToTop,
  pauseAllJobs,
  pauseJob,
  pruneMissingLibraryItems,
  refreshLibraryMissingStatus,
  resumeAllJobs,
  retryAllFailed,
  retryJob,
  saveSettings,
  setLibraryItemCollection,
  setLibraryItemTags,
  takePendingInspectUrls,
  toggleLibraryFavorite,
} from "./lib/ipc";
import {
  getViewVariants,
  resolveTransition,
  springSnappy,
  tactileTap,
} from "./lib/motion";
import {
  findLocalDuplicate,
  isAuthErrorCodeOrMessage,
  parseSpeedToBps,
} from "./lib/templates";
import type {
  AppSettings,
  BinaryProgressEvent,
  BinaryStatus,
  BrowserTargetStatus,
  CollectionRow,
  ConversionTarget,
  DownloadProgressEvent,
  EnqueueRequest,
  InspectResult,
  JobRow,
  LibraryItemRow,
  LibrarySortOption,
  MasteringOptions,
  StorageBreakdown,
} from "./types/download";

type ActiveView = "intake" | "queue" | "library";
type ThemeMode = "dark" | "light";

const VIEW_ORDER: ActiveView[] = ["intake", "queue", "library"];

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
  speedLimitKbps: null,
  directConnections: 4,
  filenameTemplate: "{title} [{id}]",
  domainRulesJson: "[]",
  clipboardMonitor: true,
  defaultEmbedMetadata: true,
  defaultEmbedThumbnail: true,
  defaultSponsorblock: null,
};

function readInitialTheme(): ThemeMode {
  if (typeof window === "undefined") return "dark";
  const stored = window.localStorage.getItem("dly.theme");
  return stored === "light" ? "light" : "dark";
}

function isPreviewMode(): boolean {
  if (typeof window === "undefined" || isTauriRuntime()) return false;
  return new URLSearchParams(window.location.search).get("preview") === "1";
}

function makePreviewData() {
  const thumb = (label: string, bg: string) =>
    `data:image/svg+xml;utf8,${encodeURIComponent(
      `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360"><rect width="640" height="360" fill="${bg}"/><text x="50%" y="50%" dominant-baseline="middle" text-anchor="middle" fill="#f2f2f0" font-family="system-ui,sans-serif" font-size="28" font-weight="600">${label}</text></svg>`,
    )}`;

  const previewInspect: InspectResult = {
    sourceUrl: "https://example.com/watch?v=dly-demo",
    site: "youtube.com",
    title: "Architecture Walkthrough — 4K HDR Studio Edit",
    tier: "ytDlp",
    isCollection: false,
    uploader: "Studio Lab",
    durationSecs: 615,
    isPlaylistUrl: true,
    chapters: [
      { title: "Intro", startTime: 0, endTime: 75 },
      { title: "Pipeline", startTime: 75, endTime: 290 },
      { title: "Mastering", startTime: 290, endTime: 615 },
    ],
    subtitles: [
      { lang: "en", name: "English", isAuto: false },
      { lang: "ar", name: "Arabic", isAuto: false },
      { lang: "ja", name: "Japanese", isAuto: true },
    ],
    formats: [
      {
        formatId: "313",
        ext: "webm",
        resolution: "2160p",
        fps: 60,
        hasVideo: true,
        hasAudio: false,
        label: "2160p WEBM 60fps (no audio)",
      },
      {
        formatId: "22",
        ext: "mp4",
        resolution: "1080p",
        fps: 30,
        hasVideo: true,
        hasAudio: true,
        label: "1080p MP4",
      },
    ],
    items: [
      {
        id: "demo-1",
        index: 0,
        title: "Architecture Walkthrough — 4K HDR Studio Edit",
        url: "https://example.com/watch?v=dly-demo",
        thumbnail: thumb("4K MASTER · 10:15", "#1f2937"),
        mediaKind: "video",
        ext: "mp4",
        width: 3840,
        height: 2160,
        durationSecs: 615,
        filesizeApprox: 248_000_000,
        isSelected: true,
        formats: [],
        headers: {},
      },
    ],
    warnings: [],
  };

  const previewJobs: JobRow[] = [
    {
      id: "pj-1",
      url: "https://example.com/watch?v=demo1",
      title: "Multi-Segment Documentary (4K)",
      site: "youtube.com",
      mediaKind: "video",
      engineTier: "yt-dlp",
      outputDir: "/Downloads/DLy/Videos",
      status: "downloading",
      percent: 64.2,
      speed: "14.8 MiB/s",
      eta: "00:18",
      bytesDownloaded: 184_000_000,
      bytesTotal: 286_000_000,
      createdAt: "2026-12-20T09:00:00Z",
      updatedAt: "2026-12-20T09:02:00Z",
      priority: 10,
    },
    {
      id: "pj-2",
      url: "https://example.com/track.flac",
      title: "Ambient Session Master",
      site: "bandcamp.com",
      mediaKind: "audio",
      engineTier: "direct",
      convertTo: "flac",
      outputDir: "/Downloads/DLy/Audio",
      status: "completed",
      percent: 100,
      bytesDownloaded: 42_000_000,
      bytesTotal: 42_000_000,
      outputPath: "/Downloads/DLy/Audio/Ambient Session Master.flac",
      createdAt: "2026-12-20T08:50:00Z",
      updatedAt: "2026-12-20T08:51:00Z",
      priority: 0,
    },
  ];

  const previewLibrary: LibraryItemRow[] = [
    {
      id: "pl-1",
      title: "Architecture Walkthrough",
      sourceUrl: "https://example.com/watch?v=dly-demo",
      site: "youtube.com",
      mediaKind: "video",
      filePath: "/Downloads/DLy/Videos/demo.mp4",
      fileExt: "mp4",
      fileSize: 248_000_000,
      width: 3840,
      height: 2160,
      durationSecs: 615,
      thumbnailPath: thumb("VIDEO · 4K", "#1e293b"),
      fileMissing: false,
      createdAt: "2026-12-20T08:40:00Z",
      isFavorite: true,
      tags: ["studio", "4k"],
      collectionId: "c-1",
    },
    {
      id: "pl-2",
      title: "Ambient Session Master",
      sourceUrl: "https://example.com/track.flac",
      site: "bandcamp.com",
      mediaKind: "audio",
      filePath: "/Downloads/DLy/Audio/ambient.flac",
      fileExt: "flac",
      fileSize: 42_000_000,
      durationSecs: 248,
      fileMissing: false,
      createdAt: "2026-12-20T08:20:00Z",
      isFavorite: false,
      tags: ["audio", "flac"],
      collectionId: "c-1",
    },
    {
      id: "pl-3",
      title: "Contact Sheet Poster",
      sourceUrl: "https://example.com/poster.png",
      site: "artstation.com",
      mediaKind: "image",
      filePath: "/Downloads/DLy/Images/poster.png",
      fileExt: "png",
      fileSize: 8_400_000,
      width: 2560,
      height: 1440,
      thumbnailPath: thumb("POSTER · PNG", "#3b2314"),
      fileMissing: false,
      createdAt: "2026-12-20T08:10:00Z",
      isFavorite: true,
      tags: ["design"],
      collectionId: null,
    },
  ];

  const previewCollections: CollectionRow[] = [
    { id: "c-1", name: "Reference Vault", color: "#e85d04", itemCount: 2, createdAt: "2026-12-20T00:00:00Z" },
  ];

  const previewStorage: StorageBreakdown = {
    totalBytes: 298_400_000,
    totalCount: 3,
    videoBytes: 248_000_000,
    videoCount: 1,
    audioBytes: 42_000_000,
    audioCount: 1,
    imageBytes: 8_400_000,
    imageCount: 1,
    gifBytes: 0,
    gifCount: 0,
  };

  const previewBins: BinaryStatus[] = [
    {
      tool: "ytDlp",
      id: "yt-dlp",
      source: "managed",
      version: "2026.12.14",
      updateAvailable: false,
      requiredFor: "Video, audio & streams",
    },
    {
      tool: "ffmpeg",
      id: "ffmpeg",
      source: "managed",
      version: "ffmpeg 7.1",
      updateAvailable: false,
      requiredFor: "Muxing & mastering",
    },
    {
      tool: "galleryDl",
      id: "gallery-dl",
      source: "managed",
      version: "1.28.4",
      updateAvailable: false,
      requiredFor: "Image galleries",
    },
    {
      tool: "deno",
      id: "deno",
      source: "managed",
      version: "deno 2.1.4",
      updateAvailable: false,
      requiredFor: "JS extraction runtime",
    },
  ];

  const previewSpeeds: Record<string, number[]> = {
    "pj-1": [3e6, 5.2e6, 7.8e6, 9.1e6, 11.4e6, 13.0e6, 12.6e6, 14.8e6],
  };

  const previewLogs: Record<string, string[]> = {
    "pj-1": [
      "[dly] resolved yt-dlp (managed) + deno JS runtime",
      "[youtube] Extracting URL: https://example.com/watch?v=demo1",
      "[download] 64.2% of 286.00MiB at 14.80MiB/s ETA 00:18",
    ],
  };

  return {
    previewInspect,
    previewJobs,
    previewLibrary,
    previewCollections,
    previewStorage,
    previewBins,
    previewSpeeds,
    previewLogs,
  };
}

export function App() {
  const reduced = useReducedMotion();
  const preview = useMemo(() => (isPreviewMode() ? makePreviewData() : null), []);

  const [theme, setTheme] = useState<ThemeMode>(readInitialTheme);
  const [view, setView] = useState<ActiveView>("intake");
  const prevViewRef = useRef<ActiveView>("intake");
  const viewDirection =
    VIEW_ORDER.indexOf(view) >= VIEW_ORDER.indexOf(prevViewRef.current) ? 1 : -1;

  const [urlInput, setUrlInput] = useState("");
  const [lastAuth, setLastAuth] = useState<SessionAuthOverride>({});
  const [clipboardUrl, setClipboardUrl] = useState<string | null>(null);

  const [settings, setSettings] = useState<AppSettings>(FALLBACK_SETTINGS);
  const [binaries, setBinaries] = useState<BinaryStatus[]>(preview?.previewBins ?? []);
  const [binaryProgress, setBinaryProgress] = useState<Record<string, BinaryProgressEvent>>({});
  const [bootstrapDismissed, setBootstrapDismissed] = useState(false);
  const [browsers, setBrowsers] = useState<BrowserTargetStatus[]>([]);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [paletteOpen, setPaletteOpen] = useState(false);

  const [inspecting, setInspecting] = useState(false);
  const [inspectError, setInspectError] = useState<string | null>(null);
  const [inspectErrorCode, setInspectErrorCode] = useState<string | null>(null);
  const [inspectResult, setInspectResult] = useState<InspectResult | null>(
    preview?.previewInspect ?? null,
  );
  const [selectedIds, setSelectedIds] = useState<Set<string>>(
    new Set(preview ? preview.previewInspect.items.map((i) => i.id) : []),
  );
  const [selectedFormatId, setSelectedFormatId] = useState("");
  const [convertTo, setConvertTo] = useState<ConversionTarget>("native");
  const [galleryFolder, setGalleryFolder] = useState("");
  const [mastering, setMastering] = useState<MasteringOptions>({
    embedMetadata: true,
    embedThumbnail: true,
  });
  const [queueing, setQueueing] = useState(false);

  const [jobs, setJobs] = useState<JobRow[]>(preview?.previewJobs ?? []);
  const [speedHistory, setSpeedHistory] = useState<Record<string, number[]>>(
    preview?.previewSpeeds ?? {},
  );
  const [liveLogs, setLiveLogs] = useState<Record<string, string[]>>(
    preview?.previewLogs ?? {},
  );

  const [libraryItems, setLibraryItems] = useState<LibraryItemRow[]>(
    preview?.previewLibrary ?? [],
  );
  const [collections, setCollections] = useState<CollectionRow[]>(
    preview?.previewCollections ?? [],
  );
  const [storage, setStorage] = useState<StorageBreakdown | null>(
    preview?.previewStorage ?? null,
  );
  const [libraryKind, setLibraryKind] = useState("all");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [activeTag, setActiveTag] = useState("");
  const [activeCollectionId, setActiveCollectionId] = useState("all");
  const [librarySearch, setLibrarySearch] = useState("");
  const [librarySort, setLibrarySort] = useState<LibrarySortOption>("date_desc");
  const [refreshingLibrary, setRefreshingLibrary] = useState(false);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);

  const [draggingOver, setDraggingOver] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const navigateView = useCallback((next: ActiveView) => {
    prevViewRef.current = view;
    setView(next);
  }, [view]);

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

  // Global Ctrl+K / Cmd+K shortcut for Command Palette
  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((prev) => !prev);
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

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
      const [items, colls, stats] = await Promise.all([
        listLibraryItems({
          kind: libraryKind,
          search: librarySearch,
          sort: librarySort,
          favoritesOnly,
          tag: activeTag || undefined,
          collectionId: activeCollectionId,
        }),
        listCollections(),
        getStorageBreakdown(),
      ]);
      setLibraryItems(items);
      setCollections(colls);
      setStorage(stats);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }, [libraryKind, librarySearch, librarySort, favoritesOnly, activeTag, activeCollectionId, notify]);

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
    async (
      targetUrl: string,
      auth: SessionAuthOverride = {},
      singleVideoOnly?: boolean,
    ) => {
      const cleanUrl = targetUrl.trim();
      if (!cleanUrl) return;
      setUrlInput(cleanUrl);
      navigateView("intake");
      setInspectError(null);
      setInspectErrorCode(null);
      setLastAuth(auth);

      if (!isTauriRuntime()) {
        setInspectError("Inspect requires running DLy as the Tauri desktop app.");
        setInspectErrorCode("DESKTOP_ONLY");
        return;
      }

      setInspecting(true);
      try {
        const res = await inspectUrl({
          url: cleanUrl,
          cookieFile: auth.cookieFile,
          cookiesFromBrowser: auth.cookiesFromBrowser,
          singleVideoOnly,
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
        setInspectErrorCode(parsed.code);
        setInspectError(`${parsed.code}: ${parsed.message}`);
      } finally {
        setInspecting(false);
      }
    },
    [navigateView],
  );

  // Initial desktop bootstrap + auto-install missing binaries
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
        setMastering({
          embedMetadata: loadedSettings.defaultEmbedMetadata,
          embedThumbnail: loadedSettings.defaultEmbedThumbnail,
          sponsorblockRemove: loadedSettings.defaultSponsorblock ?? undefined,
        });
        setJobs(loadedJobs);
        setBinaries(loadedBins);
        setBrowsers(loadedBrowsers);

        if (loadedBins.some((b) => b.source === "missing" && !b.satisfiesVia)) {
          bootstrapMissingBinaries()
            .then((report) => {
              if (!active) return;
              setBinaries(report.statuses);
            })
            .catch(() => {});
        } else if (loadedSettings.autoCheckUpdates) {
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

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const timer = window.setTimeout(() => {
      reloadLibrary();
    }, 120);
    return () => window.clearTimeout(timer);
  }, [reloadLibrary]);

  const handleProgress = useCallback(
    (evt: DownloadProgressEvent) => {
      const bps = parseSpeedToBps(evt.speed);
      if (bps > 0) {
        setSpeedHistory((prev) => {
          const cur = prev[evt.jobId] ?? [];
          return { ...prev, [evt.jobId]: [...cur.slice(-23), bps] };
        });
      }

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
          priority: evt.priority ?? current.priority,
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
  useInspectUrlEvents((incomingUrl) => runInspect(incomingUrl));
  useBinaryProgressEvents(
    (ev) => {
      setBootstrapDismissed(false);
      setBinaryProgress((prev) => ({ ...prev, [ev.tool]: ev }));
      if (ev.stage === "ready") {
        reloadBinaries();
      }
    },
    (report) => {
      setBinaries(report.statuses);
    },
  );
  useJobLogEvents((ev) => {
    setLiveLogs((prev) => {
      const cur = prev[ev.jobId] ?? [];
      return { ...prev, [ev.jobId]: [...cur.slice(-149), ev.line] };
    });
  });
  useClipboardUrlDetector(settings.clipboardMonitor && isTauriRuntime(), (detected) => {
    if (detected !== urlInput.trim()) {
      setClipboardUrl(detected);
    }
  });

  async function handleRetryBinaryTool(toolId: string) {
    if (!isTauriRuntime()) return;
    try {
      await installOrUpdateBinary(toolId, toolId === "deno");
      await reloadBinaries();
      notify("success", `${toolId} ready`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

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
        embedMetadata: settings.defaultEmbedMetadata,
        embedThumbnail: settings.defaultEmbedThumbnail,
      }));
      const created = await enqueueBatch(requests);
      setJobs((prev) => [...created, ...prev]);
      navigateView("queue");
      notify(
        "success",
        created.length === 1 ? "Queued 1 download" : `Queued ${created.length} downloads`,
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
        headers: Object.keys(item.headers).length > 0 ? item.headers : undefined,
        cookieFile: lastAuth.cookieFile,
        cookiesFromBrowser: lastAuth.cookiesFromBrowser,
        clipStart: mastering.clipStart,
        clipEnd: mastering.clipEnd,
        sponsorblockRemove: mastering.sponsorblockRemove,
        splitChapters: mastering.splitChapters,
        subtitleLangs: mastering.subtitleLangs,
        embedSubs: mastering.embedSubs,
        embedMetadata: mastering.embedMetadata,
        embedThumbnail: mastering.embedThumbnail,
      }));

      const created = await enqueueBatch(requests);
      setJobs((prev) => [...created, ...prev]);
      navigateView("queue");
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

  async function handleSpeedLimitChange(kbps: number) {
    const next: AppSettings = { ...settings, speedLimitKbps: kbps > 0 ? kbps : null };
    setSettings(next);
    if (isTauriRuntime()) {
      try {
        await saveSettings(next);
        notify("info", kbps > 0 ? `Speed limit set to ${Math.round(kbps / 1024)} MB/s` : "Speed limit removed");
      } catch (err) {
        const parsed = parseBackendError(err);
        notify("error", `${parsed.code}: ${parsed.message}`);
      }
    }
  }

  async function handleRetryWithBrowserCookies(job: JobRow, browserId: string) {
    if (!isTauriRuntime()) return;
    try {
      const created = await enqueueBatch([
        {
          url: job.url,
          title: job.title ?? undefined,
          formatId: job.formatId ?? undefined,
          cookiesFromBrowser: browserId,
        },
      ]);
      setJobs((prev) => [...created, ...prev]);
      notify("info", `Retrying with ${browserId} cookies`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handlePause(jobId: string) {
    if (!isTauriRuntime()) return;
    try {
      await pauseJob(jobId);
      await reloadJobs();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleCancel(jobId: string) {
    if (!isTauriRuntime()) return;
    try {
      await cancelJob(jobId);
      await reloadJobs();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleRetry(jobId: string) {
    if (!isTauriRuntime()) return;
    try {
      await retryJob(jobId);
      await reloadJobs();
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleDeleteJob(jobId: string) {
    if (!isTauriRuntime()) {
      setJobs((prev) => prev.filter((j) => j.id !== jobId));
      return;
    }
    try {
      await deleteJob(jobId);
      setJobs((prev) => prev.filter((j) => j.id !== jobId));
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleMoveToTop(jobId: string) {
    if (!isTauriRuntime()) return;
    try {
      await moveJobToTop(jobId);
      await reloadJobs();
      notify("info", "Moved job to top of queue");
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handlePauseAll() {
    if (!isTauriRuntime()) return;
    const count = await pauseAllJobs();
    await reloadJobs();
    notify("info", `Paused ${count} active download${count === 1 ? "" : "s"}`);
  }

  async function handleResumeAll() {
    if (!isTauriRuntime()) return;
    const resumed = await resumeAllJobs();
    await reloadJobs();
    notify("info", `Resumed ${resumed.length} download${resumed.length === 1 ? "" : "s"}`);
  }

  async function handleRetryAllFailed() {
    if (!isTauriRuntime()) return;
    const retried = await retryAllFailed();
    await reloadJobs();
    notify("info", `Retried ${retried.length} failed job${retried.length === 1 ? "" : "s"}`);
  }

  async function handleClearFinished() {
    if (!isTauriRuntime()) {
      setJobs((prev) => prev.filter((j) => j.status !== "completed" && j.status !== "cancelled"));
      return;
    }
    try {
      const removed = await clearFinishedJobs();
      await reloadJobs();
      notify("info", `Cleared ${removed} finished job${removed === 1 ? "" : "s"}`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleToggleFavorite(id: string) {
    if (!isTauriRuntime()) {
      setLibraryItems((prev) =>
        prev.map((i) => (i.id === id ? { ...i, isFavorite: !i.isFavorite } : i)),
      );
      return;
    }
    try {
      const next = await toggleLibraryFavorite(id);
      setLibraryItems((prev) =>
        prev.map((i) => (i.id === id ? { ...i, isFavorite: next } : i)),
      );
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleUpdateTags(id: string, tags: string[]) {
    if (!isTauriRuntime()) {
      setLibraryItems((prev) => prev.map((i) => (i.id === id ? { ...i, tags } : i)));
      return;
    }
    await setLibraryItemTags(id, tags);
    setLibraryItems((prev) => prev.map((i) => (i.id === id ? { ...i, tags } : i)));
  }

  async function handleUpdateCollection(id: string, collectionId: string | null) {
    if (!isTauriRuntime()) {
      setLibraryItems((prev) =>
        prev.map((i) => (i.id === id ? { ...i, collectionId } : i)),
      );
      return;
    }
    await setLibraryItemCollection(id, collectionId);
    await reloadLibrary();
  }

  async function handleCreateCollection(name: string) {
    if (!isTauriRuntime()) {
      setCollections((prev) => [
        ...prev,
        { id: `c-${Date.now()}`, name, itemCount: 0, createdAt: new Date().toISOString() },
      ]);
      return;
    }
    try {
      await createCollection(name);
      await reloadLibrary();
      notify("success", `Created collection "${name}"`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleBulkTag(ids: string[], tag: string) {
    if (!isTauriRuntime()) return;
    const count = await bulkTagLibraryItems(ids, tag);
    await reloadLibrary();
    notify("success", `Tagged ${count} item${count === 1 ? "" : "s"} with #${tag}`);
  }

  async function handleBulkDelete(ids: string[], deleteFiles: boolean) {
    if (!isTauriRuntime()) return;
    const count = await bulkDeleteLibraryItems(ids, deleteFiles);
    await reloadLibrary();
    notify("info", `Deleted ${count} item${count === 1 ? "" : "s"}`);
  }

  async function handleBulkMoveCollection(ids: string[], collectionId: string | null) {
    if (!isTauriRuntime()) return;
    await Promise.all(ids.map((id) => setLibraryItemCollection(id, collectionId)));
    await reloadLibrary();
    notify("success", `Updated ${ids.length} item${ids.length === 1 ? "" : "s"}`);
  }

  async function handleCaptureFrame(id: string, timestampSecs: number) {
    if (!isTauriRuntime()) return;
    try {
      const savedPath = await captureVideoFrame(id, timestampSecs);
      notify("success", `Captured frame: ${savedPath}`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleExportManifest(format: "json" | "csv") {
    if (!isTauriRuntime()) return;
    try {
      const content = await exportLibraryManifest(format);
      await navigator.clipboard?.writeText(content);
      notify("success", `Copied ${format.toUpperCase()} library manifest to clipboard`);
    } catch (err) {
      const parsed = parseBackendError(err);
      notify("error", `${parsed.code}: ${parsed.message}`);
    }
  }

  async function handleDeleteLibraryItem(id: string, deleteFile: boolean) {
    if (!isTauriRuntime()) {
      setLibraryItems((prev) => prev.filter((item) => item.id !== id));
      setLightboxIndex(null);
      return;
    }
    try {
      await deleteLibraryItem(id, deleteFile);
      setLibraryItems((prev) => {
        const next = prev.filter((item) => item.id !== id);
        if (lightboxIndex !== null) {
          if (next.length === 0) setLightboxIndex(null);
          else if (lightboxIndex >= next.length) setLightboxIndex(next.length - 1);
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
    if (!isTauriRuntime()) return;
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
    if (!isTauriRuntime()) return;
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
    if (e.currentTarget === e.target) setDraggingOver(false);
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
      navigateView("intake");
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

  const duplicateItem = useMemo(
    () => (inspectResult ? findLocalDuplicate(inspectResult.sourceUrl, libraryItems) : null),
    [inspectResult, libraryItems],
  );

  const primaryBrowser = browsers.find((b) => b.detected) ?? null;
  const showInspectCookieRetry =
    Boolean(inspectError) &&
    isAuthErrorCodeOrMessage(inspectErrorCode, inspectError) &&
    Boolean(primaryBrowser);

  const viewVariants = useMemo(
    () => getViewVariants(viewDirection, reduced),
    [viewDirection, reduced],
  );

  return (
    <MotionConfig reducedMotion="user">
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
                <div className="brand-sub">Studio Archiver</div>
              </div>
            </div>

            <nav className="nav-list">
              {(
                [
                  {
                    id: "intake" as const,
                    label: "Inspect",
                    icon: <InboxIcon size={16} />,
                    badge: inspectResult ? inspectResult.items.length : 0,
                    accent: Boolean(inspectResult),
                  },
                  {
                    id: "queue" as const,
                    label: "Queue",
                    icon: <QueueIcon size={16} />,
                    badge: activeJobsCount > 0 ? activeJobsCount : jobs.length,
                    accent: activeJobsCount > 0,
                  },
                  {
                    id: "library" as const,
                    label: "Library",
                    icon: <GalleryIcon size={16} />,
                    badge: libraryItems.length,
                    accent: false,
                  },
                ]
              ).map((nav) => (
                <button
                  key={nav.id}
                  type="button"
                  className={`nav-item ${view === nav.id ? "is-active" : ""}`}
                  onClick={() => navigateView(nav.id)}
                >
                  {view === nav.id && (
                    <motion.span
                      layoutId="sidebar-active-pill"
                      className="nav-active-pill"
                      transition={resolveTransition(springSnappy, reduced)}
                    />
                  )}
                  <span className="nav-item-label nav-z">
                    {nav.icon}
                    <span>{nav.label}</span>
                  </span>
                  {nav.badge > 0 && (
                    <span className={`nav-badge nav-z tabular ${nav.accent ? "is-accent" : ""}`}>
                      {nav.badge}
                    </span>
                  )}
                </button>
              ))}
            </nav>
          </div>

          <div className="sidebar-footer">
            <div className="sidebar-action-row">
              <motion.button
                type="button"
                className="btn"
                whileTap={tactileTap}
                onClick={() => {
                  setSettingsTab("general");
                  setSettingsOpen(true);
                }}
                style={{ justifyContent: "space-between", flex: 1 }}
              >
                <span className="nav-item-label">
                  <SettingsIcon size={15} />
                  <span>Settings</span>
                </span>
                {attentionCount > 0 && (
                  <span className="nav-badge is-accent tabular">{attentionCount}</span>
                )}
              </motion.button>

              <motion.button
                type="button"
                className="icon-btn"
                whileTap={tactileTap}
                title="Command Palette (Ctrl+K)"
                aria-label="Open Command Palette"
                onClick={() => setPaletteOpen(true)}
              >
                <CommandIcon size={14} />
              </motion.button>

              <motion.button
                type="button"
                className="icon-btn"
                whileTap={tactileTap}
                title={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
                aria-label={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
                onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
              >
                {theme === "dark" ? <SunIcon size={15} /> : <MoonIcon size={15} />}
              </motion.button>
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
              settings.cookieMode === "browser" ? settings.cookieBrowser ?? undefined : undefined
            }
            defaultCookieFile={
              settings.cookieMode === "file" ? settings.cookieFilePath ?? undefined : undefined
            }
            onOpenCommandPalette={() => setPaletteOpen(true)}
            clipboardUrl={clipboardUrl}
            onDismissClipboardUrl={() => setClipboardUrl(null)}
          />

          <div className="main-scroll">
            <DependencyBanner
              binaries={binaries}
              progressMap={binaryProgress}
              dismissed={bootstrapDismissed}
              onDismiss={() => setBootstrapDismissed(true)}
              onRetryTool={handleRetryBinaryTool}
              onOpenSettingsEngines={() => {
                setSettingsTab("engines");
                setSettingsOpen(true);
              }}
            />

            <AnimatePresence mode="popLayout">
              {view === "intake" && (
                <motion.div
                  key="view-intake"
                  variants={viewVariants}
                  initial="initial"
                  animate="animate"
                  exit="exit"
                  className="view-stack"
                >
                  {inspectError && (
                    <div className="error-banner" role="alert">
                      <span>{inspectError}</span>
                      <span className="intake-controls">
                        {showInspectCookieRetry && primaryBrowser && (
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() =>
                              runInspect(urlInput, { cookiesFromBrowser: primaryBrowser.id })
                            }
                          >
                            <KeyIcon size={12} />
                            <span>Retry with {primaryBrowser.name} Cookies</span>
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => setInspectError(null)}
                        >
                          Dismiss
                        </button>
                      </span>
                    </div>
                  )}

                  {inspecting ? (
                    <div className="skeleton-card" aria-busy="true" aria-label="Inspecting URL">
                      <div className="skeleton-line is-title shimmer" />
                      <div className="skeleton-line is-meta shimmer" />
                      <div className="skeleton-grid">
                        <div className="skeleton-tile shimmer" />
                        <div className="skeleton-tile shimmer" />
                        <div className="skeleton-tile shimmer" />
                      </div>
                    </div>
                  ) : inspectResult ? (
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
                      mastering={mastering}
                      onMasteringChange={setMastering}
                      duplicateItem={duplicateItem}
                      onOpenExistingDuplicate={(dup) => {
                        const idx = libraryItems.findIndex((i) => i.id === dup.id);
                        if (idx >= 0) {
                          navigateView("library");
                          setLightboxIndex(idx);
                        }
                      }}
                      onTogglePlaylistMode={(singleOnly) =>
                        runInspect(inspectResult.sourceUrl, lastAuth, singleOnly)
                      }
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
                        Paste a URL or drag links into this window to trim clips, remove sponsors,
                        pick formats, grab subtitles, or queue multi-connection downloads.
                      </p>
                    </div>
                  )}
                </motion.div>
              )}

              {view === "queue" && (
                <motion.div
                  key="view-queue"
                  variants={viewVariants}
                  initial="initial"
                  animate="animate"
                  exit="exit"
                >
                  <DownloadQueue
                    jobs={jobs}
                    speedHistory={speedHistory}
                    liveLogs={liveLogs}
                    speedLimitKbps={settings.speedLimitKbps ?? 0}
                    detectedBrowsers={browsers}
                    onSpeedLimitChange={handleSpeedLimitChange}
                    onPause={handlePause}
                    onCancel={handleCancel}
                    onRetry={handleRetry}
                    onRetryWithBrowserCookies={handleRetryWithBrowserCookies}
                    onDelete={handleDeleteJob}
                    onMoveToTop={handleMoveToTop}
                    onPauseAll={handlePauseAll}
                    onResumeAll={handleResumeAll}
                    onRetryAllFailed={handleRetryAllFailed}
                    onClearFinished={handleClearFinished}
                  />
                </motion.div>
              )}

              {view === "library" && (
                <motion.div
                  key="view-library"
                  variants={viewVariants}
                  initial="initial"
                  animate="animate"
                  exit="exit"
                >
                  <LibraryGallery
                    items={libraryItems}
                    collections={collections}
                    storage={storage}
                    kindFilter={libraryKind}
                    onKindFilterChange={setLibraryKind}
                    favoritesOnly={favoritesOnly}
                    onFavoritesOnlyChange={setFavoritesOnly}
                    activeTag={activeTag}
                    onActiveTagChange={setActiveTag}
                    activeCollectionId={activeCollectionId}
                    onActiveCollectionChange={setActiveCollectionId}
                    search={librarySearch}
                    onSearchChange={setLibrarySearch}
                    sort={librarySort}
                    onSortChange={setLibrarySort}
                    onOpenLightbox={(idx) => setLightboxIndex(idx)}
                    onToggleFavorite={handleToggleFavorite}
                    onDeleteItem={handleDeleteLibraryItem}
                    onBulkTag={handleBulkTag}
                    onBulkDelete={handleBulkDelete}
                    onBulkMoveCollection={handleBulkMoveCollection}
                    onCreateCollection={handleCreateCollection}
                    onExportManifest={handleExportManifest}
                    onRefreshMissing={handleRefreshMissing}
                    onPruneMissing={handlePruneMissing}
                    refreshing={refreshingLibrary}
                  />
                </motion.div>
              )}
            </AnimatePresence>
          </div>
        </main>

        <AnimatePresence>
          {lightboxIndex !== null && (
            <LightboxModal
              items={libraryItems}
              collections={collections}
              activeIndex={lightboxIndex}
              onClose={() => setLightboxIndex(null)}
              onNavigate={setLightboxIndex}
              onToggleFavorite={handleToggleFavorite}
              onUpdateTags={handleUpdateTags}
              onUpdateCollection={handleUpdateCollection}
              onCaptureFrame={handleCaptureFrame}
              onDeleteItem={handleDeleteLibraryItem}
              onCopyUrl={(sourceUrl) => {
                navigator.clipboard
                  ?.writeText(sourceUrl)
                  .then(() => notify("info", "Copied source URL"))
                  .catch(() => notify("error", "Clipboard write denied"));
              }}
              onCopyPath={(filePath) => {
                navigator.clipboard
                  ?.writeText(filePath)
                  .then(() => notify("info", "Copied file path"))
                  .catch(() => notify("error", "Clipboard write denied"));
              }}
            />
          )}
        </AnimatePresence>

        <SettingsModal
          open={settingsOpen}
          initialTab={settingsTab}
          settings={settings}
          binaries={binaries}
          browsers={browsers}
          onClose={() => setSettingsOpen(false)}
          onSaveSettings={handleSaveSettings}
          onRefreshBinaries={reloadBinaries}
          onRefreshBrowsers={reloadBrowsers}
          onNotify={notify}
        />

        <CommandPalette
          open={paletteOpen}
          theme={theme}
          libraryItems={libraryItems}
          onClose={() => setPaletteOpen(false)}
          onNavigateView={navigateView}
          onOpenSettings={() => {
            setSettingsTab("general");
            setSettingsOpen(true);
          }}
          onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
          onInspectUrl={(u) => runInspect(u)}
          onQuickSaveUrl={(u) => handleQuickSave([u], lastAuth)}
          onPauseAll={handlePauseAll}
          onResumeAll={handleResumeAll}
          onCheckUpdates={() => {
            setSettingsTab("engines");
            setSettingsOpen(true);
          }}
          onOpenLibraryItem={(idx) => {
            navigateView("library");
            setLightboxIndex(idx);
          }}
        />

        <AnimatePresence>
          {draggingOver && (
            <motion.div
              key="drop-portal"
              className="drop-overlay"
              aria-hidden="true"
              initial={{ opacity: 0, scale: 0.97 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 0.97 }}
              transition={resolveTransition(springSnappy, reduced)}
            >
              <strong>Drop link to inspect or queue</strong>
              <span>Supports videos, audio, images, GIFs, galleries, and webpages</span>
            </motion.div>
          )}
        </AnimatePresence>

        {toasts.length > 0 && (
          <div className="toast-stack" role="status" aria-live="polite">
            <AnimatePresence initial={false}>
              {toasts.map((toast) => (
                <motion.div
                  key={toast.id}
                  layout
                  drag="x"
                  dragConstraints={{ left: 0, right: 180 }}
                  dragElastic={0.4}
                  onDragEnd={(_e, info) => {
                    if (Math.abs(info.offset.x) > 80) {
                      setToasts((prev) => prev.filter((item) => item.id !== toast.id));
                    }
                  }}
                  initial={reduced ? { opacity: 0 } : { opacity: 0, x: 40, scale: 0.96 }}
                  animate={{ opacity: 1, x: 0, scale: 1 }}
                  exit={reduced ? { opacity: 0 } : { opacity: 0, x: 60, scale: 0.95 }}
                  transition={resolveTransition(springSnappy, reduced)}
                  className={`toast-item is-${toast.kind}`}
                >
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
                </motion.div>
              ))}
            </AnimatePresence>
          </div>
        )}
      </div>
    </MotionConfig>
  );
}
