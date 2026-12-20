import type {
  ConversionTarget,
  DownloadStatus,
  EngineTier,
  FormatOption,
  MediaKind,
} from "../types/download";

export interface ParsedBackendError {
  code: string;
  message: string;
}

/** Extracts unique http(s) URLs from pasted text or drag-and-drop payloads. */
export function extractUrlsFromText(input: string): string[] {
  const matches = input.match(/https?:\/\/[^\s"'<>]+/gi) ?? [];
  const seen = new Set<string>();
  const out: string[] = [];

  for (const raw of matches) {
    const cleaned = raw.replace(/[),.;!?]+$/, "").trim();
    if (!cleaned || seen.has(cleaned)) continue;
    try {
      const parsed = new URL(cleaned);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        seen.add(cleaned);
        out.push(cleaned);
      }
    } catch {
      // Ignore malformed candidate tokens.
    }
  }
  return out;
}

export function formatBytes(bytes?: number | null): string {
  if (bytes === undefined || bytes === null || !Number.isFinite(bytes) || bytes < 0) {
    return "—";
  }
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`;
}

export function formatDuration(seconds?: number | null): string {
  if (seconds === undefined || seconds === null || !Number.isFinite(seconds) || seconds <= 0) {
    return "";
  }
  const total = Math.floor(seconds);
  const hrs = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (hrs > 0) {
    return `${hrs}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

export function formatDimensions(width?: number | null, height?: number | null): string {
  if (!width || !height || width <= 0 || height <= 0) return "";
  return `${width} × ${height}`;
}

export function formatShortDate(iso?: string | null): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: date.getFullYear() !== new Date().getFullYear() ? "numeric" : undefined,
  });
}

export function parseBackendError(err: unknown): ParsedBackendError {
  const raw = err instanceof Error ? err.message : String(err ?? "Unknown error");
  const match = raw.match(/^\[([A-Z0-9_]+)\]\s*(.+)$/s);
  if (match) {
    return { code: match[1], message: match[2].trim() };
  }
  return { code: "ERROR", message: raw.trim() || "Unexpected error" };
}

export function mediaKindLabel(kind: MediaKind | string): string {
  switch (kind) {
    case "video":
      return "Video";
    case "image":
      return "Image";
    case "gif":
      return "GIF";
    case "audio":
      return "Audio";
    default:
      return "Media";
  }
}

export function tierLabel(tier?: EngineTier | string | null): string {
  switch (tier) {
    case "direct":
      return "Direct HTTP";
    case "ytDlp":
      return "yt-dlp";
    case "galleryDl":
      return "gallery-dl";
    case "htmlScrape":
      return "HTML Media";
    default:
      return "Auto";
  }
}

export function statusLabel(status: DownloadStatus): string {
  switch (status) {
    case "queued":
      return "Queued";
    case "downloading":
      return "Downloading";
    case "merging":
      return "Merging";
    case "converting":
      return "Converting";
    case "paused":
      return "Paused";
    case "completed":
      return "Saved";
    case "failed":
      return "Failed";
    case "cancelled":
      return "Cancelled";
  }
}

export function conversionLabel(target: ConversionTarget): string {
  switch (target) {
    case "native":
      return "Original format";
    case "gif":
      return "GIF (2-pass palette)";
    case "mp4":
      return "MP4 (Original / Faststart)";
    case "mp4H264":
      return "MP4 (H.264 Compatible)";
    case "mkv":
      return "MKV Container";
    case "webm":
      return "WebM (VP9 / Opus)";
    case "mp3":
      return "MP3 (320k Audio)";
    case "m4a":
      return "M4A (AAC Audio)";
    case "opus":
      return "Opus Audio";
    case "flac":
      return "FLAC (Lossless Audio)";
    case "wav":
      return "WAV (PCM Audio)";
    case "png":
      return "PNG image";
    case "jpg":
      return "JPG image";
  }
}

export function formatOptionLabel(fmt: FormatOption): string {
  if (fmt.label && fmt.label.trim().length > 0) {
    return fmt.label;
  }
  const parts: string[] = [];
  parts.push(fmt.ext.toUpperCase());
  if (fmt.resolution) parts.push(fmt.resolution);
  if (fmt.fps) parts.push(`${Math.round(fmt.fps)}fps`);
  if (!fmt.hasVideo && fmt.hasAudio) parts.push("audio only");
  if (fmt.hasVideo && !fmt.hasAudio) parts.push("video only");
  if (fmt.filesizeApprox) parts.push(formatBytes(fmt.filesizeApprox));
  return parts.join(" · ");
}

export function isTerminalJobStatus(status: DownloadStatus): boolean {
  return status === "completed" || status === "failed" || status === "cancelled";
}

export function isActiveJobStatus(status: DownloadStatus): boolean {
  return (
    status === "queued" ||
    status === "downloading" ||
    status === "merging" ||
    status === "converting"
  );
}
