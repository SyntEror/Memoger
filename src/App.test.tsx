import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as api from "./api";
import App from "./App";
import type { Drive, ScanProgress, Summary, Totals } from "./types";

vi.mock("./api");
const mocked = vi.mocked(api);

const driveC: Drive = { letter: "C", label: "Local Disk", total: 2000, free: 1000 };

function totals(part: Partial<Totals> = {}): Totals {
  return { files: 0, dirs: 0, diskBytes: 0, categoryBytes: new Array(12).fill(0), topLevel: [], ...part };
}

/** A finished scan of C: — 900 bytes found, 800 of them videos, 100 unaccounted. */
function summary(part: Partial<Summary> = {}): Summary {
  const categoryBytes = new Array(12).fill(0);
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
    lastAccessRecorded: true,
    ...part,
  };
}

beforeEach(() => {
  mocked.listDrives.mockResolvedValue([driveC]);
  mocked.getSummary.mockRejectedValue({ kind: "noScan" });
  mocked.queryRows.mockResolvedValue({ total: 0, rows: [] });
  mocked.cancelScan.mockResolvedValue(undefined);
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
  expect(alert.textContent).toMatch(/already running/i);
  expect(screen.queryByRole("dialog")).toBeNull();
  screen.getByRole("button", { name: "Scan C:" }); // the screen is usable again
});
