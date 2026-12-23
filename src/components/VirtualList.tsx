import { type HTMLAttributes, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";

interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "onScroll"> {
  count: number;
  rowHeight: number;
  /** Must return an element with a key. */
  renderRow: (index: number) => ReactNode;
  /** The rows about to be drawn, `to` not included. */
  onNeedRows: (from: number, to: number) => void;
  /** A row to keep in view, for moving with the keyboard. */
  reveal?: number;
  /** Changes when the rows are a different list: it starts again at the top. */
  resetKey?: unknown;
}

/** Rows drawn above and below what is visible, so a fast scroll does not show gaps. */
const EXTRA = 10;

/** A scrolling list that draws only the rows in view. Every row is `rowHeight` tall. */
export function VirtualList({ count, rowHeight, renderRow, onNeedRows, reveal, resetKey, ...rest }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  // Until it is measured. A test environment has no layout and stays at this.
  const [height, setHeight] = useState(600);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      if (el.clientHeight) setHeight(el.clientHeight);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const from = Math.max(0, Math.floor(scrollTop / rowHeight) - EXTRA);
  const to = Math.min(count, Math.ceil((scrollTop + height) / rowHeight) + EXTRA);

  useEffect(() => {
    if (to > from) onNeedRows(from, to);
  }, [from, to, onNeedRows]);

  useLayoutEffect(() => {
    if (box.current) box.current.scrollTop = 0;
    setScrollTop(0);
  }, [resetKey]);

  // Also when the list changes or its length becomes known: the row may be far down a new list.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || reveal === undefined) return;
    const top = reveal * rowHeight;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + rowHeight > el.scrollTop + height) el.scrollTop = top + rowHeight - height;
  }, [reveal, rowHeight, height, resetKey, count]);

  const rows: ReactNode[] = [];
  for (let i = from; i < to; i++) rows.push(renderRow(i));
  return (
    <div {...rest} ref={box} onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}>
      <div style={{ height: count * rowHeight }}>
        <div style={{ transform: `translateY(${from * rowHeight}px)` }}>{rows}</div>
      </div>
    </div>
  );
}
