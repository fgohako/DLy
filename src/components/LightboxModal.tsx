import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import {
  formatBytes,
  formatDimensions,
  formatDuration,
  formatShortDate,
  mediaKindLabel,
} from "../lib/format";
import { openMediaPath, revealMediaPath, toMediaSrc } from "../lib/ipc";
import { resolveTransition, springGentle, springLayout, tactileTap } from "../lib/motion";
import { formatTimestamp } from "../lib/templates";
import type { CollectionRow, LibraryItemRow } from "../types/download";
import {
  AudioIcon,
  CameraIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  CloseIcon,
  CopyIcon,
  ExternalIcon,
  FolderIcon,
  PauseIcon,
  PlayIcon,
  StarIcon,
  TagIcon,
  TrashIcon,
} from "./Icons";

interface LightboxModalProps {
  items: LibraryItemRow[];
  collections: CollectionRow[];
  activeIndex: number;
  onClose: () => void;
  onNavigate: (nextIndex: number) => void;
  onToggleFavorite: (id: string) => void;
  onUpdateTags: (id: string, tags: string[]) => void;
  onUpdateCollection: (id: string, collectionId: string | null) => void;
  onCaptureFrame: (id: string, timestampSecs: number) => void;
  onDeleteItem: (id: string, deleteFile: boolean) => void;
  onCopyUrl: (url: string) => void;
  onCopyPath: (filePath: string) => void;
}

const WAVE_BARS = [24, 48, 72, 42, 86, 62, 94, 52, 76, 38, 66, 90, 56, 40, 74, 82, 46, 64, 34, 58, 84, 50, 68, 44];

function CustomAudioPlayer({ src, title }: { src: string; title: string }) {
  const audioRef = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(0);

  function togglePlay() {
    const el = audioRef.current;
    if (!el) return;
    if (el.paused) {
      el.play().catch(() => {});
      setPlaying(true);
    } else {
      el.pause();
      setPlaying(false);
    }
  }

  const ratio = duration > 0 ? Math.min(1, current / duration) : 0;

  return (
    <div className="lightbox-audio-box">
      <div className="audio-header-row">
        <span className="audio-badge-icon">
          <AudioIcon size={22} />
        </span>
        <div>
          <strong className="audio-title">{title}</strong>
          <div className="panel-meta tabular">
            {formatTimestamp(current)} / {formatTimestamp(duration)}
          </div>
        </div>
      </div>

      <div className="audio-waveform" aria-hidden="true">
        {WAVE_BARS.map((height, idx) => {
          const filled = idx / WAVE_BARS.length <= ratio;
          return (
            <span
              key={idx}
              className={`wave-bar ${filled ? "is-played" : ""} ${playing && filled ? "is-live" : ""}`}
              style={{ height: `${height}%` }}
            />
          );
        })}
      </div>

      <div className="audio-controls-row">
        <motion.button
          type="button"
          className="btn btn-primary btn-sm"
          whileTap={tactileTap}
          onClick={togglePlay}
          aria-label={playing ? "Pause audio" : "Play audio"}
        >
          {playing ? <PauseIcon size={14} /> : <PlayIcon size={14} />}
          <span>{playing ? "Pause" : "Play"}</span>
        </motion.button>
        <input
          type="range"
          className="audio-seek"
          min={0}
          max={duration || 100}
          step={0.1}
          value={current}
          aria-label="Audio seek bar"
          onChange={(e) => {
            const next = Number(e.target.value);
            if (audioRef.current) audioRef.current.currentTime = next;
            setCurrent(next);
          }}
        />
      </div>

      <audio
        ref={audioRef}
        src={src}
        preload="metadata"
        onTimeUpdate={(e) => setCurrent(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => setDuration(e.currentTarget.duration || 0)}
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => setPlaying(false)}
      />
    </div>
  );
}

export function LightboxModal({
  items,
  collections,
  activeIndex,
  onClose,
  onNavigate,
  onToggleFavorite,
  onUpdateTags,
  onUpdateCollection,
  onCaptureFrame,
  onDeleteItem,
  onCopyUrl,
  onCopyPath,
}: LightboxModalProps) {
  const reduced = useReducedMotion();
  const videoRef = useRef<HTMLVideoElement>(null);
  const [tagDraft, setTagDraft] = useState("");
  const item = items[activeIndex];
  const hasPrev = activeIndex > 0;
  const hasNext = activeIndex < items.length - 1;

  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT")) {
        return;
      }
      if (e.key === "Escape") {
        onClose();
      } else if (e.key === "ArrowLeft" && activeIndex > 0) {
        onNavigate(activeIndex - 1);
      } else if (e.key === "ArrowRight" && activeIndex < items.length - 1) {
        onNavigate(activeIndex + 1);
      } else if ((e.key === "f" || e.key === "F") && item) {
        onToggleFavorite(item.id);
      } else if (e.key === " " && videoRef.current) {
        e.preventDefault();
        if (videoRef.current.paused) videoRef.current.play().catch(() => {});
        else videoRef.current.pause();
      }
    }
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [activeIndex, items.length, item, onClose, onNavigate, onToggleFavorite]);

  if (!item) return null;

  const mediaSrc = toMediaSrc(item.filePath);
  const dims = formatDimensions(item.width, item.height);
  const duration = formatDuration(item.durationSecs);
  const tags = item.tags ?? [];

  function handleAddTag() {
    const clean = tagDraft.trim().toLowerCase();
    if (!clean || !item) return;
    if (!tags.includes(clean)) {
      onUpdateTags(item.id, [...tags, clean]);
    }
    setTagDraft("");
  }

  return (
    <motion.div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={item.title}
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={resolveTransition({ duration: 0.16 }, reduced)}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <motion.div
        className="modal-panel is-lightbox"
        initial={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.96, y: 10 }}
        animate={reduced ? { opacity: 1 } : { opacity: 1, scale: 1, y: 0 }}
        exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.97, y: 8 }}
        transition={resolveTransition(springGentle, reduced)}
      >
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

          <div className="intake-controls">
            <motion.button
              type="button"
              whileTap={tactileTap}
              className={`icon-btn ${item.isFavorite ? "is-fav" : ""}`}
              aria-label={item.isFavorite ? "Remove from favorites" : "Add to favorites"}
              onClick={() => onToggleFavorite(item.id)}
              title="Favorite (F)"
            >
              <StarIcon size={16} filled={Boolean(item.isFavorite)} />
            </motion.button>
            <button
              type="button"
              className="icon-btn"
              aria-label="Close lightbox"
              onClick={onClose}
            >
              <CloseIcon size={16} />
            </button>
          </div>
        </div>

        <div className="lightbox-stage">
          {hasPrev && (
            <motion.button
              type="button"
              whileTap={tactileTap}
              className="lightbox-nav-btn is-prev"
              aria-label="Previous item"
              onClick={() => onNavigate(activeIndex - 1)}
            >
              <ChevronLeftIcon size={18} />
            </motion.button>
          )}

          <AnimatePresence mode="wait">
            <motion.div
              key={item.id}
              layoutId={`library-media-${item.id}`}
              className="lightbox-media-frame"
              initial={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.98 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.98 }}
              transition={resolveTransition(springLayout, reduced)}
            >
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
                  ref={videoRef}
                  className="lightbox-media"
                  src={mediaSrc}
                  controls
                  autoPlay
                  playsInline
                />
              ) : item.mediaKind === "audio" ? (
                <CustomAudioPlayer src={mediaSrc} title={item.title} />
              ) : (
                <img
                  className="lightbox-media"
                  src={mediaSrc}
                  alt={item.title}
                />
              )}
            </motion.div>
          </AnimatePresence>

          {hasNext && (
            <motion.button
              type="button"
              whileTap={tactileTap}
              className="lightbox-nav-btn is-next"
              aria-label="Next item"
              onClick={() => onNavigate(activeIndex + 1)}
            >
              <ChevronRightIcon size={18} />
            </motion.button>
          )}
        </div>

        <div className="lightbox-meta-bar">
          <div className="chip-strip">
            <span className="filter-label">
              <TagIcon size={12} /> Tags:
            </span>
            {tags.map((t) => (
              <button
                key={t}
                type="button"
                className="mini-tag"
                title="Click to remove tag"
                onClick={() => onUpdateTags(item.id, tags.filter((x) => x !== t))}
              >
                #{t} ×
              </button>
            ))}
            <span className="inline-creator">
              <input
                type="text"
                className="input input-xs"
                placeholder="+ tag"
                value={tagDraft}
                onChange={(e) => setTagDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") handleAddTag();
                }}
              />
            </span>
          </div>

          <select
            className="select select-sm"
            aria-label="Assign collection"
            value={item.collectionId ?? ""}
            onChange={(e) => onUpdateCollection(item.id, e.target.value || null)}
          >
            <option value="">No collection</option>
            {collections.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name}
              </option>
            ))}
          </select>
        </div>

        <div className="modal-footer">
          <div className="panel-meta mono" title={item.filePath}>
            <span>Saved {formatShortDate(item.createdAt)}</span>
            <span>·</span>
            <span>{item.filePath}</span>
          </div>

          <div className="intake-controls">
            {item.mediaKind === "video" && !item.fileMissing && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onCaptureFrame(item.id, videoRef.current?.currentTime ?? 0)}
              >
                <CameraIcon size={14} />
                <span>Capture PNG</span>
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopyPath(item.filePath)}
            >
              <CopyIcon size={14} />
              <span>Copy Path</span>
            </button>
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
              <span>Delete</span>
            </button>
          </div>
        </div>
      </motion.div>
    </motion.div>
  );
}
