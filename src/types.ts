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
  "holding",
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
  holding: "Holding area",
};

/** Safe: the proof is on this PC. Review: Memoger cannot vouch for it. Keep: it cannot be removed. */
export type Verdict = "safe" | "review" | "keep";
export const VERDICT_LABEL: Record<Verdict, string> = { safe: "Safe", review: "Review", keep: "Keep" };

/** The part of Windows where a Keep item is dealt with instead. */
export type Place = "installedApps" | "storage" | "recycleBin";

export type NodeKind = "dir" | "file" | "link";
export type OwnerKind = "windows" | "program" | "game" | "project" | "toolCache" | "you" | "memoger";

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
  verdict: Verdict;
  /** What removing this item alone gives back: a file that also has a name elsewhere gives nothing. */
  frees: number;
  /** What removing the Safe items in it, or it when it is Safe itself, gives back. */
  reclaimable: number;
  /** In the holding area now. */
  gone: boolean;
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
  /** When each saved scan this one can be compared with was made, newest first. */
  earlier: number[];
  /** Why this whole-drive scan could not be saved for a later comparison. */
  notSaved: string | null;
  lastAccessRecorded: boolean;
  /** Something was moved, put back or deleted for good since this scan. */
  stale: boolean;
  /** Memoger runs as administrator, so removal is off. */
  elevated: boolean;
}

/** Why an item has its verdict, in sentences. A command to type stands between backticks. */
export interface Explanation {
  verdict: Verdict;
  rule: string;
  reason: string;
  proof: string[];
  comesBack: string | null;
  place: Place | null;
  ownerEvidence: string | null;
  frees: number;
  sharedWith: { label: string; bytes: number }[];
  /** There are more places than `sharedWith` names. */
  sharedPartial: boolean;
  linksIn: string[];
  linksInTotal: number;
  /** Why it cannot go on the removal list; null when it can. */
  cannotRemove: string | null;
}

export interface RemovalLine {
  info: NodeInfo;
  path: string;
  explanation: Explanation;
}

export interface RemovalReview {
  safe: RemovalLine[];
  review: RemovalLine[];
  refused: RemovalLine[];
  frees: number;
  /** The holding area they go to. */
  holding: string;
}

export interface HeldRef {
  drive: string;
  id: number;
}

export type RemovalResult =
  | { kind: "moved"; node: number; held: HeldRef }
  | { kind: "skipped" | "refused"; node: number; why: string };

export interface HeldItem {
  id: number;
  name: string;
  from: string;
  isDir: boolean;
  removedMs: number;
  size: number;
  frees: number;
  verdict: Verdict;
  reason: string;
}

export type SettledAs = "neverMoved" | "wasMoved" | "finishedDeleting" | "missing";

export interface HeldList {
  items: { at: HeldRef; item: HeldItem }[];
  size: number;
  frees: number;
  /** What an interrupted run had left, and how it was settled just now. */
  settled: { id: number; name: string; what: SettledAs }[];
  /** Memoger runs as administrator, so it only looks. */
  elevated: boolean;
  /** Holding folders that could not be opened, each with why. */
  unusable: string[];
}

export type RestoreResult = { kind: "restored"; at: HeldRef; path: string } | { kind: "blocked"; at: HeldRef; why: string };
export type EmptyResult = { kind: "emptied"; at: HeldRef } | { kind: "failed"; at: HeldRef; why: string };

export interface ItemDetail {
  info: NodeInfo;
  path: string;
  categoryBytes: number[];
  explanation: Explanation;
}

export type AppError =
  | { kind: "noScan" | "staleScan" | "scanRunning" | "notFound" | "notAFolder" | "cancelled" | "elevated" }
  | { kind: "io"; message: string };

export type GroupBy = "category" | "owner" | "fileType" | "ageBand" | "verdict";
export type Sort = "size" | "created" | "modified" | "accessed" | "name" | "itemCount" | "reclaimable";
export type AgeBand = "thisMonth" | "thisYear" | "oneToThreeYears" | "older";

export type Scope =
  | { kind: "children"; parent: number }
  | { kind: "files" }
  | { kind: "groups"; by: GroupBy }
  /** The topmost items of one verdict. Only category, owner and text narrow it. */
  | { kind: "roots"; verdict: Verdict }
  /** The topmost items of at least `minSize` bytes that nothing new was put in for `days`. */
  | { kind: "untouched"; minSize: number; days: number }
  /** What each project can rebuild; with `idleDays`, only projects not worked on for that long. */
  | { kind: "projects"; idleDays: number | null }
  | { kind: "projectFolders"; project: number }
  /** The folders that gained since the saved scan of that time, largest gain first. */
  | { kind: "grew"; since: number }
  /** What the last search for duplicates found. */
  | { kind: "duplicates" };

export interface Filter {
  category?: Category | null;
  owner?: string | null;
  fileType?: string | null;
  ageBand?: AgeBand | null;
  verdict?: Verdict | null;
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

/** `then` is null when it was not there, or was too small to be saved. */
export type GrownRow = { row: "grown"; path: string; then: number | null; gain: number } & NodeInfo;

export interface ProjectRow {
  row: "project";
  /** The project's own folder. */
  id: number;
  name: string;
  path: string;
  /** What it can rebuild. */
  folders: number[];
  size: number;
  frees: number;
  lastWorkedMs: number | null;
}

/** One file, with every name it has. */
export interface CopyRow {
  info: NodeInfo;
  /** Of its first name, like `inside`. */
  path: string;
  nodes: number[];
  /** The folders around it: with one of them on the removal list, this copy goes too. */
  inside: number[];
  /** In the holding area now. */
  gone: boolean;
}

/** Files with exactly the same contents. */
export interface CopiesRow {
  row: "copies";
  /** Of each. */
  size: number;
  /** What keeping one copy gives back at most. */
  frees: number;
  copies: CopyRow[];
}

export interface DuplicateProgress {
  /** Files whose ends were compared; then, once `ofBytes` is not zero, those read whole. */
  files: number;
  ofFiles: number;
  bytes: number;
  ofBytes: number;
}

export interface DuplicatesFound {
  sets: number;
  /** Files that could not be compared. */
  unread: number;
  /** Files whose "last opened" date Windows may have moved. */
  datesMayMove: number;
}

export interface PlannedItem {
  info: NodeInfo;
  path: string;
}

/** Which items would free a given amount. */
export interface GoalPlan {
  add: PlannedItem[];
  /** What the removal list frees as it is, and with `add`. */
  listed: number;
  total: number;
  short: number;
  /** Packages shared between projects: what adding all of these frees on top. */
  shared: { nodes: number[]; frees: number } | null;
  /** To look at when there is a shortfall. Never added by the app. */
  review: PlannedItem[];
}

export type Row =
  | ({ row: "item" } & NodeInfo)
  | GrownRow
  | ProjectRow
  | CopiesRow
  | { row: "group"; key: string; label: string; diskSize: number; count: number };

export interface Page {
  total: number;
  rows: Row[];
}
