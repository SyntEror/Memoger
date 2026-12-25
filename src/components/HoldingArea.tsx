import { useEffect, useRef, useState } from "react";
import * as api from "../api";
import { countOf, formatBytes, formatWhen } from "../format";
import type { HeldList, HeldRef } from "../types";
import { Dialog, dialogOpen } from "./Dialog";
import { HoldingNotes, type Notes } from "./HoldingNotes";
import { VerdictMark } from "./VerdictMark";

interface Props {
  held: HeldList | null;
  notes: Notes;
  onClose: () => void;
  /** After putting back or deleting: the items that are no longer held. */
  onChanged: (left: HeldRef[]) => Promise<void>;
  onError: (error: unknown) => void;
}

const key = (at: HeldRef) => `${at.drive}${at.id}`;

/** What Memoger removed, until it is put back or deleted for good. */
export function HoldingArea({ held, notes, onClose, onChanged, onError }: Props) {
  const screen = useRef<HTMLElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  /** What did not work, as a sentence each. */
  const [failed, setFailed] = useState<{ name: string; what: string; why: string }[]>([]);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    screen.current?.focus();
    return () => before?.focus();
  }, []);
  // A button that had the focus and is no longer there leaves it on nothing.
  useEffect(() => {
    if (document.activeElement === document.body && !dialogOpen()) screen.current?.focus();
  });

  const items = held?.items ?? [];
  // Only what is still held counts as chosen.
  const chosen = items.filter(({ at }) => ticked.has(key(at)));
  const chosenFrees = chosen.reduce((sum, { item }) => sum + item.frees, 0);

  /** Runs one of the two commands on the chosen items and says what did not work. */
  const act = async (
    command: (items: HeldRef[]) => Promise<{ kind: string; at: HeldRef; why?: string }[]>,
    what: string,
  ) => {
    setBusy(true);
    setFailed([]);
    try {
      const results = await command(chosen.map(({ at }) => at));
      const name = (at: HeldRef) => chosen.find((entry) => key(entry.at) === key(at))?.item.name ?? "An item";
      setFailed(results.flatMap(({ at, why }) => (why === undefined ? [] : [{ name: name(at), what, why }])));
      await onChanged(results.filter(({ why }) => why === undefined).map(({ at }) => at));
    } catch (error) {
      onError(error);
    }
    setAsking(false);
    setBusy(false);
  };

  const toggle = (id: string) => {
    const next = new Set(ticked);
    if (!next.delete(id)) next.add(id);
    setTicked(next);
  };
  const all = items.length > 0 && chosen.length === items.length;

  return (
    <section
      ref={screen}
      className="holding"
      aria-label="Holding area"
      tabIndex={-1}
      onKeyDown={(event) => event.key === "Escape" && !asking && onClose()}
    >
      <div className="holding-top">
        <div className="spring">
          <p className="label">Holding area</p>
          <h2 className="fig">{held ? `${countOf(items.length, "item")}, about ${formatBytes(held.frees)} waiting` : "Looking…"}</h2>
          <p className="quiet">
            Things you removed with Memoger. They can be put back exactly where they were. The space comes back only when
            you delete them for good.
          </p>
        </div>
        <div className="actions">
          <button type="button" className="button" disabled={busy || !chosen.length || held?.elevated} onClick={() => void act(api.restoreItems, "was not put back.")}>
            Put back {chosen.length > 0 && countOf(chosen.length, "item")}
          </button>
          <button type="button" className="button danger" disabled={busy || !chosen.length || held?.elevated} onClick={() => setAsking(true)}>
            Delete {chosen.length > 0 && countOf(chosen.length, "item")} for good…
          </button>
          <button type="button" className="button secondary" aria-label="Close holding area" onClick={onClose}>
            Close
          </button>
        </div>
      </div>

      <HoldingNotes {...notes} />
      {failed.length > 0 && (
        <div className="alert" role="alert">
          <span className="mark" aria-hidden="true" />
          <div>
            {failed.map(({ name, what, why }, i) => (
              <p key={i}>
                <b>{`${name} ${what}`}</b> {why}
              </p>
            ))}
          </div>
        </div>
      )}

      <div className="held" tabIndex={0} role="group" aria-label="Held items">
        {held && !items.length && <p className="empty">Nothing is held. What you remove waits here until you delete it for good.</p>}
        {items.length > 0 && (
          <table>
            <thead>
              <tr className="label">
                <th>
                  <input
                    type="checkbox"
                    aria-label="Select all"
                    checked={all}
                    disabled={busy}
                    onChange={() => setTicked(new Set(all ? [] : items.map(({ at }) => key(at))))}
                  />
                </th>
                <th>Name</th>
                <th>Came from</th>
                <th>Removed</th>
                <th>Size</th>
                <th>Verdict and reason</th>
              </tr>
            </thead>
            <tbody>
              {items.map(({ at, item }) => (
                <tr key={key(at)} className={ticked.has(key(at)) ? "ticked" : undefined}>
                  <td>
                    <input
                      type="checkbox"
                      aria-label={`Select ${item.name}`}
                      checked={ticked.has(key(at))}
                      disabled={busy}
                      onChange={() => toggle(key(at))}
                    />
                  </td>
                  <td>
                    <b>{item.name}</b>
                  </td>
                  <td className="mono quiet">{item.from}</td>
                  <td className="quiet">{formatWhen(item.removedMs)}</td>
                  <td className="fig">{formatBytes(item.size)}</td>
                  <td>
                    <VerdictMark verdict={item.verdict} />
                    <p className="quiet">{item.reason}</p>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {asking && (
        <Dialog
          role="alertdialog"
          className="delete"
          title={`Delete ${countOf(chosen.length, "item")} for good?`}
          initialFocus={cancel}
          onClose={() => !busy && setAsking(false)}
        >
          <p>
            <b>This cannot be undone.</b> {chosen.length === 1 ? "It" : "They"} will not go to the Windows Recycle Bin, and
            Memoger will not be able to put {chosen.length === 1 ? "it" : "them"} back.
          </p>
          <ul className="results" tabIndex={0} aria-label="To be deleted">
            {chosen.map(({ at, item }) => (
              <li key={key(at)}>
                <div>
                  <b>{item.name}</b> <p className="mono quiet">{item.from}</p>
                </div>
                <span className="fig">{formatBytes(item.size)}</span>
              </li>
            ))}
          </ul>
          <p className="gives-back">
            Gives back about <b className="fig">{formatBytes(chosenFrees)}</b>
          </p>
          <div className="dialog-foot">
            <span className="spring quiet" role="status">
              {busy && "Deleting…"}
            </span>
            <button ref={cancel} type="button" className="button" disabled={busy} onClick={() => setAsking(false)}>
              Cancel
            </button>
            <button
              type="button"
              className="button danger"
              disabled={busy}
              onClick={() => void act(api.emptyHolding, "could not be deleted completely.")}
            >
              Delete for good
            </button>
          </div>
        </Dialog>
      )}
    </section>
  );
}
