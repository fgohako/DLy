import { useMemo, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import {
  formatBytes,
  isActiveJobStatus,
  isTerminalJobStatus,
  mediaKindLabel,
  parseBackendError,
  statusLabel,
  tierLabel,
} from "../lib/format";
import { getJobLogs, openMediaPath, revealMediaPath } from "../lib/ipc";
import { resolveTransition, springLayout, springSnappy, tactileTap } from "../lib/motion";
import {
  formatSpeedBps,
  isAuthErrorCodeOrMessage,
  parseSpeedToBps,
} from "../lib/templates";
import type { BrowserTargetStatus, DownloadStatus, JobRow } from "../types/download";
import {
  ArrowUpIcon,
  CloseIcon,
  ExternalIcon,
  FolderIcon,
  KeyIcon,
  PauseIcon,
  PlayIcon,
  QueueIcon,
  RefreshIcon,
  TerminalIcon,
  TrashIcon,
} from "./Icons";

interface DownloadQueueProps {
  jobs: JobRow[];
  speedHistory: Record<string, number[]>;
  liveLogs: Record<string, string[]>;
  speedLimitKbps: number;
  detectedBrowsers: BrowserTargetStatus[];
  onSpeedLimitChange: (kbps: number) => void;
  onPause: (jobId: string) => void;
  onCancel: (jobId: string) => void;
  onRetry: (jobId: string) => void;
  onRetryWithBrowserCookies: (job: JobRow, browserId: string) => void;
  onDelete: (jobId: string) => void;
  onMoveToTop: (jobId: string) => void;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onRetryAllFailed: () => void;
  onClearFinished: () => void;
}

type QueueFilter = "all" | "active" | "paused" | "finished";

function statusTagClass(status: DownloadStatus): string {
  switch (status) {
    case "completed":
      return "tag tag-success";
    case "failed":
      return "tag tag-danger";
    case "paused":
    case "cancelled":
      return "tag tag-warning";
    case "downloading":
    case "merging":
    case "converting":
      return "tag tag-accent";
    default:
      return "tag";
  }
}

function SpeedSparkline({ samples }: { samples: number[] }) {
  if (samples.length < 2) return null;
  const max = Math.max(...samples, 1);
  const w = 96;
  const h = 22;
  const pts = samples
    .map((val, idx) => {
      const x = (idx / Math.max(1, samples.length - 1)) * w;
      const y = h - 2 - (val / max) * (h - 4);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <svg
      className="sparkline"
      width={w}
      height={h}
      viewBox={`0 0 ${w} ${h}`}
      aria-hidden="true"
    >
      <polyline points={pts} fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinejoin="round" strokeLinecap="round" />
    </svg>
  );
}

export function DownloadQueue({
  jobs,
  speedHistory,
  liveLogs,
  speedLimitKbps,
  detectedBrowsers,
  onSpeedLimitChange,
  onPause,
  onCancel,
  onRetry,
  onRetryWithBrowserCookies,
  onDelete,
  onMoveToTop,
  onPauseAll,
  onResumeAll,
  onRetryAllFailed,
  onClearFinished,
}: DownloadQueueProps) {
  const reduced = useReducedMotion();
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [expandedLogs, setExpandedLogs] = useState<Set<string>>(new Set());
  const [fetchedLogs, setFetchedLogs] = useState<Record<string, string[]>>({});

  const activeCount = useMemo(
    () => jobs.filter((j) => isActiveJobStatus(j.status)).length,
    [jobs],
  );
  const pausedCount = useMemo(
    () => jobs.filter((j) => j.status === "paused").length,
    [jobs],
  );
  const failedCount = useMemo(
    () => jobs.filter((j) => j.status === "failed").length,
    [jobs],
  );
  const finishedCount = useMemo(
    () => jobs.filter((j) => isTerminalJobStatus(j.status)).length,
    [jobs],
  );

  const aggregateBps = useMemo(() => {
    return jobs
      .filter((j) => j.status === "downloading")
      .reduce((sum, j) => sum + parseSpeedToBps(j.speed), 0);
  }, [jobs]);

  const visibleJobs = useMemo(() => {
    switch (filter) {
      case "active":
        return jobs.filter((j) => isActiveJobStatus(j.status));
      case "paused":
        return jobs.filter((j) => j.status === "paused");
      case "finished":
        return jobs.filter((j) => isTerminalJobStatus(j.status));
      default:
        return jobs;
    }
  }, [jobs, filter]);

  const primaryBrowser = detectedBrowsers.find((b) => b.detected) ?? null;

  async function toggleLogDrawer(jobId: string) {
    const next = new Set(expandedLogs);
    if (next.has(jobId)) {
      next.delete(jobId);
      setExpandedLogs(next);
      return;
    }
    next.add(jobId);
    setExpandedLogs(next);
    try {
      const lines = await getJobLogs(jobId);
      setFetchedLogs((prev) => ({ ...prev, [jobId]: lines }));
    } catch {
      // Non-fatal in preview mode
    }
  }

  if (jobs.length === 0) {
    return (
      <div className="empty-state">
        <span className="empty-icon">
          <QueueIcon size={20} />
        </span>
        <h3 className="empty-title">No downloads queued</h3>
        <p className="empty-desc">
          Inspect a link above to choose formats or items, or press Quick Save to queue right away.
        </p>
      </div>
    );
  }

  return (
    <section className="panel" aria-label="Download queue">
      <div className="panel-header queue-header-wrap">
        <div className="pill-group" role="tablist" aria-label="Queue filter">
          {(
            [
              ["all", "All", jobs.length],
              ["active", "Active", activeCount],
              ["paused", "Paused", pausedCount],
              ["finished", "Finished", finishedCount],
            ] as Array<[QueueFilter, string, number]>
          ).map(([id, label, count]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={filter === id}
              className={`pill-btn ${filter === id ? "is-active" : ""}`}
              onClick={() => setFilter(id)}
            >
              {filter === id && (
                <motion.span
                  layoutId="queue-filter-pill"
                  className="pill-indicator"
                  transition={resolveTransition(springSnappy, reduced)}
                />
              )}
              <span className="pill-label">
                <span>{label}</span>
                <span className="tabular">({count})</span>
              </span>
            </button>
          ))}
        </div>

        <div className="intake-controls queue-telemetry">
          {aggregateBps > 0 && (
            <span className="tag tag-accent tabular">
              {formatSpeedBps(aggregateBps)}
            </span>
          )}

          <select
            className="select select-sm tabular"
            aria-label="Global speed limit"
            value={String(speedLimitKbps)}
            onChange={(e) => onSpeedLimitChange(Number(e.target.value) || 0)}
          >
            <option value="0">Unlimited speed</option>
            <option value="2048">Limit 2 MB/s</option>
            <option value="5120">Limit 5 MB/s</option>
            <option value="10240">Limit 10 MB/s</option>
            <option value="25600">Limit 25 MB/s</option>
          </select>

          {activeCount > 0 && (
            <motion.button
              type="button"
              className="btn btn-sm"
              whileTap={tactileTap}
              onClick={onPauseAll}
            >
              <PauseIcon size={13} />
              <span>Pause All</span>
            </motion.button>
          )}
          {pausedCount > 0 && (
            <motion.button
              type="button"
              className="btn btn-sm"
              whileTap={tactileTap}
              onClick={onResumeAll}
            >
              <PlayIcon size={13} />
              <span>Resume All</span>
            </motion.button>
          )}
          {failedCount > 0 && (
            <motion.button
              type="button"
              className="btn btn-sm"
              whileTap={tactileTap}
              onClick={onRetryAllFailed}
            >
              <RefreshIcon size={13} />
              <span>Retry Failed ({failedCount})</span>
            </motion.button>
          )}
          <button
            type="button"
            className="btn btn-sm btn-ghost"
            disabled={finishedCount === 0}
            onClick={onClearFinished}
          >
            Clear finished
          </button>
        </div>
      </div>

      <div className="panel-body">
        <div className="queue-list">
          <AnimatePresence initial={false}>
            {visibleJobs.map((job) => {
              const pct = Math.max(0, Math.min(100, job.percent || 0));
              const active = isActiveJobStatus(job.status);
              const terminal = isTerminalJobStatus(job.status);
              const canCancel = active || job.status === "paused";
              const canRetry =
                job.status === "paused" || job.status === "failed" || job.status === "cancelled";
              const parsedError = job.errorMessage ? parseBackendError(job.errorMessage) : null;
              const isAuthErr =
                job.status === "failed" &&
                isAuthErrorCodeOrMessage(job.errorCode, job.errorMessage);
              const logsOpen = expandedLogs.has(job.id);
              const combinedLogs = liveLogs[job.id]?.length
                ? liveLogs[job.id]
                : fetchedLogs[job.id] ?? [];
              const spark = speedHistory[job.id] ?? [];

              return (
                <motion.article
                  key={job.id}
                  layout
                  initial={reduced ? { opacity: 0 } : { opacity: 0, y: 10 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.98 }}
                  transition={resolveTransition(springLayout, reduced)}
                  className="queue-row"
                >
                  <div className="queue-row-top">
                    <div className="queue-info">
                      <div className="queue-title" title={job.title || job.url}>
                        {job.title || job.url}
                      </div>
                      <div className="queue-sub">
                        <span className={statusTagClass(job.status)}>{statusLabel(job.status)}</span>
                        <span className="tag">{mediaKindLabel(job.mediaKind)}</span>
                        {job.engineTier && <span className="tag">{tierLabel(job.engineTier)}</span>}
                        {job.convertTo && job.convertTo !== "native" && (
                          <span className="tag">→ {job.convertTo.toUpperCase()}</span>
                        )}
                        {job.site && <span>{job.site}</span>}
                      </div>
                    </div>

                    <div className="queue-actions">
                      {job.status === "downloading" && spark.length >= 2 && (
                        <SpeedSparkline samples={spark} />
                      )}

                      {(job.status === "queued" || job.status === "paused") && (
                        <motion.button
                          type="button"
                          className="icon-btn"
                          title="Move to top"
                          aria-label="Move job to top"
                          whileTap={tactileTap}
                          onClick={() => onMoveToTop(job.id)}
                        >
                          <ArrowUpIcon size={14} />
                        </motion.button>
                      )}

                      <motion.button
                        type="button"
                        className={`icon-btn ${logsOpen ? "is-active" : ""}`}
                        title="Toggle live log console"
                        aria-label="Toggle live log console"
                        whileTap={tactileTap}
                        onClick={() => toggleLogDrawer(job.id)}
                      >
                        <TerminalIcon size={14} />
                      </motion.button>

                      {(job.status === "downloading" || job.status === "queued") && (
                        <motion.button
                          type="button"
                          className="icon-btn"
                          title="Pause download"
                          aria-label="Pause download"
                          whileTap={tactileTap}
                          onClick={() => onPause(job.id)}
                        >
                          <PauseIcon size={15} />
                        </motion.button>
                      )}

                      {canRetry && (
                        <motion.button
                          type="button"
                          className="icon-btn"
                          title="Retry / Resume"
                          aria-label="Retry download"
                          whileTap={tactileTap}
                          onClick={() => onRetry(job.id)}
                        >
                          <RefreshIcon size={15} />
                        </motion.button>
                      )}

                      {canCancel && (
                        <motion.button
                          type="button"
                          className="icon-btn"
                          title="Cancel download"
                          aria-label="Cancel download"
                          whileTap={tactileTap}
                          onClick={() => onCancel(job.id)}
                        >
                          <CloseIcon size={15} />
                        </motion.button>
                      )}

                      {job.status === "completed" && job.outputPath && (
                        <>
                          <motion.button
                            type="button"
                            className="icon-btn"
                            title="Open file"
                            aria-label="Open downloaded file"
                            whileTap={tactileTap}
                            onClick={() => openMediaPath(job.outputPath!)}
                          >
                            <ExternalIcon size={15} />
                          </motion.button>
                          <motion.button
                            type="button"
                            className="icon-btn"
                            title="Show in folder"
                            aria-label="Show file in folder"
                            whileTap={tactileTap}
                            onClick={() => revealMediaPath(job.outputPath!)}
                          >
                            <FolderIcon size={15} />
                          </motion.button>
                        </>
                      )}

                      {terminal && (
                        <motion.button
                          type="button"
                          className="icon-btn"
                          title="Remove from queue"
                          aria-label="Remove job from queue"
                          whileTap={tactileTap}
                          onClick={() => onDelete(job.id)}
                        >
                          <TrashIcon size={15} />
                        </motion.button>
                      )}
                    </div>
                  </div>

                  <div className="progress-track" aria-hidden="true">
                    <motion.div
                      className={`progress-fill ${
                        job.status === "completed"
                          ? "is-done"
                          : job.status === "failed"
                            ? "is-error"
                            : job.status === "paused"
                              ? "is-paused"
                              : ""
                      }`}
                      initial={false}
                      animate={{
                        scaleX: (job.status === "completed" ? 100 : pct) / 100,
                      }}
                      transition={resolveTransition(springSnappy, reduced)}
                      style={{ transformOrigin: "left center", width: "100%" }}
                    />
                  </div>

                  <div className="queue-stats tabular">
                    <span>
                      {pct.toFixed(0)}%
                      {job.bytesDownloaded > 0
                        ? ` · ${formatBytes(job.bytesDownloaded)}${job.bytesTotal ? ` / ${formatBytes(job.bytesTotal)}` : ""}`
                        : ""}
                    </span>
                    <span>
                      {[job.speed, job.eta ? `ETA ${job.eta}` : null]
                        .filter(Boolean)
                        .join(" · ") || (job.outputPath ?? job.url)}
                    </span>
                  </div>

                  {parsedError && (
                    <div className="error-banner" role="alert">
                      <span>
                        <strong>{parsedError.code}:</strong> {parsedError.message}
                      </span>
                      {isAuthErr && primaryBrowser && (
                        <motion.button
                          type="button"
                          className="btn btn-sm"
                          whileTap={tactileTap}
                          onClick={() => onRetryWithBrowserCookies(job, primaryBrowser.id)}
                        >
                          <KeyIcon size={12} />
                          <span>Retry with {primaryBrowser.name} Cookies</span>
                        </motion.button>
                      )}
                    </div>
                  )}

                  <AnimatePresence>
                    {logsOpen && (
                      <motion.div
                        key="log-drawer"
                        className="log-console mono"
                        initial={{ opacity: 0, y: -4 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -4 }}
                        transition={resolveTransition({ duration: 0.16 }, reduced)}
                      >
                        {combinedLogs.length === 0 ? (
                          <div className="log-empty">No subprocess output recorded yet.</div>
                        ) : (
                          combinedLogs.map((line, idx) => (
                            <div key={idx} className="log-line">
                              {line}
                            </div>
                          ))
                        )}
                      </motion.div>
                    )}
                  </AnimatePresence>
                </motion.article>
              );
            })}
          </AnimatePresence>
        </div>
      </div>
    </section>
  );
}
