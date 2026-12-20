/// <reference types="vite/client" />
import { describe, expect, it } from "vitest";
import chromeManifestRaw from "../extension/manifest.chromium.json?raw";
import firefoxManifestRaw from "../extension/manifest.firefox.json?raw";
import popupHtmlRaw from "../extension/src/popup.html?raw";
import {
  EXTENSION_PRESETS,
  buildDeepLinkUrl,
  buildNativePayload,
  buildPresetPayload,
  classifyStreamUrl,
  dedupeMediaItems,
  formatCookieHeader,
  originPatternForUrl,
} from "../extension/src/shared.js";

describe("DLy MV3 extension shared helpers & manifests", () => {
  it("classifies HLS/DASH manifests and direct media while ignoring stream segments", () => {
    expect(classifyStreamUrl("https://cdn.example.com/master.m3u8?token=1")).toEqual({
      mediaKind: "video",
      ext: "m3u8",
      isManifest: true,
      label: "HLS stream (.m3u8)",
    });

    expect(
      classifyStreamUrl("https://cdn.example.com/stream/init", "application/dash+xml"),
    ).toEqual({
      mediaKind: "video",
      ext: "mpd",
      isManifest: true,
      label: "DASH stream (.mpd)",
    });

    expect(classifyStreamUrl("https://cdn.example.com/clip.webm")).toEqual({
      mediaKind: "video",
      ext: "webm",
      isManifest: false,
      label: "Video (.webm)",
    });

    expect(classifyStreamUrl("https://cdn.example.com/seg-001.ts")).toBeNull();
    expect(classifyStreamUrl("https://cdn.example.com/chunk.m4s")).toBeNull();
    expect(classifyStreamUrl("https://cdn.example.com/index.html")).toBeNull();
    expect(classifyStreamUrl("https://cdn.example.com/favicon.ico")).toBeNull();
  });

  it("formats Cookie headers cleanly and strips CR/LF injection characters", () => {
    expect(
      formatCookieHeader([
        { name: "session_id", value: "abc123" },
        { name: "bad\r\n;name", value: "val\r\nue" },
        { name: "", value: "ignored" },
      ]),
    ).toBe("session_id=abc123; badname=value");

    expect(formatCookieHeader([])).toBeUndefined();
    expect(formatCookieHeader(undefined)).toBeUndefined();
  });

  it("builds camelCase NativeMessage payloads matching Rust schema and keeps dly:// cookie-free", () => {
    const payload = buildNativePayload({
      action: "download",
      url: "https://example.com/watch?v=9",
      title: "Sample Clip",
      convertTo: "gif",
      referer: "https://example.com/",
      cookieHeader: "sid=secret123",
    });

    expect(payload).toEqual({
      action: "download",
      url: "https://example.com/watch?v=9",
      title: "Sample Clip",
      convertTo: "gif",
      headers: { Referer: "https://example.com/" },
      cookieHeader: "sid=secret123",
    });

    const deepLink = buildDeepLinkUrl({
      action: "inspect",
      url: "https://example.com/watch?v=9",
      title: "Sample Clip",
      convertTo: "native",
    });
    expect(deepLink.startsWith("dly://inspect?")).toBe(true);
    expect(deepLink).not.toContain("secret123");
    expect(originPatternForUrl("https://sub.example.com:8443/path")).toBe(
      "https://sub.example.com:8443/*",
    );
  });

  it("deduplicates scanned media items while keeping first non-empty titles", () => {
    const items = dedupeMediaItems([
      { url: "https://example.com/a.mp4", title: "" },
      { url: "https://example.com/a.mp4", title: "Clip A" },
      { url: "ftp://example.com/ignored.mp4", title: "Bad scheme" },
      { url: "https://example.com/b.png", title: "Frame B" },
    ]);
    expect(items).toEqual([
      { url: "https://example.com/a.mp4", title: "Clip A" },
      { url: "https://example.com/b.png", title: "Frame B" },
    ]);
  });

  it("enforces MV3 manifests without idle content_scripts or unconditional cookie access", () => {
    const chromium = JSON.parse(chromeManifestRaw) as {
      manifest_version: number;
      permissions: string[];
      optional_permissions: string[];
    };
    const firefox = JSON.parse(firefoxManifestRaw) as {
      manifest_version: number;
      permissions: string[];
      optional_permissions: string[];
      browser_specific_settings: { gecko: { id: string } };
    };

    for (const m of [chromium, firefox]) {
      expect(m.manifest_version).toBe(3);
      expect("content_scripts" in m).toBe(false);
      expect(m.permissions).not.toContain("cookies");
      expect(m.optional_permissions).toContain("cookies");
    }

    expect(firefox.browser_specific_settings.gecko.id).toBe("dly@dly.app");
    expect(popupHtmlRaw).not.toMatch(/<script(?![^>]*\bsrc=)[^>]*>/i);
  });

  it("defines quick presets, builds preset payloads, and wires #presetSelect in popup.html", () => {
    expect(EXTENSION_PRESETS.map((p) => p.id)).toEqual([
      "best_video",
      "mp4_1080p",
      "audio_mp3",
      "inspect",
    ]);

    const item = {
      url: "https://example.com/watch?v=42",
      title: "Demo Stream",
      mediaKind: "video",
    };

    expect(buildPresetPayload("mp4_1080p", item)).toEqual({
      action: "download",
      url: "https://example.com/watch?v=42",
      title: "Demo Stream",
      mediaKind: "video",
      convertTo: "mp4H264",
      formatId: "bv*[height<=1080]+ba/b[height<=1080]/best",
    });

    expect(buildPresetPayload("audio_mp3", item)).toEqual({
      action: "download",
      url: "https://example.com/watch?v=42",
      title: "Demo Stream",
      mediaKind: "video",
      convertTo: "mp3",
    });

    expect(buildPresetPayload("inspect", item)).toEqual({
      action: "inspect",
      url: "https://example.com/watch?v=42",
      title: "Demo Stream",
      mediaKind: "video",
    });

    expect(buildPresetPayload("unknown_preset", item)).toEqual({
      action: "download",
      url: "https://example.com/watch?v=42",
      title: "Demo Stream",
      mediaKind: "video",
    });

    expect(popupHtmlRaw).toContain('id="presetSelect"');
    expect(popupHtmlRaw).not.toMatch(/<script(?![^>]*\bsrc=)[^>]*>/i);
  });
});
