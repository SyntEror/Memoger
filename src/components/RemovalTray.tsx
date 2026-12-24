import { countOf, formatBytes } from "../format";

interface Props {
  count: number;
  /** What the whole list gives back together. Null while it is being worked out. */
  frees: number | null;
  onReview: () => void;
  onClear: () => void;
}

/** The removal list, always in sight while something is on it. */
export function RemovalTray({ count, frees, onReview, onClear }: Props) {
  return (
    <section className="tray" aria-label="Removal list">
      <b>{countOf(count, "item")} on the removal list</b>
      <span className="tray-frees">
        frees <span className="fig">{frees === null ? "…" : formatBytes(frees)}</span> once the holding area is emptied
      </span>
      <button type="button" className="button" onClick={onClear}>
        Clear
      </button>
      <button type="button" className="button" onClick={onReview}>
        Review and remove
      </button>
    </section>
  );
}
