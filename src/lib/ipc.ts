import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import type {
  AppSettings,
  BinaryStateRow,
  BinaryStatus,
  BrowserTargetStatus,
  EnqueueRequest,
  InspectResult,
  InstallReport,
  JobRow,
  LibraryItemRow,
  LibrarySortOption,
} from "../types/download";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in window &&
    Boolean((window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
  );
}

export function toMediaSrc(localPath?: string | null): string | undefined {
  if (!localPath) return undefined;
  if (
    localPath.startsWith("http://") ||
    localPath.startsWith("https://") ||
    localPath.startsWith("data:") ||
    localPath.startsWith("asset:")
  ) {
    return localPath;
  }
  return isTauriRuntime() ? convertFileSrc(localPath) : undefined;
}

export async function getDefaultDownloadDir(): Promise<string> {
  return invoke<string>("default_download_dir");
}

export async function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export async function saveSettings(settings: AppSettings): Promise<AppSettings> {
  return invoke<AppSettings>("save_settings", { settings });
}

export async function getBinaryStatuses(): Promise<BinaryStatus[]> {
  return invoke<BinaryStatus[]>("get_binary_statuses");
}

export async function checkBinaryUpdates(force = false): Promise<BinaryStateRow[]> {
  return invoke<BinaryStateRow[]>("check_binary_updates", { force });
}

export async function installOrUpdateBinary(
  tool: string,
  forceDeno = false,
): Promise<BinaryStatus> {
  return invoke<BinaryStatus>("install_or_update_binary", {
    tool,
    forceDeno,
  });
}

export async function installMissingBinaries(): Promise<BinaryStatus[]> {
  return invoke<BinaryStatus[]>("install_missing_binaries");
}

export interface InspectUrlArgs {
  url: string;
  headers?: Record<string, string>;
  cookieFile?: string;
  cookiesFromBrowser?: string;
}

export async function inspectUrl(args: InspectUrlArgs): Promise<InspectResult> {
  return invoke<InspectResult>("inspect_url", {
    url: args.url,
    headers: args.headers,
    cookieFile: args.cookieFile,
    cookiesFromBrowser: args.cookiesFromBrowser,
  });
}

export async function enqueueDownload(request: EnqueueRequest): Promise<JobRow> {
  return invoke<JobRow>("enqueue_download", { request });
}

export async function enqueueBatch(requests: EnqueueRequest[]): Promise<JobRow[]> {
  return invoke<JobRow[]>("enqueue_batch", { requests });
}

export async function listJobs(): Promise<JobRow[]> {
  return invoke<JobRow[]>("list_jobs");
}

export async function pauseJob(jobId: string): Promise<void> {
  return invoke<void>("pause_job", { jobId });
}

export async function cancelJob(jobId: string): Promise<void> {
  return invoke<void>("cancel_job", { jobId });
}

export async function retryJob(jobId: string): Promise<JobRow> {
  return invoke<JobRow>("retry_job", { jobId });
}

export async function clearFinishedJobs(): Promise<number> {
  return invoke<number>("clear_finished_jobs");
}

export async function deleteJob(jobId: string): Promise<boolean> {
  return invoke<boolean>("delete_job", { jobId });
}

export async function listLibraryItems(params?: {
  kind?: string;
  search?: string;
  sort?: LibrarySortOption;
}): Promise<LibraryItemRow[]> {
  return invoke<LibraryItemRow[]>("list_library_items", {
    kind: params?.kind && params.kind !== "all" ? params.kind : undefined,
    search: params?.search?.trim() ? params.search.trim() : undefined,
    sort: params?.sort,
  });
}

export async function deleteLibraryItem(id: string, deleteFile: boolean): Promise<boolean> {
  return invoke<boolean>("delete_library_item", { id, deleteFile });
}

export async function refreshLibraryMissingStatus(): Promise<LibraryItemRow[]> {
  return invoke<LibraryItemRow[]>("refresh_library_missing_status");
}

export async function pruneMissingLibraryItems(): Promise<number> {
  return invoke<number>("prune_missing_library_items");
}

export async function listBrowserIntegrations(): Promise<BrowserTargetStatus[]> {
  return invoke<BrowserTargetStatus[]>("list_browser_integrations");
}

export async function installBrowserIntegrations(args?: {
  chromiumExtensionId?: string;
  installDeepLink?: boolean;
}): Promise<InstallReport> {
  return invoke<InstallReport>("install_browser_integrations", {
    chromiumExtensionId: args?.chromiumExtensionId?.trim() || undefined,
    installDeepLink: args?.installDeepLink ?? true,
  });
}

export async function uninstallBrowserIntegrations(): Promise<InstallReport> {
  return invoke<InstallReport>("uninstall_browser_integrations");
}

export async function takePendingInspectUrls(): Promise<string[]> {
  return invoke<string[]>("take_pending_inspect_urls");
}

export async function pickDirectory(defaultPath?: string): Promise<string | null> {
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title: "Select download folder",
    defaultPath,
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickCookieFile(): Promise<string | null> {
  const selected = await openDialog({
    directory: false,
    multiple: false,
    title: "Select Netscape cookies.txt file",
    filters: [{ name: "Cookie files", extensions: ["txt"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export async function openMediaPath(path: string): Promise<void> {
  await openPath(path);
}

export async function revealMediaPath(path: string): Promise<void> {
  await revealItemInDir(path);
}
