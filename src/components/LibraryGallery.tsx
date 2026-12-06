import { useMemo, useState } from "react";
import {
  formatBytes,
  formatDimensions,
  formatDuration,
  formatShortDate,
  mediaKindLabel,
} from "../lib/format";
import { openMediaPath, revealMediaPath, toMediaSrc } from "../lib/ipc";
import type { LibraryItemRow, LibrarySortOption, MediaKind } from "../types/download";
import {
  AudioIcon,
  ExternalIcon,
  FilmIcon,
  FolderIcon,
  GalleryIcon,
  ImageIcon,
  RefreshIcon,
  SearchIcon,
  TrashIcon,
} from "./Icons";

interface LibraryGalleryProps {
  items: LibraryItemRow[];
  kindFilter: string;
  onKindFilterChange: (kind: string) => void;
  search: string;
  onSearchChange: (search: string) => void;
  sort: LibrarySortOption;
  onSortChange: (sort: LibrarySortOption) => void;
  onOpenLightbox: (index: number) => void;
  onDeleteItem: (id: string, deleteFile: boolean) => void;
  onRefreshMissing: () => void;
  onPruneMissing: () => void;
  refreshing: boolean;
}

const KIND_TABS: Array<{ id: string; label: string }> = [
  { id: "all", label: "All" },
  { id: "video", label: "Video" },
  { id: "image", label: "Image" },
  { id: "gif", label: "GIF" },
  { id: "audio", label: "Audio" },
];

function KindFallbackIcon({ kind }: { kind: MediaKind | string }) {
  switch (kind) {
    case "video":
      return <FilmIcon size={24} />;
    case "audio":
      return <AudioIcon size={24} />;
    default:
      return <ImageIcon size={24} />;
  }
}

export function LibraryGallery({
  items,
  kindFilter,
  onKindFilterChange,
  search,
  onSearchChange,
  sort,
  onSortChange,
  onOpenLightbox,
  onDeleteItem,
  onRefreshMissing,
  onPruneMissing,
  refreshing,
}: LibraryGalleryProps) {
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const missingCount = useMemo(
    () => items.filter((item) => item.fileMissing).length,
    [items],
  );

  return (
    <section className="panel" aria-label="Downloaded media library">
      <div className="panel-header">
        <div className="pill-group" role="tablist" aria-label="Filter library by media type">
          {KIND_TABS.map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={kindFilter === tab.id}
              className={`pill-btn ${kindFilter === tab.id ? "is-active" : ""}`}
              onClick={() => onKindFilterChange(tab.id)}
            >
              {tab.label}
            </button>
          ))}
        </div>

        <div className="intake-controls">
          <div className="url-input-wrap" style={{ minWidth: 210 }}>
            <span className="url-input-icon">
              <SearchIcon size={14} />
            </span>
            <input
              type="search"
              className="input"
              style={{ paddingLeft: 34, width: "100%" }}
              aria-label="Search library"
              placeholder="Search title, site, or link..."
              value={search}
              onChange={(e) => onSearchChange(e.target.value)}
            />
          </div>

          <select
            className="select"
            aria-label="Sort library"
            value={sort}
            onChange={(e) => onSortChange(e.target.value as LibrarySortOption)}
          >
            <option value="date_desc">Newest first</option>
            <option value="date_asc">Oldest first</option>
            <option value="size_desc">Largest first</option>
            <option value="size_asc">Smallest first</option>
            <option value="title_asc">Title A-Z</option>
          </select>

          <button
            type="button"
            className="btn btn-sm"
            disabled={refreshing}
            onClick={onRefreshMissing}
            title="Check library files on disk"
          >
            <RefreshIcon size={14} />
            <span>{refreshing ? "Checking..." : "Verify files"}</span>
          </button>

          {missingCount > 0 && (
            <button
              type="button"
              className="btn btn-sm btn-danger"
              onClick={onPruneMissing}
            >
              Prune missing ({missingCount})
            </button>
          )}
        </div>
      </div>

      <div className="panel-body">
        {items.length === 0 ? (
          <div className="empty-state">
            <span className="empty-icon">
              <GalleryIcon size={20} />
            </span>
            <h3 className="empty-title">
              {search.trim() || kindFilter !== "all"
                ? "No matching library items"
                : "Your local media archive is empty"}
            </h3>
            <p className="empty-desc">
              {search.trim() || kindFilter !== "all"
                ? "Try clearing your search filter or switching media type tabs."
                : "Completed downloads appear here with cached thumbnails, quick open actions, and an in-app media lightbox."}
            </p>
          </div>
        ) : (
          <div className="media-grid">
            {items.map((item, idx) => {
              const thumbSrc = toMediaSrc(
                item.thumbnailPath ??
                  (item.mediaKind === "image" || item.mediaKind === "gif"
                    ? item.filePath
                    : undefined),
              );
              const duration = formatDuration(item.durationSecs);
              const dims = formatDimensions(item.width, item.height);
              const confirming = confirmDeleteId === item.id;

              return (
                <article
                  key={item.id}
                  className={`media-card ${item.fileMissing ? "is-missing" : ""}`}
                >
                  <div className="media-thumb-box">
                    <button
                      type="button"
                      className="media-thumb-btn"
                      aria-label={`Preview ${item.title}`}
                      onClick={() => onOpenLightbox(idx)}
                    >
                      {thumbSrc && !item.fileMissing ? (
                        <img
                          className="media-thumb-img"
                          src={thumbSrc}
                          alt={item.title}
                          loading="lazy"
                        />
                      ) : (
                        <div className="media-thumb-fallback">
                          <KindFallbackIcon kind={item.mediaKind} />
                          <span>
                            {item.fileMissing ? "File missing" : mediaKindLabel(item.mediaKind)}
                          </span>
                        </div>
                      )}

                      <div className="media-corner-tl">
                        <span className="media-badge-overlay">
                          {mediaKindLabel(item.mediaKind)}
                        </span>
                        {item.fileExt && (
                          <span className="media-badge-overlay">
                            {item.fileExt.toUpperCase()}
                          </span>
                        )}
                      </div>

                      {item.fileMissing && (
                        <div className="media-corner-tr">
                          <span className="tag tag-danger">Missing</span>
                        </div>
                      )}

                      {(duration || dims) && (
                        <div className="media-corner-br">
                          <span className="media-badge-overlay">{duration || dims}</span>
                        </div>
                      )}
                    </button>
                  </div>

                  <div className="media-card-body">
                    <div className="media-card-title" title={item.title}>
                      {item.title}
                    </div>
                    <div className="media-card-meta">
                      <span>{item.site || formatShortDate(item.createdAt)}</span>
                      <span>
                        {item.fileSize ? formatBytes(item.fileSize) : formatShortDate(item.createdAt)}
                      </span>
                    </div>

                    {confirming ? (
                      <div className="media-card-actions">
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => {
                            onDeleteItem(item.id, false);
                            setConfirmDeleteId(null);
                          }}
                        >
                          Unlist
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm btn-danger"
                          onClick={() => {
                            onDeleteItem(item.id, true);
                            setConfirmDeleteId(null);
                          }}
                        >
                          Delete file
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => setConfirmDeleteId(null)}
                        >
                          Cancel
                        </button>
                      </div>
                    ) : (
                      <div className="media-card-actions">
                        {!item.fileMissing && (
                          <>
                            <button
                              type="button"
                              className="icon-btn"
                              title="Open with system default app"
                              aria-label="Open file externally"
                              onClick={() => openMediaPath(item.filePath)}
                            >
                              <ExternalIcon size={14} />
                            </button>
                            <button
                              type="button"
                              className="icon-btn"
                              title="Reveal in folder"
                              aria-label="Reveal file in folder"
                              onClick={() => revealMediaPath(item.filePath)}
                            >
                              <FolderIcon size={14} />
                            </button>
                          </>
                        )}
                        <button
                          type="button"
                          className="icon-btn"
                          title="Delete item"
                          aria-label={`Delete ${item.title}`}
                          onClick={() => setConfirmDeleteId(item.id)}
                        >
                          <TrashIcon size={14} />
                        </button>
                      </div>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
