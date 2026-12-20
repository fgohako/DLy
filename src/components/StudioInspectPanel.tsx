import { useMemo, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { conversionLabel, formatOptionLabel } from "../lib/format";
import { resolveTransition, springSnappy, tactileTap } from "../lib/motion";
import { formatTimestamp, parseTimestampToSecs } from "../lib/templates";
import type {
  ConversionTarget,
  InspectResult,
  MasteringOptions,
} from "../types/download";
import { ScissorsIcon, SlidersIcon, SubtitlesIcon } from "./Icons";

type StudioTab = "format" | "clipper" | "subtitles";

interface StudioInspectPanelProps {
  result: InspectResult;
  selectedFormatId: string;
  onFormatChange: (formatId: string) => void;
  convertTo: ConversionTarget;
  onConvertToChange: (target: ConversionTarget) => void;
  galleryFolder: string;
  onGalleryFolderChange: (value: string) => void;
  mastering: MasteringOptions;
  onMasteringChange: (next: MasteringOptions) => void;
  onTogglePlaylistMode?: (singleOnly: boolean) => void;
}

const PRESET_CHIPS: Array<{ id: ConversionTarget; label: string }> = [
  { id: "native", label: "Original" },
  { id: "mp4H264", label: "MP4 H.264" },
  { id: "mp4", label: "MP4 Fast" },
  { id: "mkv", label: "MKV" },
  { id: "webm", label: "WebM" },
  { id: "gif", label: "GIF" },
  { id: "mp3", label: "MP3 320k" },
  { id: "flac", label: "FLAC" },
  { id: "wav", label: "WAV" },
  { id: "opus", label: "Opus" },
  { id: "m4a", label: "M4A" },
];

const SPONSORBLOCK_CATS = [
  { id: "sponsor", label: "Sponsor" },
  { id: "selfpromo", label: "Self-Promo" },
  { id: "interaction", label: "Reminders" },
  { id: "intro", label: "Intro" },
  { id: "outro", label: "Outro" },
  { id: "music_offtopic", label: "Non-Music" },
];

export function StudioInspectPanel({
  result,
  selectedFormatId,
  onFormatChange,
  convertTo,
  onConvertToChange,
  galleryFolder,
  onGalleryFolderChange,
  mastering,
  onMasteringChange,
  onTogglePlaylistMode,
}: StudioInspectPanelProps) {
  const reduced = useReducedMotion();
  const [tab, setTab] = useState<StudioTab>("format");

  const formats = useMemo(() => {
    if (result.formats.length > 0) return result.formats;
    if (result.items.length === 1) return result.items[0].formats;
    return [];
  }, [result.formats, result.items]);

  const duration = result.durationSecs ?? 0;
  const chapters = result.chapters ?? [];
  const subtitles = result.subtitles ?? [];

  const sbSelected = useMemo(
    () =>
      new Set(
        (mastering.sponsorblockRemove ?? "")
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
      ),
    [mastering.sponsorblockRemove],
  );

  const subSelected = useMemo(
    () =>
      new Set(
        (mastering.subtitleLangs ?? "")
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
      ),
    [mastering.subtitleLangs],
  );

  const startSecs = mastering.clipStart ? parseTimestampToSecs(mastering.clipStart) ?? 0 : 0;
  const endSecs =
    mastering.clipEnd && duration > 0
      ? Math.min(duration, parseTimestampToSecs(mastering.clipEnd) ?? duration)
      : duration;

  function toggleSb(id: string) {
    const next = new Set(sbSelected);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    onMasteringChange({
      ...mastering,
      sponsorblockRemove: next.size > 0 ? Array.from(next).join(",") : undefined,
    });
  }

  function toggleSub(lang: string) {
    const next = new Set(subSelected);
    if (next.has(lang)) next.delete(lang);
    else next.add(lang);
    onMasteringChange({
      ...mastering,
      subtitleLangs: next.size > 0 ? Array.from(next).join(",") : undefined,
    });
  }

  const startPct = duration > 0 ? Math.min(100, Math.max(0, (startSecs / duration) * 100)) : 0;
  const endPct = duration > 0 ? Math.min(100, Math.max(startPct, (endSecs / duration) * 100)) : 100;

  return (
    <div className="studio-panel">
      <div className="studio-tab-row">
        <div className="pill-group" role="tablist" aria-label="Studio mastering options">
          {(
            [
              { id: "format" as const, label: "Format & Mastering", icon: <SlidersIcon size={13} /> },
              {
                id: "clipper" as const,
                label: `Clipper${chapters.length > 0 ? ` (${chapters.length})` : ""}`,
                icon: <ScissorsIcon size={13} />,
              },
              {
                id: "subtitles" as const,
                label: `Subs & Meta${subtitles.length > 0 ? ` (${subtitles.length})` : ""}`,
                icon: <SubtitlesIcon size={13} />,
              },
            ]
          ).map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={tab === item.id}
              className={`pill-btn ${tab === item.id ? "is-active" : ""}`}
              onClick={() => setTab(item.id)}
            >
              {tab === item.id && (
                <motion.span
                  layoutId="studio-tab-pill"
                  className="pill-indicator"
                  transition={resolveTransition(springSnappy, reduced)}
                />
              )}
              <span className="pill-label">
                {item.icon}
                <span>{item.label}</span>
              </span>
            </button>
          ))}
        </div>

        {(result.isPlaylistUrl || result.sourceUrl.includes("list=")) &&
          onTogglePlaylistMode && (
            <motion.button
              type="button"
              className="btn btn-sm"
              whileTap={tactileTap}
              onClick={() => onTogglePlaylistMode(!result.isCollection)}
            >
              {result.isCollection ? "Switch to Single Video" : "Expand Full Playlist"}
            </motion.button>
          )}
      </div>

      <AnimatePresence mode="wait">
        {tab === "format" && (
          <motion.div
            key="studio-format"
            className="studio-body"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={resolveTransition({ duration: 0.16 }, reduced)}
          >
            <div className="format-bar">
              <label className="field-label format-bar-field">
                <span>Quality / Stream</span>
                <select
                  className="select"
                  value={selectedFormatId}
                  onChange={(e) => onFormatChange(e.target.value)}
                  disabled={formats.length === 0}
                >
                  <option value="">Best native quality</option>
                  {formats.map((fmt) => (
                    <option key={fmt.formatId} value={fmt.formatId}>
                      {formatOptionLabel(fmt)}
                    </option>
                  ))}
                </select>
              </label>

              <label className="field-label format-bar-field">
                <span>Output Preset</span>
                <select
                  className="select"
                  value={convertTo}
                  onChange={(e) => onConvertToChange(e.target.value as ConversionTarget)}
                >
                  {PRESET_CHIPS.map((p) => (
                    <option key={p.id} value={p.id}>
                      {conversionLabel(p.id)}
                    </option>
                  ))}
                </select>
              </label>

              {(result.isCollection || result.items.length > 1) && (
                <label className="field-label format-bar-field">
                  <span>Collection Folder</span>
                  <input
                    type="text"
                    className="input"
                    placeholder="Subfolder name"
                    value={galleryFolder}
                    onChange={(e) => onGalleryFolderChange(e.target.value)}
                  />
                </label>
              )}
            </div>

            <div className="chip-strip" role="group" aria-label="Quick format presets">
              {PRESET_CHIPS.map((chip) => (
                <motion.button
                  key={chip.id}
                  type="button"
                  whileTap={tactileTap}
                  className={`chip-btn ${convertTo === chip.id ? "is-active" : ""}`}
                  onClick={() => onConvertToChange(chip.id)}
                >
                  {chip.label}
                </motion.button>
              ))}
            </div>
          </motion.div>
        )}

        {tab === "clipper" && (
          <motion.div
            key="studio-clipper"
            className="studio-body"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={resolveTransition({ duration: 0.16 }, reduced)}
          >
            <div className="clipper-row">
              <label className="field-label">
                <span>Clip Start</span>
                <input
                  type="text"
                  className="input mono tabular"
                  placeholder="00:00"
                  value={mastering.clipStart ?? ""}
                  onChange={(e) =>
                    onMasteringChange({
                      ...mastering,
                      clipStart: e.target.value || undefined,
                    })
                  }
                />
              </label>
              <label className="field-label">
                <span>Clip End</span>
                <input
                  type="text"
                  className="input mono tabular"
                  placeholder={duration > 0 ? formatTimestamp(duration) : "01:30"}
                  value={mastering.clipEnd ?? ""}
                  onChange={(e) =>
                    onMasteringChange({
                      ...mastering,
                      clipEnd: e.target.value || undefined,
                    })
                  }
                />
              </label>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                style={{ alignSelf: "end" }}
                onClick={() =>
                  onMasteringChange({
                    ...mastering,
                    clipStart: undefined,
                    clipEnd: undefined,
                  })
                }
              >
                Reset Range
              </button>
              <label className="inline-toggle" style={{ alignSelf: "end" }}>
                <input
                  type="checkbox"
                  checked={Boolean(mastering.splitChapters)}
                  onChange={(e) =>
                    onMasteringChange({ ...mastering, splitChapters: e.target.checked })
                  }
                />
                <span>Split by chapters</span>
              </label>
            </div>

            {duration > 0 && (
              <div className="clipper-timeline">
                <div className="clipper-track">
                  <div
                    className="clipper-selection"
                    style={{
                      left: `${startPct}%`,
                      width: `${Math.max(2, endPct - startPct)}%`,
                    }}
                  />
                  {chapters.map((ch, idx) => (
                    <span
                      key={`${ch.startTime}-${idx}`}
                      className="clipper-chapter-tick"
                      title={ch.title}
                      style={{ left: `${Math.min(99, (ch.startTime / duration) * 100)}%` }}
                    />
                  ))}
                </div>
                <div className="clipper-sliders">
                  <input
                    type="range"
                    min={0}
                    max={Math.floor(duration)}
                    value={Math.floor(startSecs)}
                    aria-label="Clip start slider"
                    onChange={(e) => {
                      const val = Math.min(Number(e.target.value), Math.max(0, Math.floor(endSecs) - 1));
                      onMasteringChange({ ...mastering, clipStart: formatTimestamp(val) });
                    }}
                  />
                  <input
                    type="range"
                    min={0}
                    max={Math.floor(duration)}
                    value={Math.floor(endSecs)}
                    aria-label="Clip end slider"
                    onChange={(e) => {
                      const val = Math.max(Number(e.target.value), Math.floor(startSecs) + 1);
                      onMasteringChange({ ...mastering, clipEnd: formatTimestamp(val) });
                    }}
                  />
                </div>
                <div className="clipper-range-meta tabular">
                  <span>{formatTimestamp(startSecs)}</span>
                  <span>
                    Duration: {formatTimestamp(Math.max(0, endSecs - startSecs))} / {formatTimestamp(duration)}
                  </span>
                  <span>{formatTimestamp(endSecs)}</span>
                </div>
              </div>
            )}

            {chapters.length > 0 && (
              <div className="chip-strip" aria-label="Chapters">
                {chapters.map((ch, idx) => (
                  <button
                    key={`${ch.title}-${idx}`}
                    type="button"
                    className="chip-btn tabular"
                    onClick={() =>
                      onMasteringChange({
                        ...mastering,
                        clipStart: formatTimestamp(ch.startTime),
                        clipEnd: formatTimestamp(ch.endTime),
                      })
                    }
                  >
                    {formatTimestamp(ch.startTime)} · {ch.title}
                  </button>
                ))}
              </div>
            )}

            <div className="studio-subgroup">
              <span className="field-caption">SponsorBlock Auto-Remove</span>
              <div className="chip-strip">
                {SPONSORBLOCK_CATS.map((cat) => (
                  <motion.button
                    key={cat.id}
                    type="button"
                    whileTap={tactileTap}
                    className={`chip-btn ${sbSelected.has(cat.id) ? "is-active" : ""}`}
                    onClick={() => toggleSb(cat.id)}
                  >
                    {cat.label}
                  </motion.button>
                ))}
              </div>
            </div>
          </motion.div>
        )}

        {tab === "subtitles" && (
          <motion.div
            key="studio-subtitles"
            className="studio-body"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={resolveTransition({ duration: 0.16 }, reduced)}
          >
            <div className="studio-subgroup">
              <span className="field-caption">Subtitles</span>
              {subtitles.length > 0 ? (
                <div className="chip-strip">
                  {subtitles.slice(0, 24).map((sub) => (
                    <motion.button
                      key={sub.lang}
                      type="button"
                      whileTap={tactileTap}
                      className={`chip-btn ${subSelected.has(sub.lang) ? "is-active" : ""}`}
                      onClick={() => toggleSub(sub.lang)}
                    >
                      {sub.lang.toUpperCase()}
                      {sub.isAuto ? " (auto)" : ""}
                    </motion.button>
                  ))}
                </div>
              ) : (
                <input
                  type="text"
                  className="input mono"
                  placeholder="Optional language codes (e.g. en,ar,ja)"
                  value={mastering.subtitleLangs ?? ""}
                  onChange={(e) =>
                    onMasteringChange({
                      ...mastering,
                      subtitleLangs: e.target.value || undefined,
                    })
                  }
                />
              )}
            </div>

            <div className="studio-toggles-row">
              <label className="inline-toggle">
                <input
                  type="checkbox"
                  checked={Boolean(mastering.embedSubs)}
                  onChange={(e) =>
                    onMasteringChange({ ...mastering, embedSubs: e.target.checked })
                  }
                />
                <span>Embed subtitles into container</span>
              </label>

              <label className="inline-toggle">
                <input
                  type="checkbox"
                  checked={mastering.embedMetadata ?? true}
                  onChange={(e) =>
                    onMasteringChange({ ...mastering, embedMetadata: e.target.checked })
                  }
                />
                <span>Embed metadata tags</span>
              </label>

              <label className="inline-toggle">
                <input
                  type="checkbox"
                  checked={mastering.embedThumbnail ?? true}
                  onChange={(e) =>
                    onMasteringChange({ ...mastering, embedThumbnail: e.target.checked })
                  }
                />
                <span>Embed cover thumbnail</span>
              </label>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
