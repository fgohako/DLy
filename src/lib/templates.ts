import type { DomainRule, LibraryItemRow } from "../types/download";

export interface TemplateSample {
  title: string;
  site: string;
  uploader: string;
  id: string;
  date: string;
  ext: string;
  resolution: string;
}

export const DEFAULT_TEMPLATE_SAMPLE: TemplateSample = {
  title: "Studio Demo Reel",
  site: "youtube",
  uploader: "DLy Creator",
  id: "dQw4w9WgXcQ",
  date: "2026-12-20",
  ext: "mp4",
  resolution: "1080p",
};

export const TEMPLATE_TOKENS: Array<{
  token: string;
  label: string;
  sample: string;
}> = [
  { token: "{title}", label: "Title", sample: DEFAULT_TEMPLATE_SAMPLE.title },
  { token: "{site}", label: "Site", sample: DEFAULT_TEMPLATE_SAMPLE.site },
  { token: "{uploader}", label: "Uploader", sample: DEFAULT_TEMPLATE_SAMPLE.uploader },
  { token: "{id}", label: "ID", sample: DEFAULT_TEMPLATE_SAMPLE.id },
  { token: "{date}", label: "Date", sample: DEFAULT_TEMPLATE_SAMPLE.date },
  { token: "{resolution}", label: "Resolution", sample: DEFAULT_TEMPLATE_SAMPLE.resolution },
  { token: "{ext}", label: "Extension", sample: DEFAULT_TEMPLATE_SAMPLE.ext },
];

const WINDOWS_RESERVED = /^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(\..*)?$/i;

export function sanitizeFilenameClient(input: string): string {
  const cleaned = input
    .replace(/[<>:"/\\|?*\x00-\x1f]/g, "_")
    .trim()
    .replace(/[. ]+$/, "");
  if (!cleaned || cleaned === "." || cleaned === "..") return "download";
  return WINDOWS_RESERVED.test(cleaned) ? `_${cleaned}` : cleaned;
}

/** Live filename preview matching Rust `render_filename_template` sanitization. */
export function renderFilenamePreview(
  pattern: string,
  sample?: Partial<TemplateSample>,
): string {
  const values: TemplateSample = { ...DEFAULT_TEMPLATE_SAMPLE, ...sample };
  const base = pattern.trim() || "{title} [{id}]";
  const rendered = base
    .replaceAll("{title}", values.title)
    .replaceAll("{site}", values.site)
    .replaceAll("{uploader}", values.uploader)
    .replaceAll("{id}", values.id)
    .replaceAll("{date}", values.date)
    .replaceAll("{resolution}", values.resolution)
    .replaceAll("{ext}", values.ext);

  const safe = sanitizeFilenameClient(rendered);
  const extSuffix = `.${values.ext}`;
  if (pattern.includes("{ext}") || safe.toLowerCase().endsWith(extSuffix.toLowerCase())) {
    return safe;
  }
  return `${safe}${extSuffix}`;
}

export function parseDomainRules(json?: string | null): DomainRule[] {
  if (!json || !json.trim()) return [];
  try {
    const parsed = JSON.parse(json) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((entry): entry is Record<string, unknown> => Boolean(entry && typeof entry === "object"))
      .map((entry) => ({
        domain: String(entry.domain ?? "").trim(),
        subfolder: entry.subfolder ? String(entry.subfolder).trim() : null,
        preset: entry.preset ? String(entry.preset).trim() : null,
      }))
      .filter((r) => r.domain.length > 0);
  } catch {
    return [];
  }
}

export function serializeDomainRules(rules: DomainRule[]): string {
  const clean = rules
    .map((r) => ({
      domain: r.domain.trim().toLowerCase().replace(/^www\./, ""),
      subfolder: r.subfolder?.trim() || null,
      preset: r.preset?.trim() || null,
    }))
    .filter((r) => r.domain.length > 0);
  return JSON.stringify(clean);
}

/** Parses human speed strings ("5.20 MiB/s", "840 KiB/s", "12 MB/s") into bytes/sec. */
export function parseSpeedToBps(speed?: string | null): number {
  if (!speed) return 0;
  const match = speed.trim().match(/([\d.]+)\s*(B|KB|KiB|MB|MiB|GB|GiB)\/s/i);
  if (!match) return 0;
  const value = Number(match[1]);
  if (!Number.isFinite(value) || value <= 0) return 0;
  const unit = match[2].toLowerCase();
  const mult =
    unit === "gib"
      ? 1024 ** 3
      : unit === "gb"
        ? 1000 ** 3
        : unit === "mib"
          ? 1024 ** 2
          : unit === "mb"
            ? 1000 ** 2
            : unit === "kib"
              ? 1024
              : unit === "kb"
                ? 1000
                : 1;
  return value * mult;
}

export function formatSpeedBps(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 B/s";
  const KiB = 1024;
  const MiB = KiB * 1024;
  const GiB = MiB * 1024;
  if (bps >= GiB) return `${(bps / GiB).toFixed(2)} GiB/s`;
  if (bps >= MiB) return `${(bps / MiB).toFixed(2)} MiB/s`;
  if (bps >= KiB) return `${(bps / KiB).toFixed(1)} KiB/s`;
  return `${Math.round(bps)} B/s`;
}

/** Parses `MM:SS`, `HH:MM:SS`, or numeric seconds into seconds. */
export function parseTimestampToSecs(ts: string): number | null {
  const clean = ts.trim();
  if (!clean) return null;
  if (/^\d+(\.\d+)?$/.test(clean)) {
    const n = Number(clean);
    return Number.isFinite(n) && n >= 0 ? n : null;
  }
  const parts = clean.split(":").map((p) => Number(p.trim()));
  if (parts.some((p) => !Number.isFinite(p) || p < 0)) return null;
  if (parts.length === 2) {
    return parts[0] * 60 + parts[1];
  }
  if (parts.length === 3) {
    return parts[0] * 3600 + parts[1] * 60 + parts[2];
  }
  return null;
}

export function formatTimestamp(secs: number): string {
  if (!Number.isFinite(secs) || secs < 0) return "00:00";
  const total = Math.floor(secs);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) {
    return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

/** Extracts deduplicated http(s) URLs from multi-line text / .txt batch imports, skipping # comments. */
export function parseBatchUrls(text: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const matches = line.match(/https?:\/\/[^\s"'<>]+/gi) ?? [];
    for (const raw of matches) {
      const cleaned = raw.replace(/[),.;!?]+$/, "").trim();
      if (!cleaned || seen.has(cleaned)) continue;
      try {
        const u = new URL(cleaned);
        if (u.protocol === "http:" || u.protocol === "https:") {
          seen.add(cleaned);
          out.push(cleaned);
        }
      } catch {
        // Skip invalid tokens
      }
    }
  }
  return out;
}

export function normalizeUrlForDupCheck(raw: string): string {
  const trimmed = raw.trim().replace(/\/+$/, "");
  try {
    const u = new URL(trimmed);
    u.hash = "";
    u.hostname = u.hostname.toLowerCase();
    return u.toString().replace(/\/+$/, "");
  } catch {
    return trimmed;
  }
}

export function findLocalDuplicate(
  url: string,
  library: LibraryItemRow[],
): LibraryItemRow | null {
  const norm = normalizeUrlForDupCheck(url);
  if (!norm) return null;
  for (const item of library) {
    if (item.fileMissing) continue;
    if (normalizeUrlForDupCheck(item.sourceUrl) === norm) {
      return item;
    }
  }
  return null;
}

export function isAuthErrorCodeOrMessage(
  code?: string | null,
  message?: string | null,
): boolean {
  const hay = `${code ?? ""} ${message ?? ""}`.toLowerCase();
  return (
    hay.includes("captcha_required") ||
    hay.includes("sign in") ||
    hay.includes("log in") ||
    hay.includes("login required") ||
    hay.includes("cookies-from-browser") ||
    hay.includes("age-restricted") ||
    hay.includes("private video") ||
    hay.includes("members-only") ||
    hay.includes("authentication") ||
    hay.includes("401 unauthorized") ||
    hay.includes("not logged in")
  );
}
