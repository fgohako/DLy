import { useEffect } from "react";
import {
  formatBytes,
  formatDimensions,
  formatDuration,
  formatShortDate,
  mediaKindLabel,
} from "../lib/format";
import { openMediaPath, revealMediaPath, toMediaSrc } from "../lib/ipc";
import type { LibraryItemRow } from "../types/download";
import {
  AudioIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  CloseIcon,
  CopyIcon,
  ExternalIcon,
  FolderIcon,
  TrashIcon,
} from "./Icons";

interface LightboxModalProps {
  items: LibraryItemRow[];
  activeIndex: number;
  onClose: () => void;
  onNavigate: (nextIndex: number) => void;
  onDeleteItem: (id: string, deleteFile: boolean) => void;
  onCopyUrl: (url: string) => void;
}

export function LightboxModal({
  items,
  activeIndex,
  onClose,
  onNavigate,
  onDeleteItem,
  onCopyUrl,
}: LightboxModalProps) {
  const item = items[activeIndex];
  const hasPrev = activeIndex > 0;
  const hasNext = activeIndex < items.length - 1;

  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        onClose();
      } else if (e.key === "ArrowLeft" && activeIndex > 0) {
        onNavigate(activeIndex - 1);
      } else if (e.key === "ArrowRight" && activeIndex < items.length - 1) {
        onNavigate(activeIndex + 1);
      }
    }
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [activeIndex, items.length, onClose, onNavigate]);

  if (!item) return null;

  const mediaSrc = toMediaSrc(item.filePath);
  const dims = formatDimensions(item.width, item.height);
  const duration = formatDuration(item.durationSecs);

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={item.title}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-panel is-lightbox">
        <div className="modal-header">
          <div className="panel-title-block">
            <h2 className="panel-title">{item.title}</h2>
            <div className="panel-meta tabular">
              <span className="tag">{mediaKindLabel(item.mediaKind)}</span>
              {item.fileExt && <span className="tag">{item.fileExt.toUpperCase()}</span>}
              <span>
                {activeIndex + 1} / {items.length}
              </span>
              {item.site && <span>{item.site}</span>}
              {dims && <span>{dims}</span>}
              {duration && <span>{duration}</span>}
              {item.fileSize ? <span>{formatBytes(item.fileSize)}</span> : null}
            </div>
          </div>

          <button
            type="button"
            className="icon-btn"
            aria-label="Close lightbox"
            onClick={onClose}
          >
            <CloseIcon size={16} />
          </button>
        </div>

        <div className="lightbox-stage">
          {hasPrev && (
            <button
              type="button"
              className="lightbox-nav-btn is-prev"
              aria-label="Previous item"
              onClick={() => onNavigate(activeIndex - 1)}
            >
              <ChevronLeftIcon size={18} />
            </button>
          )}

          {item.fileMissing || !mediaSrc ? (
            <div className="media-thumb-fallback" style={{ color: "#d5d7dc" }}>
              <span>
                {item.fileMissing
                  ? "This media file is no longer present at its saved location."
                  : "Media preview is available inside the DLy desktop runtime."}
              </span>
            </div>
          ) : item.mediaKind === "video" ? (
            <video
              key={item.id}
              className="lightbox-media"
              src={mediaSrc}
              controls
              autoPlay
              playsInline
            />
          ) : item.mediaKind === "audio" ? (
            <div className="lightbox-audio-box">
              <AudioIcon size={36} />
              <strong>{item.title}</strong>
              <audio key={item.id} src={mediaSrc} controls autoPlay style={{ width: "100%" }} />
            </div>
          ) : (
            <img
              key={item.id}
              className="lightbox-media"
              src={mediaSrc}
              alt={item.title}
            />
          )}

          {hasNext && (
            <button
              type="button"
              className="lightbox-nav-btn is-next"
              aria-label="Next item"
              onClick={() => onNavigate(activeIndex + 1)}
            >
              <ChevronRightIcon size={18} />
            </button>
          )}
        </div>

        <div className="modal-footer">
          <div className="panel-meta mono" title={item.filePath}>
            <span>Saved {formatShortDate(item.createdAt)}</span>
            <span>·</span>
            <span>{item.filePath}</span>
          </div>

          <div className="intake-controls">
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopyUrl(item.sourceUrl)}
            >
              <CopyIcon size={14} />
              <span>Copy URL</span>
            </button>
            {!item.fileMissing && (
              <>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => openMediaPath(item.filePath)}
                >
                  <ExternalIcon size={14} />
                  <span>Open</span>
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => revealMediaPath(item.filePath)}
                >
                  <FolderIcon size={14} />
                  <span>Reveal</span>
                </button>
              </>
            )}
            <button
              type="button"
              className="btn btn-sm btn-danger"
              onClick={() => onDeleteItem(item.id, true)}
            >
              <TrashIcon size={14} />
              <span>Delete file</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
