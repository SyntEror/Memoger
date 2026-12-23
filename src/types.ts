// The wire types of the Rust side, mirrored by hand (src-tauri/src/dto.rs and memoger-core).

/** In the order of every `categoryBytes` array. */
export const CATEGORIES = [
  "system",
  "recycleBin",
  "caches",
  "games",
  "apps",
  "development",
  "videos",
  "images",
  "audio",
  "documents",
  "archives",
  "other",
] as const;
export type Category = (typeof CATEGORIES)[number];

export const CATEGORY_LABEL: Record<Category, string> = {
  system: "System",
  recycleBin: "Recycle Bin",
  caches: "Caches and temporary files",
  games: "Games",
  apps: "Apps",
  development: "Development",
  videos: "Videos",
  images: "Images",
  audio: "Audio",
  documents: "Documents",
  archives: "Archives and installers",
  other: "Other",
};

export type NodeKind = "dir" | "file" | "link";
export type OwnerKind = "windows" | "program" | "game" | "project" | "toolCache" | "you";

export interface Owner {
  name: string;
  kind: OwnerKind;
  /** False when the only evidence is a name match. */
  confirmed: boolean;
}

export interface NodeInfo {
  id: number;
  parent: number | null;
  name: string;
  kind: NodeKind;
  diskSize: number;
  logicalSize: number;
  itemCount: number;
  createdMs: number;
  modifiedMs: number;
  accessedMs: number;
  /** For a folder: the category holding the most bytes inside it. */
  category: Category;
  owner: Owner | null;
  shared: boolean;
  /** A folder Windows would not let Memoger list: what is inside is not counted. */
  unreadable: boolean;
  linkTarget: string | null;
}

export interface Totals {
  files: number;
  dirs: number;
  diskBytes: number;
  categoryBytes: number[];
  topLevel: [name: string, bytes: number][];
}

export interface Drive {
  letter: string;
  label: string;
  total: number;
  free: number;
}

export interface Reconciliation {
  used: number;
  scanned: number;
  unaccounted: number;
  unreadable: string[];
}

export interface ItemRef {
  scan: number;
  node: number;
}

export type ScanRoot = { kind: "drive"; letter: string } | { kind: "folder"; item: ItemRef };

export interface ScanProgress {
  totals: Totals;
  current: string;
}

export interface Summary {
  scan: number;
  root: string;
  rootNode: number;
  wholeDrive: boolean;
  totals: Totals;
  reconciliation: Reconciliation | null;
  /** Folders that refused access, for any scan. */
  unreadable: string[];
  driveTotal: number;
  driveFree: number;
  lastAccessRecorded: boolean;
}

export interface ItemDetail {
  info: NodeInfo;
  path: string;
  categoryBytes: number[];
}

export type AppError =
  | { kind: "noScan" | "staleScan" | "scanRunning" | "notFound" | "notAFolder" | "cancelled" }
  | { kind: "io"; message: string };

export type GroupBy = "category" | "owner" | "fileType" | "ageBand";
export type Sort = "size" | "created" | "modified" | "accessed" | "name" | "itemCount";
export type AgeBand = "thisMonth" | "thisYear" | "oneToThreeYears" | "older";

export type Scope = { kind: "children"; parent: number } | { kind: "files" } | { kind: "groups"; by: GroupBy };

export interface Filter {
  category?: Category | null;
  owner?: string | null;
  fileType?: string | null;
  ageBand?: AgeBand | null;
  minSize?: number | null;
  /** Inclusive, Unix milliseconds. */
  created?: [from: number, to: number] | null;
  modified?: [from: number, to: number] | null;
  text?: string | null;
}

export interface Query {
  scope: Scope;
  filter: Filter;
  sort: Sort;
  descending: boolean;
  offset: number;
  limit: number;
}

export type Row =
  | ({ row: "item" } & NodeInfo)
  | { row: "group"; key: string; label: string; diskSize: number; count: number };

export interface Page {
  total: number;
  rows: Row[];
}
