import { useCallback, useEffect, useState } from "react";
import * as api from "./api";
import type { AppError, Drive, DuplicateProgress, DuplicatesFound, HeldList, HeldRef, ItemRef, Query, RemovalResult, ScanProgress, ScanRoot, Summary } from "./types";

const PAGE = 200;

export function rootQuery(parent: number): Query {
  return { scope: { kind: "children", parent }, filter: {}, sort: "size", descending: true, offset: 0, limit: PAGE };
}

export function errorText(error: unknown): string {
  const e = error as Partial<AppError> | null;
  switch (e?.kind) {
    case "noScan":
      return "Nothing has been scanned yet. Scan a drive first.";
    case "staleScan":
      return "That list was from an earlier scan, so it has been reloaded.";
    case "scanRunning":
      return "A scan or a search for duplicates is running. Wait for it to finish, or cancel it.";
    case "notFound":
      return "That item is not in this scan any more. Scan again to refresh the list.";
    case "notAFolder":
      return "Only a folder can be scanned on its own.";
    case "elevated":
      return "Memoger only looks while it runs as administrator: it moves, puts back and deletes nothing.";
    case "io":
      return `Windows refused that: ${(e as { message: string }).message}`;
    default:
      return typeof error === "string" ? error : "Something went wrong. Try that again.";
  }
}

/** What the drive bar and the tiles draw, whether a scan is running or finished. */
export interface Picture {
  /** "C:\" or a folder's path. */
  root: string;
  wholeDrive: boolean;
  /** What shares and bar widths are a part of: the drive, or the folder's own total. */
  whole: number;
  free: number;
  /** What Windows reports as used; for a folder, what was found. */
  used: number;
  found: number;
  /** `used - found`: unaccounted after a scan, not read yet during one. */
  rest: number;
  categoryBytes: number[];
}

export function picture(
  summary: Summary | null,
  progress: ScanProgress | null,
  scanRoot: ScanRoot | null,
  drives: Drive[],
): Picture | null {
  if (scanRoot) {
    const found = progress?.totals.diskBytes ?? 0;
    const categoryBytes = progress?.totals.categoryBytes ?? [];
    const drive = scanRoot.kind === "drive" ? drives.find((d) => d.letter === scanRoot.letter) : undefined;
    if (!drive) return { root: "this folder", wholeDrive: false, whole: found, free: 0, used: found, found, rest: 0, categoryBytes };
    const used = drive.total - drive.free;
    return {
      root: `${drive.letter}:\\`,
      wholeDrive: true,
      whole: drive.total,
      free: drive.free,
      used,
      found,
      rest: Math.max(used - found, 0),
      categoryBytes,
    };
  }
  if (!summary) return null;
  const { totals, reconciliation } = summary;
  const base = { root: summary.root, categoryBytes: totals.categoryBytes, found: totals.diskBytes };
  if (!reconciliation) return { ...base, wholeDrive: false, whole: totals.diskBytes, free: 0, used: totals.diskBytes, rest: 0 };
  return {
    ...base,
    wholeDrive: true,
    whole: summary.driveTotal,
    free: summary.driveFree,
    used: reconciliation.used,
    rest: reconciliation.unaccounted,
  };
}

/** The screen's state: the drives, the loaded scan, the running scan, the list's query. */
export function useMemoger() {
  const [drives, setDrives] = useState<Drive[]>([]);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [scanRoot, setScanRoot] = useState<ScanRoot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState<Query>(() => rootQuery(0));
  const [selected, select] = useState<ItemRef | null>(null);
  /** The removal list: items of the loaded scan. */
  const [basket, setBasket] = useState<number[]>([]);
  /** What the whole removal list gives back together. Null while it is being worked out. */
  const [basketFrees, setBasketFrees] = useState<number | null>(null);
  /** What the last removal moved and nobody has put back since. */
  const [lastMoved, setLastMoved] = useState<HeldRef[]>([]);
  const [held, setHeld] = useState<HeldList | null>(null);
  /** What interrupted runs were settled as. The Rust side tells it once, so it is kept until dismissed. */
  const [settled, setSettled] = useState<HeldList["settled"]>([]);

  /** How far the search for duplicates is, while one runs, and how the last one of this scan ended. */
  const [searching, setSearching] = useState<DuplicateProgress | null>(null);
  const [searched, setSearched] = useState<(DuplicatesFound & { minSize: number }) | null>(null);

  /** Loads the current scan and puts the list back at its top. */
  const reload = useCallback(async () => {
    select(null);
    setBasket([]); // its ids belong to the scan that was loaded
    setSearched(null);
    try {
      const loaded = await api.getSummary();
      setSummary(loaded);
      setQuery(rootQuery(loaded.rootNode));
    } catch (error) {
      // Nothing is loaded before the first scan, and after one that was cancelled.
      setSummary(null);
      if ((error as Partial<AppError> | null)?.kind !== "noScan") throw error;
    }
  }, []);

  /** Shows an error from a command. A scan the owner cancelled is not an error. */
  const report = useCallback(
    (error: unknown) => {
      const kind = (error as Partial<AppError> | null)?.kind;
      if (kind === "cancelled") return;
      if (kind === "staleScan") reload().catch(() => {});
      setError(errorText(error));
    },
    [reload],
  );

  const refreshHeld = useCallback(async () => {
    try {
      const list = await api.listHeld();
      setHeld(list);
      setSettled((before) => [...before, ...list.settled]);
    } catch (error) {
      report(error);
    }
  }, [report]);

  useEffect(() => {
    void refreshHeld();
    api.listDrives().then(setDrives, report);
    // The Rust side keeps its scan when only the window reloads.
    reload().catch(report);
  }, [reload, report, refreshHeld]);

  const scan = summary?.scan;
  useEffect(() => {
    setBasketFrees(null);
    if (scan === undefined || !basket.length) return;
    let current = true;
    // A moment after the picking stops: a long list takes seconds to work out.
    const timer = setTimeout(() => {
      api.reviewRemoval(scan, basket).then(
        (review) => current && setBasketFrees(review.frees),
        (error) => current && report(error),
      );
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [scan, basket, report]);

  /** Something was moved, put back or deleted: the same scan and the same place in the list, read again. */
  const refresh = useCallback(async () => {
    await refreshHeld();
    try {
      setSummary(await api.getSummary());
      setQuery((query) => ({ ...query }));
    } catch (error) {
      // Things can be put back before anything was scanned.
      if ((error as Partial<AppError> | null)?.kind !== "noScan") report(error);
    }
  }, [report, refreshHeld]);

  /** After the holding-area screen put back or deleted these. */
  const left = useCallback(
    async (gone: HeldRef[]) => {
      setLastMoved((now) => now.filter((ref) => !gone.some((at) => at.drive === ref.drive && at.id === ref.id)));
      await refresh();
    },
    [refresh],
  );

  /** After a removal. What was only in the way stays on the list, to be tried again. */
  const moved = useCallback(
    (results: RemovalResult[]) => {
      setLastMoved(results.flatMap((result) => (result.kind === "moved" ? [result.held] : [])));
      setBasket(results.flatMap((result) => (result.kind === "skipped" ? [result.node] : [])));
      void refresh();
    },
    [refresh],
  );

  const putBackLast = useCallback(async () => {
    const results = await api.restoreItems(lastMoved);
    setLastMoved(results.flatMap((result) => (result.kind === "blocked" ? [result.at] : [])));
    await refresh();
    return results;
  }, [lastMoved, refresh]);

  const startScan = useCallback(
    async (root: ScanRoot) => {
      setError(null);
      setProgress(null);
      setScanRoot(root);
      try {
        await api.startScan(root, setProgress);
      } catch (error) {
        report(error);
      }
      // Whatever happened, show what is loaded now: a cancelled scan leaves nothing.
      await reload().catch(report);
      setScanRoot(null);
    },
    [reload, report],
  );

  /** The list of duplicates, if it is on screen, read again. */
  const rereadDuplicates = useCallback(
    () => setQuery((now) => (now.scope.kind === "duplicates" ? { ...now, offset: 0 } : now)),
    [],
  );

  const findDuplicates = useCallback(
    async (minSize: number) => {
      if (scan === undefined) return;
      setError(null);
      setSearching({ files: 0, ofFiles: 0, bytes: 0, ofBytes: 0 });
      try {
        // A last word of progress may come after the answer.
        const found = await api.findDuplicates(scan, minSize, (progress) => setSearching((now) => now && progress));
        setSearched({ ...found, minSize });
        rereadDuplicates();
      } catch (error) {
        report(error);
      }
      setSearching(null);
    },
    [scan, report, rereadDuplicates],
  );

  const forgetDuplicates = useCallback(async () => {
    if (scan === undefined) return;
    try {
      await api.forgetDuplicates(scan);
      setSearched(null);
      rereadDuplicates();
      setBasket((now) => [...now]); // what the list frees may be more now
    } catch (error) {
      report(error);
    }
  }, [scan, report, rereadDuplicates]);

  const cancelScan = useCallback(() => {
    api.cancelScan().catch(report);
  }, [report]);

  return {
    drives,
    summary,
    progress,
    scanning: scanRoot !== null,
    picture: picture(summary, progress, scanRoot, drives),
    error,
    query,
    setQuery,
    selected,
    select,
    basket,
    toggleBasket: useCallback(
      (node: number) => setBasket((now) => (now.includes(node) ? now.filter((n) => n !== node) : [...now, node])),
      [],
    ),
    pick: useCallback(
      (nodes: number[], on: boolean) =>
        setBasket((now) => [...now.filter((node) => !nodes.includes(node)), ...(on ? nodes : [])]),
      [],
    ),
    clearBasket: useCallback(() => setBasket([]), []),
    basketFrees,
    moved,
    lastMoved,
    putBackLast,
    held,
    settled,
    dismissSettled: useCallback(() => setSettled([]), []),
    left,
    startScan,
    cancelScan,
    searching,
    searched,
    findDuplicates,
    forgetDuplicates,
    report,
    dismissError: useCallback(() => setError(null), []),
  };
}
