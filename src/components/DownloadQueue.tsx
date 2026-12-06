import { useMemo, useState } from "react";
import {
  formatBytes,
  isActiveJobStatus,
  isTerminalJobStatus,
  mediaKindLabel,
  parseBackendError,
  statusLabel,
  tierLabel,
} from "../lib/format";
import { openMediaPath, revealMediaPath } from "../lib/ipc";
import type { DownloadStatus, JobRow } from "../types/download";
import {
  CloseIcon,
  ExternalIcon,
  FolderIcon,
  PauseIcon,
  QueueIcon,
  RefreshIcon,
  TrashIcon,
} from "./Icons";

interface DownloadQueueProps {
  jobs: JobRow[];
  onPause: (jobId: string) => void;
  onCancel: (jobId: string) => void;
  onRetry: (jobId: string) => void;
  onDelete: (jobId: string) => void;
  onClearFinished: () => void;
}

type QueueFilter = "all" | "active" | "finished";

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

export function DownloadQueue({
  jobs,
  onPause,
  onCancel,
  onRetry,
  onDelete,
  onClearFinished,
}: DownloadQueueProps) {
  const [filter, setFilter] = useState<QueueFilter>("all");

  const activeCount = useMemo(
    () => jobs.filter((j) => isActiveJobStatus(j.status) || j.status === "paused").length,
    [jobs],
  );
  const finishedCount = useMemo(
    () => jobs.filter((j) => isTerminalJobStatus(j.status)).length,
    [jobs],
  );

  const visibleJobs = useMemo(() => {
    switch (filter) {
      case "active":
        return jobs.filter((j) => !isTerminalJobStatus(j.status));
      case "finished":
        return jobs.filter((j) => isTerminalJobStatus(j.status));
      default:
        return jobs;
    }
  }, [jobs, filter]);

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
      <div className="panel-header">
        <div className="pill-group" role="tablist" aria-label="Queue filter">
          <button
            type="button"
            role="tab"
            aria-selected={filter === "all"}
            className={`pill-btn ${filter === "all" ? "is-active" : ""}`}
            onClick={() => setFilter("all")}
          >
            <span>All</span>
            <span className="tabular">({jobs.length})</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={filter === "active"}
            className={`pill-btn ${filter === "active" ? "is-active" : ""}`}
            onClick={() => setFilter("active")}
          >
            <span>Active</span>
            <span className="tabular">({activeCount})</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={filter === "finished"}
            className={`pill-btn ${filter === "finished" ? "is-active" : ""}`}
            onClick={() => setFilter("finished")}
          >
            <span>Finished</span>
            <span className="tabular">({finishedCount})</span>
          </button>
        </div>

        <button
          type="button"
          className="btn btn-sm"
          disabled={finishedCount === 0}
          onClick={onClearFinished}
        >
          Clear finished
        </button>
      </div>

      <div className="panel-body">
        <div className="queue-list">
          {visibleJobs.map((job) => {
            const pct = Math.max(0, Math.min(100, job.percent || 0));
            const active = isActiveJobStatus(job.status);
            const terminal = isTerminalJobStatus(job.status);
            const canCancel = active || job.status === "paused";
            const canRetry =
              job.status === "paused" || job.status === "failed" || job.status === "cancelled";
            const parsedError = job.errorMessage ? parseBackendError(job.errorMessage) : null;

            return (
              <article key={job.id} className="queue-row">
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
                    {(job.status === "downloading" || job.status === "queued") && (
                      <button
                        type="button"
                        className="icon-btn"
                        title="Pause download"
                        aria-label="Pause download"
                        onClick={() => onPause(job.id)}
                      >
                        <PauseIcon size={15} />
                      </button>
                    )}

                    {canRetry && (
                      <button
                        type="button"
                        className="icon-btn"
                        title="Retry / Resume"
                        aria-label="Retry download"
                        onClick={() => onRetry(job.id)}
                      >
                        <RefreshIcon size={15} />
                      </button>
                    )}

                    {canCancel && (
                      <button
                        type="button"
                        className="icon-btn"
                        title="Cancel download"
                        aria-label="Cancel download"
                        onClick={() => onCancel(job.id)}
                      >
                        <CloseIcon size={15} />
                      </button>
                    )}

                    {job.status === "completed" && job.outputPath && (
                      <>
                        <button
                          type="button"
                          className="icon-btn"
                          title="Open file"
                          aria-label="Open downloaded file"
                          onClick={() => openMediaPath(job.outputPath!)}
                        >
                          <ExternalIcon size={15} />
                        </button>
                        <button
                          type="button"
                          className="icon-btn"
                          title="Show in folder"
                          aria-label="Show file in folder"
                          onClick={() => revealMediaPath(job.outputPath!)}
                        >
                          <FolderIcon size={15} />
                        </button>
                      </>
                    )}

                    {terminal && (
                      <button
                        type="button"
                        className="icon-btn"
                        title="Remove from queue"
                        aria-label="Remove job from queue"
                        onClick={() => onDelete(job.id)}
                      >
                        <TrashIcon size={15} />
                      </button>
                    )}
                  </div>
                </div>

                <div className="progress-track" aria-hidden="true">
                  <div
                    className={`progress-fill ${
                      job.status === "completed"
                        ? "is-done"
                        : job.status === "failed"
                          ? "is-error"
                          : job.status === "paused"
                            ? "is-paused"
                            : ""
                    }`}
                    style={{ width: `${job.status === "completed" ? 100 : pct}%` }}
                  />
                </div>

                <div className="queue-stats">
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
                  </div>
                )}
              </article>
            );
          })}
        </div>
      </div>
    </section>
  );
}
