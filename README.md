# DLy

Cross-platform desktop universal media downloader and lightweight browser companion for **Linux** (`.AppImage`, `.deb`) and **Windows 10/11** (`.msi`, NSIS `.exe`), built with **Tauri v2 (Rust)**, **React 19 / TypeScript**, and an event-driven **MV3 WebExtension**.

## Core Capabilities

- **4-Tier Extraction Waterfall**: Routes links automatically across Direct HTTP (`reqwest` with `Range` resume), `yt-dlp` (+ `ffmpeg` muxing & JS runtime), `gallery-dl` (multi-image posts & albums), and static HTML fallback scraping while surfacing explicit reasons for unsupported, DRM, or CAPTCHA-gated targets.
- **Managed Verified Runtimes**: Lightweight installer; missing binaries (`yt-dlp`, `gallery-dl`, `ffmpeg`, `deno` when `node`/`deno` isn't on `PATH`) download on demand with strict SHA256 verification and idle-only atomic swap.
- **Pre-Download Picker & Post-Download Gallery**: Inspect multi-media pages/playlists in a selectable contact-sheet grid, track live queue progress/speed/ETA with process-tree pause/cancel, convert optionally to 2-pass `.gif`, `mp4`, audio (`mp3`/`m4a`/`opus`), or `png`/`jpg`, and browse saved media with offline cached thumbnails, search/sort/filter, and keyboard-navigable lightbox preview.
- **Zero-Idle-RAM Browser Companion**: Chromium & Firefox MV3 extension (`extension/`) with zero idle content scripts, right-click menus, passive `.m3u8`/`.mpd` `webRequest` detection, on-demand active tab scan, and opt-in scoped cookie forwarding (owner-only `0600`/ACL temp files zero-wiped immediately after job end). When DLy GUI is closed, Quick Downloads execute via a detached `--headless-worker` and exit to 0 MB idle RAM.

## Repository Layout

```text
DLy/
├── .github/workflows/   # CI checks & cross-platform Linux + Windows release builds
├── extension/           # Lightweight MV3 Chromium + Firefox companion (no idle content scripts)
├── scripts/             # Extension bundle packager (scripts/build-extension.mjs)
├── src/                 # React 19 + TypeScript UI (Intake, MediaPickerGrid, Queue, Library, Lightbox, Settings)
├── src-tauri/           # Rust Tauri v2 backend, SQLite WAL DB, extractors, queue, native messaging IPC
└── tests/               # Vitest unit tests (UI helpers + extension unit/manifest tests)
```

## Development & Verification

```bash
npm install

# Frontend checks, production build & extension bundles
npm run typecheck
npm test
npm run build
npm run build:extension

# Rust lint & backend/IPC integration tests
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

# Run desktop app in development
npm run tauri dev
```

## Browser Companion Setup (Unpacked Extension)

1. Run `npm run build:extension` to output clean MV3 packages in `extension/dist/chromium/` and `extension/dist/firefox/`.
2. Load `extension/dist/chromium/` via `chrome://extensions` (Developer mode -> Load unpacked) or `extension/dist/firefox/manifest.json` via `about:debugging`.
3. Open DLy **Settings -> Browser Companion** (paste the Chromium extension ID if prompted for unpacked development) and click **Install / Refresh Native Hosts**.

## Production Installers

```bash
npm run tauri build
```

Generates platform packages under `src-tauri/target/release/bundle/` (`.AppImage` / `.deb` on Linux; `.msi` / NSIS `.exe` on Windows 10/11).
