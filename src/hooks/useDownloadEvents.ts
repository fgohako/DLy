import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import { extractUrlsFromText } from "../lib/format";
import { isTauriRuntime } from "../lib/ipc";
import type {
  BinaryProgressEvent,
  BootstrapReport,
  DownloadProgressEvent,
  JobLogEvent,
} from "../types/download";

export function useDownloadEvents(
  onProgress: (event: DownloadProgressEvent) => void,
): void {
  const handlerRef = useRef(onProgress);
  handlerRef.current = onProgress;

  useEffect(() => {
    if (!isTauriRuntime()) return;

    let cancelled = false;
    let unlisten: (() => void) | undefined;

    listen<DownloadProgressEvent>("download://progress", (event) => {
      if (!cancelled) {
        handlerRef.current(event.payload);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}

export function useInspectUrlEvents(onInspectUrl: (url: string) => void): void {
  const handlerRef = useRef(onInspectUrl);
  handlerRef.current = onInspectUrl;

  useEffect(() => {
    if (!isTauriRuntime()) return;

    let cancelled = false;
    let unlisten: (() => void) | undefined;

    listen<string>("dly://inspect-url", (event) => {
      if (!cancelled && event.payload) {
        handlerRef.current(event.payload);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}

export function useBinaryProgressEvents(
  onProgress: (event: BinaryProgressEvent) => void,
  onBootstrapDone?: (report: BootstrapReport) => void,
): void {
  const progRef = useRef(onProgress);
  const doneRef = useRef(onBootstrapDone);
  progRef.current = onProgress;
  doneRef.current = onBootstrapDone;

  useEffect(() => {
    if (!isTauriRuntime()) return;

    let cancelled = false;
    let unlistenProg: (() => void) | undefined;
    let unlistenDone: (() => void) | undefined;

    listen<BinaryProgressEvent>("dly://binary-progress", (event) => {
      if (!cancelled && event.payload) {
        progRef.current(event.payload);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenProg = fn;
    });

    listen<BootstrapReport>("dly://binary-statuses", (event) => {
      if (!cancelled && event.payload && doneRef.current) {
        doneRef.current(event.payload);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenDone = fn;
    });

    return () => {
      cancelled = true;
      unlistenProg?.();
      unlistenDone?.();
    };
  }, []);
}

export function useJobLogEvents(onLog: (event: JobLogEvent) => void): void {
  const ref = useRef(onLog);
  ref.current = onLog;

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    listen<JobLogEvent>("dly://job-log", (event) => {
      if (!cancelled && event.payload) {
        ref.current(event.payload);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}

export function useClipboardUrlDetector(
  enabled: boolean,
  onDetectedUrl: (url: string) => void,
): void {
  const lastSeenRef = useRef<string>("");
  const cbRef = useRef(onDetectedUrl);
  cbRef.current = onDetectedUrl;

  useEffect(() => {
    if (!enabled || typeof window === "undefined" || !navigator.clipboard?.readText) {
      return;
    }

    async function checkClipboard() {
      try {
        const text = await navigator.clipboard.readText();
        const urls = extractUrlsFromText(text);
        if (urls.length === 0) return;
        const candidate = urls[0];
        if (candidate && candidate !== lastSeenRef.current) {
          lastSeenRef.current = candidate;
          cbRef.current(candidate);
        }
      } catch {
        // Clipboard read denied or unfocused — ignore silently
      }
    }

    window.addEventListener("focus", checkClipboard);
    return () => window.removeEventListener("focus", checkClipboard);
  }, [enabled]);
}
