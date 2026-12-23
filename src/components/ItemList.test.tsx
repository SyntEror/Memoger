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
});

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
