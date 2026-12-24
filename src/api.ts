// The only file that talks to the Rust side. One function per command.
import { getVersion } from "@tauri-apps/api/app";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Drive, ItemDetail, ItemRef, Page, Query, ScanProgress, ScanRoot, Summary } from "./types";

export const listDrives = () => invoke<Drive[]>("list_drives");

/** Resolves with the new scan's id. Rejects with an `AppError`, `cancelled` included. */
export function startScan(root: ScanRoot, onProgress: (progress: ScanProgress) => void): Promise<number> {
  const channel = new Channel<ScanProgress>();
  channel.onmessage = onProgress;
  return invoke<number>("start_scan", { root, onProgress: channel });
}

export const cancelScan = () => invoke<void>("cancel_scan");
export const getSummary = () => invoke<Summary>("get_summary");
export const queryRows = (scan: number, query: Query) => invoke<Page>("query_rows", { scan, query });
export const getItem = (item: ItemRef) => invoke<ItemDetail>("get_item", { item });
export const openInExplorer = (item: ItemRef) => invoke<void>("open_in_explorer", { item });

// The window's own bar. Each of these is allowed by name in src-tauri/capabilities/default.json,
// and dragging the bar is Tauri's `data-tauri-drag-region`, which needs `allow-start-dragging`.
export const minimizeWindow = () => getCurrentWindow().minimize();
export const toggleMaximizeWindow = () => getCurrentWindow().toggleMaximize();
export const closeWindow = () => getCurrentWindow().close();
export const isWindowMaximized = () => getCurrentWindow().isMaximized();
export const appVersion = () => getVersion();
