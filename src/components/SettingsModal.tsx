import { useEffect, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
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
import { resolveTransition, springGentle, springSnappy, tactileTap } from "../lib/motion";
import {
  parseDomainRules,
  renderFilenamePreview,
  serializeDomainRules,
  TEMPLATE_TOKENS,
} from "../lib/templates";
import type {
  AppSettings,
  BinaryStatus,
  BrowserTargetStatus,
  DomainRule,
  FolderOrganization,
  InstallReport,
} from "../types/download";
import { CloseIcon, FolderIcon, PlusIcon, RefreshIcon, TrashIcon } from "./Icons";

interface SettingsModalProps {
  open: boolean;
  initialTab?: SettingsTab;
  settings: AppSettings;
  binaries: BinaryStatus[];
  browsers: BrowserTargetStatus[];
  onClose: () => void;
  onSaveSettings: (next: AppSettings) => Promise<void>;
  onRefreshBinaries: () => Promise<void>;
  onRefreshBrowsers: () => Promise<void>;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

export type SettingsTab = "general" | "network" | "engines" | "browser" | "auth";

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
  initialTab,
  settings,
  binaries,
  browsers,
  onClose,
  onSaveSettings,
  onRefreshBinaries,
  onRefreshBrowsers,
  onNotify,
}: SettingsModalProps) {
  const reduced = useReducedMotion();
  const [tab, setTab] = useState<SettingsTab>(initialTab ?? "general");
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [rules, setRules] = useState<DomainRule[]>([]);
  const [newRuleDomain, setNewRuleDomain] = useState("");
  const [newRuleSubfolder, setNewRuleSubfolder] = useState("");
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
    setRules(parseDomainRules(settings.domainRulesJson));
    setEngineMessage(null);
    if (initialTab) setTab(initialTab);
  }, [settings, open, initialTab]);

  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  const filenamePreview = renderFilenamePreview(draft.filenameTemplate);

  async function handleBrowseDownloadDir() {
    if (!isTauriRuntime()) return;
    const picked = await pickDirectory(draft.downloadDir);
    if (picked) setDraft((prev) => ({ ...prev, downloadDir: picked }));
  }

  async function handleBrowseCookieFile() {
    if (!isTauriRuntime()) return;
    const picked = await pickCookieFile();
    if (picked) setDraft((prev) => ({ ...prev, cookieFilePath: picked }));
  }

  async function handleSave() {
    setSaving(true);
    try {
      const next: AppSettings = {
        ...draft,
        domainRulesJson: serializeDomainRules(rules),
      };
      await onSaveSettings(next);
      onNotify("success", "Settings saved");
      onClose();
    } catch (err) {
      const parsed = parseBackendError(err);
      onNotify("error", `${parsed.code}: ${parsed.message}`);
    } finally {
      setSaving(false);
    }
  }

  function handleAddRule() {
    const domain = newRuleDomain.trim().toLowerCase().replace(/^www\./, "");
    if (!domain) return;
    setRules((prev) => [
      ...prev.filter((r) => r.domain !== domain),
      { domain, subfolder: newRuleSubfolder.trim() || null, preset: null },
    ]);
    setNewRuleDomain("");
    setNewRuleSubfolder("");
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
    <AnimatePresence>
      {open && (
        <motion.div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="DLy Settings"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={resolveTransition({ duration: 0.14 }, reduced)}
          onClick={(e) => {
            if (e.target === e.currentTarget) onClose();
          }}
        >
          <motion.div
            className="modal-panel"
            initial={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.96, y: 12 }}
            animate={reduced ? { opacity: 1 } : { opacity: 1, scale: 1, y: 0 }}
            exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.97, y: 8 }}
            transition={resolveTransition(springGentle, reduced)}
          >
            <div className="modal-header">
              <div className="panel-title-block">
                <h2 className="panel-title">Preferences & Managed Runtime</h2>
                <p className="panel-meta">
                  Storage templates, multi-connection queue, verified engines, companion, and auth
                </p>
              </div>
              <button type="button" className="icon-btn" aria-label="Close settings" onClick={onClose}>
                <CloseIcon size={16} />
              </button>
            </div>

            <div className="settings-tabs" role="tablist" aria-label="Settings sections">
              {(
                [
                  ["general", "Storage & Templates"],
                  ["network", "Queue & Network"],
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
                  {tab === id && (
                    <motion.span
                      layoutId="settings-tab-pill"
                      className="pill-indicator"
                      transition={resolveTransition(springSnappy, reduced)}
                    />
                  )}
                  <span className="pill-label">{label}</span>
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
                      <option value="byDate">By date (YYYY-MM)</option>
                      <option value="flat">Single flat folder</option>
                    </select>
                  </label>

                  <div className="template-builder">
                    <label className="field-label">
                      <span>Filename template</span>
                      <input
                        type="text"
                        className="input mono"
                        value={draft.filenameTemplate}
                        onChange={(e) =>
                          setDraft((prev) => ({ ...prev, filenameTemplate: e.target.value }))
                        }
                      />
                    </label>
                    <div className="chip-strip">
                      {TEMPLATE_TOKENS.map((t) => (
                        <motion.button
                          key={t.token}
                          type="button"
                          whileTap={tactileTap}
                          className="chip-btn mono"
                          onClick={() =>
                            setDraft((prev) => ({
                              ...prev,
                              filenameTemplate: `${prev.filenameTemplate} ${t.token}`.trim(),
                            }))
                          }
                        >
                          {t.token}
                        </motion.button>
                      ))}
                    </div>
                    <div className="template-preview mono">
                      <span className="muted-inline">Preview: </span>
                      {filenamePreview}
                    </div>
                  </div>

                  <div className="template-builder">
                    <span className="field-caption">Per-Domain Auto-Routing Rules</span>
                    <div className="field-row">
                      <input
                        type="text"
                        className="input"
                        placeholder="youtube.com"
                        value={newRuleDomain}
                        onChange={(e) => setNewRuleDomain(e.target.value)}
                      />
                      <input
                        type="text"
                        className="input"
                        placeholder="Subfolder (e.g. Lectures)"
                        value={newRuleSubfolder}
                        onChange={(e) => setNewRuleSubfolder(e.target.value)}
                      />
                      <button type="button" className="btn btn-sm" onClick={handleAddRule}>
                        <PlusIcon size={13} /> Add
                      </button>
                    </div>
                    {rules.length > 0 && (
                      <div className="rules-list">
                        {rules.map((r) => (
                          <div key={r.domain} className="binary-row">
                            <span className="mono">
                              {r.domain} → <strong>{r.subfolder || "(default)"}</strong>
                            </span>
                            <button
                              type="button"
                              className="icon-btn"
                              aria-label={`Remove rule for ${r.domain}`}
                              onClick={() =>
                                setRules((prev) => prev.filter((x) => x.domain !== r.domain))
                              }
                            >
                              <TrashIcon size={13} />
                            </button>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </>
              )}

              {tab === "network" && (
                <>
                  <div className="settings-grid">
                    <label className="field-label">
                      <span>Max concurrent downloads (1–10)</span>
                      <input
                        type="number"
                        min={1}
                        max={10}
                        className="input tabular"
                        value={draft.maxConcurrent}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            maxConcurrent: Math.max(1, Math.min(10, Number(e.target.value) || 1)),
                          }))
                        }
                      />
                    </label>

                    <label className="field-label">
                      <span>Direct HTTP Range connections ({draft.directConnections})</span>
                      <input
                        type="range"
                        min={1}
                        max={16}
                        value={draft.directConnections}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            directConnections: Math.max(1, Math.min(16, Number(e.target.value) || 4)),
                          }))
                        }
                      />
                    </label>
                  </div>

                  <label className="field-label">
                    <span>Global speed limit in KB/s (0 = unlimited)</span>
                    <input
                      type="number"
                      min={0}
                      step={512}
                      className="input tabular"
                      value={draft.speedLimitKbps ?? 0}
                      onChange={(e) => {
                        const val = Number(e.target.value) || 0;
                        setDraft((prev) => ({
                          ...prev,
                          speedLimitKbps: val > 0 ? val : null,
                        }));
                      }}
                    />
                  </label>

                  <label className="setting-row">
                    <span className="setting-row-text">
                      <span className="setting-row-title">Clipboard URL auto-detector</span>
                      <span className="setting-row-desc">
                        Offers a 1-click Inspect / Quick Save bar when you focus DLy with a copied link
                      </span>
                    </span>
                    <input
                      type="checkbox"
                      checked={draft.clipboardMonitor}
                      onChange={(e) =>
                        setDraft((prev) => ({ ...prev, clipboardMonitor: e.target.checked }))
                      }
                    />
                  </label>

                  <label className="setting-row">
                    <span className="setting-row-text">
                      <span className="setting-row-title">Embed metadata & cover thumbnails by default</span>
                      <span className="setting-row-desc">
                        Applies `--embed-metadata --embed-thumbnail` when ffmpeg is available
                      </span>
                    </span>
                    <input
                      type="checkbox"
                      checked={draft.defaultEmbedMetadata && draft.defaultEmbedThumbnail}
                      onChange={(e) =>
                        setDraft((prev) => ({
                          ...prev,
                          defaultEmbedMetadata: e.target.checked,
                          defaultEmbedThumbnail: e.target.checked,
                        }))
                      }
                    />
                  </label>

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
                        Shows an OS toast after background browser-triggered saves complete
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
                  <div className="intake-controls">
                    <button
                      type="button"
                      className="btn btn-primary"
                      disabled={installingMissing || !isTauriRuntime()}
                      onClick={handleInstallMissing}
                    >
                      {installingMissing ? "Installing..." : "Install missing tools"}
                    </button>
                    <button
                      type="button"
                      className="btn"
                      disabled={checkingUpdates || !isTauriRuntime()}
                      onClick={handleCheckUpdates}
                    >
                      <RefreshIcon size={14} />
                      <span>{checkingUpdates ? "Checking..." : "Check updates"}</span>
                    </button>
                  </div>

                  {engineMessage && (
                    <div
                      className={
                        engineMessage.kind === "error"
                          ? "error-banner"
                          : engineMessage.kind === "success"
                            ? "warning-banner"
                            : "setting-row"
                      }
                    >
                      <span>{engineMessage.text}</span>
                    </div>
                  )}

                  <div className="browser-list">
                    {binaries.map((status) => (
                      <div key={status.id} className="binary-row">
                        <div className="panel-title-block">
                          <div className="panel-meta">
                            <strong style={{ color: "var(--text-primary)", fontSize: 13 }}>
                              {status.id}
                            </strong>
                            <span className={sourceBadgeClass(status.source)}>
                              {sourceLabel(status)}
                            </span>
                            {status.updateAvailable && (
                              <span className="tag tag-accent">Update available</span>
                            )}
                          </div>
                          <span className="panel-meta mono">
                            {status.version || status.requiredFor}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={busyTool === status.id || !isTauriRuntime()}
                          onClick={() => handleToolAction(status.id)}
                        >
                          {busyTool === status.id
                            ? "Working..."
                            : status.source === "missing"
                              ? "Install"
                              : "Update"}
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
                          setDraft((prev) => ({ ...prev, customYtdlpPath: e.target.value || null }))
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
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
