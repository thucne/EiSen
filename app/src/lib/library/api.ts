import { invoke } from "@tauri-apps/api/core";

export interface LibrarySettings {
  ocrEnabled: boolean;
  rememberCopies: boolean;
  privateMode: boolean;
  excludedApps: string[];
  maxAgeDays: number | null;
  maxItems: number;
  maxSizeMib: number | null;
}

export interface LibraryItem {
  path: string;
  filename: string;
  version: string | null;
  createdAt: number;
  sourceApp: string | null;
  favorite: boolean;
  pinned: boolean;
  collections: string[];
  managedCopy: boolean;
  canTrash: boolean;
}

export interface LibrarySnapshot {
  items: LibraryItem[];
  apps: string[];
  collections: string[];
  settings: LibrarySettings;
}

export interface LibraryQuery {
  text: string;
  sourceApp: string | null;
  after: number | null;
  before: number | null;
  favorite: boolean;
  pinned: boolean;
  collection: string | null;
}

export type ItemAction =
  | { kind: "favorite" | "pin"; enabled: boolean }
  | { kind: "addToCollection" | "removeFromCollection"; name: string }
  | { kind: "remove" };

export type CollectionAction =
  | { kind: "create" | "remove"; name: string }
  | { kind: "rename"; name: string; replacement: string };

export const list = (query: LibraryQuery) =>
  invoke<LibrarySnapshot>("cmd_library_list", { query });

export const updateSettings = (settings: LibrarySettings) =>
  invoke<void>("cmd_library_update_settings", { settings });

export const updateItem = (path: string, action: ItemAction) =>
  invoke<void>("cmd_library_update_item", { path, action });

export const updateCollection = (action: CollectionAction) =>
  invoke<void>("cmd_library_update_collection", { action });

export const trash = (path: string, version: string) =>
  invoke<void>("cmd_library_trash", { path, version });

export const thumbnail = (path: string, version: string) =>
  invoke<string>("cmd_library_thumbnail", { path, version });

export const preview = (path: string, version: string) =>
  invoke<string>("cmd_library_preview", { path, version });

export async function importImage(file: Blob): Promise<void> {
  const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
  await invoke("cmd_import_image", { bytes });
}
