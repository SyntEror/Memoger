import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "../api";
import App from "../App";
import { formatBytes } from "../format";
import type { Explanation, NodeInfo, RemovalLine, RemovalReview, Summary, Verdict } from "../types";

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

const NAMES = ["target", "Northwind", "index.js"]; // items 1, 2 and 3

function info(id: number, verdict: Verdict = "safe"): NodeInfo {
  return {
    id,
    parent: 0,
    name: NAMES[id - 1],
    kind: "dir",
    diskSize: 100 * id,
    logicalSize: 100 * id,
    itemCount: 1,
    createdMs: 0,
    modifiedMs: 0,
    accessedMs: 0,
    category: "other",
    owner: null,
    shared: false,
    unreadable: false,
    linkTarget: null,
    verdict,
    frees: 100 * id,
    reclaimable: 0,
    gone: false,
  };
}

function explanation(part: Partial<Explanation> = {}): Explanation {
  return {
    verdict: "safe",
    rule: "buildOutput",
    reason: "What cargo built for this project.",
    proof: [],
    comesBack: "`cargo build` rebuilds it.",
    place: null,
    ownerEvidence: null,
    frees: 100,
    sharedWith: [],
    sharedPartial: false,
    linksIn: [],
    linksInTotal: 0,
    cannotRemove: null,
    ...part,
  };
}

const line = (id: number, part: Partial<Explanation> = {}): RemovalLine => ({
  info: info(id, part.verdict),
  path: `C:\\code\\${NAMES[id - 1]}`,
  explanation: explanation(part),
});

function reviewIs(part: Partial<RemovalReview>) {
  mocked.reviewRemoval.mockResolvedValue({ safe: [], review: [], refused: [], frees: 123, holding: "C:\\Memoger Holding", ...part });
}
const held = (id: number) => ({ drive: "C", id });

beforeEach(() => {
  mocked.listDrives.mockResolvedValue([{ letter: "C", label: "Local Disk", total: 2000, free: 1000 }]);
  mocked.getSummary.mockResolvedValue(summary);
  mocked.queryRows.mockResolvedValue({ total: 3, rows: [1, 2, 3].map((id) => ({ row: "item", ...info(id) })) });
  mocked.getItem.mockImplementation(async ({ node }) => ({ ...line(node), categoryBytes: new Array(13).fill(0) }));
  mocked.isWindowMaximized.mockResolvedValue(false);
  mocked.startScan.mockResolvedValue(2);
  mocked.listHeld.mockResolvedValue({ items: [], size: 0, frees: 0, settled: [], unusable: [], elevated: false });
  reviewIs({ safe: [line(1)] });
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

/** Puts the first `count` rows on the removal list with the keyboard. */
async function pick(count: number) {
  render(<App />);
  await screen.findByText("target");
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard(Array(count).fill(" ").join("{ArrowDown}"));
}
const reviewButton = () => screen.findByRole("button", { name: "Review and remove" });
async function openReview(count: number) {
  await pick(count);
  await userEvent.click(await reviewButton());
  const dialog = await screen.findByRole("dialog", { name: "Review the removal list" });
  await within(dialog).findByText(/Nothing is deleted/);
  return dialog;
}
const moveButton = () => screen.getByRole("button", { name: /^Move \d/ }) as HTMLButtonElement;

async function openMenu(name: string) {
  const top = screen.getByRole("menuitem", { name });
  await userEvent.hover(top);
  if (top.getAttribute("aria-expanded") !== "true") await userEvent.click(top);
  return screen.getByRole("menu", { name });
}
const removeEntry = async (name: string) => within(await openMenu("Remove")).getByRole("menuitem", { name });
const isOff = (entry: HTMLElement) => entry.getAttribute("aria-disabled") === "true";

it("keeps a running total that is the Frees of the whole selection", async () => {
  await pick(2);
  screen.getByText("2 items on the removal list");
  await screen.findByText(formatBytes(123));
  expect(mocked.reviewRemoval).toHaveBeenLastCalledWith(1, [1, 2]);
  await userEvent.click(screen.getByRole("button", { name: "Clear" }));
  expect(screen.queryByText(/on the removal list/)).toBeNull();
});

it("works the total out once when several rows are picked in a row", async () => {
  await pick(3);
  await screen.findByText(formatBytes(123));
  expect(mocked.reviewRemoval).toHaveBeenCalledTimes(1);
  expect(mocked.reviewRemoval).toHaveBeenCalledWith(1, [1, 2, 3]);
});

it("lists what the app cannot vouch for apart, and needs a tick for it", async () => {
  reviewIs({ safe: [line(1)], review: [line(2, { verdict: "review", reason: "No installed program claims this.", comesBack: null })] });
  const dialog = await openReview(2);
  within(dialog).getByRole("heading", { name: "Safe to remove" });
  within(dialog).getByRole("heading", { name: "The app cannot vouch for these" });
  within(dialog).getByText("No installed program claims this.");
  expect(moveButton().disabled).toBe(true);
  await userEvent.click(within(dialog).getByRole("checkbox", { name: "I have checked this 1 item myself" }));
  expect(moveButton().disabled).toBe(false);
});

it("needs no tick when everything is safe", async () => {
  const dialog = await openReview(1);
  within(dialog).getByText("C:\\code\\target");
  expect(within(dialog).queryByRole("checkbox")).toBeNull();
  expect(moveButton().disabled).toBe(false);
});

it("shows why an item cannot be removed and never sends it", async () => {
  reviewIs({ safe: [line(1)], refused: [line(3, { cannotRemove: "Already included with target." })] });
  mocked.removeItems.mockResolvedValue([{ kind: "moved", node: 1, held: held(7) }]);
  const dialog = await openReview(3);
  within(dialog).getByRole("heading", { name: "Cannot be removed" });
  within(dialog).getByText("Already included with target.");
  await userEvent.click(moveButton());
  expect(mocked.removeItems).toHaveBeenCalledWith(1, [1], expect.any(Function));
});

it("cannot move anything when nothing can be moved", async () => {
  reviewIs({ refused: [line(3, { cannotRemove: "It must be kept." })] });
  await openReview(1);
  expect((screen.getByRole("button", { name: "Move 0 items to the holding area" }) as HTMLButtonElement).disabled).toBe(true);
});

it("moves on confirm and reports every item's result", async () => {
  reviewIs({ safe: [line(1), line(2), line(3)] });
  mocked.removeItems.mockResolvedValue([
    { kind: "moved", node: 1, held: held(7) },
    { kind: "skipped", node: 2, why: "Windows would not let it move." },
    { kind: "refused", node: 3, why: "The proof that made it safe is gone. Scan again." },
  ]);
  await openReview(3);
  const asked = mocked.queryRows.mock.calls.length;
  await userEvent.click(moveButton());
  expect(mocked.removeItems).toHaveBeenCalledWith(1, [1, 2, 3], expect.any(Function));
  const dialog = await screen.findByRole("dialog", { name: "1 of 3 items moved to the holding area" });
  within(dialog).getByText("Moved.");
  within(dialog).getByText(/Windows would not let it move\./);
  within(dialog).getByText(/The proof that made it safe is gone\. Scan again\./);
  expect(mocked.queryRows.mock.calls.length).toBeGreaterThan(asked); // the list no longer shows what moved
  await userEvent.click(within(dialog).getByRole("button", { name: "Done" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  screen.getByText("1 item on the removal list"); // what was only in the way can be tried again
});

it("cannot be closed while things are moving", async () => {
  let finish!: () => void;
  mocked.removeItems.mockImplementation(
    () => new Promise((resolve) => (finish = () => resolve([{ kind: "moved", node: 1, held: held(7) }]))),
  );
  await openReview(1);
  await userEvent.click(moveButton());
  await userEvent.keyboard("{Escape}");
  screen.getByRole("dialog");
  await act(async () => finish());
  await screen.findByRole("dialog", { name: "1 of 1 item moved to the holding area" });
});

it("puts back what was just moved", async () => {
  mocked.removeItems.mockResolvedValue([{ kind: "moved", node: 1, held: held(7) }]);
  mocked.restoreItems.mockResolvedValue([{ kind: "restored", at: held(7), path: "C:\\code\\target" }]);
  await openReview(1);
  await userEvent.click(moveButton());
  await userEvent.click(await screen.findByRole("button", { name: "Put everything back" }));
  expect(mocked.restoreItems).toHaveBeenCalledWith([held(7)]);
  await screen.findByText("Put back where it was.");
  expect(screen.queryByRole("button", { name: "Put everything back" })).toBeNull();
});

it("says why something could not be put back", async () => {
  mocked.removeItems.mockResolvedValue([{ kind: "moved", node: 1, held: held(7) }]);
  mocked.restoreItems.mockResolvedValue([{ kind: "blocked", at: held(7), why: "Something else is there now." }]);
  await openReview(1);
  await userEvent.click(moveButton());
  await userEvent.click(await screen.findByRole("button", { name: "Put everything back" }));
  await screen.findByText(/Something else is there now\./);
  screen.getByRole("button", { name: "Put everything back" }); // it is still held, so it can be tried again
});

it("holds focus, closes on Escape and gives focus back", async () => {
  const dialog = await openReview(1);
  expect(dialog.getAttribute("aria-modal")).toBe("true");
  expect(dialog.contains(document.activeElement)).toBe(true);
  // The list of items is one of them, so the keyboard can scroll it.
  const controls = [within(dialog).getByRole("group"), ...within(dialog).getAllByRole("button")];
  act(() => controls[controls.length - 1].focus());
  await userEvent.tab();
  expect(document.activeElement).toBe(controls[0]);
  await userEvent.tab({ shift: true });
  expect(document.activeElement).toBe(controls[controls.length - 1]);
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(await reviewButton());
});

it("leaves the title bar usable while a dialog is open", async () => {
  await openReview(1);
  expect(document.querySelector("main")?.hasAttribute("inert")).toBe(true);
  expect(screen.getByRole("button", { name: "Minimize" }).closest("[inert]")).toBeNull();
  // The menu can be opened, but nothing in it reaches past the dialog. Leaving the app does.
  expect(isOff(await removeEntry("Clear removal list"))).toBe(true);
  expect(isOff(within(await openMenu("File")).getByRole("menuitem", { name: "Scan C:" }))).toBe(true);
  expect(isOff(within(await openMenu("File")).getByRole("menuitem", { name: "Exit" }))).toBe(false);
});

it("empties the list when a new scan loads", async () => {
  await pick(1);
  await reviewButton();
  mocked.getSummary.mockResolvedValue({ ...summary, scan: 2 });
  await userEvent.click(screen.getByRole("button", { name: "Scan C:" }));
  await waitFor(() => expect(screen.queryByText(/on the removal list/)).toBeNull());
});

it("offers its three entries in the menu", async () => {
  mocked.removeItems.mockResolvedValue([{ kind: "moved", node: 1, held: held(7) }]);
  mocked.restoreItems.mockResolvedValue([{ kind: "blocked", at: held(7), why: "Something else is there now." }]);
  render(<App />);
  await screen.findByText("target");
  for (const name of ["Review and remove…", "Clear removal list", "Put back what was just moved"]) {
    expect(isOff(await removeEntry(name))).toBe(true);
  }
  await userEvent.click(await removeEntry("Add to removal list"));
  await userEvent.click(await removeEntry("Clear removal list"));
  expect(screen.queryByText(/on the removal list/)).toBeNull();

  await userEvent.click(await removeEntry("Add to removal list"));
  await userEvent.click(await removeEntry("Review and remove…"));
  await within(await screen.findByRole("dialog")).findByText(/Nothing is deleted/);
  await userEvent.click(moveButton());
  await userEvent.click(await screen.findByRole("button", { name: "Done" }));

  await userEvent.click(await removeEntry("Put back what was just moved"));
  expect(mocked.restoreItems).toHaveBeenCalledWith([held(7)]);
  expect((await screen.findByRole("alert")).textContent).toContain("Something else is there now.");
});

it("tells when the review itself is refused", async () => {
  await pick(1);
  await reviewButton();
  mocked.reviewRemoval.mockRejectedValue({ kind: "elevated" });
  fireEvent.click(await reviewButton());
  expect((await screen.findByRole("alert")).textContent).toContain("administrator");
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("opens the holding area from the results", async () => {
  mocked.removeItems.mockResolvedValue([{ kind: "moved", node: 1, held: held(7) }]);
  await openReview(1);
  const asked = mocked.listHeld.mock.calls.length;
  await userEvent.click(moveButton());
  await userEvent.click(await screen.findByRole("button", { name: "Open holding area" }));
  await screen.findByRole("region", { name: "Holding area" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(mocked.listHeld.mock.calls.length).toBeGreaterThan(asked); // it was read again after the move
});
