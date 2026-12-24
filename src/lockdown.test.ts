import { expect, it } from "vitest";

it("uses no native alert, confirm or prompt", () => {
  const files = import.meta.glob(["./**/*.ts", "./**/*.tsx", "!./**/*.test.*"], { query: "?raw", import: "default", eager: true });
  expect(Object.keys(files).length).toBeGreaterThan(10); // the pattern still finds the app
  const natives = Object.entries(files).filter(([, text]) => /\b(alert|confirm|prompt)\s*\(/.test(text as string));
  expect(natives.map(([name]) => name)).toEqual([]);
});
