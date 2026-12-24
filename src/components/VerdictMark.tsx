import { VERDICT_LABEL, type Verdict } from "../types";

const SHAPE: Record<Verdict, string> = {
  safe: "M3 7.3l2.6 2.6L11 4.4",
  review: "M9.6 6a3.6 3.6 0 1 1-7.2 0a3.6 3.6 0 1 1 7.2 0M8.8 8.8L12 12",
  keep: "M3.8 6.8h6.4v4.4H3.8zM4.8 6.2V4.6a2.2 2.2 0 0 1 4.4 0v1.6",
};

/** An icon and the word: a verdict is never told by colour alone. */
export function VerdictMark({ verdict }: { verdict: Verdict }) {
  return (
    <span className={`verdict verdict-${verdict}`}>
      <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
        <path d={SHAPE[verdict]} />
      </svg>
      <span>{VERDICT_LABEL[verdict]}</span>
    </span>
  );
}

/** The tick of a row that is on the removal list. */
export function PickedMark() {
  return (
    <svg className="picked" role="img" aria-label="On the removal list" viewBox="0 0 16 16" width="16" height="16">
      <rect x="1" y="1" width="14" height="14" rx="3" />
      <path d="M4.5 8.2l2.3 2.3 4.7-5" />
    </svg>
  );
}

/** A sentence from the Rust side, where what stands between backticks is a command to type. */
export function Sentence({ text }: { text: string }) {
  return text.split("`").map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part));
}
