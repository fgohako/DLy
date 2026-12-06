import { useMemo, useState } from "react";
import {
  formatBytes,
  formatDimensions,
  formatDuration,
  mediaKindLabel,
  tierLabel,
} from "../lib/format";
import type {
  ConversionTarget,
  InspectItem,
  InspectResult,
  MediaKind,
} from "../types/download";
import { FormatPicker } from "./FormatPicker";
import {
  AlertIcon,
  AudioIcon,
  CheckIcon,
  DownloadIcon,
  FilmIcon,
  ImageIcon,
} from "./Icons";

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
  onDownloadSelected,
  downloading,
}: MediaPickerGridProps) {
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

  const singleFormats = useMemo(() => {
    if (result.formats.length > 0) return result.formats;
    if (result.items.length === 1) return result.items[0].formats;
    return [];
  }, [result.formats, result.items]);

  return (
    <section className="panel" aria-label="Inspected media picker">
      <div className="panel-header">
        <div className="panel-title-block">
          <h2 className="panel-title">{result.title || result.sourceUrl}</h2>
          <div className="panel-meta">
            <span className="tag tag-accent">{tierLabel(result.tier)}</span>
            <span>{result.site}</span>
            <span className="tabular">{result.items.length} detected</span>
            {result.durationSecs ? (
              <span className="tabular">{formatDuration(result.durationSecs)}</span>
            ) : null}
          </div>
        </div>

        <button
          type="button"
          className="btn btn-primary"
          disabled={selectedCount === 0 || downloading}
          onClick={onDownloadSelected}
        >
          <DownloadIcon size={15} />
          <span className="tabular">
            {downloading
              ? "Queueing..."
              : `Download Selected (${selectedCount})`}
          </span>
        </button>
      </div>

      <div className="panel-body">
        {result.warnings.length > 0 && (
          <div className="warning-banner" role="status">
            <AlertIcon size={16} />
            <div>{result.warnings.join(" · ")}</div>
          </div>
        )}

        <FormatPicker
          formats={singleFormats}
          selectedFormatId={selectedFormatId}
          onFormatChange={onFormatChange}
          convertTo={convertTo}
          onConvertToChange={onConvertToChange}
          isCollection={result.isCollection || result.items.length > 1}
          galleryFolder={galleryFolder}
          onGalleryFolderChange={onGalleryFolderChange}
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
                <span>{kind === "all" ? "All" : mediaKindLabel(kind)}</span>
                <span className="tabular">({counts[kind]})</span>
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
          {visibleItems.map((item) => (
            <PickerCard
              key={item.id}
              item={item}
              selected={selectedIds.has(item.id)}
              onToggle={() => onToggleItem(item.id)}
            />
          ))}
        </div>
      </div>
    </section>
  );
}

function PickerCard({
  item,
  selected,
  onToggle,
}: {
  item: InspectItem;
  selected: boolean;
  onToggle: () => void;
}) {
  const dims = formatDimensions(item.width, item.height);
  const duration = formatDuration(item.durationSecs);

  return (
    <article className={`media-card ${selected ? "is-selected" : ""}`}>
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
              <span className="media-badge-overlay">{duration || dims}</span>
            </div>
          )}
        </button>
      </div>

      <div className="media-card-body">
        <div className="media-card-title" title={item.title || item.url}>
          {item.title || `Item #${item.index + 1}`}
        </div>
        <div className="media-card-meta">
          <span>#{item.index + 1}</span>
          <span>
            {item.filesizeApprox
              ? formatBytes(item.filesizeApprox)
              : dims || item.mediaKind}
          </span>
        </div>
      </div>
    </article>
  );
}
