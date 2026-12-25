import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "../api";
import App from "../App";
import type { CopyRow, DuplicateProgress, DuplicatesFound, GoalPlan, NodeInfo, Query, RemovalReview, Row, Summary } from "../types";

vi.mock("../api");
const mocked = vi.mocked(api);
const GB = 1024 ** 3;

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

const info = (id: number, name: string): NodeInfo => ({
  id,
  parent: 0,
  name,
  kind: "file",
  diskSize: GB,
  logicalSize: GB,
  itemCount: 1,
  createdMs: 0,
  modifiedMs: 0,
  accessedMs: 0,
  category: "other",
  owner: null,
  shared: false,
  unreadable: false,
  linkTarget: null,
  verdict: "review",
  frees: GB,
  reclaimable: 0,
  gone: false,
});
const copy = (id: number, name: string, part: Partial<CopyRow> = {}): CopyRow => ({
  info: info(id, name),
  path: `C:\\here\\${name}`,
  nodes: [id],
  inside: [90, 0],
  gone: false,
  ...part,
});

/** What the Rust side would list: nothing until a search has found these. */
let copies: CopyRow[] = [];
const lastQuery = () => mocked.queryRows.mock.lastCall?.[1] as Query;
const box = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name: new RegExp(`^${name}`) });

beforeEach(() => {
  copies = [];
  mocked.listDrives.mockResolvedValue([{ letter: "C", label: "Local Disk", total: 2000, free: 1000 }]);
  mocked.getSummary.mockResolvedValue(summary);
  mocked.getItem.mockReturnValue(new Promise(() => {}));
  mocked.queryRows.mockImplementation(async (_scan, query) => {
    const rows: Row[] =
      query.scope.kind === "duplicates"
        ? copies.length
          ? [{ row: "copies", size: GB, frees: GB * (copies.length - 1), copies }]
          : []
        : [{ row: "item", ...info(90, "here"), kind: "dir" }];
    return { total: rows.length, rows };
  });
  mocked.reviewRemoval.mockResolvedValue({ safe: [], review: [], refused: [], frees: 0, holding: "C:\\Memoger Holding" });
  mocked.listHeld.mockResolvedValue({ items: [], size: 0, frees: 0, settled: [], unusable: [], elevated: false });
  mocked.isWindowMaximized.mockResolvedValue(false);
  mocked.forgetDuplicates.mockResolvedValue(undefined);
  mocked.cancelScan.mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

async function openDuplicates() {
  render(<App />);
  await screen.findByText("here");
  await userEvent.keyboard("{Control>}9{/Control}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "duplicates" }));
}

/** Finds these copies and leaves their set selected. */
async function find(...found: CopyRow[]) {
  mocked.findDuplicates.mockImplementation(async () => {
    copies = found;
    return { sets: 1, unread: 0, datesMayMove: 0 };
  });
  await openDuplicates();
  await userEvent.click((await screen.findAllByRole("button", { name: "Find duplicates" }))[0]);
  await screen.findByRole("heading", { name: `${found.length} files with the same contents` });
}

// ---- duplicates --------------------------------------------------------------------------

it("reads nothing until it is asked to, and starts at 10 MB", async () => {
  mocked.findDuplicates.mockReturnValue(new Promise(() => {}));
  await openDuplicates();
  await screen.findByText(/Memoger reads the files of 10 MB or more/);
  expect(mocked.findDuplicates).not.toHaveBeenCalled();
  await userEvent.selectOptions(screen.getByLabelText("At least"), "100 MB");
  expect(mocked.findDuplicates).not.toHaveBeenCalled();
  await userEvent.click(screen.getAllByRole("button", { name: "Find duplicates" })[0]);
  expect(mocked.findDuplicates).toHaveBeenCalledWith(1, 100 * 1024 ** 2, expect.any(Function));
});

it("shows how far it is, leaves the other views usable, and can be cancelled", async () => {
  let tell!: (progress: DuplicateProgress) => void;
  let refuse!: (error: unknown) => void;
  mocked.findDuplicates.mockImplementation((_scan, _size, onProgress) => {
    tell = onProgress;
    return new Promise<DuplicatesFound>((_, reject) => (refuse = reject));
  });
  await openDuplicates();
  await userEvent.click((await screen.findAllByRole("button", { name: "Find duplicates" }))[0]);
  act(() => tell({ files: 12, ofFiles: 40, bytes: GB, ofBytes: 4 * GB }));
  screen.getByText(/12 of 40 files, 1\.0 GB of 4\.0 GB read/);

  await userEvent.keyboard("{Control>}1{/Control}");
  await screen.findByText("here");
  await userEvent.keyboard("{Control>}9{/Control}");
  await userEvent.click(await screen.findByRole("button", { name: "Cancel the search" }));
  expect(mocked.cancelScan).toHaveBeenCalled();
  await act(async () => refuse({ kind: "cancelled" }));
  act(() => tell({ files: 13, ofFiles: 40, bytes: GB, ofBytes: 4 * GB })); // a late word changes nothing
  await screen.findByText(/Memoger reads the files/);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("tells a screen reader what the search came to, and keeps the keyboard in the list", async () => {
  let finish!: (found: DuplicatesFound) => void;
  mocked.findDuplicates.mockReturnValue(new Promise((resolve) => (finish = resolve)));
  await openDuplicates();
  await userEvent.click((await screen.findAllByRole("button", { name: "Find duplicates" }))[0]);
  screen.getByText("Searching for duplicates.");
  (await screen.findByRole("button", { name: "Cancel the search" })).focus();
  await act(async () => finish({ sets: 0, unread: 2, datesMayMove: 0 }));
  await screen.findByText(/^The search is done: 0 sets of files with the same contents\. 2 files could not be compared/);
  expect(document.activeElement).toBe(screen.getByRole("listbox"));
});

it("ticks nothing to begin with, and the last copy cannot be ticked", async () => {
  await find(copy(1, "a.mov"), copy(2, "b.mov"), copy(3, "c.mov"));
  for (const name of ["a.mov", "b.mov", "c.mov"]) expect(box(name).checked).toBe(false);
  expect(screen.queryByLabelText("Removal list")).toBeNull();

  await userEvent.click(box("a.mov"));
  expect(box("b.mov").disabled).toBe(false);
  await userEvent.click(box("c.mov"));
  screen.getByText("2 items on the removal list");
  expect(box("b.mov").disabled).toBe(true);
  within(box("b.mov").closest("label")!).getByText("The last copy stays.");

  await userEvent.click(box("a.mov"));
  expect(box("b.mov").disabled).toBe(false);
});

it("counts a copy that goes with a folder or is held already, and every name of a file", async () => {
  await find(copy(1, "a.mov", { gone: true }), copy(2, "b.mov", { nodes: [2, 5] }), copy(3, "c.mov", { inside: [77, 0] }));
  expect(box("a.mov").disabled).toBe(true); // held
  await userEvent.click(box("b.mov"));
  screen.getByText("2 items on the removal list"); // both its names
  expect(box("c.mov").disabled).toBe(true); // the last one in place
  await userEvent.click(box("b.mov"));

  // The folder the first two are in goes on the list: they go with it.
  await userEvent.keyboard("{Control>}1{/Control}");
  await screen.findByText("here");
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard(" {Control>}9{/Control}");
  await screen.findByRole("heading", { name: "3 files with the same contents" });
  expect(box("b.mov").checked).toBe(true);
  expect(box("b.mov").disabled).toBe(true);
  screen.getByText(/Goes with a folder on the removal list/);
  expect(box("c.mov").disabled).toBe(true);
});

it("says when space comes back and what waits, and forgets when asked", async () => {
  mocked.listHeld.mockResolvedValue({
    items: [{ at: { drive: "C", id: 1 }, item: { id: 1, name: "x", from: "C:\\x", isDir: false, removedMs: 0, size: GB, frees: GB, verdict: "safe", reason: "" } }],
    size: GB,
    frees: 3 * GB,
    settled: [],
    unusable: [], elevated: false,
  });
  await find(copy(1, "a.mov"), copy(2, "b.mov"));
  screen.getByText(/Space comes back only when you delete things in the holding area for good/);
  expect(screen.getByLabelText("Details").textContent).toContain("3.0 GB is waiting there now");
  copies = [];
  await userEvent.click(screen.getByRole("button", { name: "Forget these results" }));
  expect(mocked.forgetDuplicates).toHaveBeenCalledWith(1);
  await screen.findByText(/Memoger reads the files/);
});

// ---- the goal ----------------------------------------------------------------------------

const planned = (id: number, name: string) => ({ info: { ...info(id, name), verdict: "safe" as const }, path: `C:\\${name}` });
const plan: GoalPlan = {
  add: [planned(11, "target"), planned(12, "cache")],
  listed: 0,
  total: 2 * GB,
  short: 0,
  shared: null,
  review: [],
};

async function openGoal(answer: GoalPlan, amount = "2") {
  mocked.planGoal.mockResolvedValue(answer);
  render(<App />);
  await screen.findByText("here");
  await userEvent.click(screen.getByRole("menuitem", { name: "Remove" }));
  await userEvent.click(screen.getByRole("menuitem", { name: "Free up space…" }));
  const dialog = screen.getByRole("dialog", { name: "Free up space" });
  within(dialog).getByText(/Space comes back only when you delete things in the holding area for good/);
  await userEvent.type(within(dialog).getByRole("spinbutton"), `${amount}{Enter}`);
  return dialog;
}

it("plans a goal, changes nothing by itself, and hands the list to the review", async () => {
  const answer: RemovalReview = { safe: [], review: [], refused: [], frees: 2 * GB, holding: "C:\\Memoger Holding" };
  mocked.reviewRemoval.mockResolvedValue(answer);
  const dialog = await openGoal(plan);
  expect(mocked.planGoal).toHaveBeenCalledWith(1, [], 2 * GB);
  await within(dialog).findByText("target");
  within(dialog).getByText(/2 Safe items/);
  expect(screen.queryByLabelText("Removal list")).toBeNull();
  await userEvent.click(within(dialog).getByRole("button", { name: "Add 2 items and review" }));
  await screen.findByRole("dialog", { name: "Review the removal list" });
  await waitFor(() => expect(mocked.reviewRemoval).toHaveBeenCalledWith(1, [11, 12]));
  await screen.findByText("2.0 GB", { selector: "b" }); // the figure that was planned
  expect(mocked.removeItems).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
  screen.getByText("2 items on the removal list");
});

it("says how much is short, offers shared packages unticked, and never adds what needs a look", async () => {
  const dialog = await openGoal(
    { ...plan, short: 5 * GB, shared: { nodes: [21, 22], frees: GB }, review: [planned(31, "old-laptop")] },
    "7",
  );
  await within(dialog).findByText("5.0 GB short");
  within(dialog).getByText("old-laptop");
  const shared = within(dialog).getByRole<HTMLInputElement>("checkbox");
  expect(shared.checked).toBe(false);
  within(dialog).getByRole("button", { name: "Add 2 items and review" });
  await userEvent.click(shared);
  within(dialog).getByText("4.0 GB short"); // the shared ones count once they are ticked
  await userEvent.click(within(dialog).getByRole("button", { name: "Add 4 items and review" }));
  await waitFor(() => expect(mocked.reviewRemoval).toHaveBeenCalledWith(1, [11, 12, 21, 22]));
});

it("a new amount takes the old plan off the screen", async () => {
  const dialog = await openGoal(plan);
  await within(dialog).findByText("target");
  await userEvent.type(within(dialog).getByRole("spinbutton"), "0");
  expect(within(dialog).queryByText("target")).toBeNull();
  expect(within(dialog).getByRole<HTMLButtonElement>("button", { name: "Review the removal list" }).disabled).toBe(true);
});

it("as administrator there is no goal and no copy can be ticked", async () => {
  mocked.getSummary.mockResolvedValue({ ...summary, elevated: true });
  await find(copy(1, "a.mov"), copy(2, "b.mov"));
  expect(box("a.mov").disabled).toBe(true);
  await userEvent.click(screen.getByRole("menuitem", { name: "Remove" }));
  expect(screen.getByRole("menuitem", { name: "Free up space…" }).getAttribute("aria-disabled")).toBe("true");
});
