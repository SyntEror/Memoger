import { useEffect, useRef, useState } from "react";
// The one drawing of the icon. `pnpm tauri icon` makes the window's icons from the same file.
import icon from "../../docs/brand/icon.svg";
import * as api from "../api";
import { MenuBar, type MenuDef } from "./MenuBar";

const GLYPH = {
  minimize: "M0 5.5h10",
  maximize: "M.5.5h9v9h-9z",
  restore: "M2.5 2.5v-2h7v7h-2M.5 2.5h7v7h-7z",
  close: "M0 0l10 10M10 0L0 10",
};

function Glyph({ d }: { d: string }) {
  return (
    <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}

/**
 * The window's own bar, in place of the one Windows draws: the icon and name, the menu, and
 * the three window buttons. Everything that is not a button is a place to drag the window by,
 * and a double click there maximizes it: Tauri does both for `data-tauri-drag-region`.
 */
export function TitleBar({ menus }: { menus: () => MenuDef[] }) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    // Maximizing, restoring and snapping to a screen edge all change the window's size.
    const look = () => {
      api.isWindowMaximized().then(setMaximized, () => {});
    };
    look();
    window.addEventListener("resize", look);
    return () => window.removeEventListener("resize", look);
  }, []);

  return (
    // A right click here would open the web view's own menu (Refresh, Print), which no title bar has.
    <header className="titlebar" data-tauri-drag-region="deep" onContextMenu={(event) => event.preventDefault()}>
      <img className="titlebar-icon" src={icon} alt="" width="16" height="16" />
      <span className="wordmark">Memoger</span>
      <MenuBar menus={menus} />
      <div className="window-buttons">
        <button type="button" aria-label="Minimize" onClick={() => api.minimizeWindow()}>
          <Glyph d={GLYPH.minimize} />
        </button>
        <button type="button" aria-label={maximized ? "Restore" : "Maximize"} onClick={() => api.toggleMaximizeWindow()}>
          <Glyph d={maximized ? GLYPH.restore : GLYPH.maximize} />
        </button>
        <button type="button" className="close" aria-label="Close" onClick={() => api.closeWindow()}>
          <Glyph d={GLYPH.close} />
        </button>
      </div>
    </header>
  );
}

/** Help, About Memoger. A real modal dialog: the browser keeps the focus inside it and Escape closes it. */
export function AboutDialog({ onClose }: { onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [version, setVersion] = useState("");

  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
    api.appVersion().then(setVersion, () => {});
  }, []);

  return (
    <dialog ref={dialog} className="about" aria-label="About Memoger" onClose={onClose}>
      <div className="about-head">
        <img src={icon} alt="" width="56" height="56" />
        <div>
          <h2 className="wordmark">Memoger</h2>
          <p className="fig quiet">{version && `Version ${version}`}</p>
        </div>
      </div>
      <p>
        Shows what is using a drive's space: by category, by the program, game or project each item belongs to, and
        folder by folder.
      </p>
      <div className="about-safety">
        <p className="label">Read-only · No network</p>
        <p className="quiet">Memoger changes and removes nothing on the drive, and never follows a link.</p>
      </div>
      <p className="mono quiet">github.com/SyntEror/Memoger</p>
      <button type="button" className="button" onClick={() => dialog.current?.close()}>
        Close
      </button>
    </dialog>
  );
}
