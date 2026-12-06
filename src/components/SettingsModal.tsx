import { useEffect, useState } from "react";
import { parseBackendError } from "../lib/format";
import {
  checkBinaryUpdates,
  installBrowserIntegrations,
  installMissingBinaries,
  installOrUpdateBinary,
  isTauriRuntime,
  pickCookieFile,
  pickDirectory,
  uninstallBrowserIntegrations,
} from "../lib/ipc";
import type {
  AppSettings,
  BinaryStatus,
  BrowserTargetStatus,
  FolderOrganization,
  InstallReport,
} from "../types/download";
import { CloseIcon, FolderIcon, RefreshIcon } from "./Icons";

interface SettingsModalProps {
  open: boolean;
  settings: AppSettings;
  binaries: BinaryStatus[];
  browsers: BrowserTargetStatus[];
  onClose: () => void;
  onSaveSettings: (next: AppSettings) => Promise<void>;
  onRefreshBinaries: () => Promise<void>;
  onRefreshBrowsers: () => Promise<void>;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

type SettingsTab = "general" | "engines" | "browser" | "auth";

function sourceBadgeClass(source: BinaryStatus["source"]): string {
  switch (source) {
    case "managed":
    case "custom":
      return "tag tag-success";
    case "systemPath":
      return "tag";
    case "missing":
      return "tag tag-warning";
  }
}

function sourceLabel(status: BinaryStatus): string {
  switch (status.source) {
    case "managed":
      return "Managed";
    case "systemPath":
      return "System PATH";
    case "custom":
      return "Custom";
    case "missing":
      return status.satisfiesVia ? `Satisfied via ${status.satisfiesVia}` : "Not installed";
  }
}

export function SettingsModal({
  open,
  settings,
  binaries,
  browsers,
  onClose,
  onSaveSettings,
  onRefreshBinaries,
  onRefreshBrowsers,
  onNotify,
}: SettingsModalProps) {
  const [tab, setTab] = useState<SettingsTab>("general");
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [saving, setSaving] = useState(false);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [busyTool, setBusyTool] = useState<string | null>(null);
  const [installingMissing, setInstallingMissing] = useState(false);
  const [engineMessage, setEngineMessage] = useState<{
    kind: "error" | "success" | "info";
    text: string;
  } | null>(null);
  const [chromiumExtensionId, setChromiumExtensionId] = useState("");
  const [installDeepLink, setInstallDeepLink] = useState(true);
  const [browserBusy, setBrowserBusy] = useState(false);
  const [installReport, setInstallReport] = useState<InstallReport | null>(null);

  useEffect(() => {
    setDraft(settings);
    setEngineMessage(null);
  }, [settings, open]);

  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  async function handleBrowseDownloadDir() {
    if (!isTauriRuntime()) return;
    const picked = await pickDirectory(draft.downloadDir);
    if (picked) {
      setDraft((prev) => ({ ...prev, downloadDir: picked }));
    }
  }

  async function handleBrowseCookieFile() {
    if (!isTauriRuntime()) return;
    const picked = await pickCookieFile();
    if (picked) {
      setDraft((prev) => ({ ...prev, cookieFilePath: picked }));
    }
  }

  async function handleSave() {
    setSaving(true);
    try {
      await onSaveSettings(draft);
      onNotify("success", "Settings saved");
      onClose();
    } catch (err) {
      const parsed = parseBackendError(err);
      onNotify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setSaving(false);
    }
  }

  async function handleCheckUpdates() {
    setCheckingUpdates(true);
    setEngineMessage(null);
    try {
      await checkBinaryUpdates(true);
      setEngineMessage({ kind: "info", text: "Checked upstream release manifests." });
      onNotify("info", "Checked upstream release manifests");
    } catch (err) {
      const parsed = parseBackendError(err);
      const msg = `${parsed.code}: ${parsed.message}`;
      setEngineMessage({ kind: "error", text: msg });
      onNotify("error", msg);
    } finally {
      await onRefreshBinaries();
      setCheckingUpdates(false);
    }
  }

  async function handleInstallMissing() {
    setInstallingMissing(true);
    setEngineMessage(null);
    try {
      await installMissingBinaries();
      setEngineMessage({ kind: "success", text: "Missing managed tools installed." });
      onNotify("success", "Missing managed tools installed");
    } catch (err) {
      const parsed = parseBackendError(err);
      const msg = `${parsed.code}: ${parsed.message}`;
      setEngineMessage({ kind: "error", text: msg });
      onNotify("error", msg);
    } finally {
      await onRefreshBinaries();
      setInstallingMissing(false);
    }
  }

  async function handleToolAction(toolId: string) {
    setBusyTool(toolId);
    setEngineMessage(null);
    try {
      await installOrUpdateBinary(toolId, toolId === "deno");
      setEngineMessage({ kind: "success", text: `${toolId} is ready.` });
      onNotify("success", `${toolId} updated`);
    } catch (err) {
      const parsed = parseBackendError(err);
      const msg = `${parsed.code}: ${parsed.message}`;
      setEngineMessage({ kind: "error", text: msg });
      onNotify("error", msg);
    } finally {
      await onRefreshBinaries();
      setBusyTool(null);
    }
  }

  async function handleInstallBrowserIntegration() {
    setBrowserBusy(true);
    try {
      const report = await installBrowserIntegrations({
        chromiumExtensionId,
        installDeepLink,
      });
      setInstallReport(report);
      await onRefreshBrowsers();
      onNotify(
        "success",
        `Browser integration updated (${report.installedBrowsers.length} registered)`,
      );
    } catch (err) {
      const parsed = parseBackendError(err);
      onNotify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setBrowserBusy(false);
    }
  }

  async function handleUninstallBrowserIntegration() {
    setBrowserBusy(true);
    try {
      const report = await uninstallBrowserIntegrations();
      setInstallReport(report);
      await onRefreshBrowsers();
      onNotify("info", "Browser native messaging manifests removed");
    } catch (err) {
      const parsed = parseBackendError(err);
      onNotify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setBrowserBusy(false);
    }
  }

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="DLy Settings"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-panel">
        <div className="modal-header">
          <div className="panel-title-block">
            <h2 className="panel-title">Preferences & Managed Runtime</h2>
            <p className="panel-meta">
              Storage layout, verified external engines, browser companion, and session cookies
            </p>
          </div>
          <button type="button" className="icon-btn" aria-label="Close settings" onClick={onClose}>
            <CloseIcon size={16} />
          </button>
        </div>

        <div className="settings-tabs" role="tablist" aria-label="Settings sections">
          {(
            [
              ["general", "Storage & Queue"],
              ["engines", "Engines & Updates"],
              ["browser", "Browser Companion"],
              ["auth", "Session Auth"],
            ] as Array<[SettingsTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              className={`pill-btn ${tab === id ? "is-active" : ""}`}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="modal-body">
          {tab === "general" && (
            <>
              <label className="field-label">
                <span>Download folder</span>
                <div className="field-row">
                  <input
                    type="text"
                    className="input mono"
                    value={draft.downloadDir}
                    onChange={(e) =>
                      setDraft((prev) => ({ ...prev, downloadDir: e.target.value }))
                    }
                  />
                  <button
                    type="button"
                    className="btn"
                    disabled={!isTauriRuntime()}
                    onClick={handleBrowseDownloadDir}
                  >
                    <FolderIcon size={15} />
                    <span>Browse</span>
                  </button>
                </div>
              </label>

              <div className="settings-grid">
                <label className="field-label">
                  <span>Folder organization</span>
                  <select
                    className="select"
                    value={draft.folderOrganization}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        folderOrganization: e.target.value as FolderOrganization,
                      }))
                    }
                  >
                    <option value="byMediaType">By media type (Videos, Images, GIFs, Audio)</option>
                    <option value="bySite">By site domain</option>
                    <option value="flat">Single flat folder</option>
                  </select>
                </label>

                <label className="field-label">
                  <span>Max concurrent downloads (1-8)</span>
                  <input
                    type="number"
                    min={1}
                    max={8}
                    className="input tabular"
                    value={draft.maxConcurrent}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        maxConcurrent: Math.max(1, Math.min(8, Number(e.target.value) || 1)),
                      }))
                    }
                  />
                </label>
              </div>

              <label className="setting-row">
                <span className="setting-row-text">
                  <span className="setting-row-title">Convert short looping media to GIF by default</span>
                  <span className="setting-row-desc">
                    Uses 2-pass palettegen when converting videos or loops to .gif
                  </span>
                </span>
                <input
                  type="checkbox"
                  checked={draft.defaultConvertGif}
                  onChange={(e) =>
                    setDraft((prev) => ({ ...prev, defaultConvertGif: e.target.checked }))
                  }
                />
              </label>

              <label className="setting-row">
                <span className="setting-row-text">
                  <span className="setting-row-title">Desktop notification on closed-app downloads</span>
                  <span className="setting-row-desc">
                    Show OS notification when headless worker finishes a browser download
                  </span>
                </span>
                <input
                  type="checkbox"
                  checked={draft.notifyOnHeadlessComplete}
                  onChange={(e) =>
                    setDraft((prev) => ({
                      ...prev,
                      notifyOnHeadlessComplete: e.target.checked,
                    }))
                  }
                />
              </label>
            </>
          )}

          {tab === "engines" && (
            <>
              <div className="toolbar-row">
                <div className="panel-meta">
                  Binaries download from upstream with SHA256 verification and atomic swap.
                </div>
                <div className="intake-controls">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={checkingUpdates || !isTauriRuntime()}
                    onClick={handleCheckUpdates}
                  >
                    <RefreshIcon size={14} />
                    <span>{checkingUpdates ? "Checking..." : "Check updates"}</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-primary"
                    disabled={installingMissing || !isTauriRuntime()}
                    onClick={handleInstallMissing}
                  >
                    <span>{installingMissing ? "Installing..." : "Install missing"}</span>
                  </button>
                </div>
              </div>

              {engineMessage && (
                <div
                  className={
                    engineMessage.kind === "error" ? "error-banner" : "setting-row"
                  }
                  role={engineMessage.kind === "error" ? "alert" : "status"}
                >
                  <span>{engineMessage.text}</span>
                </div>
              )}

              <div className="binary-list">
                {binaries.map((bin) => (
                  <div key={bin.id} className="binary-row">
                    <div className="panel-title-block">
                      <div className="panel-meta">
                        <strong style={{ color: "var(--text-primary)", fontSize: 13 }}>
                          {bin.id}
                        </strong>
                        <span className={sourceBadgeClass(bin.source)}>
                          {sourceLabel(bin)}
                        </span>
                        {bin.source !== "missing" && !bin.version && (
                          <span className="tag tag-warning">Unresponsive</span>
                        )}
                        {bin.updateAvailable && (
                          <span className="tag tag-accent">
                            Update: {bin.latestVersion || "new build"}
                          </span>
                        )}
                      </div>
                      <span className="panel-meta tabular">
                        {bin.version ? `v${bin.version}` : bin.requiredFor}
                        {bin.installedSha256
                          ? ` · sha256:${bin.installedSha256.slice(0, 12)}`
                          : ""}
                      </span>
                      {bin.path && <span className="panel-meta mono">{bin.path}</span>}
                    </div>

                    <button
                      type="button"
                      className={`btn btn-sm ${bin.updateAvailable ? "btn-primary" : ""}`}
                      disabled={busyTool === bin.id || !isTauriRuntime()}
                      onClick={() => handleToolAction(bin.id)}
                    >
                      {busyTool === bin.id
                        ? "Working..."
                        : bin.source === "missing"
                          ? "Install"
                          : bin.updateAvailable
                            ? "Update"
                            : bin.source === "systemPath"
                              ? "Install managed"
                              : "Reinstall"}
                    </button>
                  </div>
                ))}
              </div>

              <div className="settings-grid">
                <label className="field-label">
                  <span>Custom yt-dlp path</span>
                  <input
                    type="text"
                    className="input mono"
                    placeholder="Optional custom executable path"
                    value={draft.customYtdlpPath ?? ""}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        customYtdlpPath: e.target.value || null,
                      }))
                    }
                  />
                </label>

                <label className="field-label">
                  <span>Custom gallery-dl path</span>
                  <input
                    type="text"
                    className="input mono"
                    placeholder="Optional custom executable path"
                    value={draft.customGalleryDlPath ?? ""}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        customGalleryDlPath: e.target.value || null,
                      }))
                    }
                  />
                </label>

                <label className="field-label">
                  <span>Custom ffmpeg path</span>
                  <input
                    type="text"
                    className="input mono"
                    placeholder="Optional custom executable path"
                    value={draft.customFfmpegPath ?? ""}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        customFfmpegPath: e.target.value || null,
                      }))
                    }
                  />
                </label>

                <label className="field-label">
                  <span>Custom deno path</span>
                  <input
                    type="text"
                    className="input mono"
                    placeholder="Optional custom executable path"
                    value={draft.customDenoPath ?? ""}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        customDenoPath: e.target.value || null,
                      }))
                    }
                  />
                </label>
              </div>
            </>
          )}

          {tab === "browser" && (
            <>
              <div className="settings-grid">
                <label className="field-label">
                  <span>Chromium extension ID (optional unpacked ID)</span>
                  <input
                    type="text"
                    className="input mono"
                    placeholder="32 lowercase a-p characters"
                    value={chromiumExtensionId}
                    onChange={(e) => setChromiumExtensionId(e.target.value)}
                  />
                </label>

                <label className="setting-row">
                  <span className="setting-row-text">
                    <span className="setting-row-title">Register dly:// deep link handler</span>
                    <span className="setting-row-desc">
                      Allows browser links to hand off inspection to the desktop app
                    </span>
                  </span>
                  <input
                    type="checkbox"
                    checked={installDeepLink}
                    onChange={(e) => setInstallDeepLink(e.target.checked)}
                  />
                </label>
              </div>

              <div className="intake-controls">
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={browserBusy || !isTauriRuntime()}
                  onClick={handleInstallBrowserIntegration}
                >
                  {browserBusy ? "Registering..." : "Install / Refresh Native Hosts"}
                </button>
                <button
                  type="button"
                  className="btn btn-danger"
                  disabled={browserBusy || !isTauriRuntime()}
                  onClick={handleUninstallBrowserIntegration}
                >
                  Uninstall Manifests
                </button>
              </div>

              <div className="browser-list">
                {browsers.map((target) => (
                  <div key={target.id} className="binary-row">
                    <div className="panel-title-block">
                      <div className="panel-meta">
                        <strong style={{ color: "var(--text-primary)", fontSize: 13 }}>
                          {target.name}
                        </strong>
                        <span className={target.installed ? "tag tag-success" : "tag"}>
                          {target.installed ? "Registered" : "Not registered"}
                        </span>
                        {!target.detected && (
                          <span className="tag tag-warning">Browser dir missing</span>
                        )}
                      </div>
                      <span className="panel-meta mono">{target.manifestPath}</span>
                    </div>
                  </div>
                ))}
              </div>

              {installReport && (
                <div className="setting-row">
                  <div className="setting-row-text">
                    <span className="setting-row-title">Last registration result</span>
                    <span className="setting-row-desc mono">{installReport.shimPath}</span>
                    {installReport.warnings.length > 0 && (
                      <span className="setting-row-desc" style={{ color: "var(--warning)" }}>
                        {installReport.warnings.join(" · ")}
                      </span>
                    )}
                  </div>
                </div>
              )}
            </>
          )}

          {tab === "auth" && (
            <>
              <div className="settings-grid">
                <label className="field-label">
                  <span>Default cookie source</span>
                  <select
                    className="select"
                    value={draft.cookieMode}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        cookieMode: e.target.value as AppSettings["cookieMode"],
                      }))
                    }
                  >
                    <option value="none">None (public requests only)</option>
                    <option value="browser">Extract from browser profile</option>
                    <option value="file">Netscape cookies.txt file</option>
                  </select>
                </label>

                <label className="field-label">
                  <span>Browser name (when mode = browser)</span>
                  <input
                    type="text"
                    className="input"
                    placeholder="chrome, firefox, chromium, brave, edge"
                    value={draft.cookieBrowser ?? ""}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        cookieBrowser: e.target.value || null,
                      }))
                    }
                  />
                </label>
              </div>

              <label className="field-label">
                <span>Default cookies.txt path (when mode = file)</span>
                <div className="field-row">
                  <input
                    type="text"
                    className="input mono"
                    placeholder="Path to Netscape cookies.txt"
                    value={draft.cookieFilePath ?? ""}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        cookieFilePath: e.target.value || null,
                      }))
                    }
                  />
                  <button
                    type="button"
                    className="btn"
                    disabled={!isTauriRuntime()}
                    onClick={handleBrowseCookieFile}
                  >
                    Browse
                  </button>
                </div>
              </label>

              <label className="setting-row">
                <span className="setting-row-text">
                  <span className="setting-row-title">Accept per-request cookies from browser extension</span>
                  <span className="setting-row-desc">
                    Written to 0600 temp storage only during the job and zero-wiped immediately on completion
                  </span>
                </span>
                <input
                  type="checkbox"
                  checked={draft.extensionAllowCookies}
                  onChange={(e) =>
                    setDraft((prev) => ({ ...prev, extensionAllowCookies: e.target.checked }))
                  }
                />
              </label>

              <label className="setting-row">
                <span className="setting-row-text">
                  <span className="setting-row-title">Check binary updates automatically (max once per 24h)</span>
                  <span className="setting-row-desc">
                    Passive startup check only; binaries never swap while downloads are active
                  </span>
                </span>
                <input
                  type="checkbox"
                  checked={draft.autoCheckUpdates}
                  onChange={(e) =>
                    setDraft((prev) => ({ ...prev, autoCheckUpdates: e.target.checked }))
                  }
                />
              </label>
            </>
          )}
        </div>

        <div className="modal-footer">
          <span className="panel-meta">
            All binary checksums and cookie wipe guarantees remain enforced by Rust backend.
          </span>
          <div className="intake-controls">
            <button type="button" className="btn" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={saving || !isTauriRuntime()}
              onClick={handleSave}
            >
              {saving ? "Saving..." : "Save changes"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
