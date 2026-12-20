import { describe, expect, it } from "vitest";
import {
  conversionLabel,
  extractUrlsFromText,
  formatBytes,
  formatDimensions,
  formatDuration,
  formatOptionLabel,
  mediaKindLabel,
  parseBackendError,
  tierLabel,
} from "../src/lib/format";
import {
  cappedStagger,
  getViewVariants,
  resolveTransition,
} from "../src/lib/motion";
import {
  findLocalDuplicate,
  formatSpeedBps,
  formatTimestamp,
  isAuthErrorCodeOrMessage,
  normalizeUrlForDupCheck,
  parseBatchUrls,
  parseDomainRules,
  parseSpeedToBps,
  parseTimestampToSecs,
  renderFilenamePreview,
  serializeDomainRules,
} from "../src/lib/templates";
import type { LibraryItemRow } from "../src/types/download";

describe("DLy frontend formatting and URL helpers", () => {
  it("extracts deduplicated http(s) URLs cleanly from mixed text", () => {
    const urls = extractUrlsFromText(
      "Check https://example.com/watch?v=1, https://example.com/watch?v=1 and (http://cdn.site/img.png)!",
    );
    expect(urls).toEqual([
      "https://example.com/watch?v=1",
      "http://cdn.site/img.png",
    ]);
  });

  it("ignores non-http protocols during URL extraction", () => {
    expect(extractUrlsFromText("javascript:alert(1) ftp://host/a file:///tmp/x")).toEqual(
      [],
    );
  });

  it("formats byte sizes and durations deterministically", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(268435456)).toBe("256 MB");
    expect(formatBytes(null)).toBe("—");

    expect(formatDuration(65)).toBe("1:05");
    expect(formatDuration(3661)).toBe("1:01:01");
    expect(formatDuration(0)).toBe("");
    expect(formatDimensions(1920, 1080)).toBe("1920 × 1080");
  });

  it("parses structured [ERROR_CODE] backend errors", () => {
    expect(parseBackendError("[UNSUPPORTED_OR_EMPTY] No downloadable media found")).toEqual({
      code: "UNSUPPORTED_OR_EMPTY",
      message: "No downloadable media found",
    });
    expect(parseBackendError(new Error("Connection reset"))).toEqual({
      code: "ERROR",
      message: "Connection reset",
    });
  });

  it("maps labels for kinds, tiers, conversions, and format options", () => {
    expect(mediaKindLabel("gif")).toBe("GIF");
    expect(tierLabel("galleryDl")).toBe("gallery-dl");
    expect(conversionLabel("gif")).toBe("GIF (2-pass palette)");
    expect(
      formatOptionLabel({
        formatId: "137",
        ext: "mp4",
        resolution: "1920x1080",
        fps: 60,
        hasVideo: true,
        hasAudio: false,
      }),
    ).toBe("MP4 · 1920x1080 · 60fps · video only");
  });
});

describe("DLy v2 motion and template/utility helpers", () => {
  it("caps stagger delays for large galleries and handles non-positive values", () => {
    expect(cappedStagger(-3)).toBe(0);
    expect(cappedStagger(0)).toBe(0);
    expect(cappedStagger(Number.NaN)).toBe(0);
    expect(cappedStagger(4)).toBeCloseTo(0.1, 6);
    expect(cappedStagger(100)).toBe(0.22);
    expect(cappedStagger(10, 0.05, 0.3)).toBe(0.3);
  });

  it("collapses transitions under reduced motion and preserves originals otherwise", () => {
    const spring = { type: "spring" as const, stiffness: 300, damping: 25 };
    expect(resolveTransition(spring, true)).toEqual({ duration: 0.01 });
    expect(resolveTransition(spring, false)).toBe(spring);
    expect(resolveTransition(spring, null)).toBe(spring);
  });

  it("builds directional view variants and disables spatial offset for reduced motion", () => {
    const forward = getViewVariants(1, false);
    const backward = getViewVariants(-1, false);
    const reduced = getViewVariants(1, true);

    expect((forward.initial as { x?: number }).x).toBeGreaterThan(0);
    expect((backward.initial as { x?: number }).x).toBeLessThan(0);
    expect("x" in (reduced.initial as Record<string, unknown>)).toBe(false);
    expect((reduced.animate as { transition?: { duration?: number } }).transition).toEqual({
      duration: 0.01,
    });
    expect((reduced.exit as { transition?: { duration?: number } }).transition).toEqual({
      duration: 0.01,
    });
  });

  it("parses batch URLs while ignoring comments, duplicates, and non-http schemes", () => {
    const text = [
      "# batch list",
      "",
      "https://example.com/video/1",
      "https://example.com/video/1",
      "  (https://cdn.example.org/file.mp4),",
      "ftp://host.invalid/file.mp4",
      "javascript:alert(1)",
      "http://localhost:8080/media.webm!",
    ].join("\n");

    expect(parseBatchUrls(text)).toEqual([
      "https://example.com/video/1",
      "https://cdn.example.org/file.mp4",
      "http://localhost:8080/media.webm",
    ]);
  });

  it("normalizes URLs for duplicate lookup and ignores missing library files", () => {
    expect(normalizeUrlForDupCheck("https://EXAMPLE.com/watch?v=1#t=42/")).toBe(
      "https://example.com/watch?v=1",
    );

    const makeItem = (id: string, sourceUrl: string, fileMissing: boolean): LibraryItemRow => ({
      id,
      jobId: `job-${id}`,
      sourceUrl,
      title: `Item ${id}`,
      site: "example.com",
      mediaKind: "video",
      filePath: `C:\\Downloads\\${id}.mp4`,
      fileSize: 1024,
      fileExt: "mp4",
      createdAt: "2026-12-20T00:00:00Z",
      fileMissing,
    });

    const library = [
      makeItem("missing", "https://example.com/a/", true),
      makeItem("present", "https://EXAMPLE.com/b#intro", false),
    ];

    expect(findLocalDuplicate("https://example.com/a", library)).toBeNull();
    expect(findLocalDuplicate("https://example.com/b/", library)?.id).toBe("present");
    expect(findLocalDuplicate("   ", library)).toBeNull();
  });

  it("renders filename previews with tokens, extension handling, and Windows reserved guards", () => {
    expect(
      renderFilenamePreview("{uploader} - {title} [{id}]", {
        uploader: "Acme",
        title: "Demo",
        id: "abc123",
      }),
    ).toBe("Acme - Demo [abc123].mp4");

    expect(
      renderFilenamePreview("{title}.{ext}", {
        title: "Track",
        ext: "flac",
      }),
    ).toBe("Track.flac");

    expect(
      renderFilenamePreview("{title}", {
        title: "CON",
        ext: "mp4",
      }),
    ).toBe("_CON.mp4");
  });

  it("parses and serializes domain routing rules cleanly", () => {
    expect(parseDomainRules("not-json")).toEqual([]);
    expect(parseDomainRules("")).toEqual([]);

    const serialized = serializeDomainRules([
      { domain: "WWW.YouTube.com ", subfolder: " Videos ", preset: "mp4_1080p" },
      { domain: "   ", subfolder: "ignored", preset: null },
    ]);
    expect(parseDomainRules(serialized)).toEqual([
      { domain: "youtube.com", subfolder: "Videos", preset: "mp4_1080p" },
    ]);
  });

  it("parses and formats timestamps deterministically", () => {
    expect(parseTimestampToSecs("45")).toBe(45);
    expect(parseTimestampToSecs("02:15")).toBe(135);
    expect(parseTimestampToSecs("1:02:03")).toBe(3723);
    expect(parseTimestampToSecs("-5")).toBeNull();
    expect(parseTimestampToSecs("1:2:3:4")).toBeNull();
    expect(parseTimestampToSecs("   ")).toBeNull();

    expect(formatTimestamp(65)).toBe("01:05");
    expect(formatTimestamp(3723)).toBe("01:02:03");
    expect(formatTimestamp(-1)).toBe("00:00");
  });

  it("parses and formats transfer speeds across binary and decimal units", () => {
    expect(parseSpeedToBps("2 MiB/s")).toBe(2 * 1024 ** 2);
    expect(parseSpeedToBps("512 KiB/s")).toBe(512 * 1024);
    expect(parseSpeedToBps("10 MB/s")).toBe(10 * 1000 ** 2);
    expect(parseSpeedToBps("1 GiB/s")).toBe(1024 ** 3);
    expect(parseSpeedToBps("250 B/s")).toBe(250);
    expect(parseSpeedToBps("0 MiB/s")).toBe(0);
    expect(parseSpeedToBps("invalid")).toBe(0);

    expect(formatSpeedBps(0)).toBe("0 B/s");
    expect(formatSpeedBps(512)).toBe("512 B/s");
    expect(formatSpeedBps(2048)).toBe("2.0 KiB/s");
    expect(formatSpeedBps(5 * 1024 ** 2)).toBe("5.00 MiB/s");
    expect(formatSpeedBps(1.5 * 1024 ** 3)).toBe("1.50 GiB/s");
  });

  it("detects auth-gated errors accurately without flagging generic timeouts", () => {
    expect(isAuthErrorCodeOrMessage("CAPTCHA_REQUIRED", "Verification needed")).toBe(true);
    expect(isAuthErrorCodeOrMessage("ERROR", "Please sign in to confirm your age")).toBe(true);
    expect(isAuthErrorCodeOrMessage("ERROR", "Use --cookies-from-browser chrome")).toBe(true);
    expect(isAuthErrorCodeOrMessage("HTTP_401", "401 Unauthorized")).toBe(true);
    expect(isAuthErrorCodeOrMessage("TIMEOUT", "Connection timed out after 30s")).toBe(false);
  });
});
