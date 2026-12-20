import { useMemo, useState } from "react";
import { motion, useReducedMotion } from "motion/react";
import {
  formatBytes,
  formatDimensions,
  formatDuration,
  mediaKindLabel,
  tierLabel,
} from "../lib/format";
import { cappedStagger, resolveTransition, springSnappy, tactileTap } from "../lib/motion";
import type {
  ConversionTarget,
  InspectItem,
  InspectResult,
  LibraryItemRow,
  MasteringOptions,
  MediaKind,
} from "../types/download";
import {
  AlertIcon,
  AudioIcon,
  CheckIcon,
  DownloadIcon,
  FilmIcon,
  ImageIcon,
} from "./Icons";
import { StudioInspectPanel } from "./StudioInspectPanel";

interface MediaPickerGridProps {
  result: InspectResult;
  selectedIds: Set<string>;
  onToggleItem: (id: string) => void;
  onSelectVisible: (ids: string[]) => void;
  onDeselectVisible: (ids: string[]) => void;
  selectedFormatId: string;
  onFormatChange: (formatId: string) => void;
  convertTo: ConversionTarget;
  onConvertToChange: (target: ConversionTarget) => void;
  galleryFolder: string;
  onGalleryFolderChange: (value: string) => void;
  mastering: MasteringOptions;
  onMasteringChange: (next: MasteringOptions) => void;
  duplicateItem?: LibraryItemRow | null;
  onOpenExistingDuplicate?: (item: LibraryItemRow) => void;
  onTogglePlaylistMode?: (singleOnly: boolean) => void;
  onDownloadSelected: () => void;
  downloading: boolean;
}

type KindFilter = "all" | MediaKind;

function KindIcon({ kind }: { kind: MediaKind }) {
  switch (kind) {
    case "video":
      return <FilmIcon size={24} />;
    case "audio":
      return <AudioIcon size={24} />;
    case "gif":
    case "image":
      return <ImageIcon size={24} />;
  }
}

export function MediaPickerGrid({
  result,
  selectedIds,
  onToggleItem,
  onSelectVisible,
  onDeselectVisible,
  selectedFormatId,
  onFormatChange,
  convertTo,
  onConvertToChange,
  galleryFolder,
  onGalleryFolderChange,
  mastering,
  onMasteringChange,
  duplicateItem,
  onOpenExistingDuplicate,
  onTogglePlaylistMode,
  onDownloadSelected,
  downloading,
}: MediaPickerGridProps) {
  const reduced = useReducedMotion();
  const [filter, setFilter] = useState<KindFilter>("all");

  const counts = useMemo(() => {
    const map: Record<KindFilter, number> = {
      all: result.items.length,
      video: 0,
      image: 0,
      gif: 0,
      audio: 0,
    };
    for (const item of result.items) {
      map[item.mediaKind] = (map[item.mediaKind] ?? 0) + 1;
    }
    return map;
  }, [result.items]);

  const visibleItems = useMemo(() => {
    if (filter === "all") return result.items;
    return result.items.filter((item) => item.mediaKind === filter);
  }, [result.items, filter]);

  const visibleIds = useMemo(() => visibleItems.map((item) => item.id), [visibleItems]);
  const selectedCount = selectedIds.size;
  const availableFilters = (["all", "video", "image", "gif", "audio"] as KindFilter[]).filter(
    (k) => k === "all" || counts[k] > 0,
  );

  return (
    <motion.section
      className="panel"
      aria-label="Inspected media picker"
      initial={reduced ? { opacity: 0 } : { opacity: 0, y: 12, scale: 0.992 }}
      animate={reduced ? { opacity: 1 } : { opacity: 1, y: 0, scale: 1 }}
      transition={resolveTransition(springSnappy, reduced)}
    >
      <div className="panel-header">
        <div className="panel-title-block">
          <h2 className="panel-title">{result.title || result.sourceUrl}</h2>
          <div className="panel-meta">
            <span className="tag tag-accent">{tierLabel(result.tier)}</span>
            <span>{result.site}</span>
            {result.uploader && <span>{result.uploader}</span>}
            <span className="tabular">{result.items.length} detected</span>
            {result.durationSecs ? (
              <span className="tabular">{formatDuration(result.durationSecs)}</span>
            ) : null}
          </div>
        </div>

        <motion.button
          type="button"
          className="btn btn-primary"
          disabled={selectedCount === 0 || downloading}
          whileTap={tactileTap}
          onClick={onDownloadSelected}
        >
          <DownloadIcon size={15} />
          <span className="tabular">
            {downloading
              ? "Queueing..."
              : `Download Selected (${selectedCount})`}
          </span>
        </motion.button>
      </div>

      <div className="panel-body">
        {duplicateItem && (
          <div className="warning-banner" role="status">
            <AlertIcon size={16} />
            <div className="banner-inline-row">
              <span>
                <strong>Already in Library:</strong> {duplicateItem.title}
              </span>
              {onOpenExistingDuplicate && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => onOpenExistingDuplicate(duplicateItem)}
                >
                  Open Existing
                </button>
              )}
            </div>
          </div>
        )}

        {result.warnings.length > 0 && (
          <div className="warning-banner" role="status">
            <AlertIcon size={16} />
            <div>{result.warnings.join(" · ")}</div>
          </div>
        )}

        <StudioInspectPanel
          result={result}
          selectedFormatId={selectedFormatId}
          onFormatChange={onFormatChange}
          convertTo={convertTo}
          onConvertToChange={onConvertToChange}
          galleryFolder={galleryFolder}
          onGalleryFolderChange={onGalleryFolderChange}
          mastering={mastering}
          onMasteringChange={onMasteringChange}
          onTogglePlaylistMode={onTogglePlaylistMode}
        />

        <div className="toolbar-row">
          <div className="pill-group" role="tablist" aria-label="Filter inspected media">
            {availableFilters.map((kind) => (
              <button
                key={kind}
                type="button"
                role="tab"
                aria-selected={filter === kind}
                className={`pill-btn ${filter === kind ? "is-active" : ""}`}
                onClick={() => setFilter(kind)}
              >
                {filter === kind && (
                  <motion.span
                    layoutId="inspect-filter-pill"
                    className="pill-indicator"
                    transition={resolveTransition(springSnappy, reduced)}
                  />
                )}
                <span className="pill-label">
                  <span>{kind === "all" ? "All" : mediaKindLabel(kind)}</span>
                  <span className="tabular">({counts[kind]})</span>
                </span>
              </button>
            ))}
          </div>

          <div className="intake-controls">
            <button
              type="button"
              className="btn btn-sm"
              disabled={visibleIds.length === 0}
              onClick={() => onSelectVisible(visibleIds)}
            >
              Select all
            </button>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              disabled={selectedCount === 0}
              onClick={() => onDeselectVisible(visibleIds)}
            >
              Clear selection
            </button>
          </div>
        </div>

        <div className="media-grid">
          {visibleItems.map((item, idx) => (
            <PickerCard
              key={item.id}
              item={item}
              index={idx}
              reduced={Boolean(reduced)}
              selected={selectedIds.has(item.id)}
              onToggle={() => onToggleItem(item.id)}
            />
          ))}
        </div>
      </div>
    </motion.section>
  );
}

function PickerCard({
  item,
  index,
  reduced,
  selected,
  onToggle,
}: {
  item: InspectItem;
  index: number;
  reduced: boolean;
  selected: boolean;
  onToggle: () => void;
}) {
  const dims = formatDimensions(item.width, item.height);
  const duration = formatDuration(item.durationSecs);

  return (
    <motion.article
      className={`media-card ${selected ? "is-selected" : ""}`}
      initial={reduced ? { opacity: 0 } : { opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={
        reduced
          ? { duration: 0.01 }
          : { duration: 0.2, delay: cappedStagger(index) }
      }
      whileTap={tactileTap}
    >
      <div className="media-thumb-box">
        <button
          type="button"
          className="media-thumb-btn"
          aria-pressed={selected}
          aria-label={`${selected ? "Deselect" : "Select"} ${item.title || item.url}`}
          onClick={onToggle}
        >
          {item.thumbnail ? (
            <img
              className="media-thumb-img"
              src={item.thumbnail}
              alt={item.title || "Media preview"}
              loading="lazy"
            />
          ) : (
            <div className="media-thumb-fallback">
              <KindIcon kind={item.mediaKind} />
              <span>{mediaKindLabel(item.mediaKind)}</span>
            </div>
          )}

          <div className="media-corner-tl">
            <span className="media-badge-overlay">{mediaKindLabel(item.mediaKind)}</span>
            {item.ext && (
              <span className="media-badge-overlay">{item.ext.toUpperCase()}</span>
            )}
          </div>

          <div className="media-corner-tr">
            <span className={`media-select-check ${selected ? "is-checked" : ""}`}>
              {selected ? <CheckIcon size={14} /> : null}
            </span>
          </div>

          {(duration || dims) && (
            <div className="media-corner-br">
              <span className="media-badge-overlay tabular">{duration || dims}</span>
            </div>
          )}
        </button>
      </div>

      <div className="media-card-body">
        <div className="media-card-title" title={item.title || item.url}>
          {item.title || `Item #${item.index + 1}`}
        </div>
        <div className="media-card-meta tabular">
          <span>#{item.index + 1}</span>
          <span>
            {item.filesizeApprox
              ? formatBytes(item.filesizeApprox)
              : dims || item.mediaKind}
          </span>
        </div>
      </div>
    </motion.article>
  );
}
