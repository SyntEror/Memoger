import { type KeyboardEvent, type Ref, useCallback, useEffect, useImperativeHandle, useMemo, useReducer, useRef, useState } from "react";
import * as api from "../api";
import { formatBytes, formatCount, formatDate } from "../format";
import { CATEGORY_LABEL, VERDICT_LABEL, type AgeBand, type Category, type CopiesRow, type Filter, type GroupBy, type ItemRef, type NodeKind, type ProjectRow, type Query, type Row, type Scope, type Sort, type Verdict } from "../types";
import { GROUP_LABEL, inFixedOrder, ListControls, UNTOUCHED, VIEW_LABEL, type View } from "./ListControls";
import { DuplicateControls, type DuplicateSearch, DuplicatesNote, SearchStatus } from "./Duplicates";
import { EmptyView } from "./SmartViews";
import { PickedMark, VerdictMark } from "./VerdictMark";
import { VirtualList } from "./VirtualList";

const PAGE = 200;
const ROW_HEIGHT = 36;
// ponytail: a browser cannot lay out a box much taller than 33 million pixels, so the list
// stops here and says so. Map scroll position to rows if anyone needs to scroll past it.
const MOST_ROWS = 500_000;

const SHORT_CATEGORY: Record<Category, string> = {
  system: "System",
  recycleBin: "Bin",
  caches: "Caches",
  games: "Games",
  apps: "Apps",
  development: "Dev",
  videos: "Videos",
  images: "Images",
  audio: "Audio",
  documents: "Docs",
  archives: "Archives",
  other: "Other",
  holding: "Held",
};

const AGE_LABEL: Record<AgeBand, string> = {
  thisMonth: "Modified in the last 30 days",
  thisYear: "Modified in the last year",
  oneToThreeYears: "Modified 1 to 3 years ago",
  older: "Not modified for over 3 years",
};

/** The filter a group row's key goes into when the group is opened. */
const GROUP_FILTER: Record<GroupBy, keyof Filter & GroupBy> = {
  category: "category",
  owner: "owner",
  fileType: "fileType",
  ageBand: "ageBand",
  verdict: "verdict",
};

/** One step of the way down: a folder that was opened, or a group. */
interface Level {
  scope: Scope;
  label: string;
  /** The row that was selected here when a row was opened, to come back to. */
  index: number;
  /** The filter opening this level set, taken off again when leaving it. */
  clear?: keyof Filter;
}

function groupLabel(by: GroupBy, row: Extract<Row, { row: "group" }>): string {
  if (by === "category") return CATEGORY_LABEL[row.key as Category] ?? row.label;
  if (by === "verdict") return VERDICT_LABEL[row.key as Verdict] ?? row.label;
  if (by === "ageBand") return AGE_LABEL[row.key as AgeBand] ?? row.label;
  return row.label;
}

function Icon({ kind }: { kind: "dir" | "file" | "link" | "group" }) {
  const shape = {
    dir: "M1.5 3.5h4l1.5 1.5h7.5v8h-13z",
    file: "M3.5 1.5h6l3 3v10h-9zM9.5 1.5v3h3",
    link: "M6 4.5h6.5v6.5M12.5 4.5l-9 9",
    group: "M2 3.5h12M2 8h12M2 12.5h12",
  }[kind];
  return (
    <svg className={`icon icon-${kind}`} viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <path d={shape} />
    </svg>
  );
}

/** What the top menu reads and does here. The list keeps its own view and its place in it. */
export interface ListHandle {
  view: View;
  canGoUp: boolean;
  /** What the selected row is. Null for a group, and when no row is selected. */
  selectedKind: NodeKind | null;
  /** False for a list that comes in one order only. */
  canSort: boolean;
  /** Whether the selected row may go on the removal list, or is on it and may come off. */
  canToggle: boolean;
  changeView: (view: View) => void;
  changeSort: (sort: Sort, descending: boolean) => void;
  goUp: () => void;
}

interface Props {
  scan: number;
  rootNode: number;
  rootLabel: string;
  lastAccessRecorded: boolean;
  /** The saved scans to compare with, newest first, and why this one could not be saved. */
  earlier: number[];
  notSaved: string | null;
  wholeDrive: boolean;
  query: Query;
  setQuery: (query: Query) => void;
  onSelect: (item: ItemRef | null) => void;
  /** Hears of a selected row that is more than one item: a project, or a set of copies. */
  onSelectMany: (row: ProjectRow | CopiesRow | null) => void;
  duplicates: DuplicateSearch;
  /** The removal list, and adding to it or taking off. */
  basket: number[];
  onToggle: (node: number) => void;
  /** Puts these on the removal list, or takes them all off. */
  onPick: (nodes: number[], on: boolean) => void;
  /** Off while Memoger runs as administrator. */
  removal: boolean;
  onError: (error: unknown) => void;
  handle?: Ref<ListHandle>;
}

/** The ranked list: its controls, the way down into folders and groups, and the rows. */
export function ItemList(props: Props) {
  const { scan, rootNode, rootLabel, lastAccessRecorded, earlier, notSaved, wholeDrive, query, setQuery } = props;
  const { onSelect, onSelectMany, duplicates, basket, onToggle, onPick, removal, onError, handle } = props;
  const [view, setView] = useState<View>("folders");
  const [groupBy, setGroupBy] = useState<GroupBy>("category");
  const [levels, setLevels] = useState<Level[]>([{ scope: query.scope, label: rootLabel, index: 0 }]);
  const [active, setActive] = useState(0);

  // The rows of the query on screen, by page number. A new query starts a new book before
  // anything asks for rows, so the list never mixes two queries and an answer that comes
  // late lands in a book nobody reads.
  const book = useMemo(
    () => ({ pages: new Map<number, Row[]>(), asked: new Set<number>(), total: 0, answered: false }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [scan, query],
  );
  const onScreen = useRef(book);
  onScreen.current = book;
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const total = book.total;

  const load = useCallback(
    (page: number) => {
      if (book.asked.has(page)) return;
      book.asked.add(page);
      if (query.scope.kind === "grew" && !query.scope.since) {
        book.answered = true; // there is no earlier scan to ask about
        redraw();
        return;
      }
      api.queryRows(scan, { ...query, offset: page * PAGE, limit: PAGE }).then(
        (result) => {
          book.pages.set(page, result.rows);
          book.total = result.total;
          book.answered = true;
          redraw();
        },
        (error) => {
          if (onScreen.current === book) onError(error);
        },
      );
    },
    [scan, query, book, onError],
  );

  useEffect(() => load(0), [load]);

  const needRows = useCallback(
    (from: number, to: number) => {
      for (let page = Math.floor(from / PAGE); page <= Math.floor((to - 1) / PAGE); page++) load(page);
    },
    [load],
  );

  const rowAt = (index: number) => book.pages.get(Math.floor(index / PAGE))?.[index % PAGE];
  const count = Math.min(total, MOST_ROWS);
  const activeRow = rowAt(active);
  /** The one item the selected row stands for, if it does. */
  const activeItem = activeRow?.row === "item" || activeRow?.row === "grown" ? activeRow : null;
  const activeNode = activeItem?.id ?? null;
  const activeProject = activeRow?.row === "project" ? activeRow : null;
  const activeMany = activeRow?.row === "copies" ? activeRow : activeProject;

  useEffect(() => {
    onSelect(activeNode === null ? null : { scan, node: activeNode });
  }, [activeNode, scan, onSelect]);

  useEffect(() => {
    onSelectMany(activeMany);
    return () => onSelectMany(null);
  }, [activeMany, onSelectMany]);

  /** Among the topmost Safe items what a row frees leads, and its size stands in the other column. */
  const leadsWithFrees = query.scope.kind === "roots";
  const figures = (row: Row): [lead: number, other: number] => {
    if (row.row === "grown") return [row.gain, 0];
    if (row.row === "project" || row.row === "copies") return [row.frees, 0];
    if (row.row === "group") return [row.diskSize, 0];
    return leadsWithFrees ? [row.reclaimable, row.diskSize] : [row.diskSize, row.reclaimable];
  };

  /** Bars compare rows with each other: the largest row seen so far fills the bar. */
  let largest = 0;
  for (const rows of book.pages.values()) for (const row of rows) largest = Math.max(largest, figures(row)[0]);

  // A folder that holds something to keep looks like any other here. The review says so.
  const canToggle =
    activeItem !== null &&
    (basket.includes(activeItem.id) ||
      (removal && activeItem.verdict !== "keep" && activeItem.kind !== "link" && !activeItem.unreadable && !activeItem.gone));
  const allPicked = (nodes: number[]) => nodes.every((node) => basket.includes(node));

  // ---- moving around -------------------------------------------------------------------

  const startAt = (nextView: View, scope: Scope, label: string, patch: Partial<Query> = {}) => {
    setView(nextView);
    setLevels([{ scope, label, index: 0 }]);
    setActive(0);
    setQuery({ ...query, ...patch, scope, offset: 0 });
  };

  const changeView = (next: View, by = groupBy) => {
    if (next === "folders") {
      // Folders can only be narrowed by category and text.
      const { category, text } = query.filter;
      startAt(next, { kind: "children", parent: rootNode }, rootLabel, { filter: { category, text } });
    } else if (next === "grouped") {
      startAt(next, { kind: "groups", by }, `By ${GROUP_LABEL[by].toLowerCase()}`);
    } else if (next === "biggest") {
      startAt(next, { kind: "files" }, VIEW_LABEL[next], { sort: "size", descending: true });
    } else if (next === "safe") {
      const { category, text } = query.filter;
      startAt(next, { kind: "roots", verdict: "safe" }, VIEW_LABEL[next], {
        sort: "reclaimable",
        descending: true,
        filter: { category, text },
      });
    } else if (next === "files") {
      startAt(next, { kind: "files" }, VIEW_LABEL[next]);
    } else {
      const scope = {
        grew: { kind: "grew", since: earlier[0] ?? 0 },
        untouched: UNTOUCHED,
        projects: { kind: "projects", idleDays: null },
        duplicates: { kind: "duplicates" },
      }[next] as Scope;
      const { category, text } = query.filter;
      startAt(next, scope, VIEW_LABEL[next], {
        sort: "size",
        descending: true,
        filter: next === "projects" || next === "duplicates" ? { text } : { category, text }, // those are not by category
      });
    }
  };

  const open = (row: Row | undefined, index: number) => {
    if (!row) return;
    let next: Level;
    let filter = query.filter;
    if (row.row === "group") {
      if (query.scope.kind !== "groups") return;
      const field = GROUP_FILTER[query.scope.by];
      next = { scope: { kind: "files" }, label: groupLabel(query.scope.by, row), index: 0, clear: field };
      filter = { ...filter, [field]: row.key };
    } else if (row.row === "project") {
      next = { scope: { kind: "projectFolders", project: row.id }, label: row.name, index: 0 };
    } else if (row.row !== "copies" && row.kind === "dir") {
      next = { scope: { kind: "children", parent: row.id }, label: row.name, index: 0 };
    } else {
      return; // a file has nothing inside, and a link is never followed
    }
    setLevels([...levels.slice(0, -1), { ...levels[levels.length - 1], index }, next]);
    setActive(0);
    setQuery({ ...query, scope: next.scope, filter, offset: 0 });
  };

  /** Back up to the level at `depth`, taking off the filters the levels below it set. */
  const backTo = (depth: number) => {
    if (depth < 0 || depth >= levels.length - 1) return;
    const filter = { ...query.filter };
    for (const left of levels.slice(depth + 1)) if (left.clear) filter[left.clear] = null;
    setLevels(levels.slice(0, depth + 1));
    setActive(levels[depth].index);
    setQuery({ ...query, scope: levels[depth].scope, filter, offset: 0 });
  };

  const changeFilter = useCallback(
    (patch: Partial<Filter>) => {
      const filter = { ...query.filter, ...patch };
      const needsFiles = [
        filter.owner,
        filter.fileType,
        filter.ageBand,
        filter.minSize,
        filter.created,
        filter.modified,
        filter.verdict,
      ].some((value) => value != null);
      // Leaving Safe to remove for a filter it cannot answer keeps to what is safe.
      if (view === "safe" && !("verdict" in patch) && needsFiles) filter.verdict = "safe";
      setActive(0);
      if ((view === "folders" && needsFiles) || (view === "safe" && (needsFiles || "verdict" in patch))) {
        setView("files");
        setLevels([{ scope: { kind: "files" }, label: VIEW_LABEL.files, index: 0 }]);
        setQuery({ ...query, scope: { kind: "files" }, filter, offset: 0 });
      } else {
        setQuery({ ...query, filter, offset: 0 });
      }
    },
    [query, setQuery, view],
  );

  /** Takes a filter off. One that opening a group put on comes off by leaving that group. */
  const removeFilter = (field: "owner" | "fileType" | "ageBand") => {
    const depth = levels.findIndex((level) => level.clear === field);
    if (depth > 0) backTo(depth - 1);
    else changeFilter({ [field]: null });
  };

  const changeSort = (sort: Sort, descending: boolean) => {
    if (view === "biggest") setView("files");
    setActive(0);
    setQuery({ ...query, sort, descending, offset: 0 });
  };

  useImperativeHandle(handle, () => ({
    view,
    canGoUp: levels.length > 1,
    selectedKind: activeItem?.kind ?? null,
    canSort: !inFixedOrder(query.scope),
    canToggle,
    changeView,
    changeSort,
    goUp: () => backTo(levels.length - 2),
  }));

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const last = count - 1;
    const moves: Record<string, () => void> = {
      ArrowDown: () => setActive(Math.min(active + 1, last)),
      ArrowUp: () => setActive(Math.max(active - 1, 0)),
      PageDown: () => setActive(Math.min(active + 10, last)),
      PageUp: () => setActive(Math.max(active - 10, 0)),
      Home: () => setActive(0),
      End: () => setActive(Math.max(last, 0)),
      Enter: () => open(activeRow, active),
      ArrowRight: () => open(activeRow, active),
      Backspace: () => backTo(levels.length - 2),
      ArrowLeft: () => backTo(levels.length - 2),
      " ": () => {
        if (canToggle && activeNode !== null) onToggle(activeNode);
        else if (activeProject && (removal || allPicked(activeProject.folders))) onPick(activeProject.folders, !allPicked(activeProject.folders));
      },
    };
    const move = moves[event.key];
    if (!move) return;
    event.preventDefault();
    move();
  };

  // ---- drawing -------------------------------------------------------------------------

  const chips = (["owner", "fileType", "ageBand"] as const).filter((field) => query.filter[field] != null);
  const chipText = {
    owner: (value: string) => `Belongs to ${value || "nothing known"}`,
    fileType: (value: string) => (value ? `.${value} files` : "Files with no extension"),
    ageBand: (value: string) => AGE_LABEL[value as AgeBand],
  };

  const renderRow = (index: number) => {
    const row = rowAt(index);
    const selected = index === active;
    const common = {
      id: `row-${index}`,
      role: "option" as const,
      "aria-selected": selected,
      className: selected ? "item cols selected" : "item cols",
      onClick: () => setActive(index),
      onDoubleClick: () => open(row, index),
    };
    if (!row) {
      return (
        <div key={index} {...common}>
          <span className="quiet">Loading…</span>
        </div>
      );
    }
    const [lead, other] = figures(row);
    const size = (
      <span className="cell-size">
        <span className="meter">
          <span style={{ width: `${largest ? (lead / largest) * 100 : 0}%` }} />
        </span>
        <span className="fig">
          {row.row === "grown" && "+"}
          {formatBytes(lead)}
        </span>
      </span>
    );
    if (row.row === "project") {
      return (
        <div key={index} {...common}>
          {size}
          <span className="cell-name" title={row.path}>
            {allPicked(row.folders) && <PickedMark />}
            <Icon kind="dir" />
            <span className="name">
              {row.name} <span className="quiet">{row.path}</span>
            </span>
          </span>
          <span className="fig cell-free">{formatBytes(row.size)}</span>
          <span className="cell-count">{formatCount(row.folders.length)}</span>
          <span className="cell-date">{formatDate(row.lastWorkedMs ?? 0) || "Not known"}</span>
        </div>
      );
    }
    if (row.row === "copies") {
      return (
        <div key={index} {...common}>
          {size}
          <span className="cell-name">
            <Icon kind="file" />
            <span className="name">{row.copies[0]?.info.name}</span>
          </span>
          <span className="cell-count">{formatCount(row.copies.filter((copy) => !copy.gone).length)}</span>
          <span className="fig cell-free">{formatBytes(row.size)}</span>
        </div>
      );
    }
    if (row.row === "grown") {
      return (
        <div key={index} {...common}>
          {size}
          <span className="cell-name" title={row.path}>
            {basket.includes(row.id) && <PickedMark />}
            <Icon kind={row.kind} />
            <span className="name">
              {row.name} <span className="quiet">{row.path}</span>
            </span>
          </span>
          <span className="fig cell-free">{row.then === null ? <span className="quiet">&lt;10 MB</span> : formatBytes(row.then)}</span>
          <span className="fig cell-free">{formatBytes(row.diskSize)}</span>
          <span>
            <VerdictMark verdict={row.verdict} />
          </span>
        </div>
      );
    }
    if (row.row === "group") {
      return (
        <div key={index} {...common}>
          {size}
          <span className="cell-name">
            <Icon kind="group" />
            <span className="name">{query.scope.kind === "groups" ? groupLabel(query.scope.by, row) : row.label}</span>
          </span>
          <span className="quiet cell-count">{formatCount(row.count)} files</span>
        </div>
      );
    }
    return (
      <div key={index} {...common}>
        {size}
        <span className="cell-name">
          {basket.includes(row.id) && <PickedMark />}
          <Icon kind={row.kind} />
          <span className="name">{row.name}</span>
          {row.unreadable && <span className="quiet tag">could not be read</span>}
        </span>
        <span>
          <VerdictMark verdict={row.verdict} />
        </span>
        <span className="fig cell-free">{other > 0 && formatBytes(other)}</span>
        <span className={`cell-category cat-${row.category}`}>
          <span className="key" aria-hidden="true" />
          {SHORT_CATEGORY[row.category]}
        </span>
        <span className="cell-owner">
          {row.owner?.name}
          {row.owner && !row.owner.confirmed && <span className="quiet"> (likely)</span>}
        </span>
        <span className="cell-date">{formatDate(row.modifiedMs)}</span>
        <span className="cell-date col-created">{formatDate(row.createdMs)}</span>
        {lastAccessRecorded && <span className="cell-date col-opened">{formatDate(row.accessedMs)}</span>}
      </div>
    );
  };

  const ownColumns = ["groups", "grew", "projects", "duplicates"].includes(query.scope.kind);
  return (
    <section
      className={["pane", !lastAccessRecorded && "no-opened", ownColumns && `own ${query.scope.kind}`].filter(Boolean).join(" ")}
      aria-label="What is using the space"
    >
      <ListControls
        view={view}
        top={levels[0].scope}
        onTop={(scope) => startAt(view, scope, VIEW_LABEL[view])}
        earlier={earlier}
        duplicateControls={<DuplicateControls search={duplicates} found={total > 0} />}
        groupBy={groupBy}
        query={query}
        lastAccessRecorded={lastAccessRecorded}
        onView={changeView}
        onGroupBy={(by) => {
          setGroupBy(by);
          changeView("grouped", by);
        }}
        onSort={changeSort}
        onFilter={changeFilter}
      >
        <nav className="trail" aria-label="Where you are">
          {levels.map((level, depth) =>
            depth < levels.length - 1 ? (
              <button key={depth} type="button" className="link" onClick={() => backTo(depth)}>
                {level.label}
              </button>
            ) : (
              <b key={depth} aria-current="location">
                {level.label}
              </b>
            ),
          )}
        </nav>
        {chips.map((field) => (
          <button key={field} type="button" className="chip" onClick={() => removeFilter(field)}>
            {chipText[field](query.filter[field] as string)}
            <span aria-hidden="true">×</span>
            <span className="sr">, remove this filter</span>
          </button>
        ))}
        <span className="quiet crumbs-count">
          {total > MOST_ROWS
            ? `First ${formatCount(MOST_ROWS)} of ${formatCount(total)} shown. Filter or sort to reach the rest.`
            : book.answered && `${formatCount(total)} ${total === 1 ? "row" : "rows"}`}
        </span>
      </ListControls>

      <div className="cols head" aria-hidden="true">
        <span className="label">
          {query.scope.kind === "duplicates" ? "Frees up to" : query.scope.kind === "grew" ? "Grew by" : leadsWithFrees || query.scope.kind === "projects" ? "Frees" : "Size on disk"}
        </span>
        <span className="label">{query.scope.kind === "projects" ? "Project" : "Name"}</span>
        {query.scope.kind === "grew" && (
          <>
            <span className="label cell-free">Then</span>
            <span className="label cell-free">Now</span>
            <span className="label">Verdict</span>
          </>
        )}
        {query.scope.kind === "projects" && (
          <>
            <span className="label cell-free">Size on disk</span>
            <span className="label cell-free">Folders</span>
            <span className="label">Last worked on</span>
          </>
        )}
        {query.scope.kind === "duplicates" && (
          <>
            <span className="label cell-free">Copies</span>
            <span className="label cell-free">Each</span>
          </>
        )}
        {!ownColumns && (
          <>
            <span className="label">Verdict</span>
            <span className="label cell-free">{leadsWithFrees ? "Size on disk" : "Safe to free"}</span>
            <span className="label cell-category">Category</span>
            <span className="label cell-owner">Belongs to</span>
            <span className="label">Modified</span>
            <span className="label col-created">Created</span>
            {lastAccessRecorded && <span className="label col-opened">Last opened (approximate)</span>}
          </>
        )}
      </div>

      <VirtualList
        className={book.answered && !count ? "vlist none" : "vlist"}
        role="listbox"
        tabIndex={0}
        aria-label="Items, largest first unless sorted otherwise"
        aria-activedescendant={count ? `row-${active}` : undefined}
        onKeyDown={onKeyDown}
        count={count}
        rowHeight={ROW_HEIGHT}
        renderRow={renderRow}
        onNeedRows={needRows}
        reveal={active}
        resetKey={book}
      />
      {query.scope.kind === "duplicates" && <SearchStatus search={duplicates} />}
      {query.scope.kind === "duplicates" && (duplicates.running || book.answered) && <DuplicatesNote search={duplicates} found={total > 0} filtered={Boolean(query.filter.text)} />}
      {book.answered && total === 0 && query.scope.kind !== "duplicates" && (
        <EmptyView scope={query.scope} filtered={Boolean(query.filter.text || query.filter.category)} wholeDrive={wholeDrive} />
      )}
      {query.scope.kind === "grew" && total > 0 && (
        <p className="empty">Gains of 100 MB or more. A folder that was renamed, moved or could not be read before counts as grown.</p>
      )}
      {query.scope.kind === "grew" && notSaved && (
        <p className="empty">This scan could not be saved, so a later one cannot be compared with it. {notSaved}</p>
      )}
    </section>
  );
}
