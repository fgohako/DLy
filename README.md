# DLy

DLy is a desktop media downloader and browser companion for Linux (`.AppImage`, `.deb`) and Windows 10/11 (`.msi`, `.exe`). It uses Tauri v2 (Rust), React 19 with TypeScript, and a Manifest V3 WebExtension.

## How it works

URLs pass through a four-stage extraction pipeline: direct HTTP via `reqwest` with `Range` resume support, `yt-dlp` with `ffmpeg` muxing and a JavaScript runtime, `gallery-dl` for multi-image posts and albums, and static HTML scraping as a fallback. When a site is unsupported, DRM-protected, or behind a CAPTCHA, DLy reports the specific reason.

Missing binaries (`yt-dlp`, `gallery-dl`, `ffmpeg`, and `deno` if `node` or `deno` is not on `PATH`) download on demand, verify against SHA256 checksums, and swap atomically while idle.

For multi-item pages and playlists, DLy opens a thumbnail grid before downloading so you can pick individual items. Active jobs report speed and ETA with pause and cancel controls, and can convert output to two-pass `.gif`, `mp4`, `mp3`/`m4a`/`opus` audio, or `png`/`jpg` images. Finished downloads appear in an offline gallery with cached thumbnails, search, sorting, and a keyboard-navigable lightbox.

The Chromium and Firefox extension (`extension/`) runs without idle content scripts. It adds right-click context menus, passive `.m3u8` and `.mpd` stream detection via `webRequest`, active-tab scanning when opened, and optional scoped cookie forwarding using owner-only temporary files wiped after each job ends. Quick Downloads triggered while the desktop window is closed run through a detached `--headless-worker` process and exit with no background memory footprint.

## Downloads

Installers for Linux and Windows, along with unpacked browser extension bundles, are published on [GitHub Releases](https://github.com/fgohako/DLy/releases).

## Repository layout

```text
DLy/
├── .github/workflows/   # CI checks & cross-platform Linux + Windows release builds
├── extension/           # Lightweight MV3 Chromium + Firefox companion (no idle content scripts)
├── scripts/             # Extension bundle packager (scripts/build-extension.mjs)
├── src/                 # React 19 + TypeScript UI (Intake, MediaPickerGrid, Queue, Library, Lightbox, Settings)
├── src-tauri/           # Rust Tauri v2 backend, SQLite WAL DB, extractors, queue, native messaging IPC
└── tests/               # Vitest unit tests (UI helpers + extension unit/manifest tests)
```

## Development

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

## Unpacked browser extension setup

1. Run `npm run build:extension` to write MV3 packages to `extension/dist/chromium/` and `extension/dist/firefox/`.
2. Load `extension/dist/chromium/` at `chrome://extensions` (enable Developer mode and click Load unpacked), or load `extension/dist/firefox/manifest.json` at `about:debugging`.
3. In DLy, open Settings, go to Browser Companion (paste the Chromium extension ID if prompted for an unpacked build), and click Install / Refresh Native Hosts.

## Building installers

```bash
npm run tauri build
```

This writes platform packages under `src-tauri/target/release/bundle/` (`.AppImage` and `.deb` on Linux; `.msi` and NSIS `.exe` on Windows 10/11).
