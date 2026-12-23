import { CategoryTiles } from "./components/CategoryTiles";
import { DetailPanel } from "./components/DetailPanel";
import { ItemList } from "./components/ItemList";
import { TopStrip } from "./components/TopStrip";
import { formatBytes } from "./format";
import { useMemoger } from "./useMemoger";

/** The scan root's folders, filling in while the scan runs. */
function LiveFolders({ folders }: { folders: [name: string, bytes: number][] }) {
  const sorted = [...folders].sort((a, b) => b[1] - a[1]);
  const largest = sorted[0]?.[1] ?? 0;
  return (
    <ol className="rows">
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
        unreadable={summary?.unreadable ?? []}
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
      {scanning ? (
        <section className="list" aria-label="Largest folders so far">
          <LiveFolders folders={m.progress?.totals.topLevel ?? []} />
        </section>
      ) : (
        summary && (
          <div className="main">
            {/* A new scan starts the list afresh: its rows, its place and its selection. */}
            <ItemList
              key={summary.scan}
              scan={summary.scan}
              rootNode={summary.rootNode}
              rootLabel={summary.root}
              lastAccessRecorded={summary.lastAccessRecorded}
              query={m.query}
              setQuery={m.setQuery}
              onSelect={m.select}
              onError={m.report}
            />
            <DetailPanel
              selected={m.selected}
              lastAccessRecorded={summary.lastAccessRecorded}
              onScanFolder={(item) => m.startScan({ kind: "folder", item })}
              onError={m.report}
            />
          </div>
        )
      )}
    </main>
  );
}
