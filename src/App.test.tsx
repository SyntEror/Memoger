import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "./api";
import App from "./App";
import type { Drive, ScanProgress, Summary, Totals } from "./types";

vi.mock("./api");
const mocked = vi.mocked(api);

const driveC: Drive = { letter: "C", label: "Local Disk", total: 2000, free: 1000 };

/** Opens one of the top menus and returns it. */
async function openMenu(name: string) {
  const top = screen.getByRole("menuitem", { name });
  await userEvent.hover(top); // with another menu open, the pointer alone moves it along
  if (top.getAttribute("aria-expanded") !== "true") await userEvent.click(top);
  return screen.getByRole("menu", { name });
}

function totals(part: Partial<Totals> = {}): Totals {
  return { files: 0, dirs: 0, diskBytes: 0, categoryBytes: new Array(13).fill(0), topLevel: [], ...part };
}

/** A finished scan of C: — 900 bytes found, 800 of them videos, 100 unaccounted. */
function summary(part: Partial<Summary> = {}): Summary {
  const categoryBytes = new Array(13).fill(0);
  categoryBytes[6] = 800; // videos
  categoryBytes[7] = 100; // images
  return {
    scan: 1,
    root: "C:\\",
    rootNode: 0,
    wholeDrive: true,
    totals: totals({ files: 5, dirs: 2, diskBytes: 900, categoryBytes, topLevel: [["media", 900]] }),
    reconciliation: {
      used: 1000,
      scanned: 900,
      unaccounted: 100,
      unreadable: ["C:\\System Volume Information", "C:\\Users\\someone-else"],
    },
    unreadable: ["C:\\System Volume Information", "C:\\Users\\someone-else"],
    driveTotal: 2000,
    driveFree: 1000,
    earlier: [],
    notSaved: null,
    lastAccessRecorded: true,
    stale: false,
    elevated: false,
    ...part,
  };
}

beforeEach(() => {
  mocked.listDrives.mockResolvedValue([driveC]);
  mocked.getSummary.mockRejectedValue({ kind: "noScan" });
  mocked.queryRows.mockResolvedValue({ total: 0, rows: [] });
  mocked.cancelScan.mockResolvedValue(undefined);
  mocked.listHeld.mockResolvedValue({ items: [], size: 0, frees: 0, settled: [], unusable: [], elevated: false });
  mocked.isWindowMaximized.mockResolvedValue(false);
  mocked.appVersion.mockResolvedValue("0.1.0");
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("lists drives and starts a scan of the chosen one", async () => {
  mocked.startScan.mockReturnValue(new Promise(() => {}));
  render(<App />);
  await userEvent.click(await screen.findByRole("button", { name: "Scan C:" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "drive", letter: "C" }, expect.any(Function));
});

it("shows live totals while scanning and a working Cancel", async () => {
  let onProgress!: (p: ScanProgress) => void;
  mocked.startScan.mockImplementation((_root, callback) => {
    onProgress = callback;
    return new Promise(() => {});
  });
  render(<App />);
  await userEvent.click(await screen.findByRole("button", { name: "Scan C:" }));
  act(() => onProgress({ totals: totals({ files: 42, dirs: 7, diskBytes: 5000, topLevel: [["Users", 5000]] }), current: "C:\\Users" }));
  screen.getByText("42");
  screen.getByText("Users"); // the top-level folders fill in while the scan runs
  await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(mocked.cancelScan).toHaveBeenCalled();
});

it("clears the earlier results when a second scan is cancelled", async () => {
  // The Rust side lets go of the earlier scan before it reads the drive again.
  mocked.getSummary.mockResolvedValueOnce(summary());
  mocked.startScan.mockRejectedValue({ kind: "cancelled" });
  render(<App />);
  await screen.findByRole("group", { name: "Used space check" });
  await userEvent.click(screen.getByRole("button", { name: "Scan C:" }));
  await waitFor(() => expect(screen.queryByRole("group", { name: "Used space check" })).toBeNull());
  expect(screen.queryByRole("listbox")).toBeNull();
  screen.getByText(/Scan a drive to see what is using its space/);
  expect(screen.queryByRole("alert")).toBeNull(); // cancelling is not an error
});

it("shows the reconciliation line with all three figures", async () => {
  mocked.getSummary.mockResolvedValue(summary());
  render(<App />);
  const check = await screen.findByRole("group", { name: "Used space check" });
  within(check).getByText("1000 B");
  within(check).getByText("900 B");
  within(check).getByText("100 B");
  await userEvent.click(within(check).getByRole("button", { name: /unaccounted/i }));
  screen.getByText("C:\\System Volume Information");
  screen.getByText("C:\\Users\\someone-else");
});

it("shows one tile per category with size and share, and a tile filters the list", async () => {
  mocked.getSummary.mockResolvedValue(summary());
  render(<App />);
  const tiles = await screen.findByRole("group", { name: "Categories" });
  expect(within(tiles).getAllByRole("button")).toHaveLength(12);
  const videos = within(tiles).getByRole("button", { name: /Videos/ });
  within(videos).getByText("800 B");
  within(videos).getByText("40%"); // of the 2000-byte drive
  within(within(tiles).getByRole("button", { name: /Games/ })).getByText("0 B"); // empty, still shown

  await userEvent.click(videos);
  await waitFor(() => expect(mocked.queryRows.mock.lastCall?.[1].filter.category).toBe("videos"));
  expect(mocked.queryRows.mock.lastCall?.[0]).toBe(1);
  expect(videos.getAttribute("aria-pressed")).toBe("true");
});

it("shows an error inline, not in a dialog", async () => {
  mocked.startScan.mockRejectedValue({ kind: "scanRunning" });
  render(<App />);
  await userEvent.click(await screen.findByRole("button", { name: "Scan C:" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toMatch(/is running/i);
  expect(screen.queryByRole("dialog")).toBeNull();
  screen.getByRole("button", { name: "Scan C:" }); // the screen is usable again
});

it("draws its own title bar, which the window can be dragged by", async () => {
  render(<App />);
  const bar = screen.getByRole("menubar").closest("header") as HTMLElement;
  // Tauri moves the window when this attribute is pressed, and maximizes it on a double click.
  expect(bar.getAttribute("data-tauri-drag-region")).toBe("deep");
  within(bar).getByText("Memoger");
  within(bar).getByRole("menubar");
  await screen.findByRole("button", { name: "Scan C:" });
});

it("minimizes, maximizes and closes the window from its own buttons", async () => {
  render(<App />);
  await userEvent.click(screen.getByRole("button", { name: "Minimize" }));
  expect(mocked.minimizeWindow).toHaveBeenCalled();
  await userEvent.click(await screen.findByRole("button", { name: "Maximize" }));
  expect(mocked.toggleMaximizeWindow).toHaveBeenCalled();
  await userEvent.click(screen.getByRole("button", { name: "Close" }));
  expect(mocked.closeWindow).toHaveBeenCalled();
});

it("offers Restore while the window is maximized, and looks again when it changes size", async () => {
  mocked.isWindowMaximized.mockResolvedValue(true);
  render(<App />);
  await screen.findByRole("button", { name: "Restore" });
  mocked.isWindowMaximized.mockResolvedValue(false);
  fireEvent(window, new Event("resize"));
  await screen.findByRole("button", { name: "Maximize" });
});

it("scans a drive from the File menu, and cancels from it while scanning", async () => {
  mocked.startScan.mockReturnValue(new Promise(() => {}));
  render(<App />);
  await screen.findByRole("button", { name: "Scan C:" });
  let file = await openMenu("File");
  expect(within(file).getByRole("menuitem", { name: "Cancel scan" }).getAttribute("aria-disabled")).toBe("true");
  await userEvent.click(within(file).getByRole("menuitem", { name: "Scan C:" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "drive", letter: "C" }, expect.any(Function));

  file = await openMenu("File");
  expect(within(file).getByRole("menuitem", { name: "Scan C:" }).getAttribute("aria-disabled")).toBe("true");
  await userEvent.click(within(file).getByRole("menuitem", { name: "Cancel scan" }));
  expect(mocked.cancelScan).toHaveBeenCalled();
});

it("greys the menu entries that need a scan until there is one", async () => {
  render(<App />);
  await screen.findByRole("button", { name: "Scan C:" });
  const file = await openMenu("File");
  for (const name of ["Scan only the selected folder", "Open in File Explorer"]) {
    expect(within(file).getByRole("menuitem", { name }).getAttribute("aria-disabled")).toBe("true");
  }
  const view = await openMenu("View");
  expect(within(view).getByRole("menuitemradio", { name: "Folders" }).getAttribute("aria-disabled")).toBe("true");
  expect(within(view).getByRole("menuitem", { name: "Up one level" }).getAttribute("aria-disabled")).toBe("true");
  const sort = await openMenu("Sort");
  expect(within(sort).getByRole("menuitemradio", { name: "Name" }).getAttribute("aria-disabled")).toBe("true");
});

it("closes the window from File, Exit", async () => {
  render(<App />);
  await userEvent.click(within(await openMenu("File")).getByRole("menuitem", { name: "Exit" }));
  expect(mocked.closeWindow).toHaveBeenCalled();
});

it("says what Memoger is and which version in its own About dialog", async () => {
  render(<App />);
  await userEvent.click(within(await openMenu("Help")).getByRole("menuitem", { name: "About Memoger" }));
  const about = await screen.findByRole("dialog", { name: "About Memoger" });
  await within(about).findByText("Version 0.1.0");
  within(about).getByText(/removes nothing until you confirm it/);
  await userEvent.click(within(about).getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("keeps the web view's own right-click menu off the title bar", () => {
  render(<App />);
  const bar = screen.getByRole("menubar").closest("header") as HTMLElement;
  expect(fireEvent.contextMenu(bar)).toBe(false); // false: the default was prevented
});

it("offers to look as administrator, and declining leaves everything as it was", async () => {
  mocked.getSummary.mockResolvedValue(summary());
  let answer!: (agreed: boolean) => void;
  mocked.lookAsAdministrator.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  const { container } = render(<App />);
  await screen.findByRole("group", { name: "Used space check" });
  expect(screen.queryByRole("note")).toBeNull();
  await userEvent.click(within(await openMenu("File")).getByRole("menuitem", { name: "Look as administrator…" }));
  expect(mocked.lookAsAdministrator).toHaveBeenCalledOnce();
  const window = container.querySelector(".window")!;
  expect(window.hasAttribute("inert")).toBe(true); // while Windows asks, nothing here can be used
  await act(async () => answer(false));
  expect(window.hasAttribute("inert")).toBe(false);
  expect(screen.queryByRole("alert")).toBeNull();
  screen.getByRole("group", { name: "Used space check" });
  expect(mocked.closeWindow).not.toHaveBeenCalled();
});

it("does not offer it during a scan", async () => {
  mocked.startScan.mockReturnValue(new Promise(() => {}));
  render(<App />);
  await userEvent.click(await screen.findByRole("button", { name: "Scan C:" }));
  const entry = within(await openMenu("File")).getByRole("menuitem", { name: "Look as administrator…" });
  expect(entry.getAttribute("aria-disabled")).toBe("true");
});

it("as administrator says it is look-only from the start, and does not offer it again", async () => {
  mocked.listHeld.mockResolvedValue({ items: [], size: 0, frees: 0, settled: [], unusable: [], elevated: true });
  render(<App />);
  expect((await screen.findByRole("note")).textContent).toMatch(/Look only/);
  const entry = within(await openMenu("File")).getByRole("menuitem", { name: "Look as administrator…" });
  expect(entry.getAttribute("aria-disabled")).toBe("true");
});
