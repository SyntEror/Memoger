# Memoger design

Date: 2026-12-23
Status: waiting for the owner's approval. Nothing is built.

Lines marked **(owner)** are what the owner said. Lines marked **(my call)** are
choices Claude made and the owner has not confirmed. Section 15 lists every such
call in one place.

## 1. Intent

The owner's main drive is nearly full. They do not know what is
using it, and they do not trust themselves to delete things, because a wrong
delete can break another project or program.

Memoger is a Windows desktop app that answers three questions for every folder
and file on the drive:

1. How much space does it take?
2. What is it and what does it belong to?
3. Is it safe to remove, and how do I know?

Tools like WizTree already answer question 1. Questions 2 and 3 are why this app
exists, and they get the most care.

## 2. Who it is for

One person, on their own PC. **(owner)** It is not a product for sale.
"Premium" means it looks and feels like a polished paid app. **(owner)**

The machine: a Windows 11 PC with one large NTFS drive. The owner is a
developer, so developer leftovers (`node_modules`, build output, package
caches) are expected to be a large share of the reclaimable space.

Success looks like this: the owner opens the app, sees where the space went,
frees a large part of it in one sitting, and nothing breaks afterwards.

## 3. Goals

- **See the whole drive.** Every byte is accounted for. The totals on screen add
  up to what Windows reports as used. **(owner: "full visibility")**
- **Grouped by category**: games, videos, images and so on. **(owner)**
- **Know the owner** of each item: which program, game or project it belongs to,
  with the evidence shown. **(owner)**
- **A verdict on each item**: safe to remove or not, with the reason. **(owner)**
- **A wrong "safe" must not happen.** Removing something marked safe must never
  cost the owner anything in another project or program. **(owner)**
- **Open any item in File Explorer.** **(owner)**
- **Rich sorting**: by category, by date created, and other useful ways the
  builder comes up with. **(owner)**
- **Secure, able to handle a full 2 TB drive, and easy to maintain.** **(owner)**

## 4. Non-goals

- No treemap, pie or sunburst. The owner asked for something other than a
  diagram. **(owner)**
- No licensing, accounts, telemetry, auto-update or code signing. It is not for
  sale.
- No network use of any kind. **(my call)**
- Windows and NTFS only.
- No direct permanent delete. Every removal can be undone until the owner
  empties it. **(my call)**
- No automatic or scheduled cleaning, and no "clean everything" button.
- No uninstalling programs, no registry cleaning, no running system cleanup
  commands (DISM, `docker prune`, WSL compaction). The app points to the right
  Windows tool instead. **(my call)**
- No looking inside files. The app does not open a video project to see which
  footage it references.
- No background service or live monitoring. Scans run when asked.
- No network drives.

## 5. Anti-goals

These make the app a failure even if everything else works.

- An item marked Safe that turns out to matter. One wrong Safe is worse than a
  hundred missed ones.
- Totals that do not add up to the drive's real used space.
- A silent permanent delete, for example when an item is too big for the
  Recycle Bin.
- A verdict with no stated reason.
- Deleting or counting through a junction or symlink.
- An interface that freezes on a real 2 TB drive.

## 6. Constraints

- Every popup, modal and confirmation is designed in Claude Design and built as
  the app's own component. No native `alert()`, `confirm()`, `prompt()`, and no
  operating-system message boxes for confirmations. **(owner's standing rule)**
- Toolchain already on the machine: Rust 1.100, Node 24, pnpm 10.
- The drive is nearly full, so the app must not need much disk space itself.

## 7. The whole picture: numbers that add up

**Size means space on disk**, not the nominal file size. This matters:

- Files with several hard links are counted once. The Windows folder is full of
  them, and counting each name overstates it by many GB.
- Cloud-only files (OneDrive placeholders) take no space and count as zero.
- Compressed and sparse files count what they really occupy.
- Junctions, symlinks and mount points are never followed. They are recorded,
  together with where they point, because section 10 uses that.

**Shared files: "size" and "frees" are two different numbers.** **(my call)**
pnpm keeps a store, and hard-links the same file into the store and
into every project's `node_modules`. The bytes exist once. Removing one
`node_modules` frees almost nothing, because the store still holds the file.

- **Size** adds up. Each shared file's bytes are given to exactly one place,
  picked by a fixed rule so it is the same on every scan: a known shared store
  first, otherwise the first path in sort order. Rows sum to their parent and
  to the drive.
- **Frees** is the space that really comes back. For a single row it is the
  bytes whose every link is inside that row. For the removal list it is worked
  out for the whole selection together, never as a plain sum of rows.
- A row whose content is shared says so and names where the other links are.
- Every "this frees N GB" in the app is the Frees figure. This applies to the
  removal list, the reclaim goal and the developer leftovers view.
- On a scan of one folder rather than the whole drive, links outside the folder
  are not visible. The app checks the real link counts of the selected items
  before it states a Frees figure.

**Reconciliation.** The top of the screen always shows:

    used on drive (from Windows) = scanned + unaccounted

"Unaccounted" is its own visible row. It holds folders the app was not allowed
to read (listed by path) and space no file scan can see, such as restore points
and file-system bookkeeping. It is never hidden or spread across other rows.

## 8. What the owner sees

### Main screen **(my call, the owner said "figure out a way")**

- **Top strip**: drive used and free, the reconciliation line, scan progress.
- **Category row**: one tile per category with its size and share of the drive.
  Clicking a tile filters the list to it.
- **The list**: ranked rows with a size bar, name, owner, verdict, dates. A
  folder row opens to show what is inside it, level by level. This is the main
  way to "go through everything".
- **Detail panel** for the selected row: full path, owner and the evidence for
  it, verdict and reason, how to get it back if removed, what links to it, and
  two buttons: open in File Explorer, add to removal list.
- **Removal list**: a running basket of items chosen for removal with the total
  it would free.

Results appear while the scan runs. The owner does not wait for the end.

### Categories

Every file is in exactly one category, so the tiles sum to the scanned total.
The first matching rule wins:

1. System (Windows folder, page and hibernation files, recovery data)
2. Recycle Bin
3. Caches and temporary files (matched by the rules in section 10)
4. Games
5. Apps (installed programs and their data)
6. Development (projects, toolchains, package caches)
7. By file type for everything else: Videos, Images, Audio, Documents,
   Archives and installers, Other

Category says what kind of thing it is. Owner says whose it is. They are
separate columns: a browser's cache is category "Caches", owner "Chrome".

### Sorting, grouping and filtering

- **Group by**: category, owner, folder, file type, verdict, age band.
- **Sort by**: size, reclaimable size, date created, date modified, last opened,
  name, number of items inside.
- **Filter by**: category, verdict, owner, minimum size, date range, text in the
  name or path.

"Last opened" is a hint only. Windows records it only when a system setting
says so, it updates it lazily, and backup or
antivirus tools can change it. The app reads the setting at start and hides the
column if recording is off. It is never used as proof of anything.

### Smart views **(my call, the owner asked for creative, useful ideas)**

- **Biggest files** across the whole drive.
- **Large and untouched**: big items not modified for a year or more.
- **Developer leftovers by project**: each project with the weight of its
  rebuildable folders and when the project was last worked on. "Projects not
  touched in six months" is one click.
- **Duplicates**: identical files above a size threshold. The app never picks
  which copy goes, and it refuses to remove every copy of a set.
- **What grew**: folders that gained the most since an earlier scan.
- **Reclaim goal**: "I need 200 GB". The app fills the removal list with Safe
  items, the ones that free the most first. If Safe items are not enough it says how short it is
  and shows Review candidates, but never selects them itself.

## 9. Ownership

The app works out the owner from evidence and shows that evidence.

| Owner kind | Evidence |
|---|---|
| Windows | Known system locations |
| Installed program | Windows' installed-programs registry entries and their install folders |
| Game | Launcher records (Steam and Epic first) |
| Project | Nearest folder above that holds `.git` or a project file (`package.json`, `Cargo.toml`, `*.csproj`, `pyproject.toml`, `go.mod`) |
| Tool cache | Known cache locations of package managers and browsers |
| You | Documents, Downloads, Desktop, Pictures, Videos, Music |
| Unknown | Nothing matched |

Evidence has two strengths. **Confirmed** means a record names this exact
folder. **Likely** means a name match, for example an AppData folder named like
an installed program. The interface shows which one it is. Only confirmed
evidence can support a Safe verdict.

## 10. Verdicts and the safety rules

Three verdicts. Each comes with a reason in plain words.

- **Safe**: can be regenerated or is known junk. The reason says how it comes
  back and what that costs ("`pnpm install` rebuilds it, needs internet").
- **Review**: the app cannot vouch for it. It shows facts and the owner decides.
- **Keep**: system files, installed programs and anything they depend on. Keep
  items cannot be added to the removal list. Where there is a right way to
  remove them (uninstall the program, Windows Storage settings) the reason says
  so and a button opens that place.

### The rules that make Safe trustworthy

1. **Default is Review.** Anything no rule matches is Review. Unknown is never
   Safe.
2. **Safe needs proof**, not a name. `node_modules` is Safe only inside a
   project folder that has `package.json` and a lockfile or `.git`. Rust
   `target` only next to `Cargo.toml`. `bin` and `obj` only next to a
   `*.csproj`.
3. **Keep beats Safe.** If a path or any folder above it is Keep, nothing under
   it can be Safe. An installed program that ships its own `node_modules` with
   a `package.json` stays Keep.
4. **A link downgrades Safe to Review.** If a junction or symlink anywhere else
   on the drive points into the item, something depends on it. One exception:
   a link that sits inside another rebuildable folder of the same project does
   not count, because the same install command recreates both. Without this, a
   pnpm workspace's root `node_modules` would always be Review.
5. **Your own files are never Safe.** Videos, images, documents and downloads
   are always Review. The app cannot see references inside files, such as an
   editing project that points at footage elsewhere. This is the honest limit
   of what software can know, and it is the reason for this rule.
6. **Leftovers are never Safe.** A data folder that no installed program claims
   is Review with the note "no installed program claims this". It may hold
   saves, licences or settings.
7. **Caches are matched narrowly.** A browser's `Cache` folders are Safe. The
   browser profile around them, which holds bookmarks and passwords, is Keep.
8. **Nothing in a cloud-synced folder is Safe.** OneDrive is the usual case.
   Removing a synced file also removes it from the cloud and from other
   devices. Items there are Review, the reason says so, and it points to
   OneDrive's own "Free up space", which frees the disk and keeps the file.

### Starting set of Safe rules **(my call, deliberately short)**

- Project build output with proof as in rule 2: `node_modules`, `target`,
  `.next`, `.turbo`, `bin`/`obj`, `__pycache__`.
- Package manager caches: npm, pnpm store, yarn, cargo registry, NuGet, pip,
  Gradle.
- Any folder holding a valid `CACHEDIR.TAG` file. Its creator has declared it a
  cache.
- User temp files older than seven days.
- Browser cache folders for Chrome, Edge, Firefox and Brave.
- Crash dumps and Windows error-report queues in the user profile.

Deliberately not Safe in this set: Python virtual environments, folders named
`build`, `dist` or `out`, anything matched only by being git-ignored (`.env`
files are git-ignored and irreplaceable), and old Windows installations.

The rules live in one table in the code: what it matches, the proof needed, the
verdict, the reason shown, and how the item comes back. Adding a rule means
adding a row and its tests.

## 11. Removal

> **Decided by the owner on 2026-12-23:** removed items go to Memoger's own
> holding area, not the Windows Recycle Bin. The bin has a size cap, the
> goal is to free more than it holds, and past the
> cap Windows deletes permanently. The shell can also refuse the very long
> paths found in `node_modules`.

- Removed items move to **Memoger's holding area**: a folder Memoger owns on
  the same drive as the item. Because it is the same drive, the move is a
  rename. It is instant at any size, has no size cap or path-length limit, and
  copies nothing, which matters on a full drive. **(owner)**
- A record is written before each move: original path, date, size, verdict and
  reason. If the app is interrupted, it reconciles from that record at the next
  start.
- **Undo** puts an item back at its original path. If something now exists
  there, for example a reinstall recreated `node_modules`, the app says so and
  does not overwrite.
- A folder with a file in use fails to move as a whole. Nothing is left half
  moved. It is reported as skipped.
- The owner adds items to the removal list from any view, then opens a review
  screen. It lists each item with owner, verdict, reason and the way back.
  Review items are shown separately under "the app cannot vouch for these".
- On confirm, the app checks every item again at that moment: it still exists,
  it is not a link, its verdict has not become Keep. Anything that changed is
  refused and reported.
- Each item reports its result: moved, skipped because it is in use, or refused.
- If an item cannot be moved, the app says so and leaves it where it is. It
  never falls back to a permanent delete.
- Space comes back only when the holding area is emptied. The app says so and
  shows how much is waiting. **Emptying** is a separate action with its own
  confirmation that says it cannot be undone. It deletes only what Memoger
  moved, all of it or chosen items.
- The holding area is its own row in the scan, never mixed into the categories.
- The Windows Recycle Bin is left alone. It shows as a row with its size and a
  button that opens it. Things the owner binned by hand are never touched.
- A link is never followed during removal.

## 12. How it is built **(all my call)**

- **Tauri 2 desktop app.** Rust does the scanning, classification and removal.
  The interface is React and TypeScript. Rust is fast enough for millions of
  files and the result is a small native program.
- **Two Rust parts.** A core library with no interface code in it: scan, index,
  categories, ownership, rules, removal, snapshots, queries. A thin app shell
  that exposes a few commands to the interface. The core is testable without
  starting the app.
- **The index stays in Rust.** The interface asks for one page of rows at a
  time (which parent or view, sort, filter, offset, count). It never holds the
  whole tree. Lists are virtualized.
- **The interface refers to items by id**, not by path. The Rust side maps the
  id to a path from its own scan. The interface cannot ask for an arbitrary
  path to be removed.
- **Scan**: a parallel directory walk that reads size on disk, dates and file
  ids from each directory listing, with live progress and cancel. Reading the
  NTFS master file table directly would be faster but needs administrator
  rights. It is the upgrade path if the walk is too slow on this drive.
- **Snapshots**: after each scan the per-folder totals are saved in the app's
  data folder. "What grew" compares two of them.

### Security

- No network. The content-security policy blocks remote content and the app
  ships no HTTP capability.
- The interface can call only Memoger's own commands. No general file or shell
  access is exposed to it.
- Commands take ids and fixed choices, never shell text. "Open in File
  Explorer" passes the path as an argument, not through a shell string.
- The app runs without administrator rights. A later "look as administrator"
  mode shows protected folders but is look-only: removal is switched off while
  elevated.
- Scan data holds file names and paths. It stays in the app's data folder.

### Scale

Targets, to be measured on the real drive:

- First totals on screen within seconds of starting a scan.
- A full scan of C: in minutes.
- Sorting and filtering answer in well under a second on five million files.
- Memory under 2 GB.

The same scan works on any local drive or folder the owner picks.

### Tests

The safety rules get the most tests, because that is where a mistake costs.

- Every Safe rule has a fixture that passes and a near miss that must not be
  Safe (`node_modules` with no `package.json`).
- Keep beats Safe: an installed-program fixture that contains a full project
  layout stays Keep.
- Hard links counted once, junctions not followed, totals reconcile.
- Frees is right for shared files: a fixture with a store and two projects
  hard-linked to it reports near zero for one project alone and the full
  amount for all three together.
- The workspace exception in rule 4 holds, and a link from outside the project
  still downgrades.
- An item in a cloud-synced folder is never Safe.
- Removal refuses Keep items, links and items that changed since the scan.
- One real remove-and-undo round trip on a temporary folder, including an item
  with paths longer than 260 characters.

### Accessibility

The list works from the keyboard, focus is visible, verdicts use a label and an
icon as well as colour, dialogs hold focus and close on Escape, and reduced
motion is respected.

## 13. Order of work

Each step leaves an app the owner can use.

1. **See everything.** Scan, reconciled totals, category tiles, the drill-down
   list, sort, group and filter, biggest files, open in File Explorer. This
   step includes the detection the Games, Apps and Development tiles need
   (installed programs, game launchers, project folders).
2. **Know what is safe.** Owner evidence shown per item, verdicts with reasons,
   link detection, the Frees figure, the removal list, removal with undo.
3. **Smart views.** Large and untouched, developer leftovers by project,
   duplicates, what grew, reclaim goal, look as administrator.

## 14. Left to the builder

- Library choices inside the stack above.
- The visual design, done as a proper design pass, and the confirmation dialogs
  through Claude Design.
- The exact category rules, within "one category per file, tiles sum to the
  total".
- The full list of cache locations. Each one is researched and gets its tests.
- Game launchers beyond Steam and Epic.
- How the index is laid out in memory and how snapshots are stored.
- Threshold values: duplicate minimum size, "large", "untouched".

## 15. Calls Claude made, for the owner to check

1. The main screen is category tiles over a ranked drill-down list.
2. How the holding area behaves: undo never overwrites, emptying is a separate
   step, and the Windows Recycle Bin is left alone (section 11). The holding
   area itself is the owner's decision.
3. The app never uses the network.
4. The app runs without administrator rights, and administrator mode is
   look-only.
5. The app points to Windows tools for programs and system cleanup and does not
   do those itself.
6. The starting list of Safe rules is short, and Python environments and
   `build`/`dist` folders are Review.
7. The stack is Tauri 2, Rust and React.
8. Work is done in three steps, in the order in section 13.
9. The six smart views in section 8.
10. Shared files show two numbers, Size and Frees, and every "this frees N GB"
    is the true figure (section 7).
11. Nothing in a OneDrive-synced folder is ever Safe (section 10, rule 8).
