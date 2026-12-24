import { type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";

export type MenuEntry =
  | { separator: true }
  /** A small label over the entries that follow it. Not an entry. */
  | { heading: string }
  | {
      label: string;
      /** Shown beside the entry and listened for everywhere: "Ctrl+1", "Alt+Up". */
      shortcut?: string;
      /** Cannot be used right now. It stays in the menu, greyed. */
      disabled?: boolean;
      /** For one of a set of choices: whether it is the chosen one. */
      checked?: boolean;
      onSelect: () => void;
    };

export interface MenuDef {
  label: string;
  entries: MenuEntry[];
}

interface Props {
  /** Asked each time the bar draws, so a menu shows things as they are when it opens. */
  menus: () => MenuDef[];
}

/** "Ctrl+1" or "Alt+Up" for a key press, the way a menu writes it. */
function chord(event: globalThis.KeyboardEvent): string {
  const key = event.key.startsWith("Arrow") ? event.key.slice(5) : event.key.length === 1 ? event.key.toUpperCase() : event.key;
  return `${event.ctrlKey ? "Ctrl+" : ""}${event.altKey ? "Alt+" : ""}${event.shiftKey ? "Shift+" : ""}${key}`;
}

/** The same shortcut in the spelling `aria-keyshortcuts` asks for. */
const spoken = (shortcut: string) => shortcut.replace("Ctrl", "Control").replace(/(Up|Down|Left|Right)$/, "Arrow$1");

/**
 * The top menu, as a menu bar: Alt or F10 reaches it, Alt with a menu's first letter opens
 * that menu, the arrow keys walk it, Enter picks, Escape backs out. It also listens for the
 * shortcuts its entries name, so a shortcut and its menu entry cannot drift apart.
 */
export function MenuBar({ menus }: Props) {
  const defs = menus();
  /** The open menu, and which of its entries to focus once it is drawn. */
  const [shown, setShown] = useState<{ index: number; land: "first" | "last" | null } | null>(null);
  const open = shown?.index ?? null;
  const root = useRef<HTMLDivElement>(null);
  /** Where the focus was before the bar took it, to hand it back. */
  const before = useRef<HTMLElement | null>(null);
  const latest = useRef(menus);
  latest.current = menus;

  const tops = () => [...root.current!.querySelectorAll<HTMLElement>("[data-top]")];
  const entries = () => [...root.current!.querySelectorAll<HTMLElement>("[role=menu] [role^=menuitem]")];
  const show = (index: number, land: "first" | "last" | null = null) => setShown({ index, land });

  useLayoutEffect(() => {
    if (!shown?.land) return;
    const all = entries();
    (shown.land === "first" ? all[0] : all[all.length - 1])?.focus();
  }, [shown]);

  const remember = () => {
    const now = document.activeElement as HTMLElement | null;
    if (now && now !== document.body && !root.current!.contains(now)) before.current = now;
  };

  /** Shuts everything and gives the focus back to where it was. */
  const leave = () => {
    setShown(null);
    const back = before.current;
    before.current = null;
    if (back?.isConnected) back.focus();
    else (document.activeElement as HTMLElement | null)?.blur();
  };

  useEffect(() => {
    // Alt pressed and let go with nothing in between reaches the bar, as in any Windows program.
    let altAlone = false;
    // While a dialog has the keyboard the bar stays out of its way. Alt and F10 still stop
    // here: left alone, they go on to Windows, whose own answer is the window's system menu.
    const dialogOpen = () => document.querySelector("dialog[open]") !== null;
    const down = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Alt") {
        if (!event.repeat) altAlone = true;
        return;
      }
      altAlone = false;
      const plain = !event.ctrlKey && !event.altKey && !event.shiftKey;
      if (event.key === "F10" && plain) {
        event.preventDefault();
        if (dialogOpen()) return;
        remember();
        setShown(null);
        tops()[0].focus();
        return;
      }
      if (plain || dialogOpen()) return;
      const now = latest.current();
      if (event.altKey && !event.ctrlKey && event.key.length === 1) {
        const index = now.findIndex((menu) => menu.label[0].toLowerCase() === event.key.toLowerCase());
        if (index >= 0) {
          event.preventDefault();
          remember();
          show(index, "first");
          return;
        }
      }
      const pressed = chord(event);
      for (const menu of now) {
        for (const entry of menu.entries) {
          if (!("shortcut" in entry) || entry.shortcut !== pressed) continue;
          event.preventDefault();
          if (!entry.disabled) entry.onSelect();
          return;
        }
      }
    };
    const up = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Alt" || !altAlone) return;
      altAlone = false;
      event.preventDefault();
      if (dialogOpen()) return;
      if (root.current!.contains(document.activeElement)) {
        leave();
      } else {
        remember();
        tops()[0].focus();
      }
    };
    const pressedElsewhere = (event: MouseEvent) => {
      altAlone = false;
      if (!root.current!.contains(event.target as Node)) setShown(null);
    };
    const windowLeft = () => {
      altAlone = false;
      setShown(null);
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("mousedown", pressedElsewhere);
    window.addEventListener("blur", windowLeft);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("mousedown", pressedElsewhere);
      window.removeEventListener("blur", windowLeft);
    };
    // The handlers reach only refs and state setters, which never change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    const bar = tops();
    const inMenu = target.closest("[role=menu]") !== null;
    const at = inMenu ? (open ?? 0) : bar.indexOf(target);
    const beside = (step: number) => (at + step + bar.length) % bar.length;
    const all = entries();
    const here = all.indexOf(target);
    const moves: Record<string, (() => void) | undefined> = inMenu
      ? {
          ArrowDown: () => all[(here + 1) % all.length].focus(),
          ArrowUp: () => all[(here - 1 + all.length) % all.length].focus(),
          Home: () => all[0].focus(),
          End: () => all[all.length - 1].focus(),
          ArrowRight: () => show(beside(1), "first"),
          ArrowLeft: () => show(beside(-1), "first"),
          Escape: () => {
            setShown(null);
            bar[at].focus();
          },
          Tab: leave,
        }
      : {
          ArrowRight: () => (open === null ? bar[beside(1)].focus() : show(beside(1), "first")),
          ArrowLeft: () => (open === null ? bar[beside(-1)].focus() : show(beside(-1), "first")),
          ArrowDown: () => show(at, "first"),
          ArrowUp: () => show(at, "last"),
          Home: () => bar[0].focus(),
          End: () => bar[bar.length - 1].focus(),
          Escape: () => (open === null ? leave() : setShown(null)),
        };
    const move = moves[event.key];
    if (!move) return;
    event.preventDefault();
    move();
  };

  return (
    <div className="menubar" role="menubar" aria-label="Menu" ref={root} onMouseDown={remember} onKeyDown={onKeyDown}>
      {defs.map((menu, index) => (
        <div key={menu.label} className="menu-slot" role="none">
          <button
            type="button"
            role="menuitem"
            data-top=""
            className="menu-top"
            aria-haspopup="menu"
            aria-expanded={open === index}
            tabIndex={index === 0 ? 0 : -1}
            // A click made with the keyboard (Enter, Space) carries no detail: land on the first entry.
            onClick={(event) => (open === index ? setShown(null) : show(index, event.detail === 0 ? "first" : null))}
            onPointerEnter={(event) => {
              if (open === null || open === index) return;
              show(index);
              event.currentTarget.focus();
            }}
          >
            {menu.label}
          </button>
          {open === index && (
            // A press on the menu's own edge must not start dragging the window.
            <div className="menu" role="menu" aria-label={menu.label} data-tauri-drag-region="false">
              {menu.entries.map((entry, k) =>
                "separator" in entry ? (
                  <div key={k} className="menu-sep" role="separator" />
                ) : "heading" in entry ? (
                  <div key={k} className="menu-heading label" aria-hidden="true">
                    {entry.heading}
                  </div>
                ) : (
                  <button
                    key={k}
                    type="button"
                    role={entry.checked === undefined ? "menuitem" : "menuitemradio"}
                    className="menu-item"
                    aria-checked={entry.checked}
                    aria-disabled={entry.disabled || undefined}
                    aria-keyshortcuts={entry.shortcut && spoken(entry.shortcut)}
                    tabIndex={-1}
                    // One highlight, not two: the entry under the pointer is the focused one.
                    onPointerMove={(event) => event.currentTarget.focus()}
                    onClick={() => {
                      if (entry.disabled) return;
                      leave();
                      entry.onSelect();
                    }}
                  >
                    <span className="menu-mark" aria-hidden="true" />
                    <span className="menu-label">{entry.label}</span>
                    {entry.shortcut && (
                      <span className="menu-shortcut" aria-hidden="true">
                        {entry.shortcut}
                      </span>
                    )}
                  </button>
                ),
              )}
            </div>
          )}
        </div>
      ))}
    </div>
  );
}
