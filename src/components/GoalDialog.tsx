import { type FormEvent, type ReactNode, useRef, useState } from "react";
import * as api from "../api";
import { countOf, formatBytes } from "../format";
import type { GoalPlan, HeldList, PlannedItem } from "../types";
import { Dialog } from "./Dialog";
import { WaitingNote } from "./Duplicates";
import { VerdictMark } from "./VerdictMark";

const GB = 1024 ** 3;
/** The review that follows shows every item; here the largest are enough to judge the plan by. */
const SHOWN = 50;

interface Props {
  scan: number;
  /** The removal list as it is: what it frees already counts. */
  basket: number[];
  held: HeldList | null;
  onClose: () => void;
  /** Puts these on the removal list and opens its review. */
  onReview: (add: number[]) => void;
  onError: (error: unknown) => void;
}

function Items({ items, label, action }: { items: PlannedItem[]; label: string; action?: (item: PlannedItem) => ReactNode }) {
  return (
    <ul aria-label={label}>
      {items.slice(0, SHOWN).map((item) => (
        <li key={item.info.id}>
          <div>
            <b>{item.info.name}</b>
            <p className="mono quiet">{item.path}</p>
          </div>
          <span className="fig">{formatBytes(item.info.frees)}</span>
          {action?.(item)}
        </li>
      ))}
      {items.length > SHOWN && <li className="quiet">and {countOf(items.length - SHOWN, "more item")}, all shown in the review</li>}
    </ul>
  );
}

/** "I need this much space": which Safe items would free it. It only fills the removal list. */
export function GoalDialog({ scan, basket, held, onClose, onReview, onError }: Props) {
  const [amount, setAmount] = useState("");
  const [plan, setPlan] = useState<GoalPlan | null>(null);
  const [busy, setBusy] = useState(false);
  const [withShared, setWithShared] = useState(false);
  const field = useRef<HTMLInputElement>(null);

  const work = (event: FormEvent) => {
    event.preventDefault();
    const bytes = Math.round(Number(amount) * GB);
    if (!(bytes > 0)) return;
    setBusy(true);
    setWithShared(false);
    api
      .planGoal(scan, basket, bytes)
      .then(setPlan, (error) => {
        onError(error);
        onClose();
      })
      .finally(() => setBusy(false));
  };

  /** With the shared packages, once ticked. */
  const extra = (withShared && plan?.shared) || { nodes: [], frees: 0 };
  const safe = plan ? plan.add.length + extra.nodes.length : 0;
  const short = plan ? Math.max(0, plan.short - extra.frees) : 0;
  const add = plan ? [...plan.add.map((item) => item.info.id), ...extra.nodes] : [];
  return (
    <Dialog title="Free up space" onClose={onClose} initialFocus={field}>
      <form className="goal-form" onSubmit={work}>
        <label htmlFor="goal">I need this much more free space</label>
        <input
          id="goal"
          ref={field}
          type="number"
          min="0.1"
          max="1000000"
          step="any"
          required
          value={amount}
          disabled={busy}
          onChange={(event) => {
            setAmount(event.target.value);
            setPlan(null); // it was for another amount
          }}
        />
        <span>GB</span>
        <button type="submit" className="button secondary" disabled={busy}>
          {busy ? "Working it out…" : "Work it out"}
        </button>
      </form>

      {plan && (
        <div className="dialog-body" tabIndex={0} role="group" aria-label="The plan">
          <section className="lines">
            <p role="status">
              {plan.listed > 0 && <>What is on the removal list already frees {formatBytes(plan.listed)}. </>}
              {safe > 0 && (
                <b>
                  {plan.listed > 0
                    ? `With ${countOf(safe, "more Safe item")} it frees `
                    : `${countOf(safe, "Safe item")} ${safe === 1 ? "frees" : "free"} `}
                  {formatBytes(plan.total + extra.frees)}.{" "}
                </b>
              )}
              {short > 0 && (
                <>
                  {plan.shared && !withShared
                    ? "Without the shared packages below that is"
                    : safe > 0
                      ? "That is everything Safe, and"
                      : "There is nothing Safe to add. That is"}{" "}
                  <b>{formatBytes(short)} short</b>.
                </>
              )}
            </p>
            {plan.add.length > 0 && <Items items={plan.add} label="Safe items to add" />}
          </section>
          {plan.shared && (
            <label className="vouch">
              <input type="checkbox" checked={withShared} onChange={(event) => setWithShared(event.target.checked)} />
              Also add {countOf(plan.shared.nodes.length, "folder")} of packages that projects share. That frees {formatBytes(plan.shared.frees)} more.
            </label>
          )}
          {plan.review.length > 0 && (
            <section className="lines">
              <div className="lines-head">
                <VerdictMark verdict="review" />
                <h3>Large things to look at yourself</h3>
                <span className="quiet">Memoger never adds these.</span>
              </div>
              <Items
                items={plan.review}
                label="To look at yourself"
                action={(item) => (
                  <button type="button" className="ghost" onClick={() => void api.openInExplorer({ scan, node: item.info.id }).catch(onError)}>
                    Show in File Explorer
                  </button>
                )}
              />
            </section>
          )}
        </div>
      )}
      <WaitingNote held={held} />
      <div className="dialog-foot">
        <p className="spring quiet">Nothing moves yet. You see the whole list first.</p>
        <button type="button" className="button secondary" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="button" disabled={!plan || (!add.length && !basket.length)} onClick={() => onReview(add)}>
          {add.length ? `Add ${countOf(add.length, "item")} and review` : "Review the removal list"}
        </button>
      </div>
    </Dialog>
  );
}
