import { type KeyboardEvent, useEffect, useState } from "react";
import * as api from "../api";
import { countOf, formatBytes } from "../format";
import type { ProjectRow, Row, Scope } from "../types";
import { isSmart, SMART, type SmartView, VIEW_LABEL, type View } from "./ListControls";

const ABOUT: Record<SmartView, string> = {
  biggest: "The largest files anywhere",
  safe: "What can go, with proof",
  grew: "Folders that gained since an earlier scan",
  untouched: "Big things nothing new was put in",
  projects: "What each project can rebuild",
  duplicates: "Files with the same contents",
};

/**
 * The views that answer a question, in one drop-down. It is the browser's own popover: that
 * draws it above everything, closes it on Escape or a click elsewhere, and hands the focus back.
 */
export function SmartViews({ view, onView }: { view: View; onView: (view: View) => void }) {
  const current = isSmart(view);
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const all = [...event.currentTarget.querySelectorAll("button")];
    all[(all.indexOf(document.activeElement as HTMLButtonElement) + step + all.length) % all.length].focus();
  };
  return (
    <>
      <button type="button" className={current ? "ghost smart current" : "ghost smart"} popoverTarget="smart-views">
        {current ? VIEW_LABEL[view] : "Smart views"}
        <span className="caret" aria-hidden="true" />
      </button>
      <div
        id="smart-views"
        className="smart-menu"
        popover="auto"
        role="group"
        aria-label="Smart views"
        onKeyDown={onKeyDown}
        onToggle={(event) => {
          if (event.newState !== "open") return;
          const menu = event.currentTarget;
          (menu.querySelector<HTMLElement>("[aria-pressed=true]") ?? menu.querySelector("button"))?.focus();
        }}
      >
        {SMART.map((smart, i) => (
          <button
            key={smart}
            type="button"
            aria-pressed={view === smart}
            aria-describedby={`about-${smart}`}
            aria-label={VIEW_LABEL[smart]}
            popoverTarget="smart-views"
            popoverTargetAction="hide"
            onClick={() => onView(smart)}
          >
            <span>
              <b>{VIEW_LABEL[smart]}</b>
              <span id={`about-${smart}`} className="quiet">
                {ABOUT[smart]}
              </span>
            </span>
            <span className="quiet">Ctrl+{i + 4}</span>
          </button>
        ))}
      </div>
    </>
  );
}

/** Why a list has nothing in it, and what would put something there. */
export function EmptyView({ scope, filtered, wholeDrive }: { scope: Scope; filtered: boolean; wholeDrive: boolean }) {
  let text = "Nothing here matches. Loosen a filter, or choose another category.";
  if (scope.kind === "grew" && !wholeDrive) {
    text = "Only scans of a whole drive are saved and compared. Scan the drive to see what grew.";
  } else if (scope.kind === "grew" && !scope.since) {
    text =
      "There is no earlier scan of this drive to compare with yet. Memoger saves every scan of a whole drive: scan again on another day, and this view shows which folders grew.";
  } else if (filtered) {
    // the filter is the likelier reason
  } else if (scope.kind === "grew") {
    text = "No folder grew since that scan. Folders under 10 MB are not compared.";
  } else if (scope.kind === "untouched") {
    text = "Nothing this large has been left alone for that long. Try a smaller size or a shorter time.";
  } else if (scope.kind === "projects") {
    text = scope.idleDays
      ? "No project with leftovers has been left alone for six months."
      : "Memoger found no folders that a project here can rebuild.";
  }
  return <p className="empty">{text}</p>;
}

interface ProjectProps {
  scan: number;
  project: ProjectRow;
  basket: number[];
  onPick: (nodes: number[], on: boolean) => void;
  /** Off while Memoger runs as administrator. */
  removal: boolean;
  onError: (error: unknown) => void;
}

/** The selected project: what it can rebuild, and all of that onto the removal list at once. */
export function ProjectPanel({ scan, project, basket, onPick, removal, onError }: ProjectProps) {
  const [folders, setFolders] = useState<Row[]>([]);
  useEffect(() => {
    let current = true;
    setFolders([]);
    const scope: Scope = { kind: "projectFolders", project: project.id };
    api
      .queryRows(scan, { scope, filter: {}, sort: "size", descending: true, offset: 0, limit: 50 })
      .then((page) => current && setFolders(page.rows), onError);
    return () => {
      current = false;
    };
  }, [scan, project, onError]);

  const picked = project.folders.every((node) => basket.includes(node));
  const count = project.folders.length;
  return (
    <aside className="detail" aria-label="Details" tabIndex={0}>
      <h2 className="detail-name">{project.name}</h2>
      <p className="mono detail-path">{project.path}</p>
      <p>
        {countOf(count, "folder")} that the project's own tools make again. Removing {count === 1 ? "it" : "them"} frees{" "}
        <b className="fig">{formatBytes(project.frees)}</b>. Nothing else in the project is touched.
      </p>
      <ul className="inside">
        {folders.map(
          (row) =>
            row.row === "item" && (
              <li key={row.id}>
                <span />
                <span>{row.name}</span>
                <span className="fig">{formatBytes(row.diskSize)}</span>
              </li>
            ),
        )}
        {folders.length > 0 && count > folders.length && <li className="quiet">and {count - folders.length} more</li>}
      </ul>
      <div className="detail-actions">
        <button type="button" className="button" disabled={!picked && !removal} onClick={() => onPick(project.folders, !picked)}>
          {picked ? "Take off removal list" : `Add ${countOf(count, "folder")} to removal list`}
        </button>
        {!removal && <p className="quiet">Removal is off while Memoger runs as administrator.</p>}
      </div>
      <p className="quiet">Press Enter on the project to open its folders.</p>
    </aside>
  );
}
