import { type KeyboardEvent, type ReactNode, type RefObject, useEffect, useId, useRef } from "react";
import { createPortal } from "react-dom";

interface Props {
  title: string;
  onClose: () => void;
  /** The control focused when it opens. The dialog itself when left out. */
  initialFocus?: RefObject<HTMLElement | null>;
  /** "alertdialog" for a warning that wants an answer. */
  role?: "dialog" | "alertdialog";
  className?: string;
  children: ReactNode;
}

/** Whether one of the app's dialogs is open. The menu asks: nothing in it may reach past a dialog. */
export const dialogOpen = () => document.querySelector("[aria-modal=true]") !== null;

/**
 * The app's own modal. It covers everything below the title bar and makes that inert, so the
 * window can still be moved, minimized and closed. The browser's own `showModal` would make the
 * title bar inert too. Tab stays inside, Escape closes, and the focus goes back where it was.
 */
export function Dialog({ title, onClose, initialFocus, role = "dialog", className = "", children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const heading = useId();

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const behind = document.querySelector("main:not([hidden])");
    behind?.setAttribute("inert", "");
    (initialFocus?.current ?? box.current)?.focus();
    return () => {
      behind?.removeAttribute("inert");
      // What opened it may be gone by now, along with what was removed.
      (before?.isConnected && before !== document.body ? before : behind?.querySelector<HTMLElement>("[role=listbox]"))?.focus();
    };
  }, [initialFocus]);

  // A button that had the focus and is no longer there leaves it on nothing.
  useEffect(() => {
    if (document.activeElement === document.body) box.current?.focus();
  });

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.key !== "Tab" || !box.current) return;
    const controls = [...box.current.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), [tabindex='0']")];
    if (!controls.length) return event.preventDefault();
    const [first, last] = [controls[0], controls[controls.length - 1]];
    const at = document.activeElement;
    if (event.shiftKey ? at === first || at === box.current : at === last) {
      event.preventDefault();
      (event.shiftKey ? last : first).focus();
    }
  };

  return createPortal(
    <div className="scrim">
      <div ref={box} className={`dialog ${className}`} role={role} aria-modal="true" aria-labelledby={heading} tabIndex={-1} onKeyDown={onKeyDown}>
        <h2 id={heading}>{title}</h2>
        {children}
      </div>
    </div>,
    document.body,
  );
}
