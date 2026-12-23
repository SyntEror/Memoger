import { useEffect, useState } from "react";
import * as api from "./api";
import { CategoryTiles } from "./components/CategoryTiles";
import { TopStrip } from "./components/TopStrip";
import { formatBytes, share } from "./format";
import type { Page, Query } from "./types";
import { useMemoger } from "./useMemoger";

/** The scan root's folders, filling in while the scan runs. */
function LiveFolders({ folders }: { folders: [name: string, bytes: number][] }) {
  const sorted = [...folders].sort((a, b) => b[1] - a[1]);
  const largest = sorted[0]?.[1] ?? 0;
  return (
    <ol className="rows" aria-label="Largest folders so far">
      {sorted.map(([name, bytes]) => (
        <li key={name} className="row">
          <span className="row-bar" style={{ width: `${largest ? (bytes / largest) * 100 : 0}%` }} />
          <span className="row-name">{name}</span>
          <span className="row-size fig">{formatBytes(bytes)}</span>
        </li>
      ))}
    </ol>
  );
}

/** The first page of the current query. The drill-down list of task 12 replaces this. */
function Rows({ scan, query, onError }: { scan: number; query: Query; onError: (error: unknown) => void }) {
  const [page, setPage] = useState<Page | null>(null);
  useEffect(() => {
    let current = true;
    api.queryRows(scan, query).then((loaded) => current && setPage(loaded), onError);
    return () => {
      current = false;
    };
  }, [scan, query, onError]);
  const largest = Math.max(0, ...(page?.rows.map((row) => row.diskSize) ?? []));
  return (
    <ol className="rows">
      {page?.rows.map((row) => (
        <li key={row.row === "item" ? row.id : row.key} className="row">
          <span className="row-bar" style={{ width: `${largest ? (row.diskSize / largest) * 100 : 0}%` }} />
          <span className="row-name">{row.row === "item" ? row.name : row.label}</span>
          <span className="row-size fig">{formatBytes(row.diskSize)}</span>
          <span className="row-share">{share(row.diskSize, largest)}</span>
        </li>
      ))}
    </ol>
  );
}

export default function App() {
  const m = useMemoger();
  const { picture, summary, scanning } = m;
  return (
    <main className="app">
      <TopStrip
        drives={m.drives}
        picture={picture}
        progress={m.progress}
        scanning={scanning}
        reconciliation={summary?.reconciliation ?? null}
        error={m.error}
        onScan={m.startScan}
        onCancel={m.cancelScan}
        onDismissError={m.dismissError}
      />
      {picture && (
        <CategoryTiles
          bytes={picture.categoryBytes}
          whole={picture.whole}
          active={m.query.filter.category ?? null}
          disabled={scanning}
          onPick={(category) => m.setQuery({ ...m.query, filter: { ...m.query.filter, category }, offset: 0 })}
        />
      )}
      <section className="list" aria-label="What is using the space">
        {scanning ? (
          <LiveFolders folders={m.progress?.totals.topLevel ?? []} />
        ) : (
          summary && <Rows scan={summary.scan} query={m.query} onError={m.report} />
        )}
      </section>
    </main>
  );
}
