import type { SettledAs } from "../types";

const SETTLED: Record<SettledAs, string> = {
  neverMoved: "was never moved and is where it was.",
  wasMoved: "is in the holding area.",
  finishedDeleting: "was deleted, as you had confirmed.",
  missing: "is no longer in the holding area.",
};

export interface Notes {
  /** What an interrupted run was settled as. */
  settled: { name: string; what: SettledAs }[];
  /** Holding folders that could not be opened, each with why. */
  unusable: string[];
  onDismiss: () => void;
}

/** What the owner should hear about the holding area without asking. */
export function HoldingNotes({ settled, unusable, onDismiss }: Notes) {
  return (
    <>
      {unusable.length > 0 && (
        <div className="alert" role="alert">
          <span className="mark" aria-hidden="true" />
          <div>
            {unusable.map((why) => (
              <p key={why}>{why}</p>
            ))}
          </div>
        </div>
      )}
      {settled.length > 0 && (
        <div className="note settled" role="status">
          <div>
            <p>Memoger was closed before it had finished. This is how things stand:</p>
            <ul>
              {settled.map(({ name, what }, i) => (
                <li key={i}>{`${name} ${SETTLED[what]}`}</li>
              ))}
            </ul>
          </div>
          <button type="button" className="link" onClick={onDismiss}>
            Dismiss
          </button>
        </div>
      )}
    </>
  );
}
