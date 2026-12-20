export type DownloadStatus =
  | "queued"
  | "downloading"
  | "merging"
  | "converting"
  | "paused"
  | "completed"
  | "failed"
  | "cancelled";

export type MediaKind = "video" | "image" | "gif" | "audio";

export type FolderOrganization = "byMediaType" | "flat" | "bySite" | "byDate";

export type EngineTier = "direct" | "ytDlp" | "galleryDl" | "htmlScrape";

export type BinarySource = "custom" | "managed" | "systemPath" | "missing";

export type ManagedTool = "ytDlp" | "galleryDl" | "ffmpeg" | "deno";

export type ConversionTarget =
  | "native"
  | "gif"
  | "mp4"
  | "mp4H264"
  | "mkv"
  | "webm"
  | "mp3"
  | "m4a"
  | "opus"
  | "flac"
  | "wav"
  | "png"
  | "jpg";

export interface FormatOption {
  formatId: string;
  ext: string;
  resolution?: string;
  fps?: number;
  vcodec?: string;
  acodec?: string;
  filesizeApprox?: number;
  hasVideo: boolean;
  hasAudio: boolean;
  label?: string;
}

export interface InspectItem {
  id: string;
  index: number;
  title: string;
  url: string;
  thumbnail?: string;
  mediaKind: MediaKind;
  ext?: string;
  width?: number;
  height?: number;
  durationSecs?: number;
  filesizeApprox?: number;
  isSelected: boolean;
  formats: FormatOption[];
  headers: Record<string, string>;
}

export interface ChapterInfo {
  title: string;
  startTime: number;
  endTime: number;
}

export interface SubtitleTrack {
  lang: string;
  name?: string | null;
  isAuto: boolean;
}

export interface InspectResult {
  sourceUrl: string;
  site: string;
  title: string;
  tier: EngineTier;
  isCollection: boolean;
  thumbnail?: string;
  durationSecs?: number;
  formats: FormatOption[];
  items: InspectItem[];
  warnings: string[];
  chapters?: ChapterInfo[];
  subtitles?: SubtitleTrack[];
  uploader?: string | null;
  uploadDate?: string | null;
  description?: string | null;
  isPlaylistUrl?: boolean;
  authRequiredHint?: boolean;
}

export interface MediaMetadata {
  url: string;
  title: string;
  thumbnail?: string;
  durationSecs?: number;
  formats: FormatOption[];
}

export interface MasteringOptions {
  clipStart?: string;
  clipEnd?: string;
  sponsorblockRemove?: string;
  splitChapters?: boolean;
  subtitleLangs?: string;
  embedSubs?: boolean;
  embedMetadata?: boolean;
  embedThumbnail?: boolean;
  filenameTemplate?: string;
  singleVideoOnly?: boolean;
  limitRateKbps?: number;
}

export interface EnqueueRequest {
  url: string;
  title?: string;
  mediaKind?: MediaKind;
  engineTier?: EngineTier;
  formatId?: string;
  convertTo?: ConversionTarget;
  galleryFolder?: string;
  galleryGroupId?: string;
  headers?: Record<string, string>;
  cookieFile?: string;
  cookiesFromBrowser?: string;
  cookieHeader?: string;
  priority?: number;
  clipStart?: string;
  clipEnd?: string;
  sponsorblockRemove?: string;
  splitChapters?: boolean;
  subtitleLangs?: string;
  embedSubs?: boolean;
  embedMetadata?: boolean;
  embedThumbnail?: boolean;
  filenameTemplate?: string;
  singleVideoOnly?: boolean;
  limitRateKbps?: number;
}

export interface JobRow {
  id: string;
  url: string;
  title?: string | null;
  site?: string | null;
  mediaKind: MediaKind | string;
  engineTier?: string | null;
  formatId?: string | null;
  convertTo?: string | null;
  outputDir: string;
  outputPath?: string | null;
  galleryGroupId?: string | null;
  headersJson?: string | null;
  authMode?: string | null;
  status: DownloadStatus;
  percent: number;
  speed?: string | null;
  eta?: string | null;
  bytesDownloaded: number;
  bytesTotal?: number | null;
  errorCode?: string | null;
  errorMessage?: string | null;
  createdAt: string;
  updatedAt: string;
  priority?: number;
  optionsJson?: string | null;
}

export interface LibraryItemRow {
  id: string;
  jobId?: string | null;
  galleryGroupId?: string | null;
  title: string;
  sourceUrl: string;
  site?: string | null;
  mediaKind: MediaKind | string;
  filePath: string;
  fileExt?: string | null;
  fileSize?: number | null;
  width?: number | null;
  height?: number | null;
  durationSecs?: number | null;
  thumbnailPath?: string | null;
  fileMissing: boolean;
  createdAt: string;
  isFavorite?: boolean;
  tags?: string[];
  collectionId?: string | null;
  notes?: string | null;
}

export interface CollectionRow {
  id: string;
  name: string;
  color?: string | null;
  itemCount: number;
  createdAt: string;
}

export interface StorageBreakdown {
  totalBytes: number;
  totalCount: number;
  videoBytes: number;
  videoCount: number;
  audioBytes: number;
  audioCount: number;
  imageBytes: number;
  imageCount: number;
  gifBytes: number;
  gifCount: number;
}

export interface DomainRule {
  domain: string;
  subfolder?: string | null;
  preset?: string | null;
}

export interface BinaryProgressEvent {
  tool: string;
  stage: "checking" | "downloading" | "verifying" | "extracting" | "ready" | "error" | string;
  percent: number;
  bytesDownloaded: number;
  bytesTotal?: number | null;
  speed?: string | null;
  error?: string | null;
}

export interface BootstrapReport {
  statuses: BinaryStatus[];
  failures: Record<string, string>;
}

export interface JobLogEvent {
  jobId: string;
  line: string;
  timestamp: string;
}

export interface DownloadProgressEvent {
  jobId: string;
  status: DownloadStatus;
  percent: number;
  speed?: string;
  eta?: string;
  outputPath?: string;
  error?: string;
  title?: string;
  url?: string;
  mediaKind?: string;
  bytesDownloaded?: number;
  bytesTotal?: number;
  thumbnailPath?: string;
  errorCode?: string;
  priority?: number;
}

export interface AppSettings {
  downloadDir: string;
  folderOrganization: FolderOrganization;
  maxConcurrent: number;
  customYtdlpPath?: string | null;
  customGalleryDlPath?: string | null;
  customFfmpegPath?: string | null;
  customDenoPath?: string | null;
  defaultConvertGif: boolean;
  cookieMode: "none" | "file" | "browser";
  cookieBrowser?: string | null;
  cookieFilePath?: string | null;
  extensionAllowCookies: boolean;
  autoCheckUpdates: boolean;
  notifyOnHeadlessComplete: boolean;
  speedLimitKbps?: number | null;
  directConnections: number;
  filenameTemplate: string;
  domainRulesJson: string;
  clipboardMonitor: boolean;
  defaultEmbedMetadata: boolean;
  defaultEmbedThumbnail: boolean;
  defaultSponsorblock?: string | null;
}

export interface BinaryStatus {
  tool: ManagedTool;
  id: string;
  source: BinarySource;
  path?: string | null;
  version?: string | null;
  satisfiesVia?: string | null;
  installedSha256?: string | null;
  latestVersion?: string | null;
  latestSha256?: string | null;
  updateAvailable: boolean;
  lastCheckedAt?: string | null;
  requiredFor: string;
  skipInstallReason?: string | null;
}

export interface BrowserTargetStatus {
  id: string;
  name: string;
  family: "chromium" | "firefox";
  detected: boolean;
  installed: boolean;
  manifestPath: string;
}

export interface BinaryStateRow {
  tool: string;
  version?: string | null;
  sha256?: string | null;
  sourceUrl?: string | null;
  installedAt?: string | null;
  lastCheckedAt?: string | null;
  latestVersion?: string | null;
  latestSha256?: string | null;
  updateAvailable: boolean;
}

export type LibrarySortOption =
  | "date_desc"
  | "date_asc"
  | "size_desc"
  | "size_asc"
  | "title_asc";

export interface InstallReport {
  shimPath: string;
  installedBrowsers: string[];
  skippedBrowsers: string[];
  deepLinkInstalled: boolean;
  warnings: string[];
}
