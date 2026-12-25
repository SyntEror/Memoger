import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "../api";
import App from "../App";
import { formatBytes } from "../format";
import type { HeldList, Summary } from "../types";

vi.mock("../api");
const mocked = vi.mocked(api);

const summary: Summary = {
  scan: 1,
  root: "C:\\",
  rootNode: 0,
  wholeDrive: true,
  totals: { files: 5, dirs: 2, diskBytes: 900, categoryBytes: new Array(13).fill(0), topLevel: [] },
  reconciliation: { used: 1000, scanned: 900, unaccounted: 100, unreadable: [] },
  unreadable: [],
  driveTotal: 2000,
  driveFree: 1000,
  earlier: [],
  notSaved: null,
  lastAccessRecorded: true,
  stale: false,
  elevated: false,
};

const at = (id: number) => ({ drive: "C", id });
const entry = (id: number, name: string, frees: number): HeldList["items"][number] => ({
  at: at(id),
  item: {
    id,
    name,
    from: `C:\\code\\${name}`,
    isDir: true,
    removedMs: new Date(2026, 11, 24, 9, 5).getTime(),
    size: frees,
    frees,
    verdict: "safe",
    reason: `Why ${name}.`,
  },
});
const target = entry(1, "target", 300);
const next = entry(2, ".next", 200);

function heldIs(items: HeldList["items"], part: Partial<HeldList> = {}) {
  const frees = items.reduce((sum, { item }) => sum + item.frees, 0);
  mocked.listHeld.mockResolvedValue({ items, size: frees, frees, settled: [], unusable: [], elevated: false, ...part });
}

beforeEach(() => {
  mocked.listDrives.mockResolvedValue([{ letter: "C", label: "Local Disk", total: 2000, free: 1000 }]);
  mocked.getSummary.mockResolvedValue(summary);
  mocked.queryRows.mockResolvedValue({ total: 0, rows: [] });
  mocked.isWindowMaximized.mockResolvedValue(false);
  mocked.startScan.mockReturnValue(new Promise(() => {}));
  heldIs([target, next]);
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const top = () => screen.getByRole("region", { name: "The drive" });
async function openHolding() {
  render(<App />);
  await userEvent.click(await screen.findByRole("button", { name: "Open holding area" }));
  return screen.findByRole("region", { name: "Holding area" });
}
const tick = (name: string) => userEvent.click(screen.getByRole("checkbox", { name: `Select ${name}` }));
const button = (name: RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;

async function openMenu(name: string) {
  const menu = screen.getByRole("menuitem", { name });
  await userEvent.hover(menu);
  if (menu.getAttribute("aria-expanded") !== "true") await userEvent.click(menu);
  return screen.getByRole("menu", { name });
}

it("says how much is waiting and that space returns only when it is deleted", async () => {
  render(<App />);
  await screen.findByRole("button", { name: "Open holding area" });
  const line = within(top()).getByText(/The space comes back when you delete them for good/);
  expect(line.textContent).toContain("2 items");
  expect(line.textContent).toContain(formatBytes(500));
});

it("lists each held item with where it came from, when, and why", async () => {
  const area = await openHolding();
  within(area).getByText("C:\\code\\target");
  within(area).getByText("Why target.");
  expect(within(area).getAllByText("24 Dec 2026, 09:05")).toHaveLength(2);
  expect(button(/^Put back/).disabled).toBe(true); // nothing is chosen yet
  expect(button(/^Delete/).disabled).toBe(true);
  await userEvent.click(screen.getByRole("checkbox", { name: "Select all" }));
  expect(button(/^Put back 2 items/).disabled).toBe(false);
});

it("puts chosen items back", async () => {
  await openHolding();
  mocked.restoreItems.mockResolvedValue([{ kind: "restored", at: at(1), path: "C:\\code\\target" }]);
  heldIs([next]);
  await tick("target");
  await userEvent.click(button(/^Put back 1 item/));
  expect(mocked.restoreItems).toHaveBeenCalledWith([at(1)]);
  await waitFor(() => expect(screen.queryByText("C:\\code\\target")).toBeNull());
  screen.getByText("C:\\code\\.next");
});

it("says when the place is taken and keeps the item", async () => {
  await openHolding();
  mocked.restoreItems.mockResolvedValue([{ kind: "blocked", at: at(1), why: "Something else is there now." }]);
  await tick("target");
  await userEvent.click(button(/^Put back/));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("target was not put back.");
  expect(alert.textContent).toContain("Something else is there now.");
  screen.getByText("C:\\code\\target");
});

it("asks before deleting for good, says it cannot be undone, and starts on Cancel", async () => {
  await openHolding();
  await tick("target");
  await userEvent.click(button(/^Delete/));
  const dialog = await screen.findByRole("alertdialog", { name: "Delete 1 item for good?" });
  within(dialog).getByText(/This cannot be undone/);
  within(dialog).getByText("target");
  within(dialog).getByText(formatBytes(300), { selector: ".gives-back *" });
  expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Cancel" }));
});

it("deletes only the chosen items", async () => {
  await openHolding();
  mocked.emptyHolding.mockResolvedValue([{ kind: "emptied", at: at(1) }]);
  await tick("target");
  await userEvent.click(button(/^Delete/));
  heldIs([next]);
  await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Delete for good" }));
  expect(mocked.emptyHolding).toHaveBeenCalledTimes(1);
  expect(mocked.emptyHolding).toHaveBeenCalledWith([at(1)]);
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  await waitFor(() => expect(screen.queryByText("C:\\code\\target")).toBeNull());
});

it("says when something could not be deleted", async () => {
  await openHolding();
  mocked.emptyHolding.mockResolvedValue([{ kind: "failed", at: at(1), why: "A program is using it." }]);
  await tick("target");
  await userEvent.click(button(/^Delete/));
  await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Delete for good" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("target could not be deleted completely.");
  expect(alert.textContent).toContain("A program is using it.");
});

it("does nothing when the confirmation is cancelled", async () => {
  await openHolding();
  await tick("target");
  await userEvent.click(button(/^Delete/));
  await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  await userEvent.click(button(/^Delete/));
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(mocked.emptyHolding).not.toHaveBeenCalled();
});

it("tells what an interrupted run was settled as", async () => {
  heldIs([], {
    settled: [
      { id: 1, name: "nm", what: "neverMoved" },
      { id: 2, name: "a", what: "wasMoved" },
      { id: 3, name: "b", what: "finishedDeleting" },
      { id: 4, name: "c", what: "missing" },
    ],
  });
  render(<App />);
  await screen.findByText("nm was never moved and is where it was.");
  screen.getByText("a is in the holding area.");
  screen.getByText("b was deleted, as you had confirmed.");
  screen.getByText("c is no longer in the holding area.");
  await userEvent.click(within(top()).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByText(/never moved/)).toBeNull();
});

it("says when a holding folder cannot be opened", async () => {
  heldIs([], { unusable: ["D:\\Memoger Holding belongs to another account."] });
  render(<App />);
  expect((await screen.findByRole("alert")).textContent).toContain("D:\\Memoger Holding belongs to another account.");
});

it("offers a new scan after something moved", async () => {
  mocked.getSummary.mockResolvedValue({ ...summary, stale: true });
  render(<App />);
  await screen.findByText(/Sizes are from before you moved things/);
  await userEvent.click(within(top()).getByRole("button", { name: "Scan again" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "drive", letter: "C" }, expect.any(Function));
});

it("scans the same folder again after a scan of one folder", async () => {
  mocked.getSummary.mockResolvedValue({ ...summary, root: "C:\\code", rootNode: 4, wholeDrive: false, reconciliation: null, stale: true });
  render(<App />);
  await userEvent.click(await screen.findByRole("button", { name: "Scan again" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "folder", item: { scan: 1, node: 4 } }, expect.any(Function));
});

it("offers its two entries in the menu", async () => {
  render(<App />);
  await screen.findByRole("button", { name: "Open holding area" });
  await userEvent.click(within(await openMenu("Remove")).getByRole("menuitem", { name: "Open holding area" }));
  await screen.findByRole("region", { name: "Holding area" });
  // The list is out of sight, so its entries are off.
  const view = await openMenu("View");
  expect(within(view).getByRole("menuitemradio", { name: "Folders" }).getAttribute("aria-disabled")).toBe("true");
  await userEvent.click(within(await openMenu("File")).getByRole("menuitem", { name: "Scan again" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "drive", letter: "C" }, expect.any(Function));
  expect(screen.queryByRole("region", { name: "Holding area" })).toBeNull(); // the scan is what there is to see
  expect(within(await openMenu("File")).getByRole("menuitem", { name: "Scan again" }).getAttribute("aria-disabled")).toBe("true");
});

it("closes and leaves the list as it was", async () => {
  await openHolding();
  const asked = mocked.queryRows.mock.calls.length;
  await userEvent.click(button(/^Close holding area$/));
  expect(screen.queryByRole("region", { name: "Holding area" })).toBeNull();
  screen.getByRole("listbox");
  expect(mocked.queryRows.mock.calls.length).toBe(asked);
});

it("as administrator nothing held can be put back or deleted", async () => {
  heldIs([target], { elevated: true });
  await openHolding();
  await userEvent.click(screen.getByRole("checkbox", { name: "Select all" }));
  for (const name of [/^Put back/, /^Delete .* for good/]) {
    expect(screen.getByRole<HTMLButtonElement>("button", { name }).disabled).toBe(true);
  }
});
