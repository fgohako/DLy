import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime } from "../lib/ipc";
import type { DownloadProgressEvent } from "../types/download";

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
      if (cancelled) {
        fn();
      } else {
        unlisten = fn;
      }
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
      if (cancelled) {
        fn();
      } else {
        unlisten = fn;
      }
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}
