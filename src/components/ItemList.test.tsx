import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "../api";
import App from "../App";
import type { Explanation, NodeInfo, ProjectRow, Query, Row, Summary } from "../types";

vi.mock("../api");
const mocked = vi.mocked(api);

function summary(part: Partial<Summary> = {}): Summary {
  return {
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
    ...part,
  };
}

function item(id: number, part: Partial<NodeInfo> = {}): Row {
  return {
    row: "item",
    id,
    parent: 0,
    name: `item-${id}`,
    kind: "file",
    diskSize: 100_000 - id,
    logicalSize: 100_000 - id,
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
    frees: 100_000 - id,
    reclaimable: 0,
    gone: false,
    ...part,
  };
}

const plain: Explanation = {
  verdict: "review",
  rule: "default",
  reason: "Nothing on this PC says what this is.",
  proof: [],
  comesBack: null,
  place: null,
  ownerEvidence: null,
  frees: 0,
  sharedWith: [],
  sharedPartial: false,
  linksIn: [],
  linksInTotal: 0,
  cannotRemove: null,
};

/** Every item asked about is this one. */
function detail(info: Partial<NodeInfo>, explanation: Partial<Explanation>) {
  mocked.getItem.mockImplementation(async (ref) => ({
    info: { ...(item(ref.node, info) as NodeInfo) },
    path: `C:\\item-${ref.node}`,
    categoryBytes: new Array(13).fill(0),
    explanation: { ...plain, ...explanation },
  }));
}

/** Answers every query with `total` rows made by `make`, paged as asked. */
function serve(total: number, make: (index: number, query: Query) => Row) {
  mocked.queryRows.mockImplementation(async (_scan, query) => ({
    total,
    rows: Array.from({ length: Math.max(0, Math.min(query.limit, total - query.offset)) }, (_, k) =>
      make(query.offset + k, query),
    ),
  }));
}

const folders = (i: number) => item(i + 1, { kind: "dir", name: ["alpha", "beta", "gamma"][i] });
const lastQuery = () => mocked.queryRows.mock.lastCall?.[1] as Query;
// The controls' drop-downs have options too; these are the list's own rows.
const rows = () => within(screen.getByRole("listbox")).getAllByRole("option");
const selectedName = () => within(screen.getByRole("listbox")).getByRole("option", { selected: true }).textContent;

/** An entry of the "Smart views" drop-down. The test environment cannot open one, so it stays hidden here. */
const smart = (name: string) =>
  within(document.getElementById("smart-views")!).getByText(name).closest("button")!;

beforeEach(() => {
  mocked.listDrives.mockResolvedValue([{ letter: "C", label: "Local Disk", total: 2000, free: 1000 }]);
  mocked.getSummary.mockResolvedValue(summary());
  mocked.getItem.mockImplementation(async (ref) => ({
    info: { ...(item(ref.node, { kind: "dir" }) as NodeInfo), name: `item-${ref.node}` },
    path: `C:\\item-${ref.node}`,
    categoryBytes: new Array(13).fill(0),
    explanation: plain,
  }));
  mocked.openInExplorer.mockResolvedValue(undefined);
  mocked.reviewRemoval.mockResolvedValue({ safe: [], review: [], refused: [], frees: 0, holding: "C:\\Memoger Holding" });
  mocked.startScan.mockReturnValue(new Promise(() => {}));
  mocked.listHeld.mockResolvedValue({ items: [], size: 0, frees: 0, settled: [], unusable: [], elevated: false });
  mocked.isWindowMaximized.mockResolvedValue(false);
});

/** Opens one of the top menus and returns it. */
async function openMenu(name: string) {
  const top = screen.getByRole("menuitem", { name });
  await userEvent.hover(top); // with another menu open, the pointer alone moves it along
  if (top.getAttribute("aria-expanded") !== "true") await userEvent.click(top);
  return screen.getByRole("menu", { name });
}
const checked = (menu: HTMLElement, name: string) =>
  within(menu).getByRole("menuitemradio", { name }).getAttribute("aria-checked");

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("renders only the rows in view", async () => {
  serve(10_000, (i) => item(i + 1));
  render(<App />);
  await screen.findByText("item-1");
  expect(rows().length).toBeGreaterThan(10);
  expect(rows().length).toBeLessThan(100);
  expect(screen.queryByText("item-5000")).toBeNull();
});

it("requests the next page when scrolled near the end", async () => {
  serve(10_000, (i) => item(i + 1));
  render(<App />);
  await screen.findByText("item-1");
  expect(lastQuery()).toMatchObject({ offset: 0, limit: 200 });
  fireEvent.scroll(screen.getByRole("listbox"), { target: { scrollTop: 190 * 36 } });
  await waitFor(() => expect(lastQuery()).toMatchObject({ offset: 200, limit: 200 }));
  await screen.findByText("item-205");
});

it("moves with the keyboard", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard("{ArrowDown}{ArrowDown}");
  expect(selectedName()).toContain("gamma");

  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 3 }));
  await userEvent.keyboard("{Backspace}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 0 }));
  await waitFor(() => expect(selectedName()).toContain("gamma")); // back on the folder it came from

  await userEvent.keyboard("{Home}");
  expect(selectedName()).toContain("alpha");
  await userEvent.keyboard("{End}");
  expect(selectedName()).toContain("gamma");
  await userEvent.keyboard("{ArrowUp}{ArrowRight}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 2 }));
  await userEvent.keyboard("{ArrowLeft}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 0 }));
});

it("changes sort and direction", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  await userEvent.selectOptions(screen.getByLabelText("Sort by"), "Date created");
  await userEvent.click(screen.getByRole("button", { name: "Descending" }));
  await waitFor(() => expect(lastQuery()).toMatchObject({ sort: "created", descending: false }));
  screen.getByRole("button", { name: "Ascending" });
});

it("opening a group applies its key as a filter", async () => {
  serve(1, (_i, query) =>
    query.scope.kind === "groups"
      ? { row: "group", key: "mp4", label: ".mp4", diskSize: 800, count: 2 }
      : item(1, { name: "holiday.mp4" }),
  );
  render(<App />);
  await screen.findByText("holiday.mp4");
  await userEvent.click(screen.getByRole("button", { name: "Grouped" }));
  await userEvent.selectOptions(screen.getByLabelText("Group by"), "File type");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "groups", by: "fileType" }));
  await userEvent.dblClick(await screen.findByText(".mp4"));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "files" }));
  expect(lastQuery().filter.fileType).toBe("mp4");

  // going back up returns to the groups and drops the filter
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard("{Backspace}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "groups", by: "fileType" }));
  expect(lastQuery().filter.fileType ?? null).toBeNull();
});

it("a filter that folders cannot answer switches to all files", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  await userEvent.selectOptions(screen.getByLabelText("Minimum size"), "1 GB or more");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "files" }));
  expect(lastQuery().filter.minSize).toBe(1024 ** 3);
  expect(screen.getByRole("button", { name: "All files" }).getAttribute("aria-pressed")).toBe("true");

  await userEvent.click(smart("Biggest files"));
  await waitFor(() => expect(lastQuery()).toMatchObject({ scope: { kind: "files" }, sort: "size", descending: true }));
});

it("hides Last opened when Windows does not record it", async () => {
  serve(3, folders);
  mocked.getSummary.mockResolvedValue(summary({ lastAccessRecorded: false }));
  const first = render(<App />);
  await screen.findByText("alpha");
  expect(screen.queryAllByText("Last opened (approximate)")).toHaveLength(0);
  expect(within(screen.getByLabelText("Sort by")).queryByText("Last opened")).toBeNull();
  first.unmount();

  mocked.getSummary.mockResolvedValue(summary({ lastAccessRecorded: true }));
  render(<App />);
  await screen.findByText("alpha");
  expect(screen.queryAllByText("Last opened (approximate)").length).toBeGreaterThan(0);
  within(screen.getByLabelText("Sort by")).getByText("Last opened");
});

it("opens the selected item in File Explorer", async () => {
  serve(3, folders);
  render(<App />);
  await userEvent.click(await screen.findByText("beta"));
  await screen.findByText("C:\\item-2");
  await userEvent.click(screen.getByRole("button", { name: "Open in File Explorer" }));
  expect(mocked.openInExplorer).toHaveBeenCalledWith({ scan: 1, node: 2 });
});

it("scans only the selected folder", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("C:\\item-1"); // the first row is selected to begin with
  await userEvent.click(screen.getByRole("button", { name: "Scan only this folder" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "folder", item: { scan: 1, node: 1 } }, expect.any(Function));
});

it("clears the selection and reloads on a stale scan error", async () => {
  mocked.queryRows.mockRejectedValueOnce({ kind: "staleScan" });
  mocked.queryRows.mockResolvedValue({ total: 0, rows: [] });
  render(<App />);
  await waitFor(() => expect(mocked.getSummary).toHaveBeenCalledTimes(2));
  expect((await screen.findByRole("alert")).textContent).toMatch(/earlier scan/i);
  expect(screen.queryByRole("button", { name: "Open in File Explorer" })).toBeNull();
});

it("returns to the top with its rows loaded when the query changes", async () => {
  serve(10_000, (i) => item(i + 1));
  render(<App />);
  await screen.findByText("item-1");
  const list = screen.getByRole("listbox");
  fireEvent.scroll(list, { target: { scrollTop: 1000 * 36 } });
  await screen.findByText("item-1001");
  await userEvent.selectOptions(screen.getByLabelText("Sort by"), "Name");
  await waitFor(() => expect(lastQuery().sort).toBe("name"));
  await waitFor(() => expect(list.scrollTop).toBe(0));
  await within(list).findByText("item-1");
  expect(within(list).queryByText("Loading…")).toBeNull();
});

it("acts on the item the panel shows, not on one still loading", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("C:\\item-1");
  mocked.getItem.mockReturnValue(new Promise(() => {})); // the next detail never arrives
  await userEvent.click(screen.getByText("beta"));
  screen.getByText("C:\\item-1"); // still showing the first folder
  await userEvent.click(screen.getByRole("button", { name: "Open in File Explorer" }));
  expect(mocked.openInExplorer).toHaveBeenCalledWith({ scan: 1, node: 1 });
  await userEvent.click(screen.getByRole("button", { name: "Scan only this folder" }));
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "folder", item: { scan: 1, node: 1 } }, expect.any(Function));
});

it("removing the filter a group set goes back to the groups", async () => {
  serve(1, (_i, query) =>
    query.scope.kind === "groups"
      ? { row: "group", key: "app", label: "app", diskSize: 800, count: 2 }
      : item(1, { name: "main.rs" }),
  );
  render(<App />);
  await screen.findByText("main.rs");
  await userEvent.click(screen.getByRole("button", { name: "Grouped" }));
  await userEvent.selectOptions(screen.getByLabelText("Group by"), "Owner");
  await userEvent.dblClick(await screen.findByText("app"));
  await waitFor(() => expect(lastQuery().filter.owner).toBe("app"));
  await userEvent.click(screen.getByRole("button", { name: /Belongs to app/ }));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "groups", by: "owner" }));
  expect(lastQuery().filter.owner ?? null).toBeNull();
  const trail = screen.getByRole("navigation", { name: "Where you are" });
  expect(within(trail).getByText("By owner").getAttribute("aria-current")).toBe("location");
  expect(within(trail).queryByText("app")).toBeNull();
});

it("says when a folder could not be read", async () => {
  const locked = item(1, { kind: "dir", name: "locked", diskSize: 0, itemCount: 0, unreadable: true });
  serve(1, () => locked);
  mocked.getItem.mockResolvedValue({ info: locked as NodeInfo, path: "C:\\locked", categoryBytes: new Array(13).fill(0), explanation: plain });
  render(<App />);
  await screen.findByText("C:\\locked");
  within(screen.getByRole("listbox")).getByText(/could not be read/i);
  screen.getByText(/Windows refused access to this folder/);
  expect(screen.queryByText(/in 0 files/)).toBeNull();
});

it("a folder scan says it stands alone and lists the folders that refused access", async () => {
  mocked.getSummary.mockResolvedValue(
    summary({ root: "C:\\Users", wholeDrive: false, reconciliation: null, unreadable: ["C:\\Users\\other"] }),
  );
  serve(3, folders);
  render(<App />);
  await screen.findByText(/Scanned on its own/);
  await userEvent.click(screen.getByRole("button", { name: /1 folder could not be read/ }));
  screen.getByText("C:\\Users\\other");
});

it("does not say nothing claims a folder that simply has no single owner", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("C:\\item-1"); // a folder with no owner of its own
  screen.getByText(/No single owner/);
  expect(screen.queryByText(/Nothing on this PC claims it/)).toBeNull();
});

it("switches the view from the View menu, which marks the one on screen", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  let view = await openMenu("View");
  expect(checked(view, "Folders")).toBe("true");
  await userEvent.click(within(view).getByRole("menuitemradio", { name: "All files" }));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "files" }));
  expect(screen.getByRole("button", { name: "All files" }).getAttribute("aria-pressed")).toBe("true");
  view = await openMenu("View");
  expect(checked(view, "All files")).toBe("true");
  expect(checked(view, "Folders")).toBe("false");
});

it("switches the view with Ctrl and a number", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  await userEvent.keyboard("{Control>}4{/Control}");
  await waitFor(() => expect(lastQuery()).toMatchObject({ scope: { kind: "files" }, sort: "size", descending: true }));
  expect(smart("Biggest files").getAttribute("aria-pressed")).toBe("true");
  await userEvent.keyboard("{Control>}1{/Control}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 0 }));
});

it("goes up one level from the View menu or with Alt and Up, when there is a level above", async () => {
  serve(3, folders);
  render(<App />);
  let view = await openMenu("View");
  await screen.findByText("alpha");
  expect(within(view).getByRole("menuitem", { name: "Up one level" }).getAttribute("aria-disabled")).toBe("true");
  await userEvent.keyboard("{Escape}{Escape}");

  await userEvent.dblClick(screen.getByText("beta"));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 2 }));
  view = await openMenu("View");
  await userEvent.click(within(view).getByRole("menuitem", { name: "Up one level" }));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 0 }));

  await userEvent.dblClick(screen.getByText("gamma"));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 3 }));
  await userEvent.keyboard("{Alt>}{ArrowUp}{/Alt}");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 0 }));
});

it("sorts from the Sort menu, which marks what the list is sorted by", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  let sort = await openMenu("Sort");
  expect(checked(sort, "Size")).toBe("true");
  expect(checked(sort, "Descending")).toBe("true");
  await userEvent.click(within(sort).getByRole("menuitemradio", { name: "Name" }));
  await waitFor(() => expect(lastQuery()).toMatchObject({ sort: "name", descending: true }));
  sort = await openMenu("Sort");
  await userEvent.click(within(sort).getByRole("menuitemradio", { name: "Ascending" }));
  await waitFor(() => expect(lastQuery()).toMatchObject({ sort: "name", descending: false }));
  sort = await openMenu("Sort");
  expect(checked(sort, "Name")).toBe("true");
  expect(checked(sort, "Ascending")).toBe("true");
  expect(checked(sort, "Size")).toBe("false");
});

it("leaves Last opened out of the Sort menu when Windows does not record it", async () => {
  mocked.getSummary.mockResolvedValue(summary({ lastAccessRecorded: false }));
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  const sort = await openMenu("Sort");
  within(sort).getByRole("menuitemradio", { name: "Date created" });
  expect(within(sort).queryByRole("menuitemradio", { name: "Last opened" })).toBeNull();
});

it("opens the selected row in File Explorer from the File menu or with Ctrl and E", async () => {
  serve(3, folders);
  render(<App />);
  await userEvent.click(await screen.findByText("beta"));
  await userEvent.click(within(await openMenu("File")).getByRole("menuitem", { name: "Open in File Explorer" }));
  expect(mocked.openInExplorer).toHaveBeenLastCalledWith({ scan: 1, node: 2 });
  await userEvent.click(screen.getByText("gamma"));
  await userEvent.keyboard("{Control>}e{/Control}");
  expect(mocked.openInExplorer).toHaveBeenLastCalledWith({ scan: 1, node: 3 });
});

it("scans only the selected folder from the File menu, and not a file", async () => {
  serve(2, (i) => (i === 0 ? item(1, { kind: "dir", name: "alpha" }) : item(2, { name: "notes.txt" })));
  render(<App />);
  await userEvent.click(await screen.findByText("notes.txt"));
  let file = await openMenu("File");
  const entry = () => within(file).getByRole("menuitem", { name: "Scan only the selected folder" });
  expect(entry().getAttribute("aria-disabled")).toBe("true");
  await userEvent.keyboard("{Escape}{Escape}");

  await userEvent.click(screen.getByText("alpha"));
  file = await openMenu("File");
  await userEvent.click(entry());
  expect(mocked.startScan).toHaveBeenCalledWith({ kind: "folder", item: { scan: 1, node: 1 } }, expect.any(Function));
});

// ---- verdicts ------------------------------------------------------------------------

const panel = () => screen.getByRole("complementary", { name: "Details" });
const addButton = () => screen.findByRole("button", { name: "Add to removal list" });

it("shows each row's verdict as a word, not only a colour", async () => {
  serve(3, (i) => item(i + 1, { verdict: (["safe", "review", "keep"] as const)[i] }));
  render(<App />);
  await screen.findByText("item-1");
  ["Safe", "Review", "Keep"].forEach((word, i) => within(rows()[i]).getByText(word));
});

it("offers Safe to remove, largest saving first", async () => {
  serve(2, (i) => item(i + 1, { verdict: "safe", diskSize: 5000, reclaimable: 700 }));
  render(<App />);
  await screen.findByText("item-1");
  await userEvent.click(smart("Safe to remove"));
  await waitFor(() =>
    expect(lastQuery()).toMatchObject({ scope: { kind: "roots", verdict: "safe" }, sort: "reclaimable", descending: true }),
  );
  screen.getByText("Frees");
  await waitFor(() => within(rows()[0]).getByText("700 B")); // what it frees leads the row, not its size
  // A filter this view does not know leaves it for the files that are safe.
  await userEvent.selectOptions(screen.getByLabelText("Minimum size"), "100 MB or more");
  await waitFor(() => expect(lastQuery()).toMatchObject({ scope: { kind: "files" }, filter: { verdict: "safe" } }));
});

it("filters by verdict", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  await userEvent.selectOptions(screen.getByLabelText("Verdict"), "Review");
  await waitFor(() => expect(lastQuery()).toMatchObject({ scope: { kind: "files" }, filter: { verdict: "review" } }));
});

it("groups by verdict and opens a group as a filter", async () => {
  serve(1, (i, query) =>
    query.scope.kind === "groups" ? { row: "group", key: "safe", label: "safe", diskSize: 10, count: 1 } : item(i + 1),
  );
  render(<App />);
  await screen.findByText("item-1");
  await userEvent.click(screen.getByRole("button", { name: "Grouped" }));
  await userEvent.selectOptions(screen.getByLabelText("Group by"), "Verdict");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "groups", by: "verdict" }));
  await waitFor(() => expect(selectedName()).toContain("Safe"));
  await userEvent.dblClick(rows()[0]);
  await waitFor(() => expect(lastQuery()).toMatchObject({ scope: { kind: "files" }, filter: { verdict: "safe" } }));
});

it("sorts by what is safe to free", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  await userEvent.selectOptions(screen.getByLabelText("Sort by"), "Safe to free");
  await waitFor(() => expect(lastQuery().sort).toBe("reclaimable"));
});

it("explains the verdict with the reason, the proof and the way back", async () => {
  serve(1, folders);
  detail({ kind: "dir", verdict: "safe" }, {
    verdict: "safe",
    reason: "Installed packages of a project.",
    proof: ["package.json is beside it, in C:\\code\\app."],
    comesBack: "`pnpm install` in C:\\code\\app brings it back.",
  });
  render(<App />);
  await screen.findByText("Installed packages of a project.");
  screen.getByText("package.json is beside it, in C:\\code\\app.");
  expect(screen.getByText("pnpm install").tagName).toBe("CODE");
  screen.getByText(/brings it back/);
});

it("says what a Safe verdict did not check, and only there", async () => {
  serve(1, folders);
  detail({ kind: "dir", verdict: "safe" }, { verdict: "safe" });
  const { unmount } = render(<App />);
  await screen.findByText(/^Not checked: links on other drives/);
  unmount();
  detail({ kind: "dir", verdict: "review" }, { verdict: "review", reason: "Your own files." });
  render(<App />);
  await screen.findByText("Your own files.");
  expect(screen.queryByText(/^Not checked/)).toBeNull();
});

it("says where the owner comes from", async () => {
  serve(1, folders);
  detail({ owner: { name: "app", kind: "project", confirmed: true } }, { ownerEvidence: "C:\\code\\app holds package.json." });
  render(<App />);
  await screen.findByText("C:\\code\\app holds package.json.");
});

it("a Keep item cannot be added and offers the right place", async () => {
  serve(1, (i) => item(i + 1, { verdict: "keep" }));
  mocked.openPlace.mockResolvedValue(undefined);
  detail({ verdict: "keep" }, { verdict: "keep", reason: "Quest is installed here.", place: "installedApps", cannotRemove: "Uninstall it instead." });
  render(<App />);
  expect(((await addButton()) as HTMLButtonElement).disabled).toBe(true);
  screen.getByText("Uninstall it instead.");
  await userEvent.click(screen.getByRole("button", { name: "Open Installed apps" }));
  expect(mocked.openPlace).toHaveBeenCalledWith("installedApps");
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard(" ");
  expect(within(rows()[0]).queryByRole("img", { name: "On the removal list" })).toBeNull();
});

it("says what removing it alone frees when its files are shared", async () => {
  serve(1, folders);
  detail({ frees: 0, diskSize: 100 }, { frees: 0, sharedWith: [{ label: "pnpm store", bytes: 100 }] });
  render(<App />);
  const line = (await screen.findByText(/pnpm store/)).closest("dd") as HTMLElement;
  expect(line.textContent).toContain("0 B of 100 B");
});

it("lists the links that point at the item", async () => {
  serve(1, folders);
  detail({}, { linksIn: ["C:\\other\\j points to C:\\code\\app."], linksInTotal: 7 });
  render(<App />);
  await screen.findByText("C:\\other\\j points to C:\\code\\app.");
  screen.getByText("and 6 more");
});

it("adds and takes off the removal list from the panel and with Space", async () => {
  serve(2, (i) => item(i + 1));
  render(<App />);
  await userEvent.click(await addButton());
  const tick = () => within(rows()[0]).queryByRole("img", { name: "On the removal list" });
  expect(tick()).not.toBeNull();
  await userEvent.click(await within(panel()).findByRole("button", { name: "Take off removal list" }));
  expect(tick()).toBeNull();
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard(" ");
  expect(tick()).not.toBeNull();
  await userEvent.keyboard(" ");
  expect(tick()).toBeNull();
});

it("turns removal off when Memoger runs as administrator", async () => {
  serve(1, folders);
  mocked.getSummary.mockResolvedValue(summary({ elevated: true }));
  render(<App />);
  expect(((await addButton()) as HTMLButtonElement).disabled).toBe(true);
  screen.getByText("Removal is off while Memoger runs as administrator.");
});

it("keeps the holding area out of the category tiles", async () => {
  serve(1, folders);
  render(<App />);
  const tiles = await screen.findByRole("group", { name: "Categories" });
  expect(within(tiles).getAllByRole("button")).toHaveLength(12);
  expect(within(tiles).queryByRole("button", { name: /Holding area/ })).toBeNull();
});

it("offers its two entries in the menu", async () => {
  serve(2, (i) => item(i + 1));
  render(<App />);
  await addButton();
  await userEvent.click(within(await openMenu("View")).getByRole("menuitemradio", { name: "Safe to remove" }));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "roots", verdict: "safe" }));
  await waitFor(() => within(rows()[0]).getByText("item-1"));
  await userEvent.click(within(await openMenu("Remove")).getByRole("menuitem", { name: "Add to removal list" }));
  expect(within(rows()[0]).queryByRole("img", { name: "On the removal list" })).not.toBeNull();
  within(await openMenu("Remove")).getByRole("menuitem", { name: "Take off removal list" });

  cleanup();
  serve(0, folders); // nothing to select
  render(<App />);
  await screen.findByText(/Nothing here matches/);
  const add = within(await openMenu("Remove")).getByRole("menuitem", { name: "Add to removal list" });
  expect(add.getAttribute("aria-disabled")).toBe("true");
});

// ---- smart views -----------------------------------------------------------------------

const project = (part: Partial<ProjectRow> = {}): Row => ({
  row: "project",
  id: 7,
  name: "shop",
  path: "C:\\code\\shop",
  folders: [8, 9],
  size: 3000,
  frees: 2000,
  lastWorkedMs: null,
  ...part,
});

it("every smart view asks its own question, from the drop-down and from the menu", async () => {
  mocked.getSummary.mockResolvedValue(summary({ earlier: [2000, 1000] }));
  serve(0, folders);
  render(<App />);
  await screen.findByText(/Nothing here matches/);
  const GB = 1024 ** 3;
  const asked = [
    ["Biggest files", { kind: "files" }],
    ["Safe to remove", { kind: "roots", verdict: "safe" }],
    ["What grew", { kind: "grew", since: 2000 }],
    ["Large and untouched", { kind: "untouched", minSize: GB, days: 365 }],
    ["Project leftovers", { kind: "projects", idleDays: null }],
  ] as const;
  for (const [name, scope] of asked) {
    await userEvent.click(smart(name));
    await waitFor(() => expect(lastQuery().scope).toEqual(scope));
    expect(smart(name).getAttribute("aria-pressed")).toBe("true");
  }
  await userEvent.keyboard("{Control>}1{/Control}");
  for (const [i, [name, scope]] of asked.entries()) {
    await userEvent.click(within(await openMenu("View")).getByRole("menuitemradio", { name }));
    await waitFor(() => expect(lastQuery().scope).toEqual(scope));
    await userEvent.keyboard("{Control>}1{/Control}");
    await waitFor(() => expect(lastQuery().scope.kind).toBe("children"));
    await userEvent.keyboard(`{Control>}${i + 4}{/Control}`);
    await waitFor(() => expect(lastQuery().scope).toEqual(scope));
  }
});

it("What grew says why it is empty when there is only one saved scan, and asks nothing", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  mocked.queryRows.mockClear();
  await userEvent.click(smart("What grew"));
  await screen.findByText(/no earlier scan of this drive to compare with yet/);
  expect(mocked.queryRows).not.toHaveBeenCalled();
});

it("What grew compares with the scan that is picked, in its own order", async () => {
  mocked.getSummary.mockResolvedValue(summary({ earlier: [2_000_000, 1_000_000], notSaved: "The drive is full." }));
  serve(1, (_i, query) =>
    query.scope.kind === "grew"
      ? { ...(item(4, { kind: "dir", name: "renders", diskSize: 5000 }) as NodeInfo), row: "grown", path: "C:\\renders", then: null, gain: 3072 }
      : item(5),
  );
  render(<App />);
  await screen.findByText("item-5");
  await userEvent.click(smart("What grew"));
  await screen.findByText("+3.0 KB");
  screen.getByText("<10 MB");
  screen.getByText(/could not be saved.*The drive is full/);
  expect(screen.queryByLabelText("Sort by")).toBeNull();
  within(await openMenu("Sort")).getByRole("menuitemradio", { name: "Name" });
  expect(within(screen.getByRole("menu")).getByRole("menuitemradio", { name: "Name" }).getAttribute("aria-disabled")).toBe("true");
  await userEvent.selectOptions(screen.getByLabelText("Since"), "1000000");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "grew", since: 1_000_000 }));
  // A row opens like any folder.
  await userEvent.dblClick(await screen.findByText("renders"));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "children", parent: 4 }));
});

it("Large and untouched takes another size and age", async () => {
  serve(3, folders);
  render(<App />);
  await screen.findByText("alpha");
  await userEvent.click(smart("Large and untouched"));
  await userEvent.selectOptions(await screen.findByLabelText("At least"), "100 MB");
  await userEvent.selectOptions(screen.getByLabelText("Nothing new for"), "3 years");
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "untouched", minSize: 100 * 1024 ** 2, days: 1095 }));
});

it("a project's leftovers go on the removal list together, and the project opens to its folders", async () => {
  serve(1, (_i, query) => (query.scope.kind === "projects" ? project() : item(8, { kind: "dir", name: "node_modules" })));
  render(<App />);
  await screen.findByText("node_modules");
  await userEvent.click(smart("Project leftovers"));
  await userEvent.click(await screen.findByRole("button", { name: "Add 2 folders to removal list" }));
  screen.getByText("2 items on the removal list");
  await userEvent.click(screen.getByRole("button", { name: "Take off removal list" }));
  expect(screen.queryByText("2 items on the removal list")).toBeNull();
  act(() => screen.getByRole("listbox").focus());
  await userEvent.keyboard(" ");
  screen.getByText("2 items on the removal list");

  await userEvent.click(screen.getByRole("button", { name: "Untouched for six months" }));
  await waitFor(() => expect(lastQuery().scope).toMatchObject({ kind: "projects", idleDays: 182 }));
  await userEvent.dblClick(await screen.findByText("shop", { selector: ".name" }));
  await waitFor(() => expect(lastQuery().scope).toEqual({ kind: "projectFolders", project: 7 }));
});
