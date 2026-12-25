import { useEffect, useRef } from "react";
import { countOf, formatBytes, formatCount, formatDate } from "../format";
import type { CopiesRow, CopyRow, DuplicateProgress, DuplicatesFound, HeldList } from "../types";
import { Pick } from "./ListControls";

const MB = 1024 ** 2;
const SIZES: [label: string, bytes: number][] = [
  ["1 MB", MB],
  ["10 MB", 10 * MB],
  ["100 MB", 100 * MB],
  ["1 GB", 1024 * MB],
];

/** The search for duplicates: what it did, how far it is, and what can be asked of it. */
export interface DuplicateSearch {
  minSize: number;
  onMinSize: (bytes: number) => void;
  running: DuplicateProgress | null;
  /** How the last one ended; null when there was none on this scan. */
  last: (DuplicatesFound & { minSize: number }) | null;
  onFind: () => void;
  onForget: () => void;
  onCancel: () => void;
}

/** `found`: there are sets in the list. */
export function DuplicateControls({ search, found }: { search: DuplicateSearch; found: boolean }) {
  const known = found || search.last !== null;
  return (
    <>
      <Pick label="At least" value={search.minSize} choices={SIZES} onPick={search.onMinSize} />
      <button type="button" className="ghost" disabled={search.running !== null} onClick={search.onFind}>
        {known ? "Search again" : "Find duplicates"}
      </button>
      {known && (
        <button type="button" className="ghost" disabled={search.running !== null} onClick={search.onForget}>
          Forget these results
        </button>
      )}
    </>
  );
}

const unread = (last: DuplicatesFound) =>
  last.unread > 0 && `${countOf(last.unread, "file")} could not be compared: in use, changed, or refused by Windows.`;

/** Tells a screen reader when the search starts and what came of it, and catches the keyboard
 *  focus when the button that had it goes away with the search. */
export function SearchStatus({ search }: { search: DuplicateSearch }) {
  const running = search.running !== null;
  const before = useRef(running);
  useEffect(() => {
    if (before.current !== running && document.activeElement === document.body) {
      document.querySelector<HTMLElement>(".vlist")?.focus();
    }
    before.current = running;
  }, [running]);
  const { last } = search;
  const done = last && [`The search is done: ${countOf(last.sets, "set")} of files with the same contents.`, unread(last)];
  return (
    <p role="status" className="spoken">
      {running ? "Searching for duplicates." : done?.filter(Boolean).join(" ")}
    </p>
  );
}

/** What stands under the list: how the search goes, or what it could not do. */
export function DuplicatesNote({ search, found, filtered }: { search: DuplicateSearch; found: boolean; filtered: boolean }) {
  const { running, last } = search;
  const size = (bytes: number) => SIZES.find(([, value]) => value === bytes)?.[0] ?? formatBytes(bytes);
  if (running) {
    return (
      <div className="empty search-note">
        <p>
          <b>{running.ofBytes ? "Comparing whole files. " : "Comparing the start and end of each file. "}</b>
          {formatCount(running.files)} of {countOf(running.ofFiles, "file")}
          {running.ofBytes > 0 && `, ${formatBytes(running.bytes)} of ${formatBytes(running.ofBytes)} read`}. You can use the other views meanwhile.
        </p>
        <button type="button" className="button secondary" onClick={search.onCancel}>
          Cancel the search
        </button>
      </div>
    );
  }
  if (!last && !found) {
    return (
      <div className="empty search-note">
        <p>
          Memoger reads the files of {size(search.minSize)} or more that it cannot vouch for, and compares their contents. On a full
          drive this can take several minutes. Nothing is changed, and files that are only in the cloud are left alone.
        </p>
        <button type="button" className="button" onClick={search.onFind}>
          Find duplicates
        </button>
      </div>
    );
  }
  const notes = [
    !found && (filtered ? "No set has that name." : `No two files of ${size(last?.minSize ?? search.minSize)} or more have the same contents.`),
    last && unread(last),
    last && last.datesMayMove > 0 && `Windows may have moved the "last opened" date of ${countOf(last.datesMayMove, "file")}.`,
  ].filter(Boolean);
  return notes.length ? <p className="empty">{notes.join(" ")}</p> : null;
}

/** That moving things frees nothing yet, and what already waits to be deleted. */
export function WaitingNote({ held }: { held: HeldList | null }) {
  return (
    <p className="note">
      Space comes back only when you delete things in the holding area for good.{" "}
      {held?.items.length ? (
        <>
          <b>{formatBytes(held.frees)}</b> is waiting there now.
        </>
      ) : (
        "Nothing is waiting there now."
      )}
    </p>
  );
}

interface CopiesProps {
  set: CopiesRow;
  held: HeldList | null;
  basket: number[];
  onPick: (nodes: number[], on: boolean) => void;
  /** Off while Memoger runs as administrator. */
  removal: boolean;
}

/** The copies of the selected set. None is ticked to begin with, and the last one cannot be. */
export function CopiesPanel({ set, held, basket, onPick, removal }: CopiesProps) {
  const within = (copy: CopyRow) => copy.inside.some((node) => basket.includes(node));
  // A file with several names counts as going as soon as one of them does: only a copy that
  // stays for certain is one that may be left as the last.
  const going = (copy: CopyRow) => within(copy) || copy.nodes.some((node) => basket.includes(node));
  const staying = set.copies.filter((copy) => !copy.gone && !going(copy)).length;
  return (
    <aside className="detail" aria-label="Details" tabIndex={0}>
      <h2 className="detail-name">{countOf(set.copies.length, "file")} with the same contents</h2>
      <p>{formatBytes(set.size)} each. Tick the copies to put on the removal list. One copy always stays.</p>
      <ul className="copies">
        {set.copies.map((copy) => {
          const picked = going(copy);
          const last = !picked && staying === 1;
          const why = copy.gone
            ? "In the holding area."
            : within(copy)
              ? "Goes with a folder on the removal list."
              : last
                ? "The last copy stays."
                : `Modified ${formatDate(copy.info.modifiedMs) || "at an unknown time"}.`;
          return (
            <li key={copy.nodes[0]}>
              <label>
                <input
                  type="checkbox"
                  checked={picked && !copy.gone}
                  disabled={copy.gone || within(copy) || last || (!picked && !removal)}
                  onChange={(event) => onPick(copy.nodes, event.target.checked)}
                />
                <span>
                  <b>{copy.info.name}</b>
                  <span className="mono quiet">{copy.path}</span>
                  <span className="quiet">
                    {why}
                    {copy.nodes.length > 1 && ` This file has ${copy.nodes.length} names, which go together.`}
                  </span>
                </span>
              </label>
            </li>
          );
        })}
      </ul>
      {!removal && <p className="quiet">Removal is off while Memoger runs as administrator.</p>}
      <WaitingNote held={held} />
    </aside>
  );
}

export const FIRST_MIN_SIZE = 10 * MB;
