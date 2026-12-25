import { type ReactNode, useEffect, useState } from "react";
import { formatWhen } from "../format";
import { VERDICT_LABEL, type Filter, type GroupBy, type Query, type Scope, type Sort, type Verdict } from "../types";
import { SmartViews } from "./SmartViews";

const PLAIN = ["folders", "files", "grouped"] as const;
export const SMART = ["biggest", "safe", "grew", "untouched", "projects", "duplicates"] as const;
export type SmartView = (typeof SMART)[number];
export type View = (typeof PLAIN)[number] | SmartView;
export const isSmart = (view: View): view is SmartView => (SMART as readonly View[]).includes(view);

export const VIEW_LABEL: Record<View, string> = {
  folders: "Folders",
  files: "All files",
  grouped: "Grouped",
  biggest: "Biggest files",
  safe: "Safe to remove",
  grew: "What grew",
  untouched: "Large and untouched",
  projects: "Project leftovers",
  duplicates: "Duplicates",
};

export const GROUP_LABEL: Record<GroupBy, string> = {
  category: "Category",
  owner: "Owner",
  fileType: "File type",
  ageBand: "Age",
  verdict: "Verdict",
};

export const SORT_LABEL: Record<Sort, string> = {
  size: "Size",
  modified: "Date modified",
  created: "Date created",
  accessed: "Last opened",
  name: "Name",
  itemCount: "Items inside",
  reclaimable: "Safe to free",
};

const MB = 1024 ** 2;
const SIZES: [label: string, bytes: number][] = [
  ["1 MB or more", MB],
  ["100 MB or more", 100 * MB],
  ["1 GB or more", 1024 * MB],
  ["10 GB or more", 10 * 1024 * MB],
];

const DAY = 86_400_000;
/** Each choice gives the range of modified dates it means, as of now. */
const AGES: [label: string, range: (now: number) => [number, number]][] = [
  ["In the last 30 days", (now) => [now - 30 * DAY, now]],
  ["In the last year", (now) => [now - 365 * DAY, now]],
  ["Over a year ago", (now) => [0, now - 365 * DAY]],
  ["Over 3 years ago", (now) => [0, now - 3 * 365 * DAY]],
];

const GB = 1024 * MB;
export const HALF_A_YEAR = 182;
const UNTOUCHED_SIZES: [label: string, bytes: number][] = [
  ["100 MB", 100 * MB],
  ["500 MB", 500 * MB],
  ["1 GB", GB],
  ["10 GB", 10 * GB],
];
const UNTOUCHED_DAYS: [label: string, days: number][] = [
  ["6 months", HALF_A_YEAR],
  ["1 year", 365],
  ["2 years", 2 * 365],
  ["3 years", 3 * 365],
];
export const UNTOUCHED: Scope = { kind: "untouched", minSize: GB, days: 365 };

/** These lists come in one order, largest first, whatever is asked for. */
export const inFixedOrder = (scope: Scope) => ["grew", "projects", "duplicates"].includes(scope.kind);

/** A drop-down with its label in small capitals before it. */
export function Pick({ label, name = label, value, choices, onPick }: { label: string; name?: string; value: number; choices: [label: string, value: number][]; onPick: (value: number) => void }) {
  return (
    <label className="field">
      <span className="label" aria-hidden="true">{label}</span>
      <select aria-label={name} value={value} onChange={(event) => onPick(Number(event.target.value))}>
        {choices.map(([text, value]) => (
          <option key={value} value={value}>
            {text}
          </option>
        ))}
      </select>
    </label>
  );
}

interface Props {
  view: View;
  /** What the view lists at its top, with its own choices in it. */
  top: Scope;
  onTop: (scope: Scope) => void;
  /** The saved scans there are to compare with, newest first. */
  earlier: number[];
  duplicateControls: ReactNode;
  groupBy: GroupBy;
  query: Query;
  lastAccessRecorded: boolean;
  onView: (view: View) => void;
  onGroupBy: (by: GroupBy) => void;
  onSort: (sort: Sort, descending: boolean) => void;
  onFilter: (patch: Partial<Filter>) => void;
  /** Shown on the second line, before the search box: where you are in the list. */
  children: ReactNode;
}

export function ListControls(props: Props) {
  const { view, top, onTop, earlier, duplicateControls, groupBy, query, lastAccessRecorded, onView, onGroupBy, onSort, onFilter, children } = props;
  const { filter } = query;
  const [text, setText] = useState(filter.text ?? "");
  const [age, setAge] = useState("");

  // Search a moment after the typing stops, not on every key.
  useEffect(() => {
    if (text === (filter.text ?? "")) return;
    const timer = setTimeout(() => onFilter({ text: text || null }), 250);
    return () => clearTimeout(timer);
  }, [text, filter.text, onFilter]);

  // Another control, or going back to folders, may have dropped the date filter.
  useEffect(() => {
    if (filter.modified == null) setAge("");
  }, [filter.modified]);

  const sorts = (Object.keys(SORT_LABEL) as Sort[]).filter((sort) => sort !== "accessed" || lastAccessRecorded);
  return (
    <>
      <div className="controls">
        <div className="segments" role="group" aria-label="View">
          {PLAIN.map((v) => (
            <button key={v} type="button" aria-pressed={view === v} onClick={() => onView(v)}>
              {VIEW_LABEL[v]}
            </button>
          ))}
        </div>
        <SmartViews view={view} onView={onView} />

        {top.kind === "grew" && earlier.length > 0 && (
          <Pick
            label="Since"
            value={top.since}
            choices={earlier.map((at) => [formatWhen(at), at])}
            onPick={(since) => onTop({ kind: "grew", since })}
          />
        )}
        {top.kind === "untouched" && (
          <>
            <Pick label="At least" value={top.minSize} choices={UNTOUCHED_SIZES} onPick={(minSize) => onTop({ ...top, minSize })} />
            <Pick label="Nothing new for" value={top.days} choices={UNTOUCHED_DAYS} onPick={(days) => onTop({ ...top, days })} />
          </>
        )}
        {top.kind === "projects" && (
          <button
            type="button"
            className="ghost"
            aria-pressed={top.idleDays !== null}
            onClick={() => onTop({ kind: "projects", idleDays: top.idleDays === null ? HALF_A_YEAR : null })}
          >
            Untouched for six months
          </button>
        )}

        {view === "duplicates" && duplicateControls}

        {view === "grouped" && (
          <label className="field">
            <span className="label" aria-hidden="true">Group</span>
            <select aria-label="Group by" value={groupBy} onChange={(event) => onGroupBy(event.target.value as GroupBy)}>
              {(Object.keys(GROUP_LABEL) as GroupBy[]).map((by) => (
                <option key={by} value={by}>
                  {GROUP_LABEL[by]}
                </option>
              ))}
            </select>
          </label>
        )}

        {!inFixedOrder(query.scope) && (
          <>
            <label className="field">
              <span className="label" aria-hidden="true">Sort</span>
              <select aria-label="Sort by" value={query.sort} onChange={(event) => onSort(event.target.value as Sort, query.descending)}>
                {sorts.map((sort) => (
                  <option key={sort} value={sort}>
                    {SORT_LABEL[sort]}
                  </option>
                ))}
              </select>
            </label>
            <button type="button" className="ghost" onClick={() => onSort(query.sort, !query.descending)}>
              <span className={query.descending ? "arrow down" : "arrow"} aria-hidden="true" />
              {query.descending ? "Descending" : "Ascending"}
            </button>
          </>
        )}

        {!["grew", "untouched", "projects", "duplicates"].includes(view) && (
          <>
            <label className="field">
              <select
                aria-label="Minimum size"
                value={filter.minSize ?? ""}
                onChange={(event) => onFilter({ minSize: event.target.value ? Number(event.target.value) : null })}
              >
                <option value="">Any size</option>
                {SIZES.map(([label, bytes]) => (
                  <option key={bytes} value={bytes}>
                    {label}
                  </option>
                ))}
              </select>
            </label>

            <label className="field">
              <select
                aria-label="Modified"
                value={age}
                onChange={(event) => {
                  setAge(event.target.value);
                  const range = AGES.find(([label]) => label === event.target.value)?.[1];
                  onFilter({ modified: range ? range(Date.now()) : null });
                }}
              >
                <option value="">Modified any time</option>
                {AGES.map(([label]) => (
                  <option key={label} value={label}>
                    {label}
                  </option>
                ))}
              </select>
            </label>

            <label className="field">
              <select
                aria-label="Verdict"
                value={query.scope.kind === "roots" ? query.scope.verdict : (filter.verdict ?? "")}
                onChange={(event) => onFilter({ verdict: (event.target.value || null) as Verdict | null })}
              >
                <option value="">Any verdict</option>
                {(Object.keys(VERDICT_LABEL) as Verdict[]).map((verdict) => (
                  <option key={verdict} value={verdict}>
                    {VERDICT_LABEL[verdict]}
                  </option>
                ))}
              </select>
            </label>
          </>
        )}
      </div>
      <div className="crumbs">
        {children}
        <input
          className="search"
          type="search"
          aria-label="Search names and folders"
          placeholder="Search names and folders"
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </div>
    </>
  );
}
