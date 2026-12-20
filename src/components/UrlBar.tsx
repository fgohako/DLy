import { useRef, useState, type ChangeEvent, type FormEvent } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { extractUrlsFromText } from "../lib/format";
import { resolveTransition, springSnappy, tactileTap } from "../lib/motion";
import { parseBatchUrls } from "../lib/templates";
import { isTauriRuntime, pickCookieFile } from "../lib/ipc";
import {
  ClipboardIcon,
  CloseIcon,
  CommandIcon,
  DownloadIcon,
  FileTextIcon,
  KeyIcon,
  LinkIcon,
  SearchIcon,
} from "./Icons";

export interface SessionAuthOverride {
  cookiesFromBrowser?: string;
  cookieFile?: string;
}

interface UrlBarProps {
  url: string;
  onUrlChange: (value: string) => void;
  onInspect: (url: string, auth: SessionAuthOverride) => void;
  onQuickSave: (urls: string[], auth: SessionAuthOverride) => void;
  inspecting: boolean;
  saving: boolean;
  defaultCookiesFromBrowser?: string;
  defaultCookieFile?: string;
  onOpenCommandPalette: () => void;
  clipboardUrl?: string | null;
  onDismissClipboardUrl: () => void;
}

const BROWSER_CHOICES = [
  { value: "", label: "Default from settings" },
  { value: "chrome", label: "Google Chrome" },
  { value: "chromium", label: "Chromium" },
  { value: "firefox", label: "Firefox" },
  { value: "brave", label: "Brave" },
  { value: "edge", label: "Microsoft Edge" },
];

export function UrlBar({
  url,
  onUrlChange,
  onInspect,
  onQuickSave,
  inspecting,
  saving,
  defaultCookiesFromBrowser,
  defaultCookieFile,
  onOpenCommandPalette,
  clipboardUrl,
  onDismissClipboardUrl,
}: UrlBarProps) {
  const reduced = useReducedMotion();
  const [authOpen, setAuthOpen] = useState(false);
  const [batchOpen, setBatchOpen] = useState(false);
  const [batchText, setBatchText] = useState("");
  const [cookiesFromBrowser, setCookiesFromBrowser] = useState("");
  const [cookieFile, setCookieFile] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);

  const activeAuth: SessionAuthOverride = {
    cookiesFromBrowser: cookiesFromBrowser.trim() || defaultCookiesFromBrowser || undefined,
    cookieFile: cookieFile.trim() || defaultCookieFile || undefined,
  };

  const hasAuthOverride = Boolean(cookiesFromBrowser.trim() || cookieFile.trim());
  const extracted = extractUrlsFromText(url);
  const batchUrls = parseBatchUrls(batchText);
  const targetUrl = extracted[0] ?? url.trim();
  const canSubmit = targetUrl.length > 0 && !inspecting;

  function handleSubmit(e: FormEvent) {
    e.preventDefault();
    if (!canSubmit) return;
    onInspect(targetUrl, activeAuth);
  }

  function handleQuickDownload() {
    const urls = extracted.length > 0 ? extracted : targetUrl ? [targetUrl] : [];
    if (urls.length === 0 || saving) return;
    onQuickSave(urls, activeAuth);
  }

  async function handleBrowseCookieFile() {
    if (!isTauriRuntime()) return;
    const picked = await pickCookieFile();
    if (picked) setCookieFile(picked);
  }

  function handleBatchFile(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    file.text().then((content) => {
      setBatchText((prev) => (prev.trim() ? `${prev}\n${content}` : content));
    });
    e.target.value = "";
  }

  function handleQueueBatch() {
    if (batchUrls.length === 0) return;
    onQuickSave(batchUrls, activeAuth);
    setBatchText("");
    setBatchOpen(false);
  }

  return (
    <div className="intake-header">
      <form className="url-form" onSubmit={handleSubmit}>
        <div className="url-input-wrap">
          <span className="url-input-icon">
            <LinkIcon size={16} />
          </span>
          <input
            type="text"
            inputMode="url"
            className="url-input"
            aria-label="Media or page URL"
            placeholder="Paste video, image, gallery, or webpage link (or drop links anywhere)..."
            value={url}
            onChange={(e) => onUrlChange(e.target.value)}
            spellCheck={false}
            autoComplete="off"
          />
          {url && (
            <button
              type="button"
              className="url-clear-btn"
              aria-label="Clear URL input"
              onClick={() => onUrlChange("")}
            >
              <CloseIcon size={14} />
            </button>
          )}
        </div>

        <motion.button
          type="submit"
          className="btn btn-primary"
          disabled={!canSubmit}
          whileTap={tactileTap}
        >
          <SearchIcon size={15} />
          <span>{inspecting ? "Inspecting..." : "Inspect"}</span>
        </motion.button>

        <motion.button
          type="button"
          className="btn"
          disabled={targetUrl.length === 0 || saving}
          onClick={handleQuickDownload}
          whileTap={tactileTap}
          title="Queue download immediately using best native format"
        >
          <DownloadIcon size={15} />
          <span>
            {extracted.length > 1 ? `Quick Save (${extracted.length})` : "Quick Save"}
          </span>
        </motion.button>
      </form>

      <div className="intake-secondary-row">
        <div className="intake-controls">
          <motion.button
            type="button"
            whileTap={tactileTap}
            className={`btn btn-sm ${authOpen || hasAuthOverride ? "btn-primary" : "btn-ghost"}`}
            aria-expanded={authOpen}
            onClick={() => {
              setAuthOpen((prev) => !prev);
              setBatchOpen(false);
            }}
          >
            <KeyIcon size={14} />
            <span>{hasAuthOverride ? "Session Auth Active" : "Session Cookies"}</span>
          </motion.button>

          <motion.button
            type="button"
            whileTap={tactileTap}
            className={`btn btn-sm ${batchOpen ? "btn-primary" : "btn-ghost"}`}
            aria-expanded={batchOpen}
            onClick={() => {
              setBatchOpen((prev) => !prev);
              setAuthOpen(false);
            }}
          >
            <FileTextIcon size={14} />
            <span>Batch Import</span>
          </motion.button>

          {extracted.length > 1 && (
            <span className="tag tag-accent tabular">
              {extracted.length} links detected
            </span>
          )}
        </div>

        <motion.button
          type="button"
          className="kbd-trigger"
          whileTap={tactileTap}
          onClick={onOpenCommandPalette}
          aria-label="Open Command Palette"
        >
          <CommandIcon size={12} />
          <span>Commands</span>
          <kbd className="kbd">Ctrl+K</kbd>
        </motion.button>
      </div>

      <AnimatePresence>
        {clipboardUrl && (
          <motion.div
            key="clipboard-pill"
            className="clipboard-banner"
            initial={{ opacity: 0, y: -6, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -6, scale: 0.98 }}
            transition={resolveTransition(springSnappy, reduced)}
          >
            <span className="clipboard-banner-left">
              <ClipboardIcon size={14} />
              <span className="clipboard-banner-url mono" title={clipboardUrl}>
                {clipboardUrl}
              </span>
            </span>
            <span className="intake-controls">
              <button
                type="button"
                className="btn btn-sm btn-primary"
                onClick={() => {
                  onInspect(clipboardUrl, activeAuth);
                  onDismissClipboardUrl();
                }}
              >
                Inspect
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  onQuickSave([clipboardUrl], activeAuth);
                  onDismissClipboardUrl();
                }}
              >
                Quick Save
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-label="Dismiss clipboard link"
                onClick={onDismissClipboardUrl}
              >
                <CloseIcon size={13} />
              </button>
            </span>
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {authOpen && (
          <motion.div
            key="auth-drawer"
            className="auth-drawer"
            initial={{ opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={resolveTransition(springSnappy, reduced)}
          >
            <label className="field-label">
              <span>Browser profile cookies</span>
              <select
                className="select"
                value={cookiesFromBrowser}
                onChange={(e) => setCookiesFromBrowser(e.target.value)}
              >
                {BROWSER_CHOICES.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="field-label">
              <span>Netscape cookies.txt override</span>
              <div className="field-row">
                <input
                  type="text"
                  className="input mono"
                  placeholder="Optional path to cookies.txt"
                  value={cookieFile}
                  onChange={(e) => setCookieFile(e.target.value)}
                />
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={handleBrowseCookieFile}
                  disabled={!isTauriRuntime()}
                >
                  Browse
                </button>
              </div>
            </label>
          </motion.div>
        )}

        {batchOpen && (
          <motion.div
            key="batch-drawer"
            className="batch-drawer"
            initial={{ opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={resolveTransition(springSnappy, reduced)}
          >
            <textarea
              className="textarea mono"
              rows={4}
              placeholder={"Paste one URL per line (# comments ignored)\nhttps://example.com/video-1\nhttps://example.com/gallery-2"}
              value={batchText}
              onChange={(e) => setBatchText(e.target.value)}
              aria-label="Batch URL list"
            />
            <div className="toolbar-row">
              <div className="intake-controls">
                <input
                  ref={fileRef}
                  type="file"
                  accept=".txt,text/plain"
                  hidden
                  onChange={handleBatchFile}
                />
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => fileRef.current?.click()}
                >
                  Load .txt file
                </button>
                <span className="panel-meta tabular">
                  {batchUrls.length} unique URL{batchUrls.length === 1 ? "" : "s"} ready
                </span>
              </div>
              <motion.button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={batchUrls.length === 0 || saving}
                whileTap={tactileTap}
                onClick={handleQueueBatch}
              >
                Queue All ({batchUrls.length})
              </motion.button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
