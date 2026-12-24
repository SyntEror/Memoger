import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { MenuBar, type MenuDef } from "./MenuBar";

afterEach(cleanup);

/** A bar of three menus beside a search box, which is where the focus starts. */
function setup() {
  const picked = vi.fn();
  const menus = (): MenuDef[] => [
    {
      label: "File",
      entries: [
        { label: "Scan C:", onSelect: () => picked("scan") },
        { label: "Cancel scan", shortcut: "Ctrl+K", disabled: true, onSelect: () => picked("cancel") },
        { separator: true },
        { label: "Exit", shortcut: "Alt+F4", onSelect: () => picked("exit") },
      ],
    },
    {
      label: "View",
      entries: [
        { heading: "Show" },
        { label: "Folders", shortcut: "Ctrl+1", checked: true, onSelect: () => picked("folders") },
        { label: "All files", shortcut: "Ctrl+2", checked: false, onSelect: () => picked("files") },
        { label: "Up one level", shortcut: "Alt+Up", onSelect: () => picked("up") },
      ],
    },
    { label: "Help", entries: [{ label: "About", onSelect: () => picked("about") }] },
  ];
  render(
    <>
      <input aria-label="Search" />
      <MenuBar menus={menus} />
    </>,
  );
  const search = screen.getByLabelText("Search");
  act(() => search.focus());
  return { picked, search };
}

const top = (name: string) => screen.getByRole("menuitem", { name });
const focused = () => document.activeElement?.textContent;

it("is a menu bar whose menus stay shut until one is asked for", () => {
  setup();
  screen.getByRole("menubar");
  for (const name of ["File", "View", "Help"]) {
    expect(top(name).getAttribute("aria-haspopup")).toBe("menu");
    expect(top(name).getAttribute("aria-expanded")).toBe("false");
  }
  expect(screen.queryByRole("menu")).toBeNull();
});

it("opens a menu on click and runs the entry that is clicked", async () => {
  const { picked } = setup();
  await userEvent.click(top("File"));
  screen.getByRole("menu", { name: "File" });
  expect(top("File").getAttribute("aria-expanded")).toBe("true");
  await userEvent.click(screen.getByRole("menuitem", { name: "Scan C:" }));
  expect(picked).toHaveBeenCalledWith("scan");
  expect(screen.queryByRole("menu")).toBeNull();
});

it("shuts the open menu when its name is clicked again", async () => {
  setup();
  await userEvent.click(top("File"));
  await userEvent.click(top("File"));
  expect(screen.queryByRole("menu")).toBeNull();
});

it("marks the chosen entry of a set and tells assistive tools the shortcut", async () => {
  setup();
  await userEvent.click(top("View"));
  const folders = screen.getByRole("menuitemradio", { name: "Folders" });
  expect(folders.getAttribute("aria-checked")).toBe("true");
  expect(folders.getAttribute("aria-keyshortcuts")).toBe("Control+1");
  expect(screen.getByRole("menuitemradio", { name: "All files" }).getAttribute("aria-checked")).toBe("false");
  expect(screen.getByRole("menuitem", { name: "Up one level" }).getAttribute("aria-keyshortcuts")).toBe("Alt+ArrowUp");
});

it("does nothing for an entry that cannot be used right now", async () => {
  const { picked } = setup();
  await userEvent.click(top("File"));
  const cancel = screen.getByRole("menuitem", { name: "Cancel scan" });
  expect(cancel.getAttribute("aria-disabled")).toBe("true");
  await userEvent.click(cancel);
  await userEvent.keyboard("{Control>}k{/Control}");
  expect(picked).not.toHaveBeenCalled();
  screen.getByRole("menu", { name: "File" }); // still open: nothing happened
});

it("is reached with F10, walked with the arrow keys, and gives the focus back", async () => {
  const { picked, search } = setup();
  await userEvent.keyboard("{F10}");
  expect(document.activeElement).toBe(top("File"));
  await userEvent.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(top("View"));
  await userEvent.keyboard("{ArrowDown}");
  screen.getByRole("menu", { name: "View" });
  expect(focused()).toContain("Folders"); // the heading is not an entry
  await userEvent.keyboard("{ArrowDown}");
  expect(focused()).toContain("All files");
  await userEvent.keyboard("{ArrowDown}{ArrowDown}");
  expect(focused()).toContain("Folders"); // round to the top again
  await userEvent.keyboard("{ArrowUp}");
  expect(focused()).toContain("Up one level");
  await userEvent.keyboard("{Enter}");
  expect(picked).toHaveBeenCalledWith("up");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement).toBe(search);
});

it("is reached with Alt alone, and Alt again leaves it", async () => {
  const { search } = setup();
  await userEvent.keyboard("{Alt}");
  expect(document.activeElement).toBe(top("File"));
  await userEvent.keyboard("{Alt}");
  expect(document.activeElement).toBe(search);
});

it("opens a menu with Alt and its first letter", async () => {
  setup();
  await userEvent.keyboard("{Alt>}v{/Alt}");
  screen.getByRole("menu", { name: "View" });
  expect(focused()).toContain("Folders");
});

it("shuts the menu on Escape first, then leaves the bar", async () => {
  const { search } = setup();
  await userEvent.keyboard("{F10}{ArrowDown}");
  expect(focused()).toContain("Scan C:");
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement).toBe(top("File"));
  await userEvent.keyboard("{Escape}");
  expect(document.activeElement).toBe(search);
});

it("moves to the menu beside it with Left and Right", async () => {
  setup();
  await userEvent.keyboard("{F10}{ArrowDown}{ArrowRight}");
  screen.getByRole("menu", { name: "View" });
  expect(focused()).toContain("Folders");
  await userEvent.keyboard("{ArrowLeft}{ArrowLeft}");
  screen.getByRole("menu", { name: "Help" }); // round the end of the bar
  expect(screen.getAllByRole("menu")).toHaveLength(1);
});

it("moves the open menu along as the pointer crosses the bar", async () => {
  setup();
  await userEvent.hover(top("View"));
  expect(screen.queryByRole("menu")).toBeNull(); // hovering alone opens nothing
  await userEvent.click(top("File"));
  await userEvent.hover(top("View"));
  screen.getByRole("menu", { name: "View" });
  expect(screen.getAllByRole("menu")).toHaveLength(1);
});

it("shuts when something else is clicked", async () => {
  const { search } = setup();
  await userEvent.click(top("File"));
  await userEvent.click(search);
  expect(screen.queryByRole("menu")).toBeNull();
});

it("runs an entry by its shortcut without opening anything", async () => {
  const { picked, search } = setup();
  await userEvent.keyboard("{Control>}2{/Control}");
  expect(picked).toHaveBeenCalledWith("files");
  await userEvent.keyboard("{Alt>}{ArrowUp}{/Alt}");
  expect(picked).toHaveBeenCalledWith("up");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement).toBe(search); // Alt used with another key is not Alt alone
});

it("swallows a lone Alt while a dialog has the keyboard, and stays out of its way", () => {
  const { search } = setup();
  const dialog = document.body.appendChild(document.createElement("dialog"));
  dialog.setAttribute("open", "");
  try {
    fireEvent.keyDown(window, { key: "Alt" });
    // Not prevented, the key goes on to Windows, whose own answer to Alt is the window's system menu.
    expect(fireEvent.keyUp(window, { key: "Alt" })).toBe(false);
    expect(document.activeElement).toBe(search);
    expect(fireEvent.keyDown(window, { key: "F10" })).toBe(false);
    expect(document.activeElement).toBe(search);
  } finally {
    dialog.remove();
  }
});
