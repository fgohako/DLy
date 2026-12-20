import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { extractUrlsFromText } from "../lib/format";
import { resolveTransition, springSnappy } from "../lib/motion";
import type { LibraryItemRow } from "../types/download";
import {
  CommandIcon,
  DownloadIcon,
  GalleryIcon,
  InboxIcon,
  MoonIcon,
  PauseIcon,
  PlayIcon,
  QueueIcon,
  RefreshIcon,
  SearchIcon,
  SettingsIcon,
  SunIcon,
} from "./Icons";

interface CommandAction {
  id: string;
  group: string;
  label: string;
  hint?: string;
  icon: React.ReactNode;
  run: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  theme: "dark" | "light";
  libraryItems: LibraryItemRow[];
  onClose: () => void;
  onNavigateView: (view: "intake" | "queue" | "library") => void;
  onOpenSettings: () => void;
  onToggleTheme: () => void;
  onInspectUrl: (url: string) => void;
  onQuickSaveUrl: (url: string) => void;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onCheckUpdates: () => void;
  onOpenLibraryItem: (index: number) => void;
}

export function CommandPalette({
  open,
  theme,
  libraryItems,
  onClose,
  onNavigateView,
  onOpenSettings,
  onToggleTheme,
  onInspectUrl,
  onQuickSaveUrl,
  onPauseAll,
  onResumeAll,
  onCheckUpdates,
  onOpenLibraryItem,
}: CommandPaletteProps) {
  const reduced = useReducedMotion();
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setActiveIndex(0);
      window.setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [open]);

  const actions = useMemo<CommandAction[]>(() => {
    const q = query.trim();
    const qLower = q.toLowerCase();
    const urls = extractUrlsFromText(q);
    const list: CommandAction[] = [];

    if (urls.length > 0) {
      const target = urls[0];
      list.push(
        {
          id: "url-inspect",
          group: "URL",
          label: `Inspect ${target}`,
          hint: "Enter",
          icon: <SearchIcon size={15} />,
          run: () => onInspectUrl(target),
        },
        {
          id: "url-quick-save",
          group: "URL",
          label: `Quick Save ${target}`,
          hint: "Direct queue",
          icon: <DownloadIcon size={15} />,
          run: () => onQuickSaveUrl(target),
        },
      );
    }

    const staticActions: CommandAction[] = [
      {
        id: "go-intake",
        group: "Navigate",
        label: "Go to Inspect Studio",
        hint: "1",
        icon: <InboxIcon size={15} />,
        run: () => onNavigateView("intake"),
      },
      {
        id: "go-queue",
        group: "Navigate",
        label: "Go to Download Queue",
        hint: "2",
        icon: <QueueIcon size={15} />,
        run: () => onNavigateView("queue"),
      },
      {
        id: "go-library",
        group: "Navigate",
        label: "Go to Media Library",
        hint: "3",
        icon: <GalleryIcon size={15} />,
        run: () => onNavigateView("library"),
      },
      {
        id: "go-settings",
        group: "Navigate",
        label: "Open Preferences & Engines",
        hint: "Settings",
        icon: <SettingsIcon size={15} />,
        run: onOpenSettings,
      },
      {
        id: "toggle-theme",
        group: "Appearance",
        label: `Switch to ${theme === "dark" ? "Light" : "Dark"} theme`,
        icon: theme === "dark" ? <SunIcon size={15} /> : <MoonIcon size={15} />,
        run: onToggleTheme,
      },
      {
        id: "pause-all",
        group: "Queue",
        label: "Pause All Active Downloads",
        icon: <PauseIcon size={15} />,
        run: onPauseAll,
      },
      {
        id: "resume-all",
        group: "Queue",
        label: "Resume All Paused Downloads",
        icon: <PlayIcon size={15} />,
        run: onResumeAll,
      },
      {
        id: "check-deps",
        group: "Engines",
        label: "Check & Install Engine Updates",
        icon: <RefreshIcon size={15} />,
        run: onCheckUpdates,
      },
    ];

    for (const act of staticActions) {
      if (
        !qLower ||
        act.label.toLowerCase().includes(qLower) ||
        act.group.toLowerCase().includes(qLower) ||
        (act.hint?.toLowerCase().includes(qLower) ?? false)
      ) {
        list.push(act);
      }
    }

    if (qLower && urls.length === 0) {
      libraryItems.forEach((item, idx) => {
        if (
          item.title.toLowerCase().includes(qLower) ||
          (item.site ?? "").toLowerCase().includes(qLower) ||
          (item.tags ?? []).some((t) => t.toLowerCase().includes(qLower))
        ) {
          list.push({
            id: `lib-${item.id}`,
            group: "Library",
            label: item.title,
            hint: item.site || item.mediaKind,
            icon: <GalleryIcon size={15} />,
            run: () => onOpenLibraryItem(idx),
          });
        }
      });
    }

    return list.slice(0, 14);
  }, [
    query,
    theme,
    libraryItems,
    onInspectUrl,
    onQuickSaveUrl,
    onNavigateView,
    onOpenSettings,
    onToggleTheme,
    onPauseAll,
    onResumeAll,
    onCheckUpdates,
    onOpenLibraryItem,
  ]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIndex((i) => Math.min(i + 1, Math.max(0, actions.length - 1)));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIndex((i) => Math.max(i - 1, 0));
      } else if (e.key === "Enter" && actions[activeIndex]) {
        e.preventDefault();
        actions[activeIndex].run();
        onClose();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, actions, activeIndex, onClose]);

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          className="modal-backdrop command-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Command palette"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={resolveTransition({ duration: 0.14 }, reduced)}
          onClick={(e) => {
            if (e.target === e.currentTarget) onClose();
          }}
        >
          <motion.div
            className="command-palette"
            initial={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.95, y: -12 }}
            animate={reduced ? { opacity: 1 } : { opacity: 1, scale: 1, y: 0 }}
            exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.96, y: -8 }}
            transition={resolveTransition(springSnappy, reduced)}
          >
            <div className="command-input-row">
              <CommandIcon size={16} />
              <input
                ref={inputRef}
                type="text"
                className="command-input"
                placeholder="Paste a URL to download, search library, or run a command…"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                aria-label="Command palette search"
              />
              <kbd className="kbd">ESC</kbd>
            </div>

            <div className="command-list" role="listbox">
              {actions.length === 0 ? (
                <div className="command-empty">No matching actions or library items.</div>
              ) : (
                actions.map((act, idx) => (
                  <button
                    key={act.id}
                    type="button"
                    role="option"
                    aria-selected={idx === activeIndex}
                    className={`command-item ${idx === activeIndex ? "is-active" : ""}`}
                    onMouseEnter={() => setActiveIndex(idx)}
                    onClick={() => {
                      act.run();
                      onClose();
                    }}
                  >
                    <span className="command-item-left">
                      {act.icon}
                      <span className="command-item-label">{act.label}</span>
                    </span>
                    <span className="command-item-group">
                      {act.hint || act.group}
                    </span>
                  </button>
                ))
              )}
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
