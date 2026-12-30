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
is no account, no updater and no telemetry. It is meant to look and feel
like a polished paid app all the same.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
    <img src="docs/screenshot-light.png" alt="Memoger's window: its own title bar and menu, the drive bar, twelve category tiles, the folder list and the detail panel" width="900">
  </picture>
</p>

<p align="center"><sub>The interface drawn with sample data. Every name and figure in this picture is made up.</sub></p>

## Install

Get the files from the [latest release](https://github.com/SyntEror/Memoger/releases/latest).
You need Windows 11 and a drive formatted as NTFS.

- **Installer:** download the file ending in `-setup.exe` and run it.
- **Portable:** download `memoger.exe` and run it. Nothing to install.

The files are not code-signed yet, so Windows SmartScreen may warn you. If you want to go
on, choose "More info", then "Run anyway". Each release lists the SHA-256 of its files, so
you can check what you downloaded.

Run one copy of Memoger at a time. Start with one small item marked Safe, and put it back,
before you remove a lot.

## What it does today

All three steps of the plan are built: see everything, know what is safe, and smart views.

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
- **A list to go through everything.** Folders (open a folder to go down a level, with a
  trail back up), All files, and Grouped by category, owner, file type, age or verdict.
  Six more are under [Smart views](#smart-views). Sort by size, date modified, date created, last opened, name or the
  number of items inside. Filter by category, minimum size, when it was last modified, or
  text in the name or folder. The list works from the keyboard.
- **A detail panel** for the selected row: full path, size on disk, what is inside it by
  category, owner, dates, where a link points, and a note when a file is shared with
  another location.
- **A verdict on every item**, with the reason and the proof on this PC it rests on.
  *Safe*: a cache, build output or crash dump that a named program makes again, with the
  way it comes back. *Review*: Memoger cannot vouch for it, so you decide. *Keep*: part of
  Windows or of something installed, which cannot be removed here. Whatever no rule covers
  is Review, never Safe. "Safe to remove" lists what is safe, largest saving first.
- **What removing something really frees.** A file that also has a name elsewhere, as in a
  pnpm `node_modules`, gives nothing back until its last name goes. The figure says so and
  names the other places.
- **A removal list and a holding area.** Nothing moves before you confirm it in a review
  that sets apart what Memoger cannot vouch for. Each item is read again right before it
  moves, and refused if its proof is gone. It moves to a `Memoger Holding` folder on the
  same drive, not the Recycle Bin, and can be put back exactly where it was. The space
  comes back when you delete it there for good, which asks again.
- **A reclaim goal.** Remove > Free up space asks how much more free space you need and
  picks Safe items to reach it, leaving the packages projects share until last. If Safe is
  not enough it says how much is missing and shows large things to look at yourself, which
  it never adds. Nothing moves until you have been through the usual review.
- **Look as administrator.** File > Look as administrator starts Memoger again through
  Windows' own permission prompt, to see folders Windows otherwise refuses. That window
  only looks: it moves, puts back and deletes nothing.
- **Open in File Explorer** for any row.
- **Its own title bar and menu** in place of the one Windows draws: File, View, Remove, Sort
  and Help, each entry something the window already does. See
  [The window and its menu](#the-window-and-its-menu).
- Light and dark, following Windows.

In testing, a full scan of a 2 TB drive holding 7.8 million files took about 31 seconds
and used about 1 GB of memory. Other hardware will differ.

## Smart views

| View | What it lists |
| --- | --- |
| **Biggest files** | The largest files anywhere |
| **Safe to remove** | What a rule can prove is safe, largest saving first |
| **What grew** | The folders that gained 100 MB or more since an earlier scan you pick. A renamed or moved folder counts as grown |
| **Large and untouched** | Big things in which nothing has changed for a long time |
| **Project leftovers** | Per project, the folders its own tools make again, and when it was last worked on |
| **Duplicates** | Files with exactly the same contents, compared when you ask for it |

In Duplicates nothing is ticked for you, and the last copy of a file cannot be ticked.

## The window and its menu

Memoger draws its own title bar. Drag it to move the window, double-click it to maximize,
and resize the window from its edges as usual. Minimize, maximize or restore, and close
are at the right.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/menu-dark.png">
    <img src="docs/menu-light.png" alt="The title bar with the View menu open: Folders, All files, Grouped, the six smart views, and Up one level, each with its shortcut" width="640">
  </picture>
</p>

| Menu | What is in it |
| --- | --- |
| **File** | Scan a drive, scan again, scan only the selected folder, cancel a scan, open the selected item in File Explorer, look as administrator, exit |
| **View** | Folders, All files, Grouped, the six smart views, and up one level |
| **Remove** | Add to or take off the removal list, review and remove, clear the list, put back what was just moved, free up space, open the holding area |
| **Sort** | What to sort by, and descending or ascending |
| **Help** | About Memoger |

An entry that cannot be used right now is greyed, and the menus show the view and the
sort order the list is in.

| Key | What it does |
| --- | --- |
| `Alt` or `F10` | Go to the menu bar. `Alt` again or `Esc` leaves it |
| `Alt` + `F`, `V`, `R`, `S` or `H` | Open that menu |
| Arrow keys, `Home`, `End` | Move along the bar and inside a menu |
| `Enter` or `Space` | Choose the entry |
| `Esc` | Close the menu, then leave the bar |
| `Ctrl` + `1` to `3` | Folders, All files, Grouped |
| `Ctrl` + `4` to `9` | The smart views, in the order of the table above |
| `Space` in the list | Add the selected item to the removal list, or take it off |
| `Alt` + `Up` | Up one level |
| `Ctrl` + `E` | Open the selected item in File Explorer |
| `Alt` + `F4` | Exit |

Because the bar is the app's own, two things a Windows title bar does are missing:
resting the pointer on the maximize button does not show Windows 11's snap layouts, and a
right-click on the bar opens no window menu. The Windows key with the up or down arrow
still maximizes and restores the window, and `Alt` + `Space` still opens the window menu.

## What it does not do yet

- It opens no earlier scan to look around in: a saved scan is only for comparing.
- There is no treemap or other diagram. That is a choice, not a gap.

The whole design is in
[docs/superpowers/specs/2026-12-23-memoger-design.md](docs/superpowers/specs/2026-12-23-memoger-design.md).
The plans it was built from are in
[docs/superpowers/plans](docs/superpowers/plans).

## Safety

- **Scanning changes nothing.** The scanner reads folder listings. The only files it opens
  are small records: the lists of installed games, and the first bytes of a `CACHEDIR.TAG`.
- **Contents are read only for duplicates.** When you press Find duplicates, Memoger reads
  files marked Review that have the same size and compares them. It skips files that are only in the
  cloud, asks Windows to leave "last opened" alone, and says so if it could not.
- **Scans of a whole drive are saved on this PC**, in Memoger's own folder under
  `%LOCALAPPDATA%`, so What grew has something to compare with. They hold folder names and
  sizes, no contents, and never leave the PC. The scan you browse is in memory: after
  closing the app you scan again.
- **Removing is a move you confirm.** An item moves in one step on the same drive; nothing
  is copied, nothing is overwritten, and putting back is refused when something else is in
  its place. A journal in the holding folder settles a move that was interrupted. Only
  "Delete for good" in the holding area deletes, and it cannot be undone.
- **Removal is off as administrator**, where Windows would no longer refuse a mistake.
- **No network.** The content-security policy allows no remote origin, and the app ships
  no HTTP, shell, file-system or dialog plugin. Tests in
  [src-tauri/tests/lockdown.rs](src-tauri/tests/lockdown.rs) fail if that changes.
- **Links are never followed.** Junctions, symbolic links and mount points are listed as
  links with the place they point to. Nothing behind them is counted or opened.
- **A narrow interface.** The window can call seventeen commands of Memoger's own, the four
  window calls its title bar needs (drag, minimize, maximize or restore, close), and
  nothing else. It names items by id, never by path, and "Open in File Explorer" passes
  the path as an argument, not through a shell.
- **No administrator rights unless you ask.** A folder Windows refuses is listed as unread. It is never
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
  src/rules.rs            the table of rules: what is safe, what must be kept
  src/verdict.rs          which rule each item falls under, from what is on the drive
  src/explain.rs          the reason, the proof and the way back, in words
  src/frees.rs            what removing something really gives back
  src/holding.rs          the holding area and its journal
  src/remove.rs           reads an item again, then moves it
  src/snapshot.rs         saved scans and what grew
  src/duplicates.rs       files with the same contents
  src/goal.rs             what to remove to reach a goal
  src/query.rs            sort, group, filter, one page of rows at a time
  src/category.rs         the twelve categories
  src/zone.rs, detect/    known folders, installed programs, games
  src/volume.rs           drives and the used-space check
  examples/               command-line scan, and the smart views, with timings
src-tauri/                the app shell: seventeen commands, state, security settings
src/                      the interface: React and TypeScript
  components/TitleBar.tsx the window's own bar and the About dialog
  components/MenuBar.tsx  the menu bar and its keyboard handling
  components/Dialog.tsx   the one dialog every popup uses
  styles/tokens.css       colours, type and spacing
docs/superpowers/         the design and the plans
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

Memoger is open source under the [MIT license](LICENSE). The software it is built with keeps
its own licenses, listed in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).
