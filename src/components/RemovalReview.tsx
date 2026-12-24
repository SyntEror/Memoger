import { type ReactNode, useEffect, useState } from "react";
import * as api from "../api";
import { countOf, formatBytes } from "../format";
import type { RemovalLine, RemovalResult, RemovalReview as Review, RestoreResult, Verdict } from "../types";
import { Dialog } from "./Dialog";
import { Sentence, VerdictMark } from "./VerdictMark";

interface Props {
  scan: number;
  nodes: number[];
  onClose: () => void;
  /** Told once, with every item's result, after a move. */
  onMoved: (results: RemovalResult[]) => void;
  /** Puts back what the move just took. */
  onPutBack: () => Promise<RestoreResult[]>;
  onOpenHolding: () => void;
  onError: (error: unknown) => void;
}

function Lines({ verdict, title, note, lines, children }: { verdict: Verdict; title: string; note: string; lines: RemovalLine[]; children?: ReactNode }) {
  if (!lines.length) return null;
  return (
    <section className={`lines lines-${verdict}`}>
      <div className="lines-head">
        <VerdictMark verdict={verdict} />
        <h3>{title}</h3>
        <span className="quiet">{note}</span>
      </div>
      <ul>
        {lines.map(({ info, path, explanation }) => (
          <li key={info.id}>
            <div>
              <p>
                <b>{info.name}</b>{" "}
                <span className="quiet">
                  · {info.owner ? `${info.owner.name}${info.owner.confirmed ? "" : " (likely)"}` : "owner not known"}
                </span>
              </p>
              <p className="mono quiet">{path}</p>
              <p>{explanation.cannotRemove ?? <Sentence text={explanation.reason} />}</p>
              {explanation.cannotRemove === null && explanation.comesBack && (
                <p className="quiet">
                  <Sentence text={explanation.comesBack} />
                </p>
              )}
            </div>
            {explanation.cannotRemove === null && <span className="fig">{formatBytes(explanation.frees)}</span>}
          </li>
        ))}
      </ul>
      {children}
    </section>
  );
}

const RESULT_SHAPE = {
  moved: "M10 1a9 9 0 1 0 0 18a9 9 0 1 0 0-18M5.8 10.3l2.8 2.8 5.6-6",
  skipped: "M10 1.8a8.2 8.2 0 1 0 0 16.4a8.2 8.2 0 1 0 0-16.4M6 10h8",
  refused: "M10 2.5l8 14.5H2zM10 8v4.2M10 14.4v.4",
};

/**
 * What is about to be moved, why, and what cannot be; then, in the same dialog, what became of
 * each item. Nothing moves before its button is pressed.
 */
export function RemovalReview({ scan, nodes, onClose, onMoved, onPutBack, onOpenHolding, onError }: Props) {
  // The list as it was when the dialog opened: a move takes items off it.
  const [asked] = useState(nodes);
  const [review, setReview] = useState<Review | null>(null);
  const [checked, setChecked] = useState(false);
  const [done, setDone] = useState(0);
  const [busy, setBusy] = useState(false);
  const [results, setResults] = useState<RemovalResult[] | null>(null);
  /** What became of putting each one back, by its place in the holding area. */
  const [back, setBack] = useState<Record<string, RestoreResult>>({});

  const fail = (error: unknown) => {
    onError(error);
    onClose();
  };

  useEffect(() => {
    let current = true;
    api.reviewRemoval(scan, asked).then(
      (answer) => current && setReview(answer),
      (error) => current && fail(error),
    );
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scan, asked]);

  const close = () => {
    if (!busy) onClose(); // a move that has started is seen through
  };

  if (!review) {
    return (
      <Dialog title="Review the removal list" onClose={close}>
        <p className="quiet">Looking at each item…</p>
        <div className="dialog-foot">
          <button type="button" className="button secondary" onClick={close}>
            Cancel
          </button>
        </div>
      </Dialog>
    );
  }

  const movable = [...review.safe, ...review.review];

  if (results) {
    const moved = results.filter((result) => result.kind === "moved");
    const key = (held: { drive: string; id: number }) => `${held.drive}${held.id}`;
    const stillHeld = moved.filter((result) => back[key(result.held)]?.kind !== "restored").length;
    return (
      <Dialog title={`${moved.length} of ${countOf(results.length, "item")} moved to the holding area`} onClose={close}>
        <p className="quiet">Nothing was deleted. The space comes back when you delete things in the holding area for good.</p>
        <ul className="results" tabIndex={0} aria-label="What became of each item">
          {results.map((result) => {
            const line = movable.find(({ info }) => info.id === result.node);
            const returned = result.kind === "moved" ? back[key(result.held)] : undefined;
            return (
              <li key={result.node} className={`result-${result.kind}`}>
                <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
                  <path d={RESULT_SHAPE[result.kind]} />
                </svg>
                <div>
                  <p>
                    <b>{line?.info.name}</b> <span className="mono quiet">{line?.path}</span>
                  </p>
                  {result.kind === "moved" ? (
                    <p>
                      {!returned && "Moved."}
                      {returned?.kind === "restored" && "Put back where it was."}
                      {returned?.kind === "blocked" && (
                        <>
                          <b>Not put back.</b> {returned.why}
                        </>
                      )}
                    </p>
                  ) : (
                    <p>
                      <b>{result.kind === "skipped" ? "Skipped" : "Refused"}, still where it was.</b> {result.why}
                    </p>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
        <div className="dialog-foot">
          {stillHeld > 0 && (
            <button
              type="button"
              className="button secondary"
              disabled={busy}
              onClick={() => {
                setBusy(true);
                onPutBack()
                  .then((answers) => setBack(Object.fromEntries(answers.map((answer) => [key(answer.at), answer]))), onError)
                  .finally(() => setBusy(false));
              }}
            >
              Put everything back
            </button>
          )}
          <span className="spring" />
          <button type="button" className="button secondary" disabled={busy} onClick={onOpenHolding}>
            Open holding area
          </button>
          <button type="button" className="button" disabled={busy} onClick={close}>
            Done
          </button>
        </div>
      </Dialog>
    );
  }

  const needsTick = review.review.length > 0 && !checked;
  const move = () => {
    setBusy(true);
    api
      .removeItems(
        scan,
        movable.map(({ info }) => info.id),
        () => setDone((n) => n + 1),
      )
      .then((answers) => {
        setResults(answers);
        onMoved(answers);
      }, fail)
      .finally(() => setBusy(false));
  };

  return (
    <Dialog title="Review the removal list" onClose={close}>
      <p className="quiet">
        Moves to Memoger's holding area on {review.holding.slice(0, 2)}. Nothing is deleted. You can put everything back.
      </p>
      {/* Focusable so the keyboard can scroll it. */}
      <div className="dialog-body" tabIndex={0} role="group" aria-label="Items on the removal list">
        <Lines verdict="safe" title="Safe to remove" note={countOf(review.safe.length, "item")} lines={review.safe} />
        <Lines
          verdict="review"
          title="The app cannot vouch for these"
          note={countOf(review.review.length, "item")}
          lines={review.review}
        >
          <label className="vouch">
            <input type="checkbox" checked={checked} disabled={busy} onChange={(event) => setChecked(event.target.checked)} />
            I have checked {review.review.length === 1 ? "this" : "these"} {countOf(review.review.length, "item")} myself
          </label>
        </Lines>
        <Lines
          verdict="keep"
          title="Cannot be removed"
          note={`${countOf(review.refused.length, "item")}, left where ${review.refused.length === 1 ? "it is" : "they are"}`}
          lines={review.refused}
        />
      </div>
      <div className="dialog-foot">
        <div className="spring">
          <p>
            Frees <b className="fig">{formatBytes(review.frees)}</b> once you empty the holding area.
          </p>
          <p className="quiet" role="status">
            {busy
              ? `Moving. ${done} of ${countOf(movable.length, "item")} done.`
              : needsTick && "Tick the box above to move what the app cannot vouch for."}
          </p>
        </div>
        <button type="button" className="button secondary" disabled={busy} onClick={close}>
          Cancel
        </button>
        <button type="button" className="button" disabled={busy || needsTick || !movable.length} onClick={move}>
          Move {countOf(movable.length, "item")} to the holding area
        </button>
      </div>
    </Dialog>
  );
}
