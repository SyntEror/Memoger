// The only file that talks to the Rust side. One function per command.
import { Channel, invoke } from "@tauri-apps/api/core";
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
