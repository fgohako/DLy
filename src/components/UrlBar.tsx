import { useState, type FormEvent } from "react";
import { extractUrlsFromText } from "../lib/format";
import { isTauriRuntime, pickCookieFile } from "../lib/ipc";
import { CloseIcon, DownloadIcon, KeyIcon, LinkIcon, SearchIcon } from "./Icons";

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
}: UrlBarProps) {
  const [authOpen, setAuthOpen] = useState(false);
  const [cookiesFromBrowser, setCookiesFromBrowser] = useState("");
  const [cookieFile, setCookieFile] = useState("");

  const activeAuth: SessionAuthOverride = {
    cookiesFromBrowser: cookiesFromBrowser.trim() || defaultCookiesFromBrowser || undefined,
    cookieFile: cookieFile.trim() || defaultCookieFile || undefined,
  };

  const hasAuthOverride = Boolean(cookiesFromBrowser.trim() || cookieFile.trim());
  const extracted = extractUrlsFromText(url);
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
    if (picked) {
      setCookieFile(picked);
    }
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

        <button type="submit" className="btn btn-primary" disabled={!canSubmit}>
          <SearchIcon size={15} />
          <span>{inspecting ? "Inspecting..." : "Inspect"}</span>
        </button>

        <button
          type="button"
          className="btn"
          disabled={targetUrl.length === 0 || saving}
          onClick={handleQuickDownload}
          title="Queue download immediately using best native format"
        >
          <DownloadIcon size={15} />
          <span>
            {extracted.length > 1 ? `Quick Save (${extracted.length})` : "Quick Save"}
          </span>
        </button>
      </form>

      <div className="intake-secondary-row">
        <div className="intake-controls">
          <button
            type="button"
            className={`btn btn-sm ${authOpen || hasAuthOverride ? "btn-primary" : "btn-ghost"}`}
            aria-expanded={authOpen}
            onClick={() => setAuthOpen((prev) => !prev)}
          >
            <KeyIcon size={14} />
            <span>{hasAuthOverride ? "Session Auth Active" : "Session Cookies"}</span>
          </button>
          {extracted.length > 1 && (
            <span className="tag tag-accent tabular">
              {extracted.length} links detected
            </span>
          )}
        </div>

        <span className="panel-meta">
          Direct HTTP, yt-dlp, gallery-dl, and HTML media extraction
        </span>
      </div>

      {authOpen && (
        <div className="auth-drawer">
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
        </div>
      )}
    </div>
  );
}
