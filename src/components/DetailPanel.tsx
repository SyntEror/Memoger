import { useEffect, useState } from "react";
import * as api from "../api";
import { formatBytes, formatCount, formatDate, share } from "../format";
import { CATEGORIES, CATEGORY_LABEL, type Explanation, type ItemDetail, type ItemRef, type OwnerKind, type Place, type Verdict } from "../types";
import { Sentence, VerdictMark } from "./VerdictMark";

export const OWNER_KIND: Record<OwnerKind, string> = {
  windows: "Windows",
  program: "Installed program",
  game: "Game",
  project: "Project",
  toolCache: "Tool cache",
  you: "Your files",
  memoger: "Memoger",
};

const HEADLINE: Record<Verdict, string> = {
  safe: "Safe to remove",
  review: "The app cannot vouch for this",
  keep: "Must be kept",
};

const PLACE: Record<Place, string> = {
  installedApps: "Open Installed apps",
  storage: "Open Storage settings",
  recycleBin: "Open Recycle Bin",
};

/** The verdict with everything it rests on. */
function VerdictBlock({ explanation, onError }: { explanation: Explanation; onError: (error: unknown) => void }) {
  const { verdict, reason, proof, comesBack, place, linksIn, linksInTotal } = explanation;
  return (
    <section className={`why why-${verdict}`} aria-label="Why this verdict">
      <p className="why-head">
        <VerdictMark verdict={verdict} /> <b>{HEADLINE[verdict]}</b>
      </p>
      <p>
        <Sentence text={reason} />
      </p>
      {proof.length > 0 && (
        <div>
          <h3 className="label">How Memoger knows</h3>
          <ul>
            {proof.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      )}
      {verdict === "safe" && (
        <p className="quiet">
          Not checked: links on other drives, and sync apps that do not tell Windows which folders they sync.
        </p>
      )}
      {comesBack && (
        <div>
          <h3 className="label">How it comes back</h3>
          <p>
            <Sentence text={comesBack} />
          </p>
        </div>
      )}
      {linksIn.length > 0 && (
        <div>
          <h3 className="label">Links that point here</h3>
          <ul>
            {linksIn.map((line) => (
              <li key={line}>{line}</li>
            ))}
            {linksInTotal > linksIn.length && <li className="quiet">and {formatCount(linksInTotal - linksIn.length)} more</li>}
          </ul>
        </div>
      )}
      {place && (
        <button type="button" className="button secondary" onClick={() => api.openPlace(place).catch(onError)}>
          {PLACE[place]}
        </button>
      )}
    </section>
  );
}

interface Props {
  selected: ItemRef | null;
  lastAccessRecorded: boolean;
  /** The removal list, and adding to it or taking off. */
  basket: number[];
  onToggle: (node: number) => void;
  /** Off while Memoger runs as administrator. */
  removal: boolean;
  onScanFolder: (item: ItemRef) => void;
  onError: (error: unknown) => void;
}

/** Everything known about the selected row, and the way out to File Explorer. */
export function DetailPanel({ selected, lastAccessRecorded, basket, onToggle, removal, onScanFolder, onError }: Props) {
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
  const { info, path, categoryBytes, explanation } = detail;
  const picked = basket.includes(item.node);
  const whyNot = explanation.cannotRemove ?? (removal ? null : "Removal is off while Memoger runs as administrator.");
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

      <VerdictBlock explanation={explanation} onError={onError} />
      <div className="detail-actions">
        <button
          type="button"
          className="button"
          disabled={!picked && whyNot !== null}
          aria-describedby={whyNot ? "why-not" : undefined}
          onClick={() => onToggle(item.node)}
        >
          {picked ? "Take off removal list" : "Add to removal list"}
        </button>
        {whyNot && (
          <p id="why-not" className="quiet">
            {whyNot}
          </p>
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

        {info.kind !== "link" && !info.unreadable && explanation.frees !== info.diskSize && (
          <>
            <dt className="label">Removing it alone frees</dt>
            <dd>
              <b className="fig">{formatBytes(explanation.frees)}</b> of {formatBytes(info.diskSize)}.{" "}
              {explanation.sharedWith.length > 0
                ? `The rest is also linked from: ${explanation.sharedWith
                    .map((place) => `${place.label}, ${formatBytes(place.bytes)}`)
                    .join("; ")}${explanation.sharedPartial ? "; and other places" : ""}.`
                : "The rest is also linked from places this scan did not see."}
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
              {explanation.ownerEvidence && <p className="quiet">{explanation.ownerEvidence}</p>}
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
