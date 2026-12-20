import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { formatBytes } from "../lib/format";
import { resolveTransition, springLayout, springSnappy, tactileTap } from "../lib/motion";
import type { BinaryProgressEvent, BinaryStatus } from "../types/download";
import { AlertIcon, CheckCircleIcon, RefreshIcon } from "./Icons";

interface DependencyBannerProps {
  binaries: BinaryStatus[];
  progressMap: Record<string, BinaryProgressEvent>;
  dismissed: boolean;
  onDismiss: () => void;
  onRetryTool: (toolId: string) => void;
  onOpenSettingsEngines: () => void;
}

function stageText(stage: string): string {
  switch (stage) {
    case "checking":
      return "Checking release…";
    case "downloading":
      return "Downloading…";
    case "verifying":
      return "Verifying SHA-256…";
    case "extracting":
      return "Extracting…";
    case "ready":
      return "Ready";
    case "error":
      return "Failed";
    default:
      return stage;
  }
}

export function DependencyBanner({
  binaries,
  progressMap,
  dismissed,
  onDismiss,
  onRetryTool,
  onOpenSettingsEngines,
}: DependencyBannerProps) {
  const reduced = useReducedMotion();
  const entries = Object.values(progressMap);
  const activeEntries = entries.filter(
    (e) => e.stage !== "ready" && e.stage !== "error",
  );
  const errorEntries = entries.filter((e) => e.stage === "error");
  const missingBins = binaries.filter(
    (b) => b.source === "missing" && !b.satisfiesVia && !progressMap[b.id],
  );
  const allReady =
    binaries.length > 0 &&
    activeEntries.length === 0 &&
    errorEntries.length === 0 &&
    missingBins.length === 0;

  if (dismissed && activeEntries.length === 0 && errorEntries.length === 0) {
    return null;
  }
  if (
    binaries.length === 0 &&
    activeEntries.length === 0 &&
    errorEntries.length === 0
  ) {
    return null;
  }

  return (
    <AnimatePresence mode="popLayout">
      {allReady ? (
        <motion.div
          key="engines-ready-pill"
          layout
          initial={{ opacity: 0, y: -8, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: -8, scale: 0.96 }}
          transition={resolveTransition(springSnappy, reduced)}
          className="bootstrap-ready-row"
        >
          <motion.button
            type="button"
            className="bootstrap-ready-pill"
            whileTap={tactileTap}
            onClick={onOpenSettingsEngines}
            title="View managed engine versions"
          >
            <CheckCircleIcon size={13} />
            <span>Engines Ready</span>
            <span className="tabular muted-inline">
              {binaries.filter((b) => b.source !== "missing" || b.satisfiesVia).length}/
              {binaries.length}
            </span>
          </motion.button>
          <button
            type="button"
            className="btn btn-sm btn-ghost"
            onClick={onDismiss}
            aria-label="Hide engine status pill"
          >
            Hide
          </button>
        </motion.div>
      ) : (
        <motion.section
          key="engines-bootstrap-hud"
          layout
          initial={{ opacity: 0, y: -12 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -10, scale: 0.98 }}
          transition={resolveTransition(springLayout, reduced)}
          className="bootstrap-hud"
          aria-live="polite"
          aria-label="Engine dependency setup"
        >
          <div className="bootstrap-hud-head">
            <div>
              <strong className="bootstrap-hud-title">
                {errorEntries.length > 0 && activeEntries.length === 0
                  ? "Engine setup needs attention"
                  : "Auto-installing media engines"}
              </strong>
              <span className="panel-meta">
                Runs automatically in the background with SHA-256 verification
              </span>
            </div>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={onOpenSettingsEngines}
            >
              Details
            </button>
          </div>

          <div className="bootstrap-tool-grid">
            {activeEntries.map((ev) => {
              const pct = Math.max(0, Math.min(100, ev.percent || 0));
              return (
                <motion.div
                  key={ev.tool}
                  layout
                  className="bootstrap-tool-card"
                  initial={{ opacity: 0, scale: 0.97 }}
                  animate={{ opacity: 1, scale: 1 }}
                  transition={resolveTransition(springSnappy, reduced)}
                >
                  <div className="bootstrap-tool-top">
                    <span className="mono">{ev.tool}</span>
                    <span className="panel-meta tabular">
                      {stageText(ev.stage)}
                      {ev.stage === "downloading" && ev.bytesTotal
                        ? ` · ${pct.toFixed(0)}%`
                        : ""}
                    </span>
                  </div>
                  <div className="progress-track" aria-hidden="true">
                    <motion.div
                      className="progress-fill"
                      initial={false}
                      animate={{ scaleX: ev.stage === "downloading" ? pct / 100 : 1 }}
                      transition={resolveTransition(springSnappy, reduced)}
                      style={{ transformOrigin: "left center", width: "100%" }}
                    />
                  </div>
                  <div className="bootstrap-tool-meta tabular">
                    <span>
                      {ev.bytesDownloaded > 0
                        ? `${formatBytes(ev.bytesDownloaded)}${ev.bytesTotal ? ` / ${formatBytes(ev.bytesTotal)}` : ""}`
                        : "Preparing…"}
                    </span>
                    <span>{ev.speed || ""}</span>
                  </div>
                </motion.div>
              );
            })}

            {errorEntries.map((ev) => (
              <motion.div
                key={ev.tool}
                layout
                className="bootstrap-tool-card is-error"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
              >
                <div className="bootstrap-tool-top">
                  <span className="mono" style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
                    <AlertIcon size={13} />
                    {ev.tool}
                  </span>
                  <motion.button
                    type="button"
                    className="btn btn-sm"
                    whileTap={tactileTap}
                    onClick={() => onRetryTool(ev.tool)}
                  >
                    <RefreshIcon size={12} />
                    <span>Retry</span>
                  </motion.button>
                </div>
                <div className="bootstrap-err-msg">{ev.error || "Download failed"}</div>
              </motion.div>
            ))}

            {missingBins.map((b) => (
              <div key={b.id} className="bootstrap-tool-card">
                <div className="bootstrap-tool-top">
                  <span className="mono">{b.id}</span>
                  <motion.button
                    type="button"
                    className="btn btn-sm"
                    whileTap={tactileTap}
                    onClick={() => onRetryTool(b.id)}
                  >
                    Install
                  </motion.button>
                </div>
                <div className="panel-meta">{b.requiredFor}</div>
              </div>
            ))}
          </div>
        </motion.section>
      )}
    </AnimatePresence>
  );
}
