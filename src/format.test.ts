import { expect, it } from "vitest";
import { formatBytes, formatDate, formatTogether, share } from "./format";

it("formats sizes the way Windows does, 1024 to a unit", () => {
  expect(formatBytes(0)).toBe("0 B");
  expect(formatBytes(1023)).toBe("1023 B");
  expect(formatBytes(1536)).toBe("1.5 KB");
  expect(formatBytes(1_073_741_824)).toBe("1.0 GB");
  expect(formatBytes(2e12)).toBe("1.8 TB");
});

it("formats figures that must add up in one shared unit, never above GB", () => {
  expect(formatTogether([1000, 900, 100])).toEqual(["1000 B", "900 B", "100 B"]);
  const gb = 1024 ** 3;
  expect(formatTogether([1811.4 * gb, 1764.2 * gb, 47.2 * gb])).toEqual(["1,811.4 GB", "1,764.2 GB", "47.2 GB"]);
  expect(formatTogether([3 * 1024 ** 2, 512 * 1024])).toEqual(["3.0 MB", "0.5 MB"]);
});

it("formats a local date", () => {
  expect(formatDate(new Date(2026, 11, 23, 12).getTime())).toBe("23 Dec 2026");
  expect(formatDate(0)).toBe("");
});

it("formats a share of a whole", () => {
  expect(share(120, 1000)).toBe("12%");
  expect(share(5, 1000)).toBe("<1%");
  expect(share(0, 1000)).toBe("0%");
  expect(share(5, 0)).toBe("0%");
});
