// The only file that talks to the Rust side. One function per command.
import { getVersion } from "@tauri-apps/api/app";
import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  Drive,
  EmptyResult,
  HeldList,
  HeldRef,
  ItemDetail,
  ItemRef,
  Page,
  Place,
  Query,
  RemovalResult,
  RemovalReview,
  RestoreResult,
  ScanProgress,
  ScanRoot,
  Summary,
} from "./types";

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

export const reviewRemoval = (scan: number, nodes: number[]) => invoke<RemovalReview>("review_removal", { scan, nodes });

/** Moves the items to the holding area. `onDone` hears of each one as it is settled. */
export function removeItems(scan: number, nodes: number[], onDone: (result: RemovalResult) => void): Promise<RemovalResult[]> {
  const channel = new Channel<RemovalResult>();
  channel.onmessage = onDone;
  return invoke<RemovalResult[]>("remove_items", { scan, nodes, onDone: channel });
}

export const listHeld = () => invoke<HeldList>("list_held");
export const restoreItems = (items: HeldRef[]) => invoke<RestoreResult[]>("restore_items", { items });
/** Deletes for good. */
export const emptyHolding = (items: HeldRef[]) => invoke<EmptyResult[]>("empty_holding", { items });
export const openPlace = (place: Place) => invoke<void>("open_place", { place });

// The window's own bar. Each of these is allowed by name in src-tauri/capabilities/default.json,
// and dragging the bar is Tauri's `data-tauri-drag-region`, which needs `allow-start-dragging`.
export const minimizeWindow = () => getCurrentWindow().minimize();
export const toggleMaximizeWindow = () => getCurrentWindow().toggleMaximize();
export const closeWindow = () => getCurrentWindow().close();
export const isWindowMaximized = () => getCurrentWindow().isMaximized();
export const appVersion = () => getVersion();
