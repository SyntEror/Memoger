# Memoger Step 2 ("Know what is safe") Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (the owner asked for one session building test-first, a local commit per task, and one independent review of the whole branch at the end). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every item carries a verdict (Safe, Review or Keep) with its reason and the proof shown, and a removed item moves into Memoger's own holding area, from which it can be put back exactly where it was.

**Architecture:** `memoger-core` gains one rule table (`rules.rs`), a pass that judges every item when a scan finishes (`verdict.rs`), the Frees figure (`frees.rs`), plain-word explanations (`explain.rs`), a journaled holding area (`holding.rs`) and removal that reads each item again before it moves (`remove.rs`). The Tauri shell adds six commands that take ids and fixed choices. The interface adds verdicts to the list and detail panel, a removal list with a review dialog, and a holding-area screen.

**Tech Stack:** unchanged from step 1: Rust 1.100 (`windows` 0.62, `windows-registry`, `rayon`, `serde`, `serde_json`; dev `tempfile`), Tauri 2 with `tauri-plugin-opener` (Rust side only), React 19 + TypeScript + Vite, pnpm 10, Vitest + Testing Library. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-23-memoger-design.md` (binding). This plan covers step 2 of spec section 13: sections 7 (Frees), 9 (evidence), 10 (verdicts) and 11 (removal). Step 3 (large and untouched, developer leftovers, duplicates, what grew, reclaim goal, look as administrator) gets its own plan.

**Baseline on `main` (2026-12-24, commit `9522def`), taken when the branch was cut:** `cargo test --workspace` 115 passed, 1 ignored; `pnpm test` 55 passed in 4 files; `pnpm exec tsc --noEmit` clean.

**What `main` already has:** Memoger's own title bar (the Windows frame is off) and a top menu bar (`src/components/TitleBar.tsx`, `src/components/MenuBar.tsx`), and a permission list of `core:default` plus four window calls (drag, minimize, maximize or restore, close). Step 2's actions get menu entries (table before Task 11), and the lockdown test that pins the permission list passes unchanged.

## Global Constraints

- Windows 11 and NTFS only. Runs without administrator rights. **Removal is switched off while the app runs as administrator.**
- **A wrong Safe must not happen.** Default is Review. Safe needs proof, not a name. Only confirmed evidence can support Safe.
- **No direct permanent delete.** Removal is a rename into the holding area on the same drive. If an item cannot be moved it stays where it is; there is never a fallback to deleting or to copying.
- **Undo never overwrites.** Emptying the holding area is a separate action with its own confirmation that says it cannot be undone, and it deletes only what Memoger moved.
- A junction or symlink is never followed, never removed on its own, and never deleted through.
- The Windows Recycle Bin is never touched.
- **Every "this frees N" is the Frees figure**, worked out for the whole selection together, never a sum of rows.
- No network. No HTTP, shell, general file or dialog plugin. The interface calls only Memoger's own commands; commands take ids and fixed choices, never paths or shell text.
- `memoger-core` has no Tauri dependency. `unsafe` lives only in `crates/memoger-core/src/winfs.rs`.
- No native `alert()`, `confirm()`, `prompt()` or operating-system message boxes. Every popup, modal and confirmation is designed in Claude Design first and built as the app's own component.
- No remote assets. Fonts and icons are the ones already bundled or shipped with Windows.
- Targets on the real C: drive (several million files): a whole scan including verdicts within 45 s (30 s today), memory under 2 GB, a page of rows in under 1 s.
- **Step 2 adds no permission.** `src-tauri/capabilities/default.json` is not edited by this plan, and the lockdown test that pins its list passes as `main` has it.
- **Nothing about the owner's PC goes into a committed file.** `main` is public. Paths are written with `%USERPROFILE%` or as made-up examples, and what a scan of the real drive found (names, sizes, what is installed) is reported in the chat only.
- Accessibility: the list works from the keyboard, focus is visible, verdicts use a label and an icon as well as colour, dialogs hold focus and close on Escape, reduced motion is respected.
- **Tests never touch the owner's files.** Removal, restore and emptying run only on temporary folders the tests create, with the holding area placed inside that temporary folder. No test writes to `C:\Memoger Holding`.
- The drive is nearly full: one `target/` at the workspace root, no installers.
- Commits: local only, on this step's branch, which is never pushed (`main` now has a public remote; merging and pushing are the owner's call). No `Co-Authored-By` or any AI attribution. After every commit look for `[graphify hook] launching background rebuild`; if it is missing, run `graphify hook install` once and then the `graphify` skill.
- A deliberate shortcut with a known ceiling gets a `// ponytail:` comment naming the ceiling and the upgrade path.

## Decisions this plan makes

The spec leaves these open, or two of its lines pull against each other. Each is my call for the owner to confirm.

1. **The deepest known location decides.** Spec rule 3 says nothing under a Keep folder can be Safe; rule 7 says a browser's Cache folder is Safe inside a profile that is Keep. They are reconciled like step 1's categories: a location in the known-locations table decides for itself and for what is below it. Keep still beats every Safe that rests on proof or on a tag (build output, `CACHEDIR.TAG`).
2. **Build output is Safe only inside a project Memoger found.** `node_modules` with a `package.json` inside an installed program, a tool's folder, a games folder or an unclaimed program-data folder is never Safe, because nothing there can run the install command again.
3. **Proof is a little stricter than the spec's minimum.** `target` also has to hold cargo's own `.rustc_info.json` or `CACHEDIR.TAG`; `bin` also needs an `obj` beside it; `__pycache__` may hold nothing but `.pyc`/`.pyo` files. A stricter rule can only turn a Safe into a Review.
4. **Program data: a name match is Keep, no match is Review.** A folder in AppData or ProgramData whose name matches an installed program's name or publisher is Keep ("likely, matched by name"). One nothing matches is Review with the spec's note, "no installed program claims this". Everything in `AppData\Local\Packages` (Microsoft Store apps) is Keep.
5. **Caches I could not confirm in the tool's own documentation are Review, not Safe.** After checking: Yarn (the classic page states no Windows path, the current page describes Yarn 6), Firefox (Mozilla's pages did not load) and the Windows error-report stores (Microsoft's pages give only the crash-dump folder). NuGet is narrowed to the three folders its documentation names. The table in Task 2 lists every location with what was confirmed.
6. **Edge and Brave caches stay Safe.** Chromium's documentation states the layout for Chrome; Edge and Brave use the same engine and the same three folders. This is the one Safe that rests on "same engine" rather than the tool's own page. Say so if you would rather have them Review.
7. **Temporary files: "older than seven days" means neither created nor changed in the last seven days**, and a folder is old only when everything inside it is. A folder that holds files is one thing: nothing in it is old unless all of it is (added in Task 14, after a real clone in use had its old packs called Safe). The Temp folder itself is never Safe.
8. **The holding area is `<drive>:\Memoger Holding`**, a normal visible folder at the root of the drive the item is on, holding a `README.txt`, a journal and one numbered folder per held item. It is not in AppData, so no uninstaller or cleaner can delete it behind the app's back. Memoger creates it open only to your Windows account, the system and administrators, and refuses to use one that another account made: with Windows' default permissions any account can create a folder at `C:\`, and the journal inside decides where files are put back.
9. **The holding area is a thirteenth bucket**, "Holding area", beside the twelve categories, so the totals still add up to "scanned" and it is never mixed into a category tile.
10. **On confirm, each item is read again through the scanner.** It is refused when it is gone, is now a link, its verdict got worse (Safe to Review, or anything to Keep), or its file count or byte count differs from what was reviewed. The message says to scan again. Links elsewhere on the drive are not read again at that moment; they are as the scan found them.
11. **After a removal the picture is marked stale.** Moved items disappear from every list at once and come back on Undo, but the sizes of the folders above them and the tiles still include them until the next scan. A banner says so and offers the scan. Rebuilding the totals in memory is more code than a 30-second scan is worth.
12. **Items the app cannot vouch for need a tick.** When the removal list holds Review items, the confirm button stays off until the owner ticks "I have checked these N items myself".
13. **From spec section 8, now that verdicts exist:** group by verdict, filter by verdict, sort by "safe to free", and a "Safe to remove" view that lists the topmost Safe items, largest saving first. The reclaim goal and the developer-leftovers view stay in step 3.
14. **Known limits, stated in the app where they matter:** a link on another drive, or one whose target is a volume name rather than a path, is not seen; on a whole-drive scan Frees trusts the hard links the scan found (a link inside a folder Windows refused to list would make it too high); a plain mirrored cloud folder that does not register with Windows (Dropbox classic, Google Drive mirror) is not recognised as cloud-synced.
15. **A project on the Desktop or in Downloads keeps its build-output verdicts.** Rule 5 (your own files are never Safe) covers the files themselves. A project's `node_modules` with its proof beside it is Safe wherever the project is, unless the folder syncs to the cloud. Many people keep their projects there.
16. **A Python virtual environment is not Safe even when it carries a cache tag.** Tools such as `uv` write a `CACHEDIR.TAG` into the environments they create (from my knowledge, not checked). The spec lists virtual environments as deliberately not Safe, so a tagged folder that holds `pyvenv.cfg` stays Review.
17. **A scan of one folder remembers the links the earlier scan saw pointing into it.** Such a scan cannot see the rest of the drive. Without this, a link from elsewhere would be forgotten and the folder could turn Safe.
18. **Everything inside a Safe folder is Safe, or the folder is not Safe.** If a Safe folder turns out to hold anything that is not Safe (something to keep, a folder Windows refused, a known location with another verdict), the whole folder becomes Review and names what it holds.

## Review Focus

Inputs the spec implies and a real drive will produce. Each has a test in the task that owns the code.

1. **The scan is stale when the owner confirms**: the proof file was deleted, files were added, the folder became a link, or it is already gone. Expected: refused, nothing moved, told to scan again. Tests in Task 9.
2. **A file inside the folder is in use** (dev server, open browser). Expected: the folder stays whole where it is and is reported skipped; the other items still move. Tests in Tasks 8 and 9.
3. **The app is killed between the journal record and the move, or while emptying.** Expected: the next start settles it from the journal; nothing is lost, nothing is recorded as held that is not there. Tests in Task 8.
4. **The original place is taken, or its parent is gone, at Undo** (a reinstall recreated `node_modules`). Expected: never overwritten and clearly reported; missing parent folders are recreated. Tests in Task 8.
5. **Paths longer than 260 characters and names that are not valid Unicode.** Expected: removed and put back exactly. Tests in Task 8.

Also pinned, because each would be a wrong Safe or a wrong delete: a full project layout inside an installed program (Task 3), a link from another project (Task 4), a junction inside a held item when emptying (Task 8), a holding folder replaced by a link (Task 8).

---

## File structure

```
crates/memoger-core/src/
  rules.rs        NEW  Verdict, RuleId, the one RULES table, proof checks      (Task 1)
  category.rs          + Category::Holding                                     (Task 2)
  zone.rs              + Zone.rule, OwnerKind::Memoger, cloud roots, claims    (Task 2)
  detect/*             rule per location, programs' publishers, sync roots     (Task 2)
  verdict.rs      NEW  judges every item when a scan finishes                  (Tasks 3, 4)
  index.rs             carries rules, hard-link groups, Frees, gone marks      (Tasks 3, 4, 5)
  scan.rs              reads CACHEDIR.TAG signatures                           (Task 3)
  frees.rs        NEW  Frees for a selection, where shared files also live     (Task 5)
  query.rs             verdict sort, filter, group and the Roots scope         (Task 6)
  explain.rs      NEW  reason, proof, way back and owner evidence in words     (Task 7)
  winfs.rs             + rename_no_replace, link_count, is_elevated            (Tasks 5, 8)
  holding.rs      NEW  the holding area and its journal                        (Task 8)
  remove.rs       NEW  read again, then move                                   (Task 9)
  fixtures.rs          + judged_index, Tree::finish_at, Tree::tag
crates/memoger-core/tests/
  holding.rs  remove.rs                                             NEW, real temporary folders
src-tauri/src/
  dto.rs ops.rs commands.rs state.rs lib.rs                         six new commands (Task 10)
src/
  types.ts api.ts useMemoger.ts
  components/VerdictMark.tsx   NEW                                  (Task 11)
  components/ItemList.tsx ListControls.tsx DetailPanel.tsx          (Task 11)
  components/Dialog.tsx RemovalTray.tsx RemovalReview.tsx   NEW     (Task 12)
  components/HoldingArea.tsx   NEW, TopStrip.tsx                    (Task 13)
  lockdown.test.ts             NEW                                  (Task 12)
```

`index.rs` is already the largest file. Nothing new is written into it beyond storage and accessors: the judging lives in `verdict.rs`, the selection arithmetic in `frees.rs`.

---

### Task 1: The rule table and the proofs

**Files:**
- Create: `crates/memoger-core/src/rules.rs`
- Modify: `crates/memoger-core/src/lib.rs` (add `pub mod rules;`)

**Interfaces:**
- Produces (all `Serialize`, camelCase; `Verdict` and `Place` also `Deserialize`):

```rust
pub enum Verdict { Safe, Review, Keep }

#[repr(u8)]
pub enum RuleId {
    // Review
    Default, YourFiles, CloudSynced, Leftover, Unverified, LinkedInto, HoldsUnsafe, Unread, Temp, Link,
    // Keep
    System, RecycleBin, HoldingArea, ProgramsRoot, InstalledProgram, InstalledGame, ProgramData,
    StoreAppData, ToolHome, BrowserProfile,
    // Safe
    NodeModules, CargoTarget, NextBuild, TurboCache, DotnetOutput, PyCache, PackageCache,
    CacheDirTag, TempOld, BrowserCache, CrashDumps,
}
impl RuleId {
    pub const ALL: [RuleId; 31];
    pub fn from_u8(value: u8) -> RuleId;      // an unknown value is Default
    pub fn verdict(self) -> Verdict;
    pub fn blocks_safe(self) -> bool;         // every Keep rule, and CloudSynced
    pub fn is_build_output(self) -> bool;     // NodeModules, CargoTarget, NextBuild, TurboCache, DotnetOutput, PyCache
}

pub enum Place { InstalledApps, Storage, RecycleBin }

pub struct Rule {
    pub id: RuleId,
    pub verdict: Verdict,
    /// For maintainers: what it matches and the proof it needs.
    pub matches: &'static str,
    /// Shown to the owner. May hold `{owner}` and `{program}`.
    pub reason: &'static str,
    /// Safe only: how it comes back and what that costs. May hold `{owner}`, `{command}`, `{folder}`.
    pub comes_back: &'static str,
    /// Keep only: the Windows place that removes it properly.
    pub place: Option<Place>,
}
pub const RULES: &[Rule];
pub fn rule(id: RuleId) -> &'static Rule;

/// What a folder's listing says, from names alone. Letter case is ignored.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Markers {
    pub package_json: bool,
    /// pnpm-lock.yaml, package-lock.json, npm-shrinkwrap.json, yarn.lock, bun.lock or bun.lockb
    pub lockfile: Option<&'static str>,
    pub git: bool,
    pub cargo_toml: bool,
    pub csproj: Option<String>,
    pub turbo_json: bool,
    pub obj: bool,              // a folder named obj
    pub rustc_info: bool,       // .rustc_info.json
    pub cache_tag: bool,        // a file named CACHEDIR.TAG
    pub pyvenv_cfg: bool,       // pyvenv.cfg: the folder is a Python virtual environment
    pub only_pyc: bool,         // not empty, and every entry is a *.pyc or *.pyo file
    pub project_marker: bool,   // any name zone::is_project_marker accepts
}
impl Markers { pub fn from_names<'a>(entries: impl Iterator<Item = (&'a str, bool)>) -> Markers; } // (name, is a folder)

/// The Safe rule for a folder called `name`, if its proof holds. `beside` is the listing of the
/// folder that holds it, `inside` its own listing, `in_repo` whether the holder is in a git repository.
pub fn build_output(name: &str, beside: &Markers, inside: &Markers, in_repo: bool) -> Option<RuleId>;
pub fn install_command(lockfile: Option<&str>) -> &'static str;
/// True when `head` starts with the 43 bytes "Signature: 8a477f597d28d172789f06886806bc55".
pub fn is_cache_tag(head: &[u8]) -> bool;
```

- The proofs `build_output` applies. "Versioned" means `beside.lockfile.is_some() || beside.git || in_repo`.

| Folder name | Proof | Rule |
|---|---|---|
| `node_modules` | `package.json` beside, and versioned | NodeModules |
| `target` | `Cargo.toml` beside, and `.rustc_info.json` or `CACHEDIR.TAG` inside | CargoTarget |
| `.next` | `package.json` beside, and versioned | NextBuild |
| `.turbo` | `package.json` or `turbo.json` beside, and versioned | TurboCache |
| `obj` | a `*.csproj` beside | DotnetOutput |
| `bin` | a `*.csproj` beside, and `obj` beside | DotnetOutput |
| `__pycache__` | `inside.only_pyc` | PyCache |

- The table, with the exact copy. `comes_back` is empty unless the verdict is Safe.

| Rule | Verdict | Reason shown | Comes back / place |
|---|---|---|---|
| Default | Review | Nothing Memoger knows vouches for removing this. The facts are below; you decide. | |
| YourFiles | Review | Your own files. Memoger cannot see inside files, so it cannot know whether something else refers to this, such as an editing project that uses this footage. | |
| CloudSynced | Review | Inside a folder that syncs to the cloud. Removing it here also removes it from the cloud and from your other devices. To free the disk and keep the file, right-click it in File Explorer and choose Free up space. | |
| Leftover | Review | No installed program claims this. It may hold saves, licences or settings. | |
| Unverified | Review | Looks like a cache or report folder of {owner}, but Memoger has not confirmed this location in its maker's own documentation, so it does not call it safe. | |
| LinkedInto | Review | A link somewhere else on the drive points into this, so something depends on it. | |
| HoldsUnsafe | Review | Something inside it is not safe to remove. | |
| Unread | Review | Windows did not let Memoger read all of this, so it cannot judge it. | |
| Temp | Review | Temporary files that were created or changed in the last seven days, or are part of something that was. A running program or a waiting installer may still need them. | |
| Link | Review | A link to another place. It takes no space, and Memoger never removes or follows links. | |
| System | Keep | Part of Windows. Removing it can stop Windows from starting or updating. | Storage |
| RecycleBin | Keep | The Windows Recycle Bin: things you deleted by hand. Memoger leaves it alone. | RecycleBin |
| HoldingArea | Keep | Things Memoger moved here for you. Put them back, or delete them for good, from the Holding area screen. | |
| ProgramsRoot | Keep | Windows keeps installed programs and their data in this folder. | |
| InstalledProgram | Keep | {owner} is installed here. Removing files by hand breaks it; uninstall it instead. | InstalledApps |
| InstalledGame | Keep | {owner} is installed here. Uninstall it from its launcher or from Windows. | InstalledApps |
| ProgramData | Keep | Looks like the data of an installed program ({program}), matched by name. It can hold settings, saves and licences that program needs. | InstalledApps |
| StoreAppData | Keep | Data of an app from the Microsoft Store. Windows removes it when the app is uninstalled. | InstalledApps |
| ToolHome | Keep | {owner}'s own folder: the tool itself, what was installed with it, and its settings. | |
| BrowserProfile | Keep | {owner}'s profile: bookmarks, passwords, history and extensions. | |
| NodeModules | Safe | Installed packages of a project. Nothing in it is written by hand. | `{command}` in {folder} brings it back. Needs internet unless the packages are still in the local store. |
| CargoTarget | Safe | What cargo built for this project. | `cargo build` rebuilds it. That takes build time, and no internet while the crates are still cached. |
| NextBuild | Safe | What Next.js built for this project. Next.js deletes and rewrites it itself. | `next build` or `next dev` rebuilds it. |
| TurboCache | Safe | Turborepo's saved task results for this project. | Turborepo fills it again as tasks run. Those runs are slower the first time. |
| DotnetOutput | Safe | What the .NET build produced for this project. | `dotnet build`, or building in Visual Studio, recreates it. |
| PyCache | Safe | Compiled copies Python keeps of the code beside it. | Python recreates it the next time the code runs. |
| PackageCache | Safe | {owner}'s download cache. | {owner} downloads these again the next time a project needs them. Needs internet, and the first install or build afterwards is slower. |
| CacheDirTag | Safe | The program that made this folder marked it as a cache (it holds a CACHEDIR.TAG file). | That program recreates what it needs. Its first run afterwards may be slower. |
| TempOld | Safe | Temporary files nothing has created or changed for more than seven days. | They do not come back, and nothing should need them. A file still in use refuses to move and is left where it is. |
| BrowserCache | Safe | {owner}'s cache of pages it has already loaded. | {owner} downloads pages again as you browse, a little slower the first time. Close {owner} first, or Windows will refuse the move. |
| CrashDumps | Safe | Memory snapshots Windows saved when a program crashed. | They do not come back. They are only useful to a developer looking into that crash. |

- [ ] **Step 1: Branch, only after the go-ahead in "Hold before building".** `git switch -c step2-know-what-is-safe` from the new `main`. Run the three test commands and note the new baseline. Commit this plan as `docs: step 2 plan` and apply the graphify rule.

- [ ] **Step 2: Write the failing tests** (unit tests in `rules.rs`). `m(names)` builds `Markers` from file names; a name ending in `/` is a folder.

```rust
#[test] fn every_rule_id_has_exactly_one_row()        // RULES.len() == 31; rule(id).id == id for every RuleId::ALL; from_u8(id as u8) == id
#[test] fn the_table_is_complete()                    // every reason is non-empty; comes_back is non-empty exactly when verdict == Safe;
                                                      // place.is_some() only when verdict == Keep; rule(id).verdict == id.verdict()
#[test] fn keep_and_cloud_block_safe()                // blocks_safe() is true for every Keep rule and CloudSynced, false for all others
#[test] fn node_modules_needs_package_json_and_a_lockfile_or_git() {
    let none = Markers::default();
    assert_eq!(build_output("node_modules", &m(&["package.json", "pnpm-lock.yaml"]), &none, false), Some(RuleId::NodeModules));
    assert_eq!(build_output("node_modules", &m(&["package.json", ".git/"]), &none, false), Some(RuleId::NodeModules));
    assert_eq!(build_output("node_modules", &m(&["package.json"]), &none, true), Some(RuleId::NodeModules));
    assert_eq!(build_output("node_modules", &m(&["package.json"]), &none, false), None);     // near miss: not versioned
    assert_eq!(build_output("node_modules", &m(&["pnpm-lock.yaml"]), &none, true), None);    // near miss: no package.json
    assert_eq!(build_output("node_modules2", &m(&["package.json", "yarn.lock"]), &none, false), None);
}
#[test] fn target_needs_cargo_toml_and_cargos_own_files()   // beside Cargo.toml + inside .rustc_info.json -> CargoTarget; inside CACHEDIR.TAG -> CargoTarget;
                                                            // inside notes.txt -> None; beside pom.xml + inside .rustc_info.json -> None
#[test] fn next_needs_a_versioned_package_json()            // .next: as node_modules; without package.json -> None
#[test] fn turbo_needs_a_versioned_project()                // .turbo beside turbo.json + .git/ -> TurboCache; beside turbo.json alone, not in a repo -> None
#[test] fn bin_and_obj_need_a_csproj()                      // obj beside App.csproj -> DotnetOutput; bin beside App.csproj + obj/ -> DotnetOutput;
                                                            // bin beside App.csproj without obj -> None; bin beside package.json + obj/ -> None
#[test] fn pycache_holds_only_compiled_files()              // inside a.cpython-312.pyc -> PyCache; inside a.pyc + notes.txt -> None; inside nothing -> None;
                                                            // inside a folder named x.pyc/ -> None
#[test] fn names_match_whatever_the_letter_case()           // "Node_Modules" beside "PACKAGE.JSON" + "Yarn.Lock" -> NodeModules
#[test] fn the_cache_tag_signature_is_exact()               // is_cache_tag(b"Signature: 8a477f597d28d172789f06886806bc55\n# x") is true;
                                                            // one wrong hex digit, 42 bytes, or a leading space is false
#[test] fn install_command_follows_the_lockfile()           // pnpm-lock.yaml -> "pnpm install"; package-lock.json and npm-shrinkwrap.json -> "npm install";
                                                            // yarn.lock -> "yarn install"; bun.lock and bun.lockb -> "bun install"; None -> "your package manager's install command"
```

- [ ] **Step 3: Run.** `cargo test -p memoger-core rules`. Expected: FAIL to compile.

- [ ] **Step 4: Implement `rules.rs`.** `RULES` is one `const` array in `RuleId` order; `rule(id)` indexes it.

- [ ] **Step 5: Run.** Same command. Expected: PASS, 12 tests.

- [ ] **Step 6: Commit** as `feat(core): the rule table and the proofs a Safe verdict needs`.

---

### Task 2: Known locations name their rule

**Files:**
- Modify: `crates/memoger-core/src/category.rs`, `zone.rs`, `detect/locations.rs`, `detect/programs.rs`, `detect/games.rs`, `detect/mod.rs`
- Modify (struct literals only): the `zone(...)` test helpers in `index.rs` and `zone.rs`

**Interfaces:**
- Consumes: `RuleId`, `rule` (Task 1).
- Produces:

```rust
// category.rs
pub enum Category { /* the twelve */, Holding }          // COUNT = 13; ALL has 13; file_type_category never returns Holding

// zone.rs
pub enum OwnerKind { /* the six */, Memoger }
pub const HOLDING_DIR: &str = "Memoger Holding";
pub struct Zone { /* as before */ pub rule: RuleId }
pub struct Env { /* as before, minus one_drive */ pub cloud_roots: Vec<PathBuf> }   // from OneDrive, OneDriveConsumer, OneDriveCommercial; no duplicates
/// Lowercase letters and digits only: "Brave Software, Inc." -> "bravesoftwareinc".
pub fn squash(text: &str) -> String;
impl Classifier {
    /// Each claim: (a program's name or publisher, the name to show).
    pub fn with_claims(self, claims: Vec<(String, String)>) -> Self;
    /// The installed program a folder name matches: the squashed folder name has at least three
    /// characters and a squashed claim starts with it.
    pub fn claimed_by(&self, folder: &str) -> Option<&str>;
}

// detect/programs.rs
pub struct InstalledProgram { pub name: String, pub publisher: Option<String>, pub install_location: Option<PathBuf> }

// zone.rs: Classifier also derives Clone (Task 9 hands a copy to each re-read)

// detect/mod.rs
/// Folders registered with Windows as cloud sync roots. Never fails.
pub fn sync_roots() -> Vec<PathBuf>;
/// Everything a scan needs to know about this PC: every zone, and the program names that claim folders.
pub fn classifier(env: &Env) -> Classifier;
```

- `sync_roots` reads every `UserSyncRoots` value under `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager\<provider>`. OneDrive is not always registered there (checked), so the environment variables matter too.
- `classifier` is `Classifier::new(detect_zones(env)).with_claims(...)`, one claim per program name and one per publisher. `detect_zones` adds a zone per `sync_roots()` path with the same shape as a cloud row. `ops.rs` and `examples/scan.rs` call `classifier(&env)` in place of `Classifier::new(detect_zones(&env))`.
- `program_zones` rows get `InstalledProgram`, or `InstalledGame` when the category is Games. `game_zones` rows get `InstalledGame`.
- The locations table gains a `rule` column and a `docs` column (the URL the location was confirmed on). `{...}` as in step 1.

| Location | Rule | Confirmed on |
|---|---|---|
| `{user}` (the profile itself) | Default | |
| `{windows}` and the eight system folders at `{drive}` | System | |
| `{drive}$Recycle.Bin` | RecycleBin | |
| `*\Memoger Holding` (any drive; category Holding, owner "Memoger", kind Memoger) | HoldingArea | |
| each Program Files, `{program_data}`, `{local}`, `{roaming}`, `LocalLow`, `{local}\Programs` | ProgramsRoot | |
| `{local}\Packages` | StoreAppData | |
| `*\Games`, `*\XboxGames` | Default | |
| `.cargo`, `.rustup`, `.gradle`, `{roaming}\npm`, `{local}\pnpm`, `{local}\pip`, `{local}\Yarn` | ToolHome | |
| `.cargo\registry`, `.cargo\git` | PackageCache | doc.rust-lang.org/cargo/guide/cargo-home.html ("you can always remove any part of the cache") |
| `.nuget\packages`, `{local}\NuGet\v3-cache`, `{local}\NuGet\plugins-cache` | PackageCache | learn.microsoft.com/en-us/nuget/consume-packages/managing-the-global-packages-and-cache-folders |
| `.gradle\caches`, `.gradle\wrapper\dists` | PackageCache | docs.gradle.org/current/userguide/directory_layout.html |
| `{local}\npm-cache` | PackageCache | docs.npmjs.com/cli/v11/commands/npm-cache ("self-healing") |
| `{local}\pnpm\store`, `{local}\pnpm-cache` | PackageCache | pnpm.io/settings/store, pnpm.io/settings/other, pnpm.io/cli/store ("pnpm will download them again") |
| `.bun\install\cache` | PackageCache | bun.sh/docs/install/cache |
| `go\pkg\mod` | PackageCache | go.dev/ref/mod (module cache; removed with `go clean -modcache`) |
| `{local}\pip\Cache` | PackageCache | pip.pypa.io/en/stable/topics/caching/ |
| `{local}\Yarn\Cache`, `{local}\Yarn\Berry\cache` | Unverified | not stated by Yarn's pages |
| `{local}\Temp` | Temp | |
| `{local}\CrashDumps` | CrashDumps | learn.microsoft.com/en-us/windows/win32/wer/collecting-user-mode-dumps |
| `{local}\Microsoft\Windows\WER`, `{program_data}\Microsoft\Windows\WER` | Unverified | not stated by Microsoft's pages |
| Chrome, Edge, Brave: `User Data\*\Cache`, `\*\Code Cache`, `\*\GPUCache` | BrowserCache | chromium.googlesource.com/chromium/src/+/main/docs/user_data_dir.md (see decision 6) |
| NEW: Chrome, Edge, Brave `User Data`; `{roaming}\Mozilla\Firefox\Profiles`, `{local}\Mozilla\Firefox\Profiles` (category Apps, owner the browser, kind Program) | BrowserProfile | |
| `{local}\Mozilla\Firefox\Profiles\*\cache2` | Unverified | Mozilla's pages did not load |
| Documents, Downloads, Desktop, Pictures, Videos, Music | YourFiles | |
| each of `env.cloud_roots` (owner You, no category) | CloudSynced | |

The step 1 row `{local}\NuGet` is replaced by its two cache folders. Windows often moves Documents and Pictures into OneDrive (`%USERPROFILE%\OneDrive\Documents`); the cloud row is what covers them then.

- [ ] **Step 1: Write the failing tests.**

```rust
// category.rs
#[test] fn holding_is_a_thirteenth_bucket()           // Category::COUNT == 13 == ALL.len(); ALL[12] == Holding; file_type_category("x.mp4") != Holding

// zone.rs
#[test] fn folder_names_are_matched_to_installed_programs() {
    let c = Classifier::new(vec![]).with_claims(vec![
        ("Docker Desktop".into(), "Docker Desktop".into()), ("Google LLC".into(), "Google Chrome".into()),
        ("Brave Software Inc".into(), "Brave".into()),
    ]);
    assert_eq!(c.claimed_by("Docker"), Some("Docker Desktop"));
    assert_eq!(c.claimed_by("google"), Some("Google Chrome"));          // by publisher
    assert_eq!(c.claimed_by("BraveSoftware"), Some("Brave"));           // spaces do not matter
    assert_eq!(c.claimed_by("Go"), None);                               // too short to mean anything
    assert_eq!(c.claimed_by("Zed"), None);
}
#[test] fn cloud_roots_come_from_every_onedrive_variable_once()   // a helper taking the three values: two equal paths in different case give one root

// detect/locations.rs
#[test] fn every_location_names_its_rule()            // one assertion per row of the table above, through find(&z, path).rule
#[test] fn every_safe_location_cites_its_documentation()   // for every TABLE row whose rule(row.rule).verdict == Safe: !row.docs.is_empty()
#[test] fn the_profile_around_a_browser_cache_is_keep()    // "...\Google\Chrome\User Data" is BrowserProfile, category Apps, owner "Chrome"
#[test] fn caches_not_confirmed_in_documentation_are_not_safe()   // Yarn\Cache, Yarn\Berry\cache, Firefox cache2 and both WER folders are Unverified
#[test] fn nuget_is_narrowed_to_the_folders_its_documentation_names()   // v3-cache and plugins-cache are PackageCache; no zone at {local}\NuGet
#[test] fn the_holding_area_is_known_on_any_drive()   // zone_at(r"D:\Memoger Holding"): rule HoldingArea, category Holding, owner kind Memoger
#[test] fn cloud_folders_are_never_your_ordinary_files()   // env.cloud_roots = [C:\Users\b\OneDrive]: that zone is CloudSynced, owner kind You

// detect/programs.rs and games.rs
#[test] fn program_and_game_zones_name_their_rule()   // Docker Desktop zone: InstalledProgram; C:\Games\Cyberpunk 2077: InstalledGame; a Steam game zone: InstalledGame
#[test] fn installed_programs_carry_their_publisher() // read_installed_programs() has at least one entry with publisher.is_some()

// detect/mod.rs
#[test] fn sync_roots_and_the_classifier_never_fail() // let _ = sync_roots(); classifier(&Env::from_process()).claimed_by("Microsoft").is_some()
```

Update the step 1 tests that set `env.one_drive` to use `cloud_roots`, and add `rule: RuleId::Default` to the `zone(...)` test helpers.

- [ ] **Step 2: Run.** `cargo test -p memoger-core`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** `Row` gains `rule: RuleId` and `docs: &'static str`; the `row`, `programs` and `yours` helpers take the rule. `Base::OneDrive` becomes `Base::Cloud`, one zone per `env.cloud_roots` entry.

- [ ] **Step 4: Run.** `cargo test -p memoger-core`. Expected: PASS (the step 1 tests still pass).

- [ ] **Step 5: Commit** as `feat(core): every known location names its rule and its documentation`.

---

### Task 3: A verdict on every item

**Files:**
- Create: `crates/memoger-core/src/verdict.rs`
- Modify: `crates/memoger-core/src/index.rs`, `scan.rs`, `fixtures.rs`, `lib.rs`, `examples/scan.rs`, `tests/scan.rs`
- Modify: `src-tauri/src/ops.rs` (call `classifier(&env)`)

**Interfaces:**
- Consumes: Tasks 1 and 2.
- Produces:

```rust
// index.rs
pub struct NodeInfo { /* as before */ pub verdict: Verdict }
impl IndexBuilder {
    /// The folder holds a CACHEDIR.TAG file with the standard signature.
    pub fn mark_cache_tagged(&mut self, dir: NodeId);
    pub fn finish(self, shared_stores: &[PathBuf], now_ms: i64) -> Index;      // now_ms is new
}
impl Index {
    pub fn rule(&self, id: NodeId) -> Option<RuleId>;
    /// The installed program whose name matched this item's owner, when the owner is by name only.
    pub fn claimed_by(&self, id: NodeId) -> Option<&str>;
    /// The folder whose own project file or `.git` makes this item's project.
    pub fn project_root(&self, id: NodeId) -> Option<NodeId>;
}
pub struct Inherited { /* as before, private */ }   // also carries the rule the folder hands down, and the rule it was given itself

// scan.rs
pub struct ScanOptions { /* as before */ pub now_ms: i64 }   // Default: the system clock

// verdict.rs
/// Gives every item its rule. Called by IndexBuilder::finish after sizes are settled.
pub(crate) fn judge(arena: &mut Arena, now_s: u32);

// fixtures.rs
impl Tree {
    pub fn tag(&mut self, dir: &str) -> &mut Tree;                         // mark_cache_tagged
    pub fn finish_at(self, shared_stores: &[&str], now_ms: i64) -> Index;  // finish() is finish_at(.., 0)
}
pub fn ruled(path: &str, rule: RuleId) -> Zone;   // a zone with that rule, no category, no owner
pub fn project(t: &mut Tree, root: &str);         // lists root with package.json, pnpm-lock.yaml and node_modules\x\index.js (100 bytes)
/// A small judged drive for later tasks:
/// C:\code\app\{package.json 1, pnpm-lock.yaml 1, src\main.ts 10, node_modules\x\index.js 100}   Review, Safe inside node_modules
/// C:\Windows\notepad.exe 50                                                                    Keep (zone, rule System)
/// C:\media\clip.mp4 500                                                                        Review
/// C:\j -> D:\elsewhere                                                                         a link
pub fn judged_index(now_ms: i64) -> Index;
```

- What the builder carries: `Ctx` gains `rule`. Entering a zone sets it to the zone's rule. Below a zone it is inherited, with one exception: a folder directly inside a `child_owner` folder whose rule is `ProgramsRoot` gets `ProgramData` when `classifier.claimed_by(name)` is some (remember the program's name for `Index::claimed_by`), otherwise `Leftover`. `IndexBuilder::new` already walks the folders above a scan's root through the same code, so a scan that starts below a known location still knows it.
- A scan of one folder of an earlier scan: `Index::inherited` hands down the rule that folder carries and the rule it was given. The root of the new scan takes the earlier rule as its own when that rule is Safe and is not `TempOld` (its proof was beside it, out of the new scan's sight; `TempOld` is judged again from the dates). In every other case the root is judged like any item, from the rule it carries.
- What the scanner adds: after a worker lists a folder, if the listing holds a file named `CACHEDIR.TAG` whose attributes carry none of OFFLINE (0x1000), RECALL_ON_OPEN (0x40000), RECALL_ON_DATA_ACCESS (0x400000), it reads that file's first 43 bytes and reports `is_cache_tag`; the collector calls `mark_cache_tagged`. This is the only file content the scanner ever reads.
- **The order `judge` applies, first match wins.** `base` is the rule the item's folder carries (for a file or link, its parent's). Items are visited parents first.
  1. A link: its parent's final rule when that rule is Keep or Safe; otherwise `Link`.
  2. A file at a drive root named in `SYSTEM_ROOT_FILES`: `System`.
  3. `base.blocks_safe()`: `base`. Keep beats Safe, and nothing in a cloud folder is Safe.
  4. `base` is `Temp`: the Temp folder itself (the known location's own folder) stays `Temp`. Anything below it is `TempOld` when neither it nor anything in it, at any depth, was created or modified after `now - 7 days` and nothing in it is unreadable; otherwise `Temp`.
  5. A folder Windows refused to list: `Unread`.
  6. `base` is any other rule than `Default`, `YourFiles` or `Leftover` (a known location): `base`.
  7. The parent's final verdict is Safe: the parent's rule. Everything inside a rebuildable folder goes with it.
  8. A folder for which `build_output(name, markers of its parent's listing, markers of its own listing, parent is in a repository)` gives a rule, whose parent's owner is a confirmed project, and whose own owner is that same owner: that rule.
  9. A folder marked cache-tagged that is not a known location's own folder, not a drive root, and whose own listing holds no project marker and no `pyvenv.cfg`: `CacheDirTag`.
  10. Otherwise `base`.
- Then one correction, which makes decision 18 true. For every item that is not Safe while its parent is: take the topmost Safe folder around it (walk up while the parent is Safe) and rewrite that whole folder, links included, to `Unread` when the item is a folder Windows refused, otherwise to `HoldsUnsafe`. Up to five such items per folder are remembered as its witnesses for Task 7.

- [ ] **Step 1: Write the failing tests** in `verdict.rs`. `v(&i, path)` returns `(Verdict, RuleId)`.

```rust
#[test] fn default_is_review()                              // C:\stuff\a.bin: (Review, Default)
#[test] fn node_modules_in_a_project_is_safe()              // project(C:\code\app): node_modules and node_modules\x\index.js are (Safe, NodeModules);
                                                            // C:\code\app and its package.json are (Review, Default)
#[test] fn node_modules_without_proof_is_review()           // no package.json beside it; package.json with no lockfile and no .git anywhere
#[test] fn a_part_of_a_repository_proves_its_node_modules() // C:\mono {.git, package.json}; packages\web {package.json, node_modules}: Safe, no lockfile beside
#[test] fn every_build_output_rule_has_a_pass_and_a_near_miss()   // table-driven: target, .next, .turbo, obj, bin, __pycache__, each inside a project
                                                                  // with its proof (Safe) and with one proof file taken away (Review)
#[test] fn an_installed_program_with_a_project_layout_stays_keep() // zone C:\Program Files\Foo (InstalledProgram) holding resources\app
                                                                  // {package.json, package-lock.json, node_modules}: node_modules is (Keep, InstalledProgram)
#[test] fn an_unclaimed_program_folder_with_a_project_layout_is_not_safe()   // under a ProgramsRoot zone with no claim: (Review, Leftover)
#[test] fn a_claimed_program_folder_is_keep()               // claims hold "Docker Desktop": C:\L\Docker\data.vhdx is (Keep, ProgramData), claimed_by == "Docker Desktop"
#[test] fn a_known_cache_is_safe_inside_a_keep_profile()    // zones C:\L\Chrome\User Data (BrowserProfile) and ...\User Data\*\Cache (BrowserCache):
                                                            // Default\Cache\f is Safe; Default\Bookmarks is Keep
#[test] fn a_package_cache_is_safe_and_the_tool_around_it_is_keep()   // .cargo ToolHome, .cargo\registry PackageCache
#[test] fn known_safe_locations_are_safe_and_their_neighbours_are_not()   // zones as in Task 2 under C:\L (ProgramsRoot): CrashDumps\a.dmp is (Safe, CrashDumps),
                                                                      // CrashDumpsOld\a.dmp is (Review, Leftover), Yarn\Cache\x is (Review, Unverified)
#[test] fn a_cache_tag_makes_a_folder_safe_where_nothing_forbids_it() // tagged C:\x\cache: (Safe, CacheDirTag); tagged folder under an InstalledProgram zone: Keep;
                                                                      // tagged zone folder itself: Review; tagged folder holding package.json: Review
#[test] fn a_tagged_python_environment_is_not_safe()                  // tagged C:\code\app\.venv holding pyvenv.cfg: (Review, Default)
#[test] fn a_cargo_target_is_named_as_such_not_as_a_tagged_cache()    // a project's target with Cargo.toml beside and CACHEDIR.TAG inside, tagged: (Safe, CargoTarget)
#[test] fn nothing_in_a_cloud_folder_is_safe()              // zone C:\Users\b\OneDrive (CloudSynced): a project there with full proof, and a tagged folder: (Review, CloudSynced)
#[test] fn your_folders_are_review_and_a_project_in_them_keeps_its_build_output()  // Downloads\clip.mp4: (Review, YourFiles); project(Downloads\app): node_modules Safe
#[test] fn temp_files_untouched_for_seven_days_are_safe()   // finish_at(.., NOW): Temp\old.tmp (created and modified 8 days ago) TempOld;
                                                            // Temp\new.tmp (1 day) Temp; Temp\copied.tmp (modified 30 days ago, created today) Temp;
                                                            // Temp\dir with one new file deep inside: Temp, and its old sibling file TempOld; Temp itself Temp
#[test] fn an_unreadable_folder_is_never_judged()           // marked unreadable: (Review, Unread); one inside node_modules turns the whole node_modules Unread;
                                                            // one under a System zone stays Keep
#[test] fn something_unsafe_inside_stops_a_safe_folder()    // a project's bin (with proof) holding an InstalledProgram zone: bin is (Review, HoldsUnsafe), the program Keep;
                                                            // the same with an Unverified zone inside: (Review, HoldsUnsafe)
#[test] fn everything_inside_a_safe_folder_is_safe()        // over every fixture of this file: no item is not Safe while its parent is Safe
#[test] fn a_link_alone_is_review_and_goes_with_a_safe_folder()   // C:\j: (Review, Link); a link inside node_modules: Safe
#[test] fn files_windows_keeps_at_the_drive_root_are_keep() // C:\pagefile.sys: (Keep, System)
#[test] fn the_holding_area_is_keep()                       // zone *\Memoger Holding: everything inside is (Keep, HoldingArea), category Holding
#[test] fn a_folder_scanned_alone_keeps_its_verdict()       // inherited(node_modules\x) into IndexBuilder::inheriting: its files are (Safe, NodeModules)
#[test] fn a_temp_folder_scanned_alone_is_judged_again_from_the_dates()   // Temp\dir was TempOld; scanned alone with a file created today inside: (Review, Temp)
#[test] fn a_review_folder_scanned_alone_does_not_turn_safe()   // inherited(C:\media) into a new scan: still (Review, Default); a project folder
                                                                // scanned alone still proves its node_modules from its own listing
#[test] fn judged_index_is_as_documented()                  // the four verdicts in the judged_index comment hold
```

  And in `tests/scan.rs`, on a real temporary folder:

```rust
#[test] fn a_valid_cache_tag_is_read_and_a_wrong_one_is_not()   // c1\CACHEDIR.TAG holds the signature, c2\CACHEDIR.TAG holds "hello": c1 is Safe, c2 Review
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core verdict`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** `Arena`, `Dir`, `Ctx` and the fields `judge` reads become `pub(crate)`. The rules are one byte per item beside the node list (about 8 MB on this drive); `Node` stays 48 bytes. New flag bits: cache-tagged `0b10_0000`, gone `0b100_0000` (used in Task 9). `examples/scan.rs` additionally prints bytes and item count per verdict and per rule.

- [ ] **Step 4: Run.** `cargo test --workspace`. Expected: PASS. `cargo run -p memoger-core --release --example scan -- .` prints `node_modules` and `target` of this repository under Safe.

- [ ] **Step 5: Commit** as `feat(core): a verdict on every item, with Keep beating Safe`.

---

### Task 4: Links that point in

**Files:**
- Modify: `crates/memoger-core/src/verdict.rs`, `index.rs`

**Interfaces:**
- Consumes: Task 3.
- Produces:

```rust
/// One thing that cost a folder its Safe verdict.
pub struct Witness { pub path: String, /** Where it points, for a link. */ pub target: Option<String> }

impl Index {
    /// What cost the folder around this item its Safe verdict: the links that point into it
    /// (rule LinkedInto), the folders that could not be read (Unread) or the items that are
    /// not safe (HoldsUnsafe). At most five.
    pub fn witnesses(&self, id: NodeId) -> &[Witness];
    /// The links outside this item that point at it or into it: at most `limit` of them, and
    /// how many there are in all. Includes the ones an earlier scan handed down.
    pub fn links_into(&self, id: NodeId, limit: usize) -> (Vec<Witness>, usize);
}
// Inherited also carries (link, target) for every link outside the folder that points into it,
// except the ones the exception below covered in that scan. The new index keeps them.
```

- The pass, run by `judge` after Task 3's corrections, against the verdicts as they stand before any link correction:
  1. Collect the topmost Safe items by lowercase path.
  2. For each link with a target: make the target absolute (a relative one is taken from the link's own folder, `..` resolved by text). Find a collected Safe folder among the target's own path and the folders above it. None: the link changes nothing.
  3. The link sits inside that same folder: it goes with it, nothing changes.
  4. The exception of spec rule 4: the link sits inside another Safe folder, both folders carry a build-output rule, and both have the same project as owner: nothing changes.
  5. Otherwise the folder and everything in it becomes `LinkedInto`, and the link is its witness.
  6. A link handed down by an earlier scan is outside this scan by definition: it goes through step 2 and then straight to step 5.
- It must stay fast on a drive where pnpm has made hundreds of thousands of links: one map lookup per folder of the target's path, never a walk through a folder's children.

- [ ] **Step 1: Write the failing tests** in `verdict.rs`.

```rust
#[test] fn a_link_from_elsewhere_downgrades()            // C:\other\j -> C:\code\app\node_modules\x: node_modules and all in it are (Review, LinkedInto);
                                                         // witnesses(node_modules) == [Witness { path: C:\other\j, target: Some(C:\code\app\node_modules\x) }]
#[test] fn a_folder_scanned_alone_remembers_links_from_outside()   // that fixture: inherited(C:\code\app) into a new scan of app alone, which holds no link:
                                                         // node_modules is still (Review, LinkedInto) with the same witness
#[test] fn the_workspace_exception_survives_a_folder_scan()   // the workspace fixture below: C:\mono\node_modules scanned alone stays Safe
#[test] fn links_into_lists_what_points_at_an_item()     // links_into(C:\code\app, 5) == ([the witness above], 1); links_into(C:\media, 5) == ([], 0);
                                                         // a link inside the item itself is not listed
#[test] fn a_link_inside_the_same_folder_does_not_count()   // node_modules\a -> node_modules\.pnpm\a@1: still Safe
#[test] fn the_workspace_exception_holds()               // C:\mono {.git, package.json, node_modules\.pnpm\dep}; packages\web {package.json, node_modules\dep -> C:\mono\node_modules\.pnpm\dep}:
                                                         // both node_modules stay Safe
#[test] fn a_link_from_another_project_still_downgrades()   // the same link from C:\other's node_modules (its own project): mono's node_modules is LinkedInto
#[test] fn a_link_into_a_package_cache_downgrades_it()   // a project's node_modules\x -> the store's links\x: the store is LinkedInto, the node_modules stays Safe
#[test] fn a_relative_link_target_is_resolved()          // link("dep", r"..\..\node_modules\.pnpm\dep") from another project downgrades
#[test] fn a_link_to_a_missing_place_inside_still_counts()  // target ...\node_modules\gone\deeper: downgrades
#[test] fn a_link_into_a_review_or_keep_folder_changes_nothing()
#[test] #[ignore] fn two_hundred_thousand_links_settle_within_two_seconds()   // cargo test --release -- --ignored
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core verdict`. Expected: the new tests FAIL.

- [ ] **Step 3: Implement.** Mark the two limits: `// ponytail: a link on another drive, or one whose target is a volume name, is not seen; resolve volume names if that ever matters`.

- [ ] **Step 4: Run.** `cargo test -p memoger-core verdict` and `cargo test -p memoger-core --release verdict -- --ignored`. Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): a link from elsewhere downgrades Safe to Review`.

---

### Task 5: The Frees figure

**Files:**
- Create: `crates/memoger-core/src/frees.rs`
- Modify: `crates/memoger-core/src/index.rs`, `winfs.rs`, `lib.rs`, `tests/winfs.rs`, `tests/scan.rs`

**Interfaces:**
- Consumes: Tasks 3 and 4.
- Produces:

```rust
// index.rs
pub struct NodeInfo { /* as before */
    /// What removing this row alone gives back: the bytes whose every hard link is inside it.
    pub frees: u64,
    /// What removing every Safe item inside this row would give back. For a Safe row, its frees.
    pub reclaimable: u64,
}
impl Index {
    /// Every other name of the same file in this scan. Empty when the file is not shared.
    pub fn other_names(&self, id: NodeId) -> Vec<NodeId>;
}

// winfs.rs
/// How many names the file has on its volume. Opens the file for attributes only.
pub fn link_count(file: &Path) -> io::Result<u32>;

// frees.rs
/// What removing all of `items` together gives back. An item inside another counts once.
/// `link_count` is `None` for a whole-drive scan, where every name of a file is in the scan.
/// For a scan of one folder it returns each file's real number of names, and a file counts
/// only when all of them are inside the selection.
pub fn frees_together(index: &Index, items: &[NodeId], link_count: Option<&(dyn Fn(&Path) -> Option<u32> + Sync)>) -> u64;

#[derive(Debug, Clone, PartialEq, Serialize)]   // camelCase
pub struct SharedPlace { pub label: String, pub bytes: u64 }
/// Where the files in this row are also linked from, largest first, at most five places. A place
/// is the other name's owner, or the top-level folder it sits in. `partial` is true when the row
/// holds more than 250,000 files and only that many were looked at.
pub fn shared_with(index: &Index, id: NodeId) -> (Vec<SharedPlace>, bool);
```

- How the per-row figures are built, in `finish`, after `judge`: a file that is not shared adds its bytes to its folder; a shared file's bytes are added once, at the lowest folder that holds every one of its names (a parent's id is always lower than its children's, so of two items the one with the higher id steps to its parent until they meet). Folders then sum upward. `reclaimable` is the same sum restricted to Safe files, and a shared file counts only when every one of its names is Safe. A shared file row frees 0; a link frees 0.
- The names of each shared file are kept after `finish` (they were dropped in step 1).

- [ ] **Step 1: Write the failing tests** in `frees.rs`. `store_and_two_projects()` builds: `C:\s\store\f`, `C:\p1\node_modules\f` and `C:\p2\node_modules\f` all with file id 7 and 100 bytes, each project with its proof, the zone `C:\s\store` ruled PackageCache, finished with `&[r"C:\s\store"]`.

```rust
#[test] fn frees_is_the_size_when_nothing_is_shared()        // judged_index: info(node_modules).frees == 100 == disk_size
#[test] fn one_project_alone_frees_almost_nothing() {        // the spec's fixture
    let i = store_and_two_projects();
    assert_eq!(info(&i, r"C:\p1\node_modules").frees, 0);
    assert_eq!(info(&i, r"C:\s\store").frees, 0);
    assert_eq!(info(&i, r"C:\").frees, 100);
    assert_eq!(frees_together(&i, &[id(&i, r"C:\p1\node_modules")], None), 0);
    assert_eq!(frees_together(&i, &[id(&i, r"C:\p1\node_modules"), id(&i, r"C:\p2\node_modules")], None), 0);
    assert_eq!(frees_together(&i, &[id(&i, r"C:\p1\node_modules"), id(&i, r"C:\p2\node_modules"), id(&i, r"C:\s\store")], None), 100);
}
#[test] fn reclaimable_counts_shared_bytes_only_when_every_name_is_safe()   // the fixture: info(C:\).reclaimable == 100;
                                                             // with a fourth name C:\docs\f (Review): info(C:\).reclaimable == 0
#[test] fn reclaimable_counts_only_what_is_safe()            // judged_index: info(C:\code\app).reclaimable == 100, .frees == 112
#[test] fn an_item_inside_another_chosen_item_counts_once()  // frees_together(&[app, app\node_modules]) == frees_together(&[app])
#[test] fn one_item_together_equals_its_own_figure()         // for several rows: frees_together(&[x], None) == info(x).frees
#[test] fn real_link_counts_decide_on_a_folder_scan()        // a file the scan saw once: with link_count -> Some(2) it frees 0, with Some(1) its size
#[test] fn shared_content_names_the_other_places()           // shared_with(p1\node_modules) == ([SharedPlace { label: "pnpm store", bytes: 100 }, ..], false)
#[test] fn other_names_lists_the_other_links()               // other_names(p1\node_modules\f) holds the store's f and p2's f
```

  In `tests/winfs.rs`: `link_count` is 1 for a new file, 2 after `std::fs::hard_link`, and an error for a missing file. In `tests/scan.rs`: scan only folder `a`, where `a\f` is hard-linked to `b\f` outside it; `frees_together(&index, &[root], Some(&|p| link_count(p).ok()))` is 0, and with `None` it is the file's size.

- [ ] **Step 2: Run.** `cargo test -p memoger-core frees`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** Two `u64` per folder (not per file) hold `frees` and `reclaimable`. Mark the limit: `// ponytail: on a whole-drive scan the scan's own hard links are trusted; a link inside a folder Windows refused to list would make Frees too high. Ask Windows for real link counts there too if it ever shows`.

- [ ] **Step 4: Run.** `cargo test --workspace`. Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): the Frees figure, for a row and for a selection together`.

---

### Task 6: Queries by verdict

**Files:**
- Modify: `crates/memoger-core/src/query.rs`, `index.rs`

**Interfaces:**
- Consumes: Tasks 3 to 5.
- Produces:

```rust
pub enum Scope { /* as before */
    /// The topmost items with this verdict: those whose parent has another verdict. Never the scan root.
    Roots { verdict: Verdict },
}
pub enum GroupBy { /* as before */ Verdict }      // key and label: "safe", "review", "keep"
pub enum Sort { /* as before */ Reclaimable }
pub struct Filter { /* as before */ pub verdict: Option<Verdict> }

// index.rs
pub struct NodeInfo { /* as before */ pub gone: bool }   // moved to the holding area since the scan
impl Index {
    pub fn mark_gone(&mut self, id: NodeId);    // the item and everything in it
    pub fn mark_back(&mut self, id: NodeId);
}
```

- `Roots` honours the category, owner and text filters (text against the row's own name). `Files` and `Groups` honour `verdict`. `Children` ignores it, as it ignores the other file filters.
- An item marked gone is left out of every scope.

- [ ] **Step 1: Write the failing tests** in `query.rs`, on `judged_index`.

```rust
#[test] fn roots_lists_only_the_topmost_safe_items()     // Roots { Safe }: one row, node_modules; not index.js inside it
#[test] fn roots_never_lists_the_scan_root()             // Roots { Review }: no row has id == index.root()
#[test] fn roots_respects_category_owner_and_text()      // text "nope": 0 rows; owner Some("app"): node_modules
#[test] fn files_filter_by_verdict()                     // Files, verdict Safe: [index.js]; verdict Keep: [notepad.exe]
#[test] fn groups_by_verdict_sum_to_the_total()          // keys safe 100, keep 50, review 512; the sum == totals().disk_bytes
#[test] fn sorts_by_what_is_safe_to_free()               // Children(root), Reclaimable descending: "code" (100) first
#[test] fn gone_items_are_left_out_of_every_scope()      // mark_gone(node_modules): absent from Roots { Safe }, from Children(app) and from Files;
                                                         // mark_back: present again
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core query`. Expected: the new tests FAIL to compile.

- [ ] **Step 3: Implement.** `Roots` is one pass over the items comparing each rule's verdict with its parent's.

- [ ] **Step 4: Run.** `cargo test -p memoger-core query`, then `cargo test -p memoger-core --release query -- --ignored`. Expected: PASS, the five-million-file test included.

- [ ] **Step 5: Commit** as `feat(core): sort, filter and group by verdict, and the topmost items of one`.

---

### Task 7: The explanation

**Files:**
- Create: `crates/memoger-core/src/explain.rs`
- Modify: `crates/memoger-core/src/lib.rs`

**Interfaces:**
- Consumes: Tasks 1 to 6.
- Produces (`Serialize`, camelCase):

```rust
pub struct Explanation {
    pub verdict: Verdict,
    pub rule: RuleId,
    pub reason: String,
    /// The facts on this PC the verdict rests on, one sentence each.
    pub proof: Vec<String>,
    /// Safe only.
    pub comes_back: Option<String>,
    /// Keep only.
    pub place: Option<Place>,
    /// Why this owner: the record or the file that names it. None when there is no owner.
    pub owner_evidence: Option<String>,
    pub frees: u64,
    pub shared_with: Vec<SharedPlace>,
    pub shared_partial: bool,
    /// Junctions and symlinks elsewhere that point at this item or into it, one sentence each
    /// ("`C:\other\j` points to `C:\code\app\node_modules\x`."): the first five, and how many in all.
    pub links_in: Vec<String>,
    pub links_in_total: u32,
    /// None when the item may go on the removal list; otherwise why not.
    pub cannot_remove: Option<String>,
}
pub fn explain(index: &Index, id: NodeId) -> Option<Explanation>;
```

- `reason` and `comes_back` are the table's copy with `{owner}` (the owner's name, or "the program that made it" when there is none), `{program}` (`claimed_by`), `{command}` (`install_command` of the lockfile beside it) and `{folder}` (the path of the folder that holds it) filled in.
- `proof`, by rule. "The rule's folder" is found by walking up while the parent carries the same rule.
  - Build output: "`package.json` and `pnpm-lock.yaml` are beside it, in `C:\code\app`." naming the files actually found, and for a part of a repository "`C:\mono` is a git repository."; for `target` also "It holds `.rustc_info.json`, which cargo writes."
  - PackageCache, BrowserCache, CrashDumps, ToolHome, BrowserProfile, System, RecycleBin, StoreAppData: "`<the rule's folder>` is a location Memoger knows."
  - CacheDirTag: "`<the rule's folder>` holds a `CACHEDIR.TAG` file with the standard signature."
  - TempOld and Temp: "`<the Temp folder>` is your temporary folder."
  - InstalledProgram, InstalledGame: "Windows' list of installed programs, or a launcher's own record, names `<the rule's folder>`."
  - ProgramData: "Its name matches the installed program `<program>`. No record names this folder itself."
  - Leftover: "No installed program's name or publisher matches `<folder name>`."
  - CloudSynced: "It is inside `<the rule's folder>`, which syncs to the cloud."
  - LinkedInto, Unread, HoldsUnsafe: one line per witness: "`<link>` points to `<target>`.", "`<path>` could not be read.", "`<path>` is not safe to remove."
  - Default, YourFiles, Link: no proof lines.
- `owner_evidence`, by owner kind and strength: Windows "A Windows location."; a confirmed program or game "A record on this PC names this folder."; a program by name only "Named after its folder only; no record confirms it." or, when claimed, "Its name matches the installed program `<program>`."; a game by name only "It sits in a games folder."; a project "`<project root>` holds `<the project files found>`."; a tool cache "A documented cache location."; You "One of your own folders."; Memoger "Memoger's holding area."
- `cannot_remove`, first match: the scan root "This is the folder that was scanned."; gone "Already in the holding area."; a link "A link. Memoger never removes links."; unreadable "Windows did not let Memoger read it."; verdict Keep, the rule's reason.

- [ ] **Step 1: Write the failing tests** in `explain.rs`.

```rust
#[test] fn safe_node_modules_shows_its_proof_and_the_way_back()   // judged_index: proof[0] contains "package.json", "pnpm-lock.yaml" and r"C:\code\app";
                                                                  // comes_back contains "pnpm install" and r"C:\code\app"; cannot_remove is None; frees == 100
#[test] fn keep_says_why_and_where_to_remove_it_properly()        // notepad.exe: verdict Keep, place Some(Storage), cannot_remove == Some(the System reason)
#[test] fn owner_evidence_names_the_record_or_the_file()          // src\main.ts: contains "package.json" and r"C:\code\app";
                                                                  // a by-name program folder: "Named after its folder only"; a claimed one: contains "Docker Desktop"
#[test] fn a_downgrade_lists_its_witnesses()                      // the Task 4 fixture: proof == [r"C:\other\j points to C:\code\app\node_modules\x."]
#[test] fn links_that_point_at_an_item_are_listed()               // the same fixture, explain(C:\code\app): links_in holds that sentence, links_in_total == 1;
                                                                  // seven such links: links_in.len() == 5, links_in_total == 7
#[test] fn the_scan_root_a_link_and_an_unread_folder_cannot_be_removed()
#[test] fn gone_items_cannot_be_removed_again()                   // after mark_gone
#[test] fn shared_content_says_where()                            // the Task 5 fixture: shared_with[0].label == "pnpm store", frees == 0
#[test] fn every_rule_explains_itself_without_a_hole()            // for each RuleId, a fixture item carrying it: reason is non-empty and no string in the
                                                                  // explanation contains '{' or '}'
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core explain`. Expected: FAIL to compile.

- [ ] **Step 3: Implement `explain`.**

- [ ] **Step 4: Run.** `cargo test -p memoger-core`. Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): reason, proof and the way back, in plain words`.

---

### Task 8: The holding area

**Files:**
- Create: `crates/memoger-core/src/holding.rs`, `crates/memoger-core/tests/holding.rs`
- Modify: `crates/memoger-core/src/winfs.rs`, `lib.rs`, `Cargo.toml` (add the `windows` features `Win32_System_Threading` and `Win32_Security_Authorization`), `tests/winfs.rs`, `tests/common/mod.rs`

**Interfaces:**
- Consumes: `Verdict` (Task 1), `HOLDING_DIR` (Task 2).
- Produces:

```rust
// winfs.rs
/// Renames within one volume. Fails, leaving both sides as they were, when `to` exists, when the
/// volumes differ, or when Windows refuses. Never copies. Works past 260 characters.
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()>;
/// True when this process runs with administrator rights.
pub fn is_elevated() -> bool;
/// Creates a folder that takes no access from the folder above it: full control for the
/// current account, the system and administrators, and nobody else.
pub fn create_private_dir(dir: &Path) -> io::Result<()>;
/// True when the current account owns the file or folder.
pub fn owned_by_me(path: &Path) -> io::Result<bool>;

// holding.rs
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]   // camelCase
pub struct HeldItem {
    pub id: u64,
    pub name: String,
    /// The full path it was taken from, for display.
    pub from: String,
    pub is_dir: bool,
    pub removed_ms: i64,
    /// Size on disk, and what deleting it for good frees, as worked out when it was removed.
    pub size: u64,
    pub frees: u64,
    pub verdict: Verdict,
    pub reason: String,
}
pub struct NewItem<'a> { pub from: &'a Path, pub is_dir: bool, pub size: u64, pub frees: u64, pub verdict: Verdict, pub reason: &'a str }

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]   // camelCase
pub enum SettledAs { NeverMoved, WasMoved, FinishedDeleting, Missing }
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settled { pub id: u64, pub name: String, pub what: SettledAs }

#[derive(Debug)]
pub enum HoldError {
    /// Windows refused the move: something inside is in use, or permission is missing.
    InUse(io::Error),
    /// Something already exists where the item would go.
    Exists,
    NotSameDrive,
    /// The item, or the held copy, is not there.
    Gone,
    /// The holding folder is a link, is not a folder, or belongs to another account:
    /// Memoger will not use it.
    NotOurs,
    UnknownId,
    Io(io::Error),
}

pub struct Holding { /* private: the folder */ }
impl Holding {
    /// `<letter>:\Memoger Holding`. Creates nothing.
    pub fn for_drive(letter: char) -> Holding;
    pub fn at(folder: PathBuf) -> Holding;
    pub fn folder(&self) -> &Path;
    pub fn journal_path(&self) -> PathBuf;                 // <folder>\journal.jsonl
    pub fn item_path(&self, id: u64) -> PathBuf;           // <folder>\items\<id>
    /// What is held now, after settling anything an interrupted run left. A holding folder
    /// that does not exist holds nothing and is not created.
    pub fn open(&self, now_ms: i64) -> Result<(Vec<HeldItem>, Vec<Settled>), HoldError>;
    /// Records the item, then renames it to `items\<id>\<its own name>`.
    pub fn hold(&self, item: NewItem<'_>, now_ms: i64) -> Result<HeldItem, HoldError>;
    /// Renames it back to where it came from, recreating missing folders above. Returns that path.
    pub fn restore(&self, id: u64, now_ms: i64) -> Result<PathBuf, HoldError>;
    /// Deletes the held item for good.
    pub fn empty(&self, id: u64, now_ms: i64) -> Result<(), HoldError>;
}
```

- The journal is one JSON object per line, appended and flushed to disk (`sync_data`) before the step it describes. `op` is one of:
  - `intent` with `id`, `from`, `fromWide` (the path as UTF-16 units, present only when the path is not valid Unicode), `isDir`, `at`, `size`, `frees`, `verdict`, `reason`
  - `moved`, `failed` (with `why`), `restored`, `emptying`, `emptied`, `missing`, each with `id` and `at`
- Whose folder it is: `hold`, `restore` and `empty` first check that the holding folder is a real folder, not a link, and `owned_by_me`; otherwise `NotOurs`, and nothing is touched. `open` on such a folder returns `NotOurs` too. The folder is made with `create_private_dir`; `items`, the journal and the README are made inside it and take its access. A moved item keeps the access it had, because a rename does not change it.
- `hold`, in order: make sure the folder and `items` are there, creating them and `README.txt` when missing; pick the next id and create `items\<id>` (a failed create means the id is taken: try the next); append `intent`; `rename_no_replace`; append `moved`. When the rename fails: remove the empty `items\<id>`, append `failed`, return the error.
- `open` settles, from the journal and what is on disk:
  - `intent` with no later record: the item is in `items\<id>`: append `moved`, report `WasMoved`. It is still at `from`: append `failed`, report `NeverMoved`. Neither: append `missing`, report `Missing`.
  - `moved` whose `items\<id>` is gone (deleted behind Memoger's back): append `missing`, report `Missing`.
  - `emptying` with no `emptied`: the owner already confirmed it: finish the delete, append `emptied`, report `FinishedDeleting`.
  - A last line that is not whole JSON is ignored.
- `empty` appends `emptying`, deletes `items\<id>` with `std::fs::remove_dir_all` (which does not follow links), appends `emptied`. The path comes from the id alone, never from journal text.
- `restore` accepts a `from` only if it is an absolute path on the holding folder's own drive with no `..` in it; otherwise `Io`.
- Rename errors map by Windows code: 5, 32, 33 and 1224 to `InUse`; 80 and 183 to `Exists`; 17 to `NotSameDrive`; 2 and 3 to `Gone`.
- `README.txt`, exactly: "This folder belongs to Memoger. It holds things you removed with Memoger so that they can be put back. Do not rename, move or edit anything in here. To put something back, or to delete these for good, open Memoger and choose Holding area."

- [ ] **Step 1: Write the failing tests.** In `tests/winfs.rs`:

```rust
#[test] fn rename_never_replaces()      // onto an existing file, and onto an existing folder: Err, and both sides are as they were
#[test] fn rename_moves_a_folder_whose_paths_pass_260_characters()
#[test] fn this_test_run_is_not_elevated()   // !is_elevated(), skipped with a note when the test shell itself is elevated
#[test] fn a_private_folder_takes_no_access_from_above()   // create_private_dir(tmp\p): owned_by_me is true; `icacls` on it lists exactly three
                                                           // entries and none carries "(I)" (inherited); a file created inside can be written and read back
```

  In `tests/holding.rs`. `h()` is a `Holding::at(tmp.join("Held"))` beside a `work` folder in the same temporary folder; `snapshot(dir)` lists every entry's relative path, kind, length, modified time and attributes; `new(path)` is a `NewItem` with verdict Safe and reason "test".

```rust
#[test] fn a_round_trip_puts_everything_back_exactly() {
    // work\nm holds: a file 10 levels of 40-character names deep (past 260), a read-only file,
    // a junction to work\elsewhere, and a file hard-linked to work\store\f
    let before = snapshot(&nm);
    let held = h.hold(new(&nm), 1_000).unwrap();
    assert!(!nm.exists());
    assert_eq!(snapshot(&h.item_path(held.id).join("nm")), before);
    let (items, settled) = h.open(2_000).unwrap();
    assert_eq!(items, vec![held.clone()]);
    assert!(settled.is_empty());
    assert_eq!((held.from.as_str(), held.verdict, held.reason.as_str(), held.removed_ms), (nm.to_str().unwrap(), Verdict::Safe, "test", 1_000));
    assert_eq!(h.restore(held.id, 3_000).unwrap(), nm);
    assert_eq!(snapshot(&nm), before);
    assert!(h.open(4_000).unwrap().0.is_empty());
    assert!(!h.item_path(held.id).exists());
    assert!(elsewhere.join("keep.txt").exists());          // the junction's target was never touched
}
#[test] fn a_name_that_is_not_valid_unicode_goes_back_exactly()   // a file named [0xD800, 0x61]: hold, restore, the same UTF-16 name is back
#[test] fn restore_never_overwrites()                  // recreate work\nm after hold: restore is Err(Exists); the new nm and the held one are both intact; open() still lists it
#[test] fn restore_recreates_missing_folders_above()   // delete work after hold: restore succeeds and the snapshot matches
#[test] fn a_file_in_use_stays_where_it_is()           // the file is open with share_mode(0): hold is Err(InUse); the file is intact; open() lists nothing; items\ is empty
#[test] fn a_folder_with_a_file_in_use_is_not_half_moved()   // a file inside held open with share_mode(0): hold is Err(InUse), snapshot(work\nm) is unchanged, items\ is empty
#[test] fn emptying_deletes_only_that_item() {
    // two held items; the first holds a junction to work\elsewhere, a read-only file and a path past 260
    // empty(first): Ok; item_path(first) is gone; work\elsewhere\keep.txt still exists; open() lists only the second
}
#[test] fn two_items_with_the_same_name_do_not_clash() // hold nm, recreate it, hold it again: two ids, both restorable one after the other once the place is free
#[test] fn interrupted_before_the_move_is_settled()    // append an intent line by hand, move nothing: open() holds nothing, settled == [NeverMoved], work\nm is intact
#[test] fn interrupted_after_the_move_is_settled()     // append an intent line and rename by hand into items\7\nm: open() lists id 7, settled == [WasMoved]
#[test] fn interrupted_while_emptying_finishes_the_job()   // hold, then append an emptying line by hand: open() holds nothing, settled == [FinishedDeleting], the folder is gone
#[test] fn an_item_deleted_behind_memogers_back_is_reported()   // hold, then remove items\<id> by hand: open() holds nothing, settled == [Missing]
#[test] fn a_holding_folder_that_is_a_link_is_refused()    // Held is a junction to work\elsewhere: hold is Err(NotOurs), work\nm is intact, elsewhere is unchanged
#[test] fn a_torn_last_line_is_ignored()               // append half a JSON object: open() still returns the held items
#[test] fn nothing_is_created_until_something_is_held()    // open() on a missing folder: Ok((vec![], vec![])) and the folder still does not exist
#[test] fn a_journal_that_points_off_the_drive_is_refused()   // an intent whose from is r"\\server\share\x", or holds "..": restore is Err(Io), the held item stays
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core --test holding --test winfs`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** `rename_no_replace` is `MoveFileExW` on the `\\?\` form of both paths with only `MOVEFILE_WRITE_THROUGH`: no `MOVEFILE_REPLACE_EXISTING`, no `MOVEFILE_COPY_ALLOWED`. `is_elevated` is `OpenProcessToken` and `GetTokenInformation(TokenElevation)`. `create_private_dir` is `CreateDirectoryW` with a security descriptor built from the text `D:P(A;OICI;FA;;;<the account's SID>)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)`. `owned_by_me` compares the owner from `GetNamedSecurityInfoW` with the account's SID. A folder that belongs to another account cannot be made in a test without administrator rights, so that refusal is covered by review only; say so in Task 14's report. Mark it: `// ponytail: one Memoger at a time; two running at once could interleave journal lines. Lock the journal if a second window is ever allowed`.

- [ ] **Step 4: Run.** Same command. Expected: PASS. If `a_folder_with_a_file_in_use_is_not_half_moved` shows Windows moving the folder whole instead of refusing, the requirement (nothing half moved) still holds: change the assertion to "either unchanged with `InUse`, or wholly in the holding area with `Ok`", and report it to the owner in Task 14.

- [ ] **Step 5: Commit** as `feat(core): a journaled holding area that never overwrites and never copies`.

---

### Task 9: Read again, then move

**Files:**
- Create: `crates/memoger-core/src/remove.rs`, `crates/memoger-core/tests/remove.rs`
- Modify: `crates/memoger-core/src/lib.rs`

**Interfaces:**
- Consumes: `explain` (Task 7), `Holding`, `NewItem`, `HoldError` (Task 8), `scan_with`, `Index::inherited`, `mark_gone`.
- Produces:

```rust
#[derive(Debug, Clone, PartialEq, Serialize)]   // tagged with `kind`, camelCase
pub enum Outcome {
    Moved { held: u64 },
    /// Windows refused the move; the item is where it was.
    Skipped { why: String },
    /// Memoger refused; the item is where it was.
    Refused { why: String },
}

/// Reads the item again from the drive, through the scanner, and judges it afresh.
/// `Err` holds the words to show.
pub fn recheck(index: &Index, id: NodeId, classifier: &Classifier, now_ms: i64) -> Result<(), String>;

/// Checks each item again and moves it into `holding_for(its path)`. Items are taken folders
/// first; one inside an earlier item is `Refused` as already included. A moved item is marked gone.
pub fn remove(
    index: &mut Index,
    items: &[NodeId],
    classifier: &Classifier,
    holding_for: &dyn Fn(&Path) -> Holding,
    now_ms: i64,
    on_done: &mut dyn FnMut(NodeId, &Outcome),
) -> Vec<(NodeId, Outcome)>;
```

- `recheck` scans the item's parent folder with `scan_with`, `ScanOptions.above` set to `index.inherited(parent)`, and a reader that lists the parent and everything at or below the item for real and returns an empty listing for the item's siblings. It then finds the item by name in that small index and refuses, with these words:
  - not there: "It is no longer there."
  - a link now: "It is now a link to another place."
  - a file where a folder was, or the reverse: "It is not the same kind of thing as when it was scanned."
  - the fresh verdict is Keep: "It must be kept: " and the fresh reason.
  - the scan said Safe and the fresh verdict is not: "The proof that made it safe is gone. Scan again."
  - a folder whose file count or logical bytes differ, or a file whose logical size or modified time differ: "It changed since the scan. Scan again."
- `remove`, per item: `explain(...).cannot_remove` is some: `Refused` with that text. Then `recheck`. Then `hold` with the item's `disk_size`, `frees`, verdict and the explanation's reason: `Ok` gives `Moved` and `mark_gone`; `InUse` gives `Skipped` "Windows would not let it move: a program is using something inside it, or permission is missing."; `NotOurs` gives `Refused` "The holding folder on this drive is a link or was made by another account, so Memoger will not use it."; any other error gives `Refused` with the error's text.
- The re-read costs one pass over the item (a few seconds for a very large `node_modules`). It uses two threads and a copy of the classifier per item.

- [ ] **Step 1: Write the failing tests** in `tests/remove.rs`, on real temporary folders. `proj()` creates `work\app` with `package.json`, `pnpm-lock.yaml`, `src\main.ts` and `node_modules\x\index.js`, scans `work` with no zones and returns the index; the holding area is `tmp\Held`.

```rust
#[test] fn a_safe_item_moves_and_is_marked_gone()        // remove([node_modules]): Moved; the folder is gone from work\app; info(node_modules).gone;
                                                         // the holding area lists it with verdict Safe and the NodeModules reason
#[test] fn review_items_move_too()                       // remove([src]): Moved; held verdict Review
#[test] fn keep_links_and_the_scan_root_are_refused()    // a classifier with a System zone over work\app\vendor; a junction work\app\j; the root: all Refused, nothing moved
#[test] fn an_item_whose_proof_is_gone_is_refused()      // delete pnpm-lock.yaml after the scan: Refused("The proof that made it safe is gone. Scan again.")
#[test] fn an_item_that_changed_is_refused()             // add a file inside node_modules after the scan: Refused("It changed since the scan. Scan again.")
#[test] fn an_item_replaced_by_a_link_is_refused()       // node_modules removed and recreated as a junction: Refused("It is now a link to another place."); the junction's target is untouched
#[test] fn an_item_that_is_gone_is_refused()
#[test] fn a_verdict_that_became_keep_is_refused()       // the classifier passed to remove has a System zone over work\app: Refused, starting "It must be kept: "
#[test] fn an_item_inside_another_chosen_item_is_included_once()   // remove([app, node_modules]): app Moved, node_modules Refused("Already included with app.")
#[test] fn a_skipped_item_does_not_stop_the_others()     // a file in src held open with share_mode(0): src Skipped and intact, node_modules Moved
#[test] fn nothing_moves_when_every_item_is_refused()    // snapshot(work) is unchanged and tmp\Held does not exist
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core --test remove`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run.** `cargo test --workspace`. Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): removal that reads each item again before it moves`.

---

### Task 10: Commands

**Files:**
- Modify: `src-tauri/src/dto.rs`, `ops.rs`, `commands.rs`, `state.rs`, `lib.rs`, `src-tauri/tests/lockdown.rs`

**Interfaces:**
- Consumes: everything public from Tasks 1 to 9.
- Produces, for the interface (JSON, camelCase; enums with data tagged with `kind`):

```rust
// dto.rs
pub struct ItemDetail { /* as before */ pub explanation: Explanation }
pub struct Summary { /* as before */
    /// Something was moved or put back since this scan: folder sizes and tiles are from before.
    pub stale: bool,
    /// The app runs as administrator, so removal is off.
    pub elevated: bool,
}
pub struct RemovalLine { pub info: NodeInfo, pub path: String, pub explanation: Explanation }
pub struct RemovalReview {
    pub safe: Vec<RemovalLine>,
    /// "The app cannot vouch for these."
    pub review: Vec<RemovalLine>,
    /// Cannot be moved at all; `explanation.cannot_remove` says why. Also items inside another chosen item.
    pub refused: Vec<RemovalLine>,
    /// What moving every `safe` and `review` line, and then emptying the holding area, gives back.
    pub frees: u64,
    /// The drive whose holding area they go to.
    pub holding: String,
}
pub struct HeldRef { pub drive: char, pub id: u64 }
pub enum RemovalResult { Moved { node: u32, held: HeldRef }, Skipped { node: u32, why: String }, Refused { node: u32, why: String } }
pub struct HeldEntry { pub at: HeldRef, pub item: HeldItem }
pub struct HeldList { pub items: Vec<HeldEntry>, pub size: u64, pub frees: u64, pub settled: Vec<Settled> }
pub enum RestoreResult { Restored { at: HeldRef, path: String }, Blocked { at: HeldRef, why: String } }
pub enum EmptyResult { Emptied { at: HeldRef }, Failed { at: HeldRef, why: String } }
pub enum AppError { /* as before */ Elevated }

// state.rs
impl AppState {
    /// Tests: every holding area lives in this folder instead of at a drive's root (its refs
    /// carry the drive letter 'T'), and no location is known.
    pub fn for_tests(holding: PathBuf) -> Self;
}

// ops.rs
pub fn review_removal(state: &AppState, scan: u32, nodes: Vec<u32>) -> Result<RemovalReview, AppError>;
pub fn remove_items(state: &AppState, scan: u32, nodes: Vec<u32>, on_done: &mut dyn FnMut(RemovalResult)) -> Result<Vec<RemovalResult>, AppError>;
pub fn list_held(state: &AppState) -> HeldList;
pub fn restore_items(state: &AppState, items: Vec<HeldRef>) -> Vec<RestoreResult>;
pub fn empty_holding(state: &AppState, items: Vec<HeldRef>) -> Vec<EmptyResult>;
/// "ms-settings:appsfeatures", "ms-settings:storagesense", "shell:RecycleBinFolder".
pub fn place_target(place: Place) -> &'static str;
```

- Commands registered, same names as `ops`: `review_removal`, `remove_items` (takes a `Channel<RemovalResult>`, runs on a blocking thread), `list_held`, `restore_items`, `empty_holding`, and `open_place(place)`, which opens `place_target(place)` with `tauri_plugin_opener::open_url(target, None::<&str>)`. Six new commands, beside whatever `main` has by then. None of them needs a permission: the existing test that pins `capabilities/default.json` is left exactly as `main` has it and must still pass.
- Rules the ops apply:
  - `review_removal` changes nothing. `frees` is `frees_together` over the `safe` and `review` lines, with real link counts when the scan is not a whole drive.
  - `remove_items` returns `Elevated` when the app is elevated, `ScanRunning` when a scan or another removal is running (it takes the same mark `start_scan` takes), and `StaleScan` / `NotFound` as the other commands do. It detects the known locations afresh, once per call (a program installed since the scan is then known), drops the cached query answer, and sets `stale`.
  - Where the known locations come from: `start_scan` and `remove_items` both ask the state. A normal state answers `detect::classifier(&Env::from_process())`; a `for_tests` state answers an empty classifier, so a project in a temporary folder is judged the same way when it is scanned and when it is read again (the real one would call it a temporary file).
  - `list_held` opens the holding area of every fixed NTFS drive that has one (or the `for_tests` folder) and never creates one.
  - `restore_items`: `Exists` becomes `Blocked` "Something is there now, so it was not put back. Move or rename what is there, then try again."; `Gone` becomes `Blocked` "It is no longer in the holding area."; an unknown drive or id becomes `Blocked` "Memoger has no record of that item." A restored item that was moved during the current scan is marked back.
  - `empty_holding` deletes exactly the refs it is given. The interface passes the ones the owner saw and confirmed.
- `start_scan` passes `now_ms` from the clock; `Summary.elevated` is read once when the state is made.

- [ ] **Step 1: Write the failing tests** in `ops.rs`. `judged()` is a state holding `judged_index` as scan 1. `real()` is a state made with `for_tests(tmp\Held)` holding a real scan of the Task 9 project.

```rust
#[test] fn item_detail_carries_the_explanation()         // judged: get_item(node_modules).explanation.verdict == Safe, proof is not empty
#[test] fn review_sorts_items_and_totals_frees_together() {
    // judged: review_removal(scan, [node_modules, src\main.ts, notepad.exe, index.js])
    // safe == [node_modules], review == [main.ts], refused == [notepad.exe (Keep), index.js (inside node_modules)], frees == 110
}
#[test] fn review_changes_nothing()                      // real: after review_removal the folder snapshot is unchanged and tmp\Held does not exist
#[test] fn a_stale_scan_is_rejected()                    // review_removal(99, ..) and remove_items(99, ..): StaleScan
#[test] fn removal_is_refused_while_a_scan_runs()        // scanning mark set: ScanRunning
#[test] fn removal_is_off_when_elevated()                // a state marked elevated: remove_items is Err(Elevated), get_summary().elevated
#[test] fn remove_then_restore_brings_the_row_back() {
    // real: remove_items([node_modules]) -> [Moved]; get_summary().stale; the row is absent from Roots { Safe };
    // list_held().items.len() == 1; restore_items -> [Restored]; the folder is back; the row is listed again; list_held() is empty
}
#[test] fn restore_is_blocked_when_the_place_is_taken()  // real: recreate node_modules after the move: [Blocked], and list_held() still has the item
#[test] fn empty_deletes_for_good_and_only_what_was_chosen()   // real: two held items, empty one: [Emptied], list_held() has the other
#[test] fn a_held_ref_memoger_does_not_know_is_blocked() // real: an id nothing was held under: restore_items is [Blocked], empty_holding is [Failed];
                                                         // a normal state and HeldRef { drive: '#', id: 1 }: Blocked, and no drive is touched
#[test] fn every_place_is_a_fixed_target()               // the three strings above
#[test] fn results_reach_the_interface_tagged_by_kind()  // serde_json of Moved, Blocked, Elevated; HeldRef parses from {"drive":"C","id":7}
```

  In `tests/lockdown.rs`:

```rust
#[test] fn the_interface_can_call_exactly_these_commands()   // the names inside generate_handler![...] in src/lib.rs are exactly the commands `main` has
                                                             // when the branch is cut (seven today) plus these six
#[test] fn commands_take_ids_never_paths()                   // in src/commands.rs, no command's parameter list holds String, &str, Path or PathBuf
```

- [ ] **Step 2: Run.** `cargo test -p memoger`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run.** `cargo test --workspace`. Expected: PASS.

- [ ] **Step 5: Commit** as `feat(app): six commands for the removal list and the holding area`.

---

### Menu entries for step 2 (Tasks 11 to 13)

`main` will have Memoger's own title bar and a top menu, built by another session. Each task below adds its entries to that menu component as it finds it, grouped the way the menu already groups things. Every entry does exactly what the matching button does, through the same function.

| Entry | Does | Off when | Task |
|---|---|---|---|
| Safe to remove | switches the list to the "Safe to remove" view | no scan is loaded | 11 |
| Add to removal list / Take off removal list | adds or takes off the selected item | nothing is selected, or the item cannot be removed, or Memoger runs as administrator | 11 |
| Review and remove… | opens the review dialog | the removal list is empty | 12 |
| Clear removal list | empties the removal list | the removal list is empty | 12 |
| Put back what was just moved | puts back the items of the last removal | nothing from the last removal is still held | 12 |
| Open holding area | opens the holding-area screen | never | 13 |
| Scan again | starts the same scan again | a scan is running | 13 |

If `main` has no menu when the branch is cut, stop and ask the session that started this work before Task 11.

---

### Task 11: Verdicts in the list and the detail panel

**Files:**
- Create: `src/components/VerdictMark.tsx`
- Modify: `src/types.ts`, `src/api.ts`, `src/useMemoger.ts`, `src/components/ItemList.tsx`, `ListControls.tsx`, `DetailPanel.tsx`, `CategoryTiles.tsx`, `TopStrip.tsx`, `src/styles/tokens.css`, `app.css`, `src/App.tsx`, `src/components/ItemList.test.tsx`, `src/App.test.tsx`

**Interfaces:**
- Consumes: the wire types of Task 10.
- Produces:

```ts
// types.ts (additions; the rest mirrors Task 10 by hand)
export type Verdict = "safe" | "review" | "keep";
export type Place = "installedApps" | "storage" | "recycleBin";
export const VERDICT_LABEL: Record<Verdict, string> = { safe: "Safe", review: "Review", keep: "Keep" };
// CATEGORIES gains "holding" (label "Holding area"); OwnerKind gains "memoger"; NodeInfo gains verdict, frees, reclaimable, gone;
// Scope gains { kind: "roots"; verdict: Verdict }; GroupBy gains "verdict"; Sort gains "reclaimable"; Filter gains verdict

// api.ts
reviewRemoval(scan: number, nodes: number[]): Promise<RemovalReview>
removeItems(scan: number, nodes: number[], onDone: (r: RemovalResult) => void): Promise<RemovalResult[]>
listHeld(): Promise<HeldList>
restoreItems(items: HeldRef[]): Promise<RestoreResult[]>
emptyHolding(items: HeldRef[]): Promise<EmptyResult[]>
openPlace(place: Place): Promise<void>

// useMemoger.ts
useMemoger(): { /* as before */ basket: number[]; toggleBasket(node: number): void; clearBasket(): void }
// the basket belongs to one scan: it empties whenever a scan loads

// VerdictMark.tsx: an icon and the word, never colour alone
<VerdictMark verdict={verdict} />
```

- The list: a Verdict column after Name, and a "Safe to free" column showing `reclaimable` (blank at zero). A fifth view, "Safe to remove", sends `{ kind: "roots", verdict: "safe" }` sorted by `reclaimable`, descending; there the first column shows `reclaimable` under the heading "Frees". A Verdict filter (Any, Safe, Review, Keep) switches Folders to All files like the other file filters. "Verdict" joins the group choices and "Safe to free" the sort choices. A row in the basket shows a tick; Space adds or takes off the active row unless it is Keep, a link or unreadable (the review dialog still lists anything the app refuses, with the reason).
- The detail panel, under the path and buttons: the verdict mark; the reason; "How Memoger knows" with the proof lines; "How it comes back" (Safe); the place button (Keep): "Open Installed apps", "Open Storage settings" or "Open Recycle Bin"; the owner evidence under "Belongs to"; "Removing it alone frees X" with the shared places whenever `frees` differs from the size; "Links that point here" with `linksIn` (and "and N more") when there are any; and the button "Add to removal list" / "Take off removal list", disabled with `cannotRemove` shown beside it, or with "Removal is off while Memoger runs as administrator." when `summary.elevated`.
- The twelve tiles stay twelve: the holding bucket is not a tile. The drive bar draws it as its own segment.
- The first-run line in the top strip becomes "Scan a drive to see what is using its space. Nothing is removed until you confirm it."

- [ ] **Step 1: Design pass, through Claude Design.** Call `mcp__claude-artifacts__guide` with `intent: "design"` and follow what it returns (today: `create_from_type` with the account's Design type), titled "Memoger step 2". Design, on the existing tokens in `src/styles/tokens.css` (the hard-drive-label look; colour stays the categories' job, so verdicts lead with icon and word): the three verdict marks; a list row with them and with the in-basket tick; the detail panel's verdict block in its Safe, Review and Keep forms; the removal tray; the review dialog (both sections, the tick, the totals) and its results state; the holding-area screen; the delete-for-good confirmation; the "place is taken" message. Tasks 12 and 13 build from the same design. Give the owner the link. It is not a gate: carry on unless they object.

- [ ] **Step 2: Write the failing tests** in `ItemList.test.tsx` (the `item()` helper gains `verdict: "review", frees, reclaimable: 0, gone: false`; `getItem`'s mock gains an `explanation`).

```ts
it("shows each row's verdict as a word, not only a colour")        // a row with verdict "safe": the text "Safe" is inside that row
it("offers Safe to remove, largest saving first")                  // click "Safe to remove": scope { kind: "roots", verdict: "safe" }, sort "reclaimable", descending true
it("filters by verdict")                                           // choose Verdict "Review": filter.verdict === "review" and scope.kind === "files"
it("groups by verdict and opens a group as a filter")              // Grouped by Verdict: scope { kind: "groups", by: "verdict" }; open "Safe": filter.verdict === "safe"
it("sorts by what is safe to free")                                // choose "Safe to free": sort === "reclaimable"
it("explains the verdict with the reason, the proof and the way back")   // all three texts from the mocked explanation are on screen
it("says where the owner comes from")                              // ownerEvidence is on screen under Belongs to
it("a Keep item cannot be added and offers the right place")       // "Add to removal list" is disabled, cannotRemove is on screen;
                                                                   // click "Open Installed apps": openPlace called with "installedApps"
it("says what removing it alone frees when its files are shared")  // frees 0, diskSize 100, sharedWith [{ label: "pnpm store", bytes: 100 }]: "pnpm store" is on screen
it("lists the links that point at the item")                       // linksIn ["C:\\other\\j points to C:\\code\\app."], linksInTotal 7: the sentence and "and 6 more" are on screen
it("adds and takes off the removal list from the panel and with Space")
it("turns removal off when Memoger runs as administrator")         // summary.elevated: the button is disabled and the sentence is on screen
it("keeps the holding area out of the category tiles")             // twelve tiles; no tile named "Holding area"
it("offers its two entries in the menu")                           // "Safe to remove" sends the roots query; the add entry is off with nothing selected,
                                                                   // and adds the selected item when one is
```

- [ ] **Step 3: Run.** `pnpm test`. Expected: the new tests FAIL.

- [ ] **Step 4: Implement,** to the design.

- [ ] **Step 5: Run.** `pnpm test` and `pnpm exec tsc --noEmit`. Expected: PASS, clean.

- [ ] **Step 6: Commit** as `feat(ui): verdicts with reason and proof, and a Safe to remove view`.

---

### Task 12: The removal list and its review

**Files:**
- Create: `src/components/Dialog.tsx`, `RemovalTray.tsx`, `RemovalReview.tsx`, `src/components/Removal.test.tsx`, `src/lockdown.test.ts`
- Modify: `src/App.tsx`, `src/useMemoger.ts`, `src/styles/app.css`

**Interfaces:**
- Consumes: Task 11; the design from its Step 1.
- Produces:

```tsx
// Dialog.tsx: the app's own modal (role="dialog", aria-modal). It covers everything below the
// title bar and makes that content inert, so the window's own buttons in the title bar stay
// usable. Tab stays inside, Escape closes, focus goes back to what opened it. `initialFocus`
// names the control focused on open.
<Dialog open title onClose initialFocus?>{children}</Dialog>
<RemovalTray count frees onReview onClear />      // shown while the basket is not empty
<RemovalReview scan nodes onClose onMoved />      // loads reviewRemoval, confirms, shows results

// useMemoger.ts
useMemoger(): { /* as before */ lastMoved: HeldRef[]; putBackLast(): Promise<RestoreResult[]> }
// lastMoved: what the last removal moved and is still held; emptied when it is put back
```

- If `main` already has a dialog or popup component when the branch is cut (the title-bar work may bring one), extend that one. Do not add a second.
- The tray: "N items on the removal list · frees X" with "Review and remove" and "Clear". X is `reviewRemoval(...).frees`, asked again whenever the basket changes.
- The review dialog, in this order: "Safe to remove" lines; "The app cannot vouch for these" lines with the tick "I have checked these N items myself"; "Cannot be removed" lines, each with its reason. Every line shows name, path, owner, reason and the way back. Then: "Moves to Memoger's holding area on C:. Nothing is deleted. You can put everything back." and "Frees X once you empty the holding area." Buttons: "Move N items to the holding area" (off while the tick is missing or nothing can move) and "Cancel".
- After confirming, the same dialog shows each item's result (moved, skipped with why, refused with why) and the buttons "Put everything back", "Open holding area" and "Done".

- [ ] **Step 1: Write the failing tests** in `Removal.test.tsx`, with `./api` mocked.

```ts
it("keeps a running total that is the Frees of the whole selection")   // reviewRemoval resolves frees 123: the tray shows formatBytes(123); it was called with (scan, [the ids])
it("lists what the app cannot vouch for apart, and needs a tick for it")   // the heading "The app cannot vouch for these"; the move button is disabled until the box is ticked
it("needs no tick when everything is safe")
it("shows why an item cannot be removed and never sends it")           // a refused line shows its cannotRemove; removeItems is called without that id
it("moves on confirm and reports every item's result")                 // removeItems called with (scan, ids); moved, skipped and refused each show their words
it("puts back what was just moved")                                    // "Put everything back": restoreItems called with the moved items' held refs
it("holds focus, closes on Escape and gives focus back")               // role "dialog"; Tab from the last control lands on the first; Escape closes it;
                                                                       // the "Review and remove" button has focus again
it("leaves the title bar usable while a dialog is open")               // the content below the title bar is inert; the title bar is not
it("empties the list when a new scan loads")
it("offers its three entries in the menu")                             // "Review and remove…" and "Clear removal list" are off while the list is empty and work when it
                                                                       // is not; "Put back what was just moved" is off until a removal moved something, then calls
                                                                       // restoreItems with those refs
```

  And `src/lockdown.test.ts`:

```ts
it("uses no native alert, confirm or prompt")   // every src/**/*.ts(x) outside tests, read with import.meta.glob(..., { query: "?raw" }): none matches /\b(alert|confirm|prompt)\s*\(/
```

- [ ] **Step 2: Run.** `pnpm test`. Expected: the new tests FAIL.

- [ ] **Step 3: Implement,** to the design.

- [ ] **Step 4: Check by hand** in `pnpm tauri dev`: the dialog is reachable and usable from the keyboard alone, focus is always visible, and nothing animates under the Windows "animation effects" setting.

- [ ] **Step 5: Run.** `pnpm test` and `pnpm exec tsc --noEmit`. Expected: PASS, clean.

- [ ] **Step 6: Commit** as `feat(ui): a removal list reviewed in the app's own dialog`.

---

### Task 13: The holding area screen

**Files:**
- Create: `src/components/HoldingArea.tsx`, `src/components/HoldingArea.test.tsx`
- Modify: `src/components/TopStrip.tsx`, `src/App.tsx`, `src/useMemoger.ts`, `src/styles/app.css`

**Interfaces:**
- Consumes: `Dialog` (Task 12), `listHeld`, `restoreItems`, `emptyHolding`; the design from Task 11 Step 1.
- Produces: `<HoldingArea open onClose onChanged />`, and `useMemoger()` gains `held: HeldList | null` and `refreshHeld()`, loaded at start and after every move, restore and delete.

- The top strip, whenever something is held: "Holding area: N items, about X. The space comes back when you delete them for good." with the button "Open holding area". When `summary.stale`: "Sizes are from before you moved things. Scan again to update them." with the scan button.
- The screen lists each held item: name, where it came from, when, size, verdict and reason, with a tick box per row and "Select all". Buttons: "Put back" and "Delete for good".
- "Delete for good" opens the confirmation: "Delete N items for good? This cannot be undone. X comes back." followed by the names. Its buttons are "Delete for good" and "Cancel", and Cancel has the focus when it opens.
- What an interrupted run was settled as is shown once, in words: never moved "was never moved and is where it was", was moved "is in the holding area", finished deleting "was deleted, as you had confirmed", missing "is no longer in the holding area".

- [ ] **Step 1: Write the failing tests** in `HoldingArea.test.tsx`.

```ts
it("says how much is waiting and that space returns only when it is deleted")   // listHeld: 2 items, frees 500: both the count and formatBytes(500) are in the top strip
it("puts chosen items back")                                    // tick one, "Put back": restoreItems called with exactly that ref; the list reloads
it("says when the place is taken and keeps the item")           // restoreItems resolves blocked: its words are on screen and the row is still listed
it("asks before deleting for good, says it cannot be undone, and starts on Cancel")   // the dialog holds "This cannot be undone"; document.activeElement is the Cancel button
it("deletes only the chosen items")                             // confirm: emptyHolding called with exactly the ticked refs
it("does nothing when the confirmation is cancelled")           // emptyHolding not called
it("tells what an interrupted run was settled as")              // settled [{ name: "nm", what: "neverMoved" }]: "nm was never moved and is where it was"
it("offers a new scan after something moved")                   // summary.stale: the sentence and a scan button are on screen
it("offers its two entries in the menu")                        // "Open holding area" opens the screen; "Scan again" starts the same scan and is off while one runs
```

- [ ] **Step 2: Run.** `pnpm test`. Expected: the new tests FAIL.

- [ ] **Step 3: Implement,** to the design.

- [ ] **Step 4: Run.** `pnpm test` and `pnpm exec tsc --noEmit`. Expected: PASS, clean.

- [ ] **Step 5: Commit** as `feat(ui): the holding area, with put back and delete for good`.

---

### Task 14: Acceptance on the real drive, review, report

**Files:**
- None, unless a check fails.

Nothing in this task adds any of the owner's own files to the removal list. The only things moved are inside a throw-away folder this task creates. The first real move creates `C:\Memoger Holding`; say so in the report.

- [ ] **Step 1: All tests.** `cargo test --workspace`, `cargo test -p memoger-core --release -- --ignored`, `pnpm test`, `pnpm exec tsc --noEmit`. Expected: all green.

- [ ] **Step 2: Measure the scanner alone.** `cargo run -p memoger-core --release --example scan -- C:\`. Record total time, peak working set, and bytes and items per verdict and per rule. Targets: within 45 s, under 2 GB. If either is missed, stop and report before going on.

- [ ] **Step 3: Check the verdicts on the real drive.** Start the app as the project memory note describes (`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223`, `pnpm tauri dev`), scan C:, and through `invoke` pull every row of `{ kind: "roots", verdict: "safe" }`. Check and note each result:
  - No Safe row's path is under `C:\Windows`, a Program Files folder, `%USERPROFILE%\OneDrive` or `C:\Memoger Holding`.
  - Every Safe row under AppData is one of the table's cache locations.
  - This repository's `node_modules` is Safe, its proof names `package.json` and `pnpm-lock.yaml`, its Frees is far below its size and "pnpm store" is named; its `target` is Safe with Frees close to its size.
  - A browser's `Default\Cache` is Safe and its `User Data` is Keep. `.cargo\registry` is Safe and `.cargo` is Keep. A dot-folder in the profile that no rule knows, such as `.ssh`, is Review.
  - A project inside `%USERPROFILE%\OneDrive`, if one exists, has no Safe `node_modules`.
  - Twenty Safe rows picked across the list: read each proof and confirm it is true on disk.
  - "Safe to remove", sorting by "Safe to free" and the verdict filter each answer in under 1 s.
  - The three place buttons open Installed apps, Storage and the Recycle Bin.

- [ ] **Step 4: One real round trip, on a throw-away folder only.** Create `%USERPROFILE%\memoger-acceptance\app` holding `package.json`, `pnpm-lock.yaml`, `notes.txt`, and a `node_modules` with a path past 260 characters and a junction to `%USERPROFILE%\memoger-acceptance\elsewhere`. Scan again. Then, in the app's own interface:
  - `node_modules` is Safe; add it and `notes.txt` (Review); the dialog lists them apart and needs the tick.
  - Confirm: both are in `C:\Memoger Holding\items\`, the list no longer shows them, the stale line appears.
  - Put back: the folder is exactly as it was (compare a listing with sizes taken before), and `elsewhere` was never touched.
  - Delete `pnpm-lock.yaml`, try to move `node_modules`: refused, "The proof that made it safe is gone."
  - Restore the lockfile, scan again, hold a file inside `node_modules` open, try to move it: skipped, intact.
  - Move it again, delete it for good through the confirmation: gone, and `elsewhere` still intact.
  - Delete `%USERPROFILE%\memoger-acceptance`. Stop the app and whatever listens on port 1420. Close only windows this check opened.

- [ ] **Step 5: Fix what failed** in the task that owns it, with a test that would have caught it.

- [ ] **Step 6: One independent review of the whole branch.** Dispatch the `fable-reviewer` agent on `git diff main...step2-know-what-is-safe` with this plan and the spec, asking above all for any path by which an item could be called Safe without its proof, be deleted without the owner's confirmation, or be overwritten on restore. Fix what it finds, with tests; rerun Step 1.

- [ ] **Step 7: Report to the owner:** the measurements; the checklist with each result; what was verified and what was not (at least: Yarn, Firefox and Windows error reports stay Review until their documentation is confirmed; Edge and Brave rest on Chromium's layout; links from other drives are not seen; the refusal of a holding folder made by another account was reviewed but could not be run without a second account); the five largest Safe items found; and that `C:\Memoger Holding` now exists. Step 3 of the spec gets its own plan next.
