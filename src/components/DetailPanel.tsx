import { useEffect, useState } from "react";
import * as api from "../api";
import { formatBytes, formatCount, formatDate, share } from "../format";
import { CATEGORIES, CATEGORY_LABEL, type ItemDetail, type ItemRef, type OwnerKind } from "../types";

export const OWNER_KIND: Record<OwnerKind, string> = {
  windows: "Windows",
  program: "Installed program",
  game: "Game",
  project: "Project",
  toolCache: "Tool cache",
  you: "Your files",
};

interface Props {
  selected: ItemRef | null;
  lastAccessRecorded: boolean;
  onScanFolder: (item: ItemRef) => void;
  onError: (error: unknown) => void;
}

/** Everything known about the selected row, and the way out to File Explorer. */
export function DetailPanel({ selected, lastAccessRecorded, onScanFolder, onError }: Props) {
  // What is on screen, with the item it describes. The panel keeps showing it until the next
  // one has loaded, so its buttons act on this item and never on the row just selected.
  const [shown, setShown] = useState<{ item: ItemRef; detail: ItemDetail } | null>(null);
  const scan = selected?.scan;
  const node = selected?.node;

  useEffect(() => {
    if (scan === undefined || node === undefined) {
      setShown(null);
      return;
    }
    let current = true;
    const item = { scan, node };
    api.getItem(item).then((detail) => current && setShown({ item, detail }), onError);
    return () => {
      current = false;
    };
  }, [scan, node, onError]);

  if (!selected || !shown || shown.item.scan !== selected.scan) {
    return (
      <aside className="detail" aria-label="Details">
        <p className="empty">Select a row to see where it is and what it belongs to.</p>
      </aside>
    );
  }

  const { item, detail } = shown;
  const { info, path, categoryBytes } = detail;
  const inside = CATEGORIES.map((category, i) => ({ category, bytes: categoryBytes[i] ?? 0 }))
    .filter((part) => part.bytes > 0)
    .sort((a, b) => b.bytes - a.bytes);
  return (
    // Focusable so the keyboard can scroll it when it is longer than the window.
    <aside className="detail" aria-label="Details" tabIndex={0}>
      <h2 className="detail-name">{info.name}</h2>
      <p className="mono detail-path">{path}</p>

      <div className="detail-actions">
        <button type="button" className="button" onClick={() => api.openInExplorer(item).catch(onError)}>
          Open in File Explorer
        </button>
        {info.kind === "dir" && (
          <button type="button" className="button" onClick={() => onScanFolder(item)}>
            Scan only this folder
          </button>
        )}
      </div>

      <dl className="facts">
        <dt className="label">Size on disk</dt>
        <dd>
          {info.unreadable ? (
            <span className="quiet">Not known</span>
          ) : (
            <>
              <b className="fig">{formatBytes(info.diskSize)}</b>
              {info.kind === "dir" && ` in ${formatCount(info.itemCount)} files`}
            </>
          )}
        </dd>
        {info.kind === "file" && info.logicalSize !== info.diskSize && (
          <>
            <dt className="label">Size of contents</dt>
            <dd>
              <b className="fig">{formatBytes(info.logicalSize)}</b>
            </dd>
          </>
        )}

        <dt className="label">Category</dt>
        <dd className={`cat-${info.category}`}>
          <span className="key" aria-hidden="true" /> {CATEGORY_LABEL[info.category]}
          {info.kind === "dir" && inside.length > 1 && " mostly"}
        </dd>

        <dt className="label">Belongs to</dt>
        <dd>
          {info.owner ? (
            <>
              {info.owner.name}
              <span className="quiet">
                {" "}
                · {OWNER_KIND[info.owner.kind]}
                {!info.owner.confirmed && " · likely, matched by name only"}
              </span>
            </>
          ) : (
            <span className="quiet">
              {info.kind === "dir"
                ? "No single owner. Open it to see what each part belongs to."
                : "Unknown. Nothing on this PC claims it."}
            </span>
          )}
        </dd>

        <dt className="label">Modified</dt>
        <dd>{formatDate(info.modifiedMs) || "Not recorded"}</dd>
        <dt className="label">Created</dt>
        <dd>{formatDate(info.createdMs) || "Not recorded"}</dd>
        {lastAccessRecorded && (
          <>
            <dt className="label">Last opened (approximate)</dt>
            <dd>{formatDate(info.accessedMs) || "Not recorded"}</dd>
          </>
        )}

        {info.linkTarget !== null && (
          <>
            <dt className="label">Link to</dt>
            <dd className="mono">{info.linkTarget || "somewhere Memoger could not read"}</dd>
          </>
        )}
      </dl>

      {info.unreadable && (
        <p className="note">Windows refused access to this folder, so what is inside is not counted.</p>
      )}
      {info.kind === "link" && <p className="note">A link takes no space of its own. Memoger does not look inside it.</p>}
      {info.shared && (
        <p className="note">
          Shared with other locations. The same file appears under more than one folder and takes this space once.
        </p>
      )}

      {info.kind === "dir" && inside.length > 0 && (
        <>
          <h3 className="label">What is inside</h3>
          <ul className="inside">
            {inside.map(({ category, bytes }) => (
              <li key={category} className={`cat-${category}`}>
                <span className="key" aria-hidden="true" />
                <span>{CATEGORY_LABEL[category]}</span>
                <span className="fig">{formatBytes(bytes)}</span>
                <span className="quiet">{share(bytes, info.diskSize)}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </aside>
  );
}
