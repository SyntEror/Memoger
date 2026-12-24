import { useState } from "react";
import { countOf, formatBytes, formatCount, formatTogether, share } from "../format";
import { CATEGORIES, CATEGORY_LABEL, type Drive, type HeldList, type Reconciliation, type ScanProgress, type ScanRoot } from "../types";
import type { Picture } from "../useMemoger";
import { HoldingNotes, type Notes } from "./HoldingNotes";

interface Props {
  drives: Drive[];
  picture: Picture | null;
  /** Set while a scan runs. */
  progress: ScanProgress | null;
  scanning: boolean;
  reconciliation: Reconciliation | null;
  /** Folders that refused access. Listed here for a scan of one folder. */
  unreadable: string[];
  error: string | null;
  held: HeldList | null;
  notes: Notes;
  /** Something was moved since the scan, so its sizes are from before. */
  stale: boolean;
  onOpenHolding: () => void;
  onScanAgain: () => void;
  onScan: (root: ScanRoot) => void;
  onCancel: () => void;
  onDismissError: () => void;
}

const GB = 1024 ** 3;
/** A part thinner than this would be a sliver between two gaps; its tile still shows it. */
const THINNEST = 0.0015;

/** The whole drive as one bar: each category, then what is unaccounted or not read yet, then free space. */
function DriveBar({ picture, scanning }: { picture: Picture; scanning: boolean }) {
  const { whole, categoryBytes, rest, free } = picture;
  if (whole <= 0) return <div className="bar" />;
  const parts = CATEGORIES.map((category, i) => ({ category, bytes: categoryBytes[i] ?? 0 })).filter(
    (part) => part.bytes / whole >= THINNEST,
  );
  const restName = scanning ? "Not read yet" : "Unaccounted";
  const spoken = [
    ...parts.map((part) => `${CATEGORY_LABEL[part.category]} ${formatBytes(part.bytes)}`),
    ...(rest > 0 ? [`${restName} ${formatBytes(rest)}`] : []),
    ...(picture.wholeDrive ? [`Free ${formatBytes(free)}`] : []),
  ].join(", ");
  return (
    <div className="bar" role="img" aria-label={`${picture.root}: ${spoken}`}>
      {parts.map(({ category, bytes }) => (
        <span
          key={category}
          className={`bar-part cat-${category}`}
          style={{ flexGrow: bytes }}
          title={`${CATEGORY_LABEL[category]}: ${formatBytes(bytes)}, ${share(bytes, whole)}`}
        >
          {bytes / whole >= 0.04 && share(bytes, whole)}
        </span>
      ))}
      {rest / whole >= THINNEST && (
        <span
          className={scanning ? "bar-part bar-rest bar-unread" : "bar-part bar-rest"}
          style={{ flexGrow: rest }}
          title={`${restName}: ${formatBytes(rest)}`}
        />
      )}
      {free / whole >= THINNEST && (
        <span className="bar-free" style={{ flexGrow: free }} title={`Free: ${formatBytes(free)}`} />
      )}
    </div>
  );
}

/** A ruler under the bar, in round gigabytes, so the bar's lengths can be read off. */
function Ruler({ whole }: { whole: number }) {
  const steps = [1, 2, 5, 10, 25, 50, 100, 250, 500, 1000, 2500, 5000];
  const step = (steps.find((s) => whole / (s * GB) <= 8) ?? 10_000) * GB;
  const marks = [];
  for (let at = 0; at <= whole; at += step) marks.push(at);
  if (marks.length < 3) return null;
  return (
    <div className="ruler" aria-hidden="true">
      {marks.map((at, i) => (
        <span key={at} className="tick" style={{ left: `${(at / whole) * 100}%` }}>
          {i > 0 && `${formatCount(at / GB)}${i === marks.length - 1 ? " GB" : ""}`}
        </span>
      ))}
    </div>
  );
}

/** Used = found + unaccounted, in one unit so it can be checked by eye. */
function UsedSpaceCheck({ check }: { check: Reconciliation }) {
  const [open, setOpen] = useState(false);
  const [used, found, unaccounted] = formatTogether([check.used, check.scanned, check.unaccounted]);
  return (
    <div className="check" role="group" aria-label="Used space check">
      <p className="equation">
        <span className="term">
          <span className="label">Windows reports used</span>
          <b className="fig">{used}</b>
        </span>
        <span className="operator" aria-label="equals">
          =
        </span>
        <span className="term">
          <span className="label">Memoger found</span>
          <b className="fig">{found}</b>
        </span>
        <span className="operator" aria-label="plus">
          +
        </span>
        <span className="term">
          <button type="button" className="label link" aria-expanded={open} onClick={() => setOpen(!open)}>
            Unaccounted <span className="caret" aria-hidden="true" />
          </button>
          <b className="fig">{unaccounted}</b>
        </span>
      </p>
      {open && (
        <div className="unaccounted">
          <p>
            Space Windows counts as used that a scan of files cannot see: restore points, the file system's own
            records, and whatever is inside the {formatCount(check.unreadable.length)} folders Windows did not let
            Memoger open.
          </p>
          {check.unreadable.length > 0 && (
            <ul className="paths mono">
              {check.unreadable.map((path) => (
                <li key={path}>{path}</li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}

/** What to keep in mind about a scan of one folder, and the folders in it that refused access. */
function FolderScanNote({ unreadable }: { unreadable: string[] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="check">
      <p className="quiet folder-note">
        Scanned on its own. A file this folder shares with a place outside it is counted in full here, so sizes can be
        larger than in a scan of the whole drive.
      </p>
      {unreadable.length > 0 && (
        <>
          <button type="button" className="label link" aria-expanded={open} onClick={() => setOpen(!open)}>
            {formatCount(unreadable.length)} {unreadable.length === 1 ? "folder" : "folders"} could not be read{" "}
            <span className="caret" aria-hidden="true" />
          </button>
          {open && (
            <div className="unaccounted">
              <p>Windows did not let Memoger open these, so what is inside them is not counted.</p>
              <ul className="paths mono">
                {unreadable.map((path) => (
                  <li key={path}>{path}</li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function ScanButtons({ drives, onScan }: Pick<Props, "drives" | "onScan">) {
  return (
    <>
      {drives.map((drive) => (
        <button
          key={drive.letter}
          type="button"
          className="button"
          onClick={() => onScan({ kind: "drive", letter: drive.letter })}
        >
          Scan {drive.letter}:
        </button>
      ))}
    </>
  );
}

function Headline({ picture, progress, scanning }: Pick<Props, "progress" | "scanning"> & { picture: Picture }) {
  if (scanning) {
    const totals = progress?.totals;
    return (
      <div className="headline">
        <span className="led" aria-hidden="true" />
        <span>
          Scanning {picture.root} <b className="fig hero">{formatBytes(picture.found)}</b> found
        </span>
        <span className="aside">
          <b className="fig">{formatCount(totals?.files ?? 0)}</b> files
        </span>
        <span className="aside">
          <b className="fig">{formatCount(totals?.dirs ?? 0)}</b> folders
        </span>
      </div>
    );
  }
  if (!picture.wholeDrive) {
    return (
      <div className="headline">
        <span>
          <b className="fig hero">{formatBytes(picture.found)}</b> in
        </span>
        <span className="mono path">{picture.root}</span>
      </div>
    );
  }
  const [used, free, total] = formatTogether([picture.used, picture.free, picture.whole]);
  return (
    <div className="headline">
      <span>
        <b className="fig hero">{used}</b> used
      </span>
      <span className="aside">
        <b className="fig">{free}</b> free
      </span>
      <span className="aside">
        <b className="fig">{total}</b> on {picture.root}
      </span>
      {picture.free / picture.whole < 0.1 && (
        <span className="status">
          <span className="mark" aria-hidden="true" /> Nearly full
        </span>
      )}
    </div>
  );
}

export function TopStrip(props: Props) {
  const { drives, picture, progress, scanning, reconciliation, unreadable, error, onScan, onCancel, onDismissError } = props;
  const { held, notes, stale, onOpenHolding, onScanAgain } = props;
  return (
    <section className="top" aria-label="The drive">
      <div className="top-row">
        {picture ? (
          <Headline picture={picture} progress={progress} scanning={scanning} />
        ) : (
          <div className="headline">
            <span>Scan a drive to see what is using its space. Nothing is removed until you confirm it.</span>
          </div>
        )}
        <div className="actions">
          {scanning ? (
            <button type="button" className="button" onClick={onCancel}>
              Cancel
            </button>
          ) : (
            <ScanButtons drives={drives} onScan={onScan} />
          )}
        </div>
      </div>

      {picture && (
        <>
          <DriveBar picture={picture} scanning={scanning} />
          {picture.wholeDrive && <Ruler whole={picture.whole} />}
        </>
      )}
      {scanning && <p className="current mono">{progress?.current ?? "Starting…"}</p>}
      {!scanning && reconciliation && <UsedSpaceCheck check={reconciliation} />}
      {!scanning && picture && !picture.wholeDrive && <FolderScanNote unreadable={unreadable} />}

      {held !== null && held.items.length > 0 && (
        <div className="waiting">
          <p>
            Holding area: {countOf(held.items.length, "item")}, about <b className="fig">{formatBytes(held.frees)}</b>. The space
            comes back when you delete them for good.
          </p>
          <button type="button" className="link" onClick={onOpenHolding}>
            Open holding area
          </button>
        </div>
      )}
      {!scanning && stale && (
        <div className="waiting">
          <p>Sizes are from before you moved things. Scan again to update them.</p>
          <button type="button" className="link" onClick={onScanAgain}>
            Scan again
          </button>
        </div>
      )}
      <HoldingNotes {...notes} />

      {error && (
        <p className="alert" role="alert">
          <span className="mark" aria-hidden="true" />
          <span>{error}</span>
          <button type="button" className="link" onClick={onDismissError}>
            Dismiss
          </button>
        </p>
      )}
    </section>
  );
}
