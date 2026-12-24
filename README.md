<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/banner-dark.png">
    <img src="docs/brand/banner-light.png" alt="Memoger: see where every byte on the drive goes" width="900">
  </picture>
</p>

# Memoger

Memoger is a Windows desktop app that shows what is using the space on a drive. It sorts
every file into one of twelve categories, works out which program, game or project each
item belongs to, and lets you go through the drive folder by folder in a list you can
sort, group and filter.

It was written for one person's own PC with a nearly full drive, not as a product. There
is no installer, no account, no updater and no telemetry. It is meant to look and feel
like a polished paid app all the same.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
    <img src="docs/screenshot-light.png" alt="Memoger's window: its own title bar and menu, the drive bar, twelve category tiles, the folder list and the detail panel" width="900">
  </picture>
</p>

<p align="center"><sub>The interface drawn with sample data. Every name and figure in this picture is made up.</sub></p>

## What it does today

This is step 1 of three: see everything.

- **Scan** a whole internal NTFS drive, or one folder on its own. Totals, the largest
  folders and the drive bar fill in while the scan runs, and a scan can be cancelled.
- **Numbers that add up.** Sizes are space on disk, not nominal file size: a file with
  several hard links is counted once, a cloud-only file counts as zero, and compressed
  files count what they really occupy. After a scan of a drive the top of the window shows
  the check `Windows reports used = Memoger found + Unaccounted`, and Unaccounted opens to
  list the folders Windows would not let Memoger read.
- **Twelve categories**: System, Recycle Bin, Caches and temporary files, Games, Apps,
  Development, Videos, Images, Audio, Documents, Archives and installers, Other. Every
  file is in exactly one, so the tiles add up to what was found. A tile filters the list.
- **Owners.** Each item shows what it belongs to where Memoger can tell: Windows, an
  installed program (from Windows' list of installed programs), a game (Steam and Epic
  libraries), a project (the nearest folder holding `.git` or a project file such as
  `package.json` or `Cargo.toml`), a tool's cache (npm, pnpm, cargo and others), or you
  (Documents, Downloads, Pictures and the like). An owner matched by name only is marked
  "likely".
- **A list to go through everything.** Four views: Folders (open a folder to go down a
  level, with a trail back up), All files, Biggest files, and Grouped by category, owner,
  file type or age. Sort by size, date modified, date created, last opened, name or the
  number of items inside. Filter by category, minimum size, when it was last modified, or
  text in the name or folder. The list works from the keyboard.
- **A detail panel** for the selected row: full path, size on disk, what is inside it by
  category, owner, dates, where a link points, and a note when a file is shared with
  another location.
- **Open in File Explorer** for any row.
- **Its own title bar and menu** in place of the one Windows draws: File, View, Sort and
  Help, each entry something the window already does. See
  [The window and its menu](#the-window-and-its-menu).
- Light and dark, following Windows.

In testing, a full scan of a 2 TB drive holding 7.8 million files took about 31 seconds
and used about 1 GB of memory. Other hardware will differ.

## The window and its menu

Memoger draws its own title bar. Drag it to move the window, double-click it to maximize,
and resize the window from its edges as usual. Minimize, maximize or restore, and close
are at the right.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/menu-dark.png">
    <img src="docs/menu-light.png" alt="The title bar with the View menu open: Folders, All files, Biggest files, Grouped, and Up one level, each with its shortcut" width="640">
  </picture>
</p>

| Menu | What is in it |
| --- | --- |
| **File** | Scan a drive, scan only the selected folder, cancel a scan, open the selected item in File Explorer, exit |
| **View** | Folders, All files, Biggest files, Grouped, and up one level |
| **Sort** | What to sort by, and descending or ascending |
| **Help** | About Memoger |

An entry that cannot be used right now is greyed, and the menus show the view and the
sort order the list is in.

| Key | What it does |
| --- | --- |
| `Alt` or `F10` | Go to the menu bar. `Alt` again or `Esc` leaves it |
| `Alt` + `F`, `V`, `S` or `H` | Open that menu |
| Arrow keys, `Home`, `End` | Move along the bar and inside a menu |
| `Enter` or `Space` | Choose the entry |
| `Esc` | Close the menu, then leave the bar |
| `Ctrl` + `1`, `2`, `3`, `4` | Folders, All files, Biggest files, Grouped |
| `Alt` + `Up` | Up one level |
| `Ctrl` + `E` | Open the selected item in File Explorer |
| `Alt` + `F4` | Exit |

Because the bar is the app's own, two things a Windows title bar does are missing:
resting the pointer on the maximize button does not show Windows 11's snap layouts, and a
right-click on the bar opens no window menu. The Windows key with the up or down arrow
still maximizes and restores the window, and `Alt` + `Space` still opens the window menu.

## What it does not do yet

- **It removes nothing, and it does not say what is safe to remove.** That is step 2:
  a verdict with a stated reason for each item, a removal list, and a holding area that
  removed items move to so that every removal can be undone.
- Step 3 is smart views: large and untouched, developer leftovers by project, duplicates,
  what grew since an earlier scan, and a reclaim goal.
- There is no treemap or other diagram. That is a choice, not a gap.

The whole design, including the parts not built yet, is in
[docs/superpowers/specs/2026-12-23-memoger-design.md](docs/superpowers/specs/2026-12-23-memoger-design.md).
The plan step 1 was built from is in
[docs/superpowers/plans/2026-12-23-memoger-step1-see-everything.md](docs/superpowers/plans/2026-12-23-memoger-step1-see-everything.md).

## Safety

- **Read-only.** Memoger does not write, move or delete anything on the drive it scans.
  The scanner reads folder listings and never opens a file's contents, which also keeps
  cloud-only files from being downloaded. A scan lives in memory and is gone when the app
  closes.
- **No network.** The content-security policy allows no remote origin, and the app ships
  no HTTP, shell, file-system or dialog plugin. Tests in
  [src-tauri/tests/lockdown.rs](src-tauri/tests/lockdown.rs) fail if that changes.
- **Links are never followed.** Junctions, symbolic links and mount points are listed as
  links with the place they point to. Nothing behind them is counted or opened.
- **A narrow interface.** The window can call seven commands of Memoger's own, the four
  window calls its title bar needs (drag, minimize, maximize or restore, close), and
  nothing else. It names items by id, never by path, and "Open in File Explorer" passes
  the path as an argument, not through a shell.
- **No administrator rights.** A folder Windows refuses is listed as unread. It is never
  skipped silently or counted as empty.

## Requirements

- Windows 11 and a drive formatted as NTFS. This is the only setup it has been built and
  run on.
- To build it: the [Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) for
  Windows (Microsoft C++ Build Tools and WebView2, which Windows 11 includes), Rust
  (stable, MSVC toolchain), Node.js and pnpm. It is built with Rust 1.100, Node 24 and
  pnpm 10.

## Run, build and test

```powershell
pnpm install
```

Run it from source, with live reload of the interface:

```powershell
pnpm tauri dev
```

Build the standalone program. It lands in `target\release\memoger.exe`:

```powershell
pnpm tauri build --no-bundle
```

Run the tests and the type check:

```powershell
cargo test --workspace
```

```powershell
pnpm test
```

```powershell
pnpm exec tsc --noEmit
```

The scanner also runs without the window, and prints its timings:

```powershell
cargo run -p memoger-core --release --example scan -- C:\
```

## Project layout

```
crates/memoger-core/      the scanner, the index and the queries; no interface code
  src/winfs.rs            reads folder listings from Windows (the only unsafe code)
  src/scan.rs             the parallel walk of a drive or folder
  src/index.rs            the tree: sizes, hard links, categories, owners
  src/query.rs            sort, group, filter, one page of rows at a time
  src/category.rs         the twelve categories
  src/zone.rs, detect/    known folders, installed programs, games
  src/volume.rs           drives and the used-space check
  examples/scan.rs        command-line scan with timings
src-tauri/                the app shell: seven commands, state, security settings
src/                      the interface: React and TypeScript
  components/TitleBar.tsx the window's own bar and the About dialog
  components/MenuBar.tsx  the menu bar and its keyboard handling
  styles/tokens.css       colours, type and spacing
docs/superpowers/         the design and the step 1 plan
docs/brand/               the icon and banner (SVG sources and exports)
```

The index stays on the Rust side. The interface asks for one page of rows at a time and
draws only the rows on screen, so the list stays quick on millions of files.

## Design

The look is the label on a hard drive: condensed figures in Bahnschrift, small capital
labels, an ink-and-grey frame, and colour used for one job only, saying which category a
piece of the drive belongs to. The drive bar with a ruler under it is the app's signature
and its icon. All fonts are ones Windows 11 ships, so nothing is fetched.

The icon is [docs/brand/icon.svg](docs/brand/icon.svg). After changing it, regenerate the
app icons:

```powershell
pnpm tauri icon docs/brand/icon.svg
```

That command also writes `android`, `ios` and `64x64.png` entries into `src-tauri/icons`,
which this Windows-only app does not use and does not keep.

## License

No license has been chosen yet.
