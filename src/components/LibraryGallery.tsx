import { useMemo, useRef, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import {
  formatBytes,
  formatDimensions,
  formatDuration,
  formatShortDate,
  mediaKindLabel,
} from "../lib/format";
import { openMediaPath, revealMediaPath, toMediaSrc } from "../lib/ipc";
import { cappedStagger, resolveTransition, springSnappy, tactileTap } from "../lib/motion";
import type {
  CollectionRow,
  LibraryItemRow,
  LibrarySortOption,
  MediaKind,
  StorageBreakdown,
} from "../types/download";
import {
  AudioIcon,
  CheckIcon,
  ExternalIcon,
  FilmIcon,
  FolderIcon,
  GalleryIcon,
  ImageIcon,
  LayersIcon,
  PlusIcon,
  RefreshIcon,
  SearchIcon,
  StarIcon,
  TagIcon,
  TrashIcon,
} from "./Icons";

interface LibraryGalleryProps {
  items: LibraryItemRow[];
  collections: CollectionRow[];
  storage: StorageBreakdown | null;
  kindFilter: string;
  onKindFilterChange: (kind: string) => void;
  favoritesOnly: boolean;
  onFavoritesOnlyChange: (value: boolean) => void;
  activeTag: string;
  onActiveTagChange: (tag: string) => void;
  activeCollectionId: string;
  onActiveCollectionChange: (id: string) => void;
  search: string;
  onSearchChange: (search: string) => void;
  sort: LibrarySortOption;
  onSortChange: (sort: LibrarySortOption) => void;
  onOpenLightbox: (index: number) => void;
  onToggleFavorite: (id: string) => void;
  onDeleteItem: (id: string, deleteFile: boolean) => void;
  onBulkTag: (ids: string[], tag: string) => void;
  onBulkDelete: (ids: string[], deleteFiles: boolean) => void;
  onBulkMoveCollection: (ids: string[], collectionId: string | null) => void;
  onCreateCollection: (name: string) => void;
  onExportManifest: (format: "json" | "csv") => void;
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

function StorageBar({ storage }: { storage: StorageBreakdown }) {
  if (storage.totalBytes <= 0) return null;
  const segments = [
    { id: "video", label: "Video", bytes: storage.videoBytes, count: storage.videoCount, cls: "seg-video" },
    { id: "audio", label: "Audio", bytes: storage.audioBytes, count: storage.audioCount, cls: "seg-audio" },
    { id: "image", label: "Images", bytes: storage.imageBytes, count: storage.imageCount, cls: "seg-image" },
    { id: "gif", label: "GIFs", bytes: storage.gifBytes, count: storage.gifCount, cls: "seg-gif" },
  ].filter((s) => s.bytes > 0);

  return (
    <div className="storage-card">
      <div className="storage-card-top">
        <span className="storage-title">Local Archive Usage</span>
        <span className="panel-meta tabular">
          {formatBytes(storage.totalBytes)} across {storage.totalCount} file
          {storage.totalCount === 1 ? "" : "s"}
        </span>
      </div>
      <div className="storage-bar" role="img" aria-label="Storage breakdown by media type">
        {segments.map((seg) => (
          <div
            key={seg.id}
            className={`storage-seg ${seg.cls}`}
            style={{ width: `${Math.max(2, (seg.bytes / storage.totalBytes) * 100)}%` }}
            title={`${seg.label}: ${formatBytes(seg.bytes)} (${seg.count})`}
          />
        ))}
      </div>
      <div className="storage-legend tabular">
        {segments.map((seg) => (
          <span key={seg.id} className="storage-legend-item">
            <span className={`storage-dot ${seg.cls}`} />
            <span>{seg.label}</span>
            <span className="muted-inline">{formatBytes(seg.bytes)}</span>
          </span>
        ))}
      </div>
    </div>
  );
}

function HoverVideoCardMedia({
  item,
  thumbSrc,
}: {
  item: LibraryItemRow;
  thumbSrc?: string;
}) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [hovering, setHovering] = useState(false);
  const fullSrc = item.mediaKind === "video" && !item.fileMissing ? toMediaSrc(item.filePath) : undefined;

  return (
    <div
      className="media-hover-stage"
      onMouseEnter={() => {
        if (fullSrc) {
          setHovering(true);
          videoRef.current?.play().catch(() => {});
        }
      }}
      onMouseLeave={() => {
        setHovering(false);
        if (videoRef.current) {
          videoRef.current.pause();
          videoRef.current.currentTime = 0;
        }
      }}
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
          <span>{item.fileMissing ? "File missing" : mediaKindLabel(item.mediaKind)}</span>
        </div>
      )}
      {hovering && fullSrc && (
        <video
          ref={videoRef}
          className="media-hover-video"
          src={fullSrc}
          muted
          loop
          playsInline
          autoPlay
        />
      )}
    </div>
  );
}

export function LibraryGallery({
  items,
  collections,
  storage,
  kindFilter,
  onKindFilterChange,
  favoritesOnly,
  onFavoritesOnlyChange,
  activeTag,
  onActiveTagChange,
  activeCollectionId,
  onActiveCollectionChange,
  search,
  onSearchChange,
  sort,
  onSortChange,
  onOpenLightbox,
  onToggleFavorite,
  onDeleteItem,
  onBulkTag,
  onBulkDelete,
  onBulkMoveCollection,
  onCreateCollection,
  onExportManifest,
  onRefreshMissing,
  onPruneMissing,
  refreshing,
}: LibraryGalleryProps) {
  const reduced = useReducedMotion();
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [selectMode, setSelectMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [bulkTagInput, setBulkTagInput] = useState("");
  const [newCollectionOpen, setNewCollectionOpen] = useState(false);
  const [newCollectionName, setNewCollectionName] = useState("");

  const missingCount = useMemo(
    () => items.filter((item) => item.fileMissing).length,
    [items],
  );

  const allTags = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of items) {
      for (const tag of item.tags ?? []) {
        counts.set(tag, (counts.get(tag) ?? 0) + 1);
      }
    }
    return Array.from(counts.entries()).sort((a, b) => b[1] - a[1]).slice(0, 14);
  }, [items]);

  function toggleSelect(id: string) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function handleCreateCollection() {
    const name = newCollectionName.trim();
    if (!name) return;
    onCreateCollection(name);
    setNewCollectionName("");
    setNewCollectionOpen(false);
  }

  const chosenIds = Array.from(selectedIds);

  return (
    <section className="panel" aria-label="Downloaded media library">
      <div className="panel-header queue-header-wrap">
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
              {kindFilter === tab.id && (
                <motion.span
                  layoutId="library-kind-pill"
                  className="pill-indicator"
                  transition={resolveTransition(springSnappy, reduced)}
                />
              )}
              <span className="pill-label">{tab.label}</span>
            </button>
          ))}
          <button
            type="button"
            className={`pill-btn ${favoritesOnly ? "is-active" : ""}`}
            aria-pressed={favoritesOnly}
            onClick={() => onFavoritesOnlyChange(!favoritesOnly)}
            title="Show starred items only"
          >
            <span className="pill-label">
              <StarIcon size={13} filled={favoritesOnly} />
              <span>Starred</span>
            </span>
          </button>
        </div>

        <div className="intake-controls">
          <div className="url-input-wrap" style={{ minWidth: 190 }}>
            <span className="url-input-icon">
              <SearchIcon size={14} />
            </span>
            <input
              type="search"
              className="input"
              style={{ paddingLeft: 34, width: "100%" }}
              aria-label="Search library"
              placeholder="Search title, site, or tag..."
              value={search}
              onChange={(e) => onSearchChange(e.target.value)}
            />
          </div>

          <select
            className="select select-sm"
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
            className={`btn btn-sm ${selectMode ? "btn-primary" : ""}`}
            onClick={() => {
              setSelectMode((prev) => !prev);
              setSelectedIds(new Set());
            }}
          >
            <CheckIcon size={13} />
            <span>{selectMode ? "Done" : "Select"}</span>
          </button>

          <button
            type="button"
            className="btn btn-sm"
            disabled={refreshing}
            onClick={onRefreshMissing}
            title="Check library files on disk"
          >
            <RefreshIcon size={14} />
            <span>{refreshing ? "Checking..." : "Verify"}</span>
          </button>

          {missingCount > 0 && (
            <button
              type="button"
              className="btn btn-sm btn-danger"
              onClick={onPruneMissing}
            >
              Prune ({missingCount})
            </button>
          )}
        </div>
      </div>

      <div className="panel-body">
        {storage && <StorageBar storage={storage} />}

        <div className="library-filter-strip">
          <div className="chip-strip">
            <span className="filter-label">
              <LayersIcon size={12} /> Collections:
            </span>
            <button
              type="button"
              className={`chip-btn ${activeCollectionId === "all" ? "is-active" : ""}`}
              onClick={() => onActiveCollectionChange("all")}
            >
              All
            </button>
            {collections.map((c) => (
              <button
                key={c.id}
                type="button"
                className={`chip-btn ${activeCollectionId === c.id ? "is-active" : ""}`}
                onClick={() => onActiveCollectionChange(c.id)}
              >
                {c.name} <span className="tabular muted-inline">({c.itemCount})</span>
              </button>
            ))}
            {newCollectionOpen ? (
              <span className="inline-creator">
                <input
                  type="text"
                  className="input input-xs"
                  placeholder="Collection name"
                  value={newCollectionName}
                  onChange={(e) => setNewCollectionName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") handleCreateCollection();
                    if (e.key === "Escape") setNewCollectionOpen(false);
                  }}
                />
                <button type="button" className="btn btn-sm btn-primary" onClick={handleCreateCollection}>
                  Add
                </button>
              </span>
            ) : (
              <button
                type="button"
                className="chip-btn"
                onClick={() => setNewCollectionOpen(true)}
              >
                <PlusIcon size={12} /> New
              </button>
            )}
          </div>

          {allTags.length > 0 && (
            <div className="chip-strip">
              <span className="filter-label">
                <TagIcon size={12} /> Tags:
              </span>
              {activeTag && (
                <button
                  type="button"
                  className="chip-btn is-active"
                  onClick={() => onActiveTagChange("")}
                >
                  #{activeTag} ×
                </button>
              )}
              {allTags
                .filter(([t]) => t !== activeTag)
                .map(([tag, count]) => (
                  <button
                    key={tag}
                    type="button"
                    className="chip-btn"
                    onClick={() => onActiveTagChange(tag)}
                  >
                    #{tag} <span className="tabular muted-inline">{count}</span>
                  </button>
                ))}
            </div>
          )}
        </div>

        <AnimatePresence>
          {selectMode && chosenIds.length > 0 && (
            <motion.div
              key="bulk-bar"
              className="bulk-action-bar"
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: 8 }}
              transition={resolveTransition(springSnappy, reduced)}
            >
              <strong className="tabular">{chosenIds.length} selected</strong>
              <span className="inline-creator">
                <input
                  type="text"
                  className="input input-xs"
                  placeholder="Add tag..."
                  value={bulkTagInput}
                  onChange={(e) => setBulkTagInput(e.target.value)}
                />
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    if (bulkTagInput.trim()) {
                      onBulkTag(chosenIds, bulkTagInput.trim());
                      setBulkTagInput("");
                    }
                  }}
                >
                  Apply tag
                </button>
              </span>
              <select
                className="select select-sm"
                defaultValue=""
                aria-label="Move selected to collection"
                onChange={(e) => {
                  onBulkMoveCollection(chosenIds, e.target.value || null);
                  e.target.value = "";
                }}
              >
                <option value="">Move to collection…</option>
                {collections.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.name}
                  </option>
                ))}
              </select>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onExportManifest("json")}
              >
                Export JSON
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onExportManifest("csv")}
              >
                Export CSV
              </button>
              <button
                type="button"
                className="btn btn-sm btn-danger"
                onClick={() => {
                  onBulkDelete(chosenIds, true);
                  setSelectedIds(new Set());
                }}
              >
                Delete ({chosenIds.length})
              </button>
            </motion.div>
          )}
        </AnimatePresence>

        {items.length === 0 ? (
          <div className="empty-state">
            <span className="empty-icon">
              <GalleryIcon size={20} />
            </span>
            <h3 className="empty-title">
              {search.trim() || kindFilter !== "all" || favoritesOnly || activeTag || activeCollectionId !== "all"
                ? "No matching library items"
                : "Your local media archive is empty"}
            </h3>
            <p className="empty-desc">
              {search.trim() || kindFilter !== "all" || favoritesOnly || activeTag || activeCollectionId !== "all"
                ? "Try clearing your active filters or search text."
                : "Completed downloads appear here with cached thumbnails, hover previews, tags, collections, and an in-app lightbox."}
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
              const isSelected = selectedIds.has(item.id);

              return (
                <motion.article
                  key={item.id}
                  layout
                  initial={reduced ? { opacity: 0 } : { opacity: 0, y: 10 }}
                  animate={{ opacity: 1, y: 0 }}
                  transition={
                    reduced
                      ? { duration: 0.01 }
                      : { duration: 0.2, delay: cappedStagger(idx) }
                  }
                  className={`media-card ${item.fileMissing ? "is-missing" : ""} ${isSelected ? "is-selected" : ""}`}
                >
                  <motion.div
                    className="media-thumb-box"
                    layoutId={selectMode ? undefined : `library-media-${item.id}`}
                  >
                    <button
                      type="button"
                      className="media-thumb-btn"
                      aria-label={selectMode ? `Select ${item.title}` : `Preview ${item.title}`}
                      onClick={() => (selectMode ? toggleSelect(item.id) : onOpenLightbox(idx))}
                    >
                      <HoverVideoCardMedia item={item} thumbSrc={thumbSrc} />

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

                      <div className="media-corner-tr">
                        {selectMode ? (
                          <span className={`media-select-check ${isSelected ? "is-checked" : ""}`}>
                            {isSelected ? <CheckIcon size={14} /> : null}
                          </span>
                        ) : item.fileMissing ? (
                          <span className="tag tag-danger">Missing</span>
                        ) : null}
                      </div>

                      {(duration || dims) && (
                        <div className="media-corner-br">
                          <span className="media-badge-overlay tabular">{duration || dims}</span>
                        </div>
                      )}
                    </button>
                  </motion.div>

                  <div className="media-card-body">
                    <div className="media-card-title-row">
                      <div className="media-card-title" title={item.title}>
                        {item.title}
                      </div>
                      <motion.button
                        type="button"
                        whileTap={tactileTap}
                        className={`fav-btn ${item.isFavorite ? "is-fav" : ""}`}
                        aria-label={item.isFavorite ? "Unstar item" : "Star item"}
                        onClick={() => onToggleFavorite(item.id)}
                      >
                        <StarIcon size={14} filled={Boolean(item.isFavorite)} />
                      </motion.button>
                    </div>

                    <div className="media-card-meta tabular">
                      <span>{item.site || formatShortDate(item.createdAt)}</span>
                      <span>
                        {item.fileSize ? formatBytes(item.fileSize) : formatShortDate(item.createdAt)}
                      </span>
                    </div>

                    {item.tags && item.tags.length > 0 && (
                      <div className="card-tag-row">
                        {item.tags.slice(0, 3).map((t) => (
                          <button
                            key={t}
                            type="button"
                            className="mini-tag"
                            onClick={() => onActiveTagChange(t)}
                          >
                            #{t}
                          </button>
                        ))}
                      </div>
                    )}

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
                          Delete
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
                            <motion.button
                              type="button"
                              whileTap={tactileTap}
                              className="icon-btn"
                              title="Open with system default app"
                              aria-label="Open file externally"
                              onClick={() => openMediaPath(item.filePath)}
                            >
                              <ExternalIcon size={14} />
                            </motion.button>
                            <motion.button
                              type="button"
                              whileTap={tactileTap}
                              className="icon-btn"
                              title="Reveal in folder"
                              aria-label="Reveal file in folder"
                              onClick={() => revealMediaPath(item.filePath)}
                            >
                              <FolderIcon size={14} />
                            </motion.button>
                          </>
                        )}
                        <motion.button
                          type="button"
                          whileTap={tactileTap}
                          className="icon-btn"
                          title="Delete item"
                          aria-label={`Delete ${item.title}`}
                          onClick={() => setConfirmDeleteId(item.id)}
                        >
                          <TrashIcon size={14} />
                        </motion.button>
                      </div>
                    )}
                  </div>
                </motion.article>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
