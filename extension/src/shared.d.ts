export declare const NATIVE_HOST_NAME: string;
export declare const MAX_STREAMS_PER_TAB: number;

export interface ExtensionPreset {
  id: string;
  label: string;
  action: "download" | "inspect";
  convertTo: string;
  formatId?: string;
}

export declare const EXTENSION_PRESETS: ExtensionPreset[];
export declare function buildPresetPayload(
  presetId: string,
  item: MediaCandidateItem,
  context?: { referer?: string; cookieHeader?: string },
): NativePayload;

export interface StreamClassification {
  mediaKind: "video" | "audio" | "gif" | "image";
  ext: string;
  isManifest: boolean;
  label: string;
}

export interface CookieEntry {
  name: string;
  value?: string;
}

export interface NativePayloadInput {
  action: "ping" | "download" | "inspect" | "status";
  url?: string;
  title?: string;
  mediaKind?: "video" | "image" | "gif" | "audio";
  convertTo?: string;
  formatId?: string;
  referer?: string;
  cookieHeader?: string;
}

export interface NativePayload {
  action: "ping" | "download" | "inspect" | "status";
  url?: string;
  title?: string;
  mediaKind?: string;
  convertTo?: string;
  formatId?: string;
  headers?: Record<string, string>;
  cookieHeader?: string;
}

export interface MediaCandidateItem {
  url: string;
  title?: string;
  mediaKind?: string;
  ext?: string;
  isManifest?: boolean;
  label?: string;
}

export declare function isHttpUrl(raw: string): boolean;
export declare function originPatternForUrl(raw: string): string | null;
export declare function classifyStreamUrl(
  rawUrl: string,
  contentType?: string,
): StreamClassification | null;
export declare function formatCookieHeader(
  cookies: CookieEntry[] | null | undefined,
): string | undefined;
export declare function buildNativePayload(input: NativePayloadInput): NativePayload;
export declare function buildDeepLinkUrl(input: {
  action?: "download" | "inspect";
  url: string;
  title?: string;
  convertTo?: string;
}): string;
export declare function dedupeMediaItems<T extends MediaCandidateItem>(
  items: T[],
  limit?: number,
): T[];
