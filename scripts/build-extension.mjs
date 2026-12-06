import assert from "node:assert/strict";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const extDir = path.join(rootDir, "extension");
const srcDir = path.join(extDir, "src");
const distRoot = path.join(extDir, "dist");
const tauriIconsDir = path.join(rootDir, "src-tauri", "icons");

const targets = [
  { name: "chromium", manifestFile: "manifest.chromium.json" },
  { name: "firefox", manifestFile: "manifest.firefox.json" },
];

const iconMappings = [
  ["32x32.png", "32.png"],
  ["64x64.png", "64.png"],
  ["128x128.png", "128.png"],
];

const srcFiles = ["shared.js", "background.js", "popup.html", "popup.css", "popup.js"];

rmSync(distRoot, { recursive: true, force: true });

for (const target of targets) {
  const outDir = path.join(distRoot, target.name);
  const iconsOutDir = path.join(outDir, "icons");
  mkdirSync(iconsOutDir, { recursive: true });

  for (const file of srcFiles) {
    cpSync(path.join(srcDir, file), path.join(outDir, file));
  }

  for (const [srcName, destName] of iconMappings) {
    cpSync(path.join(tauriIconsDir, srcName), path.join(iconsOutDir, destName));
  }

  const rawManifest = readFileSync(path.join(extDir, target.manifestFile), "utf8");
  const manifest = JSON.parse(rawManifest);

  assert.equal(manifest.manifest_version, 3, `${target.name}: manifest_version must be 3`);
  assert.equal(
    "content_scripts" in manifest,
    false,
    `${target.name}: content_scripts must NOT be present (zero idle injection)`,
  );
  assert.ok(
    Array.isArray(manifest.optional_permissions) &&
      manifest.optional_permissions.includes("cookies"),
    `${target.name}: cookies must be optional_permissions`,
  );
  assert.equal(
    manifest.permissions.includes("cookies"),
    false,
    `${target.name}: cookies must NOT be in unconditional permissions`,
  );
  if (target.name === "firefox") {
    assert.equal(
      manifest.browser_specific_settings?.gecko?.id,
      "dly@dly.app",
      "firefox: gecko.id must match manifests.rs FIREFOX_EXTENSION_ID",
    );
  }

  for (const iconPath of Object.values(manifest.icons)) {
    assert.ok(
      existsSync(path.join(outDir, iconPath)),
      `${target.name}: missing icon asset ${iconPath}`,
    );
  }

  const popupHtml = readFileSync(path.join(outDir, "popup.html"), "utf8");
  assert.equal(
    /<script(?![^>]*\bsrc=)[^>]*>/i.test(popupHtml),
    false,
    `${target.name}: inline <script> not allowed in MV3 popup.html`,
  );

  writeFileSync(path.join(outDir, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
}

console.log(`Built Chromium and Firefox MV3 bundles cleanly under ${distRoot}`);
