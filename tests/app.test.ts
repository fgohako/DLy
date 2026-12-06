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
