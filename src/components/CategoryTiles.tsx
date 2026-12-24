import { formatBytes, share } from "../format";
import { CATEGORIES, CATEGORY_LABEL, type Category } from "../types";

interface Props {
  /** Bytes per category, in the order of `CATEGORIES`. */
  bytes: number[];
  /** What each share is a part of. */
  whole: number;
  active: Category | null;
  /** Tiles do nothing while a scan runs: there is no list to filter yet. */
  disabled: boolean;
  onPick: (category: Category | null) => void;
}

/** One tile per category, always all twelve, in a fixed order. Also the key to the drive bar. The holding area is not one: it has its own screen. */
export function CategoryTiles({ bytes, whole, active, disabled, onPick }: Props) {
  return (
    <div className="tiles" role="group" aria-label="Categories">
      {CATEGORIES.filter((category) => category !== "holding").map((category, i) => (
        <button
          key={category}
          type="button"
          className={`tile cat-${category}`}
          aria-pressed={active === category}
          disabled={disabled}
          onClick={() => onPick(active === category ? null : category)}
        >
          <span className="tile-name" title={CATEGORY_LABEL[category]}>
            <span className="key" aria-hidden="true" />
            <span>{CATEGORY_LABEL[category]}</span>
          </span>
          <span className="tile-size fig">{formatBytes(bytes[i] ?? 0)}</span>
          <span className="tile-share">{share(bytes[i] ?? 0, whole)}</span>
        </button>
      ))}
    </div>
  );
}
