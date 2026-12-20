# DLy v2 Overhaul Report

- **Repository:** `https://github.com/fgohako/DLy`
- **Branch:** `feat/dly-v2-overhaul` (branched from base commit `5495678`)
- **Base Commit:** `5495678` (`docs: rewrite README and UI copy in plain language`)
- **Status:** Complete & Verified — all 6 build/typecheck/test checks exit `0`, live browser audit passes with `0` console/runtime errors across `1440×900` and `375×812` in Dark and Light modes.

## Executive Summary

Executed a full architectural, engine, motion-design, power-user feature, companion-extension, and test/UI verification overhaul of `DLy` across Rust (`src-tauri/`), React 19 + TypeScript (`src/`), and MV3 browser extensions (`extension/`). All work is cleanly committed on local branch `feat/dly-v2-overhaul` with zero unapproved pushes to `main` and zero DRM/CAPTCHA bypass mechanisms (auth-gated media uses user-configured `--cookies-from-browser` or opt-in ephemeral cookie headers only).

## Milestone Commit History (`5495678..HEAD`)

| Commit | Summary |
| --- | --- |
| `82238be` | `feat(updater): zero-touch parallel dependency bootstrapper with BOM decoding, mirrors, and live progress` |
| `59936cf` | `feat(engine): universal extraction retry ladder, multi-segment direct downloads, clipper/mastering, and SQLite v2 library` |
| `c56e862` | `feat(ui): complete 60fps studio overhaul with clipper, live queue telemetry, pro library, and command palette` |
| `7a9e4d3` | `feat(extension): upgrade MV3 popup presets, live desktop status, media counter, and context menus` |
| Milestone 6 | `test(verify): expand vitest suite, polish browser-audited UI defects, and add OVERHAUL_REPORT.md` |

## Root-Cause Bugs Fixed (Phases 1 & 2)

1. **BOM-encoded checksum manifests (`src-tauri/src/updater.rs`):**
   - Previously called `.text().await?` when fetching `.sha256sum` files, corrupting UTF-16LE BOM (`0xFF 0xFE`) PowerShell `Get-FileHash` manifests on Deno releases.
   - Added `decode_manifest_bytes` supporting UTF-16LE, UTF-16BE, and UTF-8 BOM manifests.
2. **Incomplete platform asset specs, mirrors & rate-limit handling (`src-tauri/src/updater.rs`):**
   - Updated `target_asset_specs_for_platform` for Windows (`x86_64`, `aarch64`, `x86` with `-gpl-shared.zip` fallback and `.dll` extraction via `extract_from_zip_matching`), Linux (`x86_64`, `aarch64`), and macOS (`x86_64`, `aarch64`), plus dual Codeberg + GitHub mirrors for `gallery-dl`.
   - Added immediate direct-URL fallback on HTTP `403`/`429` rate limits so unauthenticated GitHub API limits do not block installs.
3. **Sequential / missing-binary bootstrap failures (`src-tauri/src/updater.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/extractors/mod.rs`, `src-tauri/src/queue.rs`):**
   - Added per-tool async mutexes (`BinaryInstallLocks`), `ensure_tool_installed` (double-checked locking), `install_missing_tools_parallel`, and live `dly://binary-progress` events.
   - Wired parallel auto-bootstrapping on startup and on-demand auto-install inside `inspect_url` and `QueueManager` instead of throwing `BinaryMissing`.
4. **`yt-dlp` `--flat-playlist`, `--no-overwrites`, path quoting, and hardcoded byte progress (`src-tauri/src/extractors/ytdlp.rs`, `src-tauri/src/engine.rs`):**
   - Passed `--no-playlist` for single-video watch URLs (preserving full `formats` metadata) and `--flat-playlist` for playlist/carousel expansion.
   - Replaced `--no-overwrites` + `find_newest_file` with isolated per-job `.dly-stage-<tag>` capture supporting multi-file outputs (`Vec<PathBuf>`).
   - Fixed `--js-runtimes` Windows path separators and added retry ladder: managed JS runtime → no `--js-runtimes` → `--extractor-args "youtube:player_client=default,mweb"` on transient HTTP `403` errors, plus auth-required browser-cookie hint detection.
   - Parsed real `bytes_downloaded` / `bytes_total` progress fields, added `--continue` on resume, and streamed live stdout/stderr lines via `dly://job-log`.
5. **Single-stream direct downloads (`src-tauri/src/extractors/direct.rs`):**
   - Upgraded to concurrent multi-segment HTTP `Range` downloading (`1–16` connections, default `4`) with `.segXX` assembly into `.part` + atomic rename, token-bucket `RateLimiter`, and seamless fallback to single-stream.
   - Scoped `HEAD` pre-probing to `MediaKind::Video | MediaKind::Audio` (or explicit `min_segment_bytes`) to avoid extra round-trips on small images and single-shot servers.

## 60fps Motion Architecture (Phase 3)

- Added `motion` (`motion/react`) with centralized presets in `src/lib/motion.ts`: `springSnappy`, `springLayout`, `springGentle`, `easeOutExpo`, `tactileTap`, `tactileHover`, `cappedStagger` (capped at `0.22s`), `resolveTransition` (`{ duration: 0.01 }` under reduced motion), and directional `getViewVariants`.
- Wrapped app root in `<MotionConfig reducedMotion="user">` and animated GPU-composited properties (`transform`, `opacity`, FLIP `layout`/`layoutId`) across navigation pills, studio tabs, queue reordering/sparklines/log drawers, library-to-lightbox shared-element morphs, drag-and-drop portal, toasts, Command Palette (`Ctrl+K`), and `DependencyBanner` morphing into the compact `Engines Ready` pill.

## Power-User Features & Design Craft (Phases 4 & 5)

- **Inspect Clipper & Mastering Studio (`src/components/StudioInspectPanel.tsx`, `src-tauri/src/media.rs`):** Interactive time-range trimmer (`--download-sections` + `--force-keyframes-at-cuts`), chapter markers/ticks, split-by-chapters, SponsorBlock segment removal, subtitle language selection & embedding, metadata/thumbnail embedding, and audio/video presets (`MP4 H.264`, `MKV`, `WebM`, `GIF`, `MP3 320k`, `FLAC`, `WAV`, `Opus`, `M4A`).
- **Smart Queue & Telemetry (`src/components/DownloadQueue.tsx`, `src-tauri/src/queue.rs`):** Aggregate live speed badge, speed-limit throttle, `Pause All` / `Resume All` / `Retry All Failed`, `Move to Top` priority ordering, inline SVG sparklines, expandable 150-line per-job terminal console, batch `.txt` importer, clipboard URL auto-detector, and 1-click browser cookie retry on auth-gated errors.
- **SQLite v2 Pro Library (`src-tauri/src/db.rs`, `src/components/LibraryGallery.tsx`, `src/components/LightboxModal.tsx`):** Non-destructive v1→v2 migration adding `is_favorite`, `tags_json`, `collection_id`, `notes`, `priority`, `options_json`, and `collections` table (zero cookie columns). Added duplicate URL detection, Storage Breakdown bar, custom waveform audio mini-player, `Capture Frame PNG`, reveal/copy path, and bulk tag/move/export (JSON/CSV)/delete actions.
- **Filename Template Builder & Domain Rules (`src/lib/templates.ts`, `src-tauri/src/paths.rs`, `src/components/SettingsModal.tsx`):** Live sanitized preview with `{title}`, `{site}`, `{uploader}`, `{id}`, `{date}`, `{resolution}`, `{ext}`, Windows reserved-name protection, `By Date (YYYY-MM)` organization, and per-domain auto-routing rules.
- **Command Palette (`src/components/CommandPalette.tsx`):** Global `Ctrl+K` / `Cmd+K` palette for URL inspect/quick-save, navigation, library search, theme toggle, queue pause/resume, and engine update checks.
- **Browser Companion Extension (`extension/`):** Added `EXTENSION_PRESETS` (`best_video`, `mp4_1080p`, `audio_mp3`, `inspect`), `buildPresetPayload`, `#presetSelect` popup dropdown, pulsing status dot, tactile press transitions, and `"Extract Audio (MP3) with DLy"` context menu. Kept MV3 manifests free of `content_scripts` and unconditional `cookies` permission.

## Glimmer Orchestration Note

- Attempted to delegate Milestone 6 Vitest expansion to `glimmer-worker` (`muse-glimmer-1.5-uncensored` via `H:\Ollama\glimmer-agent.cmd`). The worker failed immediately with `WinError 10061` because local Ollama (`127.0.0.1:11434`) was not running. Per the zero-stall autonomous execution contract, test expansion in `tests/app.test.ts` and `tests/extension.test.ts` was completed directly without stalling.

## Browser Audit & UI Polish Fixes Applied

Live Vite preview audit (`http://127.0.0.1:4173/?preview=1` and `/`) caught 4 real UI defects, all fixed in `src/components/CommandPalette.tsx` and `src/styles/global.css`, rebuilt, and re-verified:

1. **Command Palette hint search:** Included `act.hint` in filter matching so typing `"Settings"` finds `"Open Preferences & Engines"`.
2. **Dark-mode native control styling:** Added `color-scheme: dark` / `color-scheme: light`, `accent-color: var(--accent)` on checkboxes, thin theme-matched scrollbars (`scrollbar-width: thin`), and `.modal-body` bottom padding (`28px`) so Settings custom-path inputs clear the footer cleanly.
3. **Mobile Queue card layout (`375×812`):** Stacked `.queue-row-top` vertically below `640px`, clamped `.queue-title` to 2 lines (no `"Mu..."` truncation), and placed the sparkline + action buttons on their own clean row.
4. **Mobile scrollbar horizontal pinch (`375×812`):** Added `max-width: 100%; overflow-x: clip;` on `html, body, #root` and switched `.modal-panel` mobile width from `calc(100vw - 16px)` to `calc(100% - 16px)`.

## Verification Matrix (Verbatim Results)

### 1. `npm run typecheck` — **PASS (exit `0`)**
```text
> dly@1.10.0 typecheck
> tsc --noEmit
```

### 2. `npm test` (`vitest run`) — **PASS (exit `0`, 21/21)**
```text
> dly@1.10.0 test
> vitest run

 RUN  v2.1.9 C:/Users/gohako/.gemini/antigravity/scratch/DLy

 ✓ tests/extension.test.ts (6 tests) 5ms
 ✓ tests/app.test.ts (15 tests) 7ms

 Test Files  2 passed (2)
      Tests  21 passed (21)
```

### 3. `npm run build` — **PASS (exit `0`)**
```text
> dly@1.10.0 build
> tsc --noEmit && vite build

vite v6.4.6 building for production...
✓ 505 modules transformed.
dist/index.html                           0.42 kB │ gzip:   0.28 kB
dist/assets/index-BcXqDwiG.css           31.28 kB │ gzip:   5.96 kB
dist/assets/measure-3--QsVBo.js           3.13 kB │ gzip:   1.37 kB
dist/assets/drag-measure-C28MTSex.js     15.52 kB │ gzip:   5.56 kB
dist/assets/layout-fetched-DyJxhXIT.js   39.42 kB │ gzip:  12.63 kB
dist/assets/index-CIlxOFOg.js           452.94 kB │ gzip: 142.70 kB
✓ built in 2.32s
```

### 4. `npm run build:extension` — **PASS (exit `0`)**
```text
> dly@1.10.0 build:extension
> node scripts/build-extension.mjs

Built Chromium and Firefox MV3 bundles cleanly under C:\Users\gohako\.gemini\antigravity\scratch\DLy\extension\dist
```

### 5. `cargo check --manifest-path src-tauri/Cargo.toml` — **PASS (exit `0`, 0 warnings)**
```text
Checking dly v1.10.0 (C:\Users\gohako\.gemini\antigravity\scratch\DLy\src-tauri)
Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.30s
```

### 6. `cargo test --manifest-path src-tauri/Cargo.toml` — **PASS (exit `0`, 38/38)**
- `tests/extraction_tests.rs`: `12 passed; 0 failed`
- `tests/integration_tests.rs`: `17 passed; 0 failed`
- `tests/native_ipc_tests.rs`: `5 passed; 0 failed`
- `tests/queue_media_auth_tests.rs`: `4 passed; 0 failed`
- `doc-tests`: `0 passed; 0 failed`

### 7. Live Browser UI Audit (`http://127.0.0.1:4173`) — **PASS**
- **Host-verified origin:** `http://127.0.0.1:4173` (`blocked_origins: none`).
- **Console/runtime errors:** `0` across all checks (`?preview=1` and `/`).
- **Desktop `1440×900` Dark Mode:** `Engines Ready 4/4` pill, Inspect Studio (`Architecture Walkthrough — 4K HDR Studio Edit` + 11 preset buttons), `Clipper (3)` tab (dual sliders, chapter ticks, SponsorBlock toggles, dark checkbox), `Subs & Meta (3)` tab, Queue telemetry (`14.80 MiB/s`, SVG sparkline, live log console drawer), Library (`285 MB across 3 files` breakdown bar, Starred/Collections/Tags, `LightboxModal` + `Escape`), Command Palette (`Ctrl+K`, `"Settings"` matches `"Open Preferences & Engines"` + `Escape`), Settings modal (`Storage & Templates` live preview, `Queue & Network`, `Engines & Updates` with thin dark scrollbar and `50.5px` bottom clearance).
- **Light Mode (`data-theme="light"`):** Surfaces, cards, borders, text, and badges verified readable after transition settles.
- **Mobile `375×812`:** Zero horizontal overflow (`scrolledDeltaX: 0`) across Inspect, Queue, and Library in Dark and Light modes; full Queue job title displayed without `"Mu..."` truncation; thin dark vertical scrollbar in Dark Library with no horizontal scrollbar.
- **Non-preview `/`:** HTTP 200, clean empty state, disabled action buttons when input empty, `0` console errors.

VERDICT: PASS
