import { useRef, useState } from "react";
import * as api from "./api";
import { CategoryTiles } from "./components/CategoryTiles";
import { DetailPanel } from "./components/DetailPanel";
import { dialogOpen } from "./components/Dialog";
import { CopiesPanel, FIRST_MIN_SIZE } from "./components/Duplicates";
import { GoalDialog } from "./components/GoalDialog";
import { HoldingArea } from "./components/HoldingArea";
import { ItemList, type ListHandle } from "./components/ItemList";
import { isSmart, SORT_LABEL, VIEW_LABEL, type View } from "./components/ListControls";
import type { MenuDef } from "./components/MenuBar";
import { RemovalReview } from "./components/RemovalReview";
import { RemovalTray } from "./components/RemovalTray";
import { ProjectPanel } from "./components/SmartViews";
import { AboutDialog, TitleBar } from "./components/TitleBar";
import { TopStrip } from "./components/TopStrip";
import { formatBytes } from "./format";
import type { CopiesRow, ProjectRow, ScanRoot, Sort } from "./types";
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
  const busy = scanning || m.searching !== null;
  /** As administrator Memoger only looks. Known from the start, before there is a scan. */
  const elevated = m.held?.elevated || summary?.elevated || false;
  const list = useRef<ListHandle>(null);
  /** The selected row, when it stands for more than one item. */
  const [many, setMany] = useState<ProjectRow | CopiesRow | null>(null);
  const [minSize, setMinSize] = useState(FIRST_MIN_SIZE);
  const [goal, setGoal] = useState(false);
  /** Windows is asking whether Memoger may start as administrator: nothing here can be used. */
  const [asking, setAsking] = useState(false);
  const [about, setAbout] = useState(false);
  const [reviewing, setReviewing] = useState(false);
  const [holding, setHolding] = useState(false);
  const notes = { settled: m.settled, unusable: m.held?.unusable ?? [], onDismiss: m.dismissSettled };

  const scan = (root: ScanRoot) => {
    setHolding(false);
    void m.startScan(root);
  };
  /** The scan on screen, from the start. */
  const scanAgain = () => {
    if (!summary) return;
    scan(
      summary.wholeDrive
        ? { kind: "drive", letter: summary.root[0] }
        : { kind: "folder", item: { scan: summary.scan, node: summary.rootNode } },
    );
  };

  const putBackLast = async () => {
    try {
      const blocked = (await m.putBackLast()).flatMap((result) => (result.kind === "blocked" ? [result.why] : []));
      if (blocked.length) m.report(blocked.join(" "));
    } catch (error) {
      m.report(error);
    }
  };

  /**
   * The top menu. Every entry is something the screen can already do. It is put together
   * when the bar asks, because the list keeps its own view and place: what it says is read
   * here, at the moment a menu opens or a shortcut is pressed.
   */
  const menus = (): MenuDef[] => {
    const shown = holding ? null : list.current; // null before a scan, while one runs, and behind the holding area
    const selected = shown && m.selected;
    const sorts = (Object.keys(SORT_LABEL) as Sort[]).filter((sort) => sort !== "accessed" || summary?.lastAccessRecorded);
    const all: MenuDef[] = [
      {
        label: "File",
        entries: [
          ...m.drives.map((drive) => ({
            label: `Scan ${drive.letter}:`,
            disabled: busy,
            onSelect: () => scan({ kind: "drive", letter: drive.letter }),
          })),
          { label: "Scan again", disabled: busy || !summary, onSelect: scanAgain },
          { separator: true },
          {
            label: "Scan only the selected folder",
            disabled: busy || !selected || shown.selectedKind !== "dir",
            onSelect: () => selected && scan({ kind: "folder", item: selected }),
          },
          { label: m.searching ? "Cancel the search" : "Cancel scan", disabled: !busy, onSelect: m.cancelScan },
          { separator: true },
          {
            label: "Open in File Explorer",
            shortcut: "Ctrl+E",
            disabled: !selected,
            onSelect: () => selected && void api.openInExplorer(selected).catch(m.report),
          },
          { separator: true },
          {
            label: "Look as administrator…",
            disabled: busy || elevated,
            onSelect: () => {
              setAsking(true);
              // After a yes this window closes, and stays as it is until then.
              api.lookAsAdministrator().then(setAsking, (error) => {
                setAsking(false);
                m.report(error);
              });
            },
          },
          { label: "Exit", shortcut: "Alt+F4", onSelect: () => void api.closeWindow() },
        ],
      },
      {
        label: "View",
        entries: [
          ...(Object.keys(VIEW_LABEL) as View[]).flatMap((view, i, views) => [
            ...(isSmart(view) && !isSmart(views[i - 1]) ? [{ separator: true } as const, { heading: "Smart views" }] : []),
            {
              label: VIEW_LABEL[view],
              shortcut: `Ctrl+${i + 1}`,
              checked: shown?.view === view,
              disabled: !shown,
              onSelect: () => shown?.changeView(view),
            },
          ]),
          { separator: true },
          { label: "Up one level", shortcut: "Alt+Up", disabled: !shown?.canGoUp, onSelect: () => shown?.goUp() },
        ],
      },
      {
        label: "Remove",
        entries: [
          {
            label: selected && m.basket.includes(selected.node) ? "Take off removal list" : "Add to removal list",
            disabled: !selected || !shown.canToggle,
            onSelect: () => selected && m.toggleBasket(selected.node),
          },
          { separator: true },
          { label: "Free up space…", disabled: scanning || !summary || elevated, onSelect: () => setGoal(true) },
          { label: "Review and remove…", disabled: !m.basket.length, onSelect: () => setReviewing(true) },
          { label: "Clear removal list", disabled: !m.basket.length, onSelect: m.clearBasket },
          { separator: true },
          { label: "Put back what was just moved", disabled: !m.lastMoved.length, onSelect: () => void putBackLast() },
          { label: "Open holding area", onSelect: () => setHolding(true) },
        ],
      },
      {
        label: "Sort",
        entries: [
          { heading: "Sort by" },
          ...sorts.map((sort) => ({
            label: SORT_LABEL[sort],
            checked: m.query.sort === sort,
            disabled: !shown?.canSort,
            onSelect: () => shown?.changeSort(sort, m.query.descending),
          })),
          { separator: true },
          { heading: "Order" },
          ...[true, false].map((descending) => ({
            label: descending ? "Descending" : "Ascending",
            checked: m.query.descending === descending,
            disabled: !shown?.canSort,
            onSelect: () => shown?.changeSort(m.query.sort, descending),
          })),
        ],
      },
      { label: "Help", entries: [{ label: "About Memoger", onSelect: () => setAbout(true) }] },
    ];
    if (!dialogOpen()) return all;
    // The title bar stays usable over a dialog, but only to handle the window.
    return all.map((menu) => ({
      ...menu,
      entries: menu.entries.map((entry) => ("onSelect" in entry && entry.label !== "Exit" ? { ...entry, disabled: true } : entry)),
    }));
  };

  return (
    <div className={elevated ? "window elevated" : "window"} inert={asking}>
      <TitleBar menus={menus} />
      {elevated && (
        <p className="look-only" role="note">
          <b>Look only.</b> Memoger runs as administrator, so it can see more folders but moves, puts back and deletes nothing. To
          remove things, close it and start it the usual way.
        </p>
      )}
      {/* Only hidden behind the holding area, so the list keeps its place. */}
      <main className="app" hidden={holding}>
        <TopStrip
          drives={m.drives}
          picture={picture}
          progress={m.progress}
          scanning={scanning}
          reconciliation={summary?.reconciliation ?? null}
          unreadable={summary?.unreadable ?? []}
          error={m.error}
          held={m.held}
          notes={notes}
          stale={summary?.stale ?? false}
          onOpenHolding={() => setHolding(true)}
          onScanAgain={scanAgain}
          onScan={scan}
          onCancel={m.cancelScan}
          onDismissError={m.dismissError}
        />
        {picture && (
          <CategoryTiles
            bytes={picture.categoryBytes}
            whole={picture.whole}
            active={m.query.filter.category ?? null}
            disabled={scanning || ["projects", "duplicates"].includes(m.query.scope.kind)}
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
                earlier={summary.earlier}
                notSaved={summary.notSaved}
                wholeDrive={summary.wholeDrive}
                query={m.query}
                setQuery={m.setQuery}
                onSelect={m.select}
                onSelectMany={setMany}
                duplicates={{
                  minSize,
                  onMinSize: setMinSize,
                  running: m.searching,
                  last: m.searched,
                  onFind: () => void m.findDuplicates(minSize),
                  onForget: () => void m.forgetDuplicates(),
                  onCancel: m.cancelScan,
                }}
                basket={m.basket}
                onToggle={m.toggleBasket}
                onPick={m.pick}
                removal={!elevated}
                onError={m.report}
                handle={list}
              />
              {many?.row === "copies" ? (
                <CopiesPanel set={many} held={m.held} basket={m.basket} onPick={m.pick} removal={!elevated} />
              ) : many ? (
                <ProjectPanel scan={summary.scan} project={many} basket={m.basket} onPick={m.pick} removal={!elevated} onError={m.report} />
              ) : (
                <DetailPanel
                  selected={m.selected}
                  lastAccessRecorded={summary.lastAccessRecorded}
                  basket={m.basket}
                  onToggle={m.toggleBasket}
                  removal={!elevated}
                  onScanFolder={(item) => scan({ kind: "folder", item })}
                  onError={m.report}
                />
              )}
            </div>
          )
        )}
        {summary && !scanning && m.basket.length > 0 && (
          <RemovalTray count={m.basket.length} frees={m.basketFrees} onReview={() => setReviewing(true)} onClear={m.clearBasket} />
        )}
      </main>
      {holding && (
        <main className="app app-holding">
          <HoldingArea held={m.held} notes={notes} onClose={() => setHolding(false)} onChanged={m.left} onError={m.report} />
          {m.error && (
            <p className="alert" role="alert">
              <span className="mark" aria-hidden="true" />
              <span>{m.error}</span>
              <button type="button" className="link" onClick={m.dismissError}>
                Dismiss
              </button>
            </p>
          )}
        </main>
      )}
      {goal && summary && (
        <GoalDialog
          scan={summary.scan}
          basket={m.basket}
          held={m.held}
          onClose={() => setGoal(false)}
          onReview={(add) => {
            m.pick(add, true);
            setGoal(false);
            setReviewing(true);
          }}
          onError={m.report}
        />
      )}
      {reviewing && summary && (
        <RemovalReview
          scan={summary.scan}
          nodes={m.basket}
          onClose={() => setReviewing(false)}
          onMoved={m.moved}
          onPutBack={m.putBackLast}
          onOpenHolding={() => {
            setReviewing(false);
            setHolding(true);
          }}
          onError={m.report}
        />
      )}
      {about && <AboutDialog onClose={() => setAbout(false)} />}
    </div>
  );
}
