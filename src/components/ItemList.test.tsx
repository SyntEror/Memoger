import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "../api";
import App from "../App";
import type { NodeInfo, Query, Row, Summary } from "../types";

vi.mock("../api");
const mocked = vi.mocked(api);

function summary(part: Partial<Summary> = {}): Summary {
  return {
    scan: 1,
    root: "C:\\",
    rootNode: 0,
    wholeDrive: true,
    totals: { files: 5, dirs: 2, diskBytes: 900, categoryBytes: new Array(12).fill(0), topLevel: [] },
    reconciliation: { used: 1000, scanned: 900, unaccounted: 100, unreadable: [] },
    unreadable: [],
    driveTotal: 2000,
    driveFree: 1000,
    lastAccessRecorded: true,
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
    ...part,
  };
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

beforeEach(() => {
  mocked.listDrives.mockResolvedValue([{ letter: "C", label: "Local Disk", total: 2000, free: 1000 }]);
  mocked.getSummary.mockResolvedValue(summary());
  mocked.getItem.mockImplementation(async (ref) => ({
    info: { ...(item(ref.node, { kind: "dir" }) as NodeInfo), name: `item-${ref.node}` },
    path: `C:\\item-${ref.node}`,
    categoryBytes: new Array(12).fill(0),
  }));
  mocked.openInExplorer.mockResolvedValue(undefined);
  mocked.startScan.mockReturnValue(new Promise(() => {}));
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

  await userEvent.click(screen.getByRole("button", { name: "Biggest files" }));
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
  mocked.getItem.mockResolvedValue({ info: locked as NodeInfo, path: "C:\\locked", categoryBytes: new Array(12).fill(0) });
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
  await userEvent.keyboard("{Control>}3{/Control}");
  await waitFor(() => expect(lastQuery()).toMatchObject({ scope: { kind: "files" }, sort: "size", descending: true }));
  expect(screen.getByRole("button", { name: "Biggest files" }).getAttribute("aria-pressed")).toBe("true");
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
