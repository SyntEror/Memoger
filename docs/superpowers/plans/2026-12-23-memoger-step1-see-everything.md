# Memoger Step 1 ("See everything") Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Windows app that scans a drive and shows where every byte goes: totals that add up to what Windows reports, category tiles, a drill-down list with sort, group and filter, and "open in File Explorer".

**Architecture:** A Rust workspace. `memoger-core` is a library with no interface code: a Win32 directory reader feeds a parallel scanner, which fills an in-memory index that classifies every file and counts hard links once; a query engine answers one page of rows at a time. A thin Tauri 2 shell exposes seven commands that take ids and fixed choices, never paths. The React interface pages rows from the backend and never holds the tree.

**Tech Stack:** Rust 1.100 (`windows`, `windows-registry`, `rayon`, `serde`, `serde_json`; dev: `tempfile`), Tauri 2 with `tauri-plugin-opener` (Rust side only), React + TypeScript + Vite, pnpm 10, Vitest + Testing Library.

**Spec:** `docs/superpowers/specs/2026-12-23-memoger-design.md`. This plan covers step 1 of spec section 13. Verdicts, owner evidence, the Frees figure and removal are step 2. Smart views other than "biggest files" are step 3. Each gets its own plan before it starts.

## Global Constraints

- Windows 11 and NTFS only. Runs without administrator rights.
- **Size means space on disk.** Hard links are counted once. Cloud-only files count as zero. Junctions, symlinks and mount points are never followed; they are recorded with where they point.
- The scanner reads directory listings only. It never opens a file's contents (this also keeps OneDrive from downloading anything).
- `used on drive = scanned + unaccounted` is always shown for a whole-drive scan. "Unaccounted" is its own visible row.
- No network. The content-security policy allows no remote origin and no HTTP, shell, general file or dialog plugin is a dependency.
- The interface can call only Memoger's own commands. Commands take ids and fixed choices, never paths or shell text.
- `memoger-core` has no Tauri dependency. `unsafe` lives only in `crates/memoger-core/src/winfs.rs`.
- No native `alert()`, `confirm()`, `prompt()` or operating-system message boxes. Any popup, modal or confirmation is designed in Claude Design first and built as the app's own component. Step 1 needs none: errors show inline.
- No remote assets (fonts, icons, scripts). Everything is bundled.
- Targets: first totals within 5 s of starting a scan, full scan of C: within 10 minutes, a page of rows in under 1 s on five million files, memory under 2 GB.
- Accessibility: the list works from the keyboard, focus is visible, dialogs hold focus and close on Escape, reduced motion is respected.
- The drive is nearly full. Keep one `target/` at the workspace root. Do not build installers in this step.
- Commits: no `Co-Authored-By` or any AI attribution. After every commit look for `[graphify hook] launching background rebuild`; if it is missing, run `graphify hook install` once and then the `graphify` skill.
- A deliberate shortcut with a known ceiling gets a `// ponytail:` comment naming the ceiling and the upgrade path.

## Decisions this plan makes

The spec leaves these to the builder. They are fixed here so tasks agree.

1. **Categories follow location first.** The deepest known location above a file decides its category. A file under no known location is categorized by its extension. This replaces "first matching rule wins" from spec section 8, which would put the pnpm store under Apps because it sits in AppData.
2. **Developer things stay together.** Project folders including their build output, toolchains and package-manager caches are **Development**. **Caches and temporary files** holds browser caches, user temp files, crash dumps and Windows error reports.
3. **Project folders** are found during the scan: a folder holding `.git`, `package.json`, `Cargo.toml`, `pyproject.toml`, `go.mod` or a `*.csproj`. The nearest one above a file owns it. Detection is off inside `node_modules`, `.git` and `target`, and inside any system, game or program location.
4. **While a scan runs** the tiles and the top-level folder sizes update live. The drill-down list unlocks when the scan completes.
5. **Scan roots** are a fixed NTFS drive, or a folder picked from the current scan. There is no free-text path and no native folder dialog.
6. **Not in step 1:** `CACHEDIR.TAG` detection (it needs a file read; it arrives with the step 2 rules) and saved snapshots (step 3, with "what grew").

## Review Focus

Inputs the spec implies and a real drive will produce. Each has a test in the task that owns the code.

1. A path longer than 260 characters (`node_modules`). Expected: scanned like any other. Tests in Tasks 2 and 7.
2. A folder that vanishes or refuses access mid-scan. Expected: the scan finishes and the path is listed under Unaccounted. Test in Task 7.
3. A file name that is not valid Unicode. Expected: shown with a replacement character, still counted, and its real path still resolves. Test in Task 6.
4. A folder with more entries than one read returns. Expected: every entry is listed. Test in Task 2.
5. A row id from an earlier scan, or a second scan started while one runs. Expected: a clear refusal and the interface recovers. Tests in Task 10.

---

## File structure

```
Cargo.toml                         workspace: src-tauri, crates/memoger-core
crates/memoger-core/
  src/lib.rs                       module list and re-exports
  src/winfs.rs                     Win32 directory reader (only unsafe code)
  src/category.rs                  Category, file-type map
  src/zone.rs                      Owner, Zone, Env, Classifier
  src/detect/mod.rs                detect_zones
  src/detect/locations.rs          table of known locations
  src/detect/programs.rs           installed programs from the registry
  src/detect/games.rs              Steam and Epic
  src/index.rs                     IndexBuilder, Index, hard-link attribution
  src/scan.rs                      parallel walk
  src/volume.rs                    drives, usage, reconciliation
  src/query.rs                     QueryEngine
  examples/scan.rs                 command-line scan with timings
  tests/common/mod.rs              temp-folder helpers
src-tauri/
  src/lib.rs  main.rs              app setup
  src/state.rs                     AppState
  src/dto.rs                       wire types
  src/ops.rs                       command logic, testable without a window
  src/commands.rs                  #[tauri::command] wrappers
  capabilities/default.json
  tauri.conf.json
  tests/lockdown.rs
src/
  api.ts                           the only file that imports @tauri-apps/api
  types.ts  format.ts  useMemoger.ts
  components/TopStrip.tsx  CategoryTiles.tsx  ListControls.tsx
  components/VirtualList.tsx  ItemList.tsx  DetailPanel.tsx
  styles/tokens.css  app.css
```

---

### Task 1: Repository, scaffold and lockdown

**Files:**
- Create: `.gitignore`, `Cargo.toml`, `crates/memoger-core/Cargo.toml`, `crates/memoger-core/src/lib.rs`, the scaffolded app, `src-tauri/tests/lockdown.rs`
- Modify: `src-tauri/capabilities/default.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`

**Interfaces:**
- Produces: a workspace where `cargo test --workspace` and `pnpm tauri dev` both work; crate names `memoger-core` (library) and `memoger` (app).

- [ ] **Step 1: Start the repository.** `git init`. `.gitignore` holds `target/`, `node_modules/`, `dist/`, `graphify-out/`, `src-tauri/gen/`. Commit the two documents under `docs/` and apply the graphify rule from Global Constraints.

- [ ] **Step 2: Scaffold.** The root already holds `docs/`, so scaffold beside it and move the contents up:

```powershell
pnpm create tauri-app memoger-scaffold --template react-ts --manager pnpm --identifier com.syntaxeror.memoger
```

If it still prompts, check `pnpm create tauri-app --help` for the current flags. Move everything from `memoger-scaffold/` to the root and delete the empty folder. Set `productName` and the window title to `Memoger`. Delete the scaffold's `greet` command and demo markup.

- [ ] **Step 3: Make the workspace.** Root `Cargo.toml` with `members = ["src-tauri", "crates/memoger-core"]` and `resolver = "2"`. `cargo new --lib crates/memoger-core`. Add it to `src-tauri` as a path dependency.

- [ ] **Step 4: Write the failing lockdown tests** in `src-tauri/tests/lockdown.rs`:

```rust
#[test]
fn webview_can_call_only_core_and_memoger_commands() {
    let cap: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
    assert_eq!(cap["permissions"], serde_json::json!(["core:default"]));
}

#[test]
fn csp_allows_no_remote_origin() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let csp = conf["app"]["security"]["csp"].as_str().expect("csp must be set");
    assert!(csp.contains("default-src 'self'"));
    for origin in csp.split_whitespace().filter(|t| t.starts_with("http")) {
        assert_eq!(origin.trim_end_matches(';'), "http://ipc.localhost");
    }
}

#[test]
fn no_network_or_general_file_plugins() {
    let manifest = include_str!("../Cargo.toml");
    for banned in ["tauri-plugin-http", "tauri-plugin-shell", "tauri-plugin-fs",
                   "tauri-plugin-dialog", "reqwest"] {
        assert!(!manifest.contains(banned), "{banned} must not be a dependency");
    }
}
```

- [ ] **Step 5: Run them.** `cargo test -p memoger --test lockdown`. Expected: the first two FAIL (the scaffold grants `opener:default` and sets no CSP).

- [ ] **Step 6: Lock down.** `permissions` becomes exactly `["core:default"]`. CSP becomes `default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; connect-src ipc: http://ipc.localhost`. `tauri-plugin-opener` stays registered in Rust; the webview gets no permission for it.

- [ ] **Step 7: Verify.** `cargo test --workspace` passes. `pnpm tauri dev` opens a window titled Memoger with an empty page and no console errors.

- [ ] **Step 8: Commit** as `chore: scaffold Memoger with a locked-down shell`.

---

### Task 2: Win32 directory reader

**Files:**
- Create: `crates/memoger-core/src/winfs.rs`, `crates/memoger-core/tests/common/mod.rs`, `crates/memoger-core/tests/winfs.rs`

**Interfaces:**
- Produces:

```rust
pub struct RawEntry {
    pub name: OsString,
    pub attributes: u32,          // FILE_ATTRIBUTE_*
    pub reparse_tag: u32,         // 0 when not a reparse point
    pub logical_size: u64,        // EndOfFile
    pub disk_size: u64,           // AllocationSize
    pub created_ms: i64,          // Unix milliseconds
    pub modified_ms: i64,
    pub accessed_ms: i64,
    pub file_id: u64,
    pub link_target: Option<PathBuf>,   // set when is_link()
}
impl RawEntry {
    pub fn is_dir(&self) -> bool;
    pub fn is_link(&self) -> bool;      // reparse point whose tag is a name surrogate
}
pub fn is_name_surrogate(tag: u32) -> bool;                    // tag & 0x2000_0000 != 0
pub fn read_dir_raw(dir: &Path) -> io::Result<Vec<RawEntry>>;  // no "." or ".."
```

- Test helpers in `tests/common/mod.rs`: `tmp() -> tempfile::TempDir`, `write(path: &Path, bytes: usize)` (creates parent folders), `junction(link: &Path, target: &Path)` (runs `cmd /C mklink /J`), `by_name(Vec<RawEntry>) -> HashMap<String, RawEntry>`.

- [ ] **Step 1: Write the failing tests** in `tests/winfs.rs`:

```rust
#[test]
fn lists_sizes_ids_and_kinds() {
    let t = tmp();
    write(&t.path().join("a.bin"), 65_536);
    std::fs::create_dir(t.path().join("sub")).unwrap();
    std::fs::hard_link(t.path().join("a.bin"), t.path().join("b.bin")).unwrap();
    junction(&t.path().join("j"), &t.path().join("sub"));
    let e = by_name(read_dir_raw(t.path()).unwrap());
    assert_eq!(e.len(), 4);
    assert_eq!(e["a.bin"].logical_size, 65_536);
    assert!(e["a.bin"].disk_size >= 65_536);
    assert_eq!(e["a.bin"].file_id, e["b.bin"].file_id);
    assert!(e["a.bin"].modified_ms > 1_600_000_000_000);
    assert!(e["sub"].is_dir() && !e["sub"].is_link());
    assert!(e["j"].is_link());
    let target = e["j"].link_target.clone().unwrap();
    assert!(target.is_absolute() && target.ends_with("sub"));
    assert!(!target.to_string_lossy().starts_with(r"\\?\"));
    assert!(!target.to_string_lossy().starts_with(r"\??\"));
}

#[test]
fn reads_directory_larger_than_one_buffer() {
    let t = tmp();
    for i in 0..5_000 { write(&t.path().join(format!("file-with-a-long-name-{i:05}.dat")), 0); }
    assert_eq!(read_dir_raw(t.path()).unwrap().len(), 5_000);
}

#[test]
fn reads_directory_beyond_260_chars() {
    let t = tmp();
    let mut deep = t.path().to_path_buf();
    for _ in 0..10 { deep.push("a".repeat(40)); }
    std::fs::create_dir_all(&deep).unwrap();
    write(&deep.join("x.bin"), 1);
    assert!(deep.as_os_str().len() > 260);
    assert_eq!(read_dir_raw(&deep).unwrap().len(), 1);
}

#[test]
fn missing_directory_is_an_error() {
    assert!(read_dir_raw(&tmp().path().join("nope")).is_err());
}

#[test]
fn only_name_surrogates_are_links() {
    assert!(is_name_surrogate(0xA000_0003));   // junction
    assert!(is_name_surrogate(0xA000_000C));   // symlink
    assert!(!is_name_surrogate(0x9000_001A));  // OneDrive folder: a real directory, must be walked
}
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core --test winfs`. Expected: FAIL, `read_dir_raw` not found.

- [ ] **Step 3: Implement `winfs.rs`.** Open the directory with `CreateFileW` (`FILE_LIST_DIRECTORY`, all share modes, `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT`) on the `\\?\` form of the path. Loop `GetFileInformationByHandleEx` with `FileIdBothDirectoryInfo` and a 64 KiB buffer until `ERROR_NO_MORE_FILES`. One handle per directory, none per file. The reparse tag is the `EaSize` field when `FILE_ATTRIBUTE_REPARSE_POINT` is set. `link_target` comes from `std::fs::read_link` with any `\\?\` or `\??\` prefix stripped; a failure leaves it `None`.

- [ ] **Step 4: Run.** Same command. Expected: PASS, 5 tests.

- [ ] **Step 5: Commit** as `feat(core): read directories with size on disk and file ids`.

---

### Task 3: Categories, owners, zones and the classifier

**Files:**
- Create: `crates/memoger-core/src/category.rs`, `crates/memoger-core/src/zone.rs`

**Interfaces:**
- Produces:

```rust
// category.rs — serde camelCase
pub enum Category { System, RecycleBin, Caches, Games, Apps, Development,
                    Videos, Images, Audio, Documents, Archives, Other }
impl Category { pub const COUNT: usize = 12; pub const ALL: [Category; 12]; pub fn index(self) -> usize; }
pub fn file_type_category(name: &str) -> Category;

// zone.rs
pub enum OwnerKind { Windows, Program, Game, Project, ToolCache, You }     // serde camelCase
pub struct Owner { pub name: String, pub kind: OwnerKind, pub confirmed: bool }
pub struct Zone {
    pub path: PathBuf,               // a whole segment may be `*`
    pub category: Option<Category>,  // None: categorize by file type
    pub owner: Option<Owner>,
    pub child_owner: bool,           // each direct child folder is its own Program owner, confirmed = false
}
pub struct Env {
    pub system_drive: PathBuf, pub windows: PathBuf, pub program_files: Vec<PathBuf>,
    pub program_data: PathBuf, pub user_profile: PathBuf, pub local_app_data: PathBuf,
    pub roaming_app_data: PathBuf, pub one_drive: Option<PathBuf>,
}
impl Env {
    pub fn from_process() -> Env;
    pub fn fake(system_drive: &str, user_profile: &str) -> Env;   // conventional layout, for tests
}
pub struct Classifier { /* private */ }
impl Classifier {
    pub fn new(zones: Vec<Zone>) -> Self;
    pub fn zone_at(&self, dir: &Path) -> Option<&Zone>;   // the zone whose path IS dir, case-insensitive
}
pub fn is_project_marker(name: &str) -> bool;
pub const PROJECT_SKIP_DIRS: [&str; 3] = ["node_modules", ".git", "target"];
pub const SYSTEM_ROOT_FILES: [&str; 4] = ["pagefile.sys", "hiberfil.sys", "swapfile.sys", "DumpStack.log.tmp"];
```

- Extensions, all lowercase, matched case-insensitively:
  - Videos: `mp4 mkv mov avi wmv webm m4v flv mpg mpeg m2ts`
  - Images: `jpg jpeg png gif webp bmp tif tiff heic avif svg psd cr2 nef arw dng ico`
  - Audio: `mp3 wav flac aac m4a ogg wma opus aiff`
  - Documents: `pdf doc docx xls xlsx ppt pptx txt md rtf odt ods odp csv epub`
  - Archives: `zip rar 7z tar gz bz2 xz tgz iso img msi msix cab`
  - `ts` is deliberately absent from Videos: on a developer's PC it is TypeScript.

- [ ] **Step 1: Write the failing tests** (unit tests in each file):

```rust
// category.rs
assert_eq!(file_type_category("Holiday.MP4"), Category::Videos);
assert_eq!(file_type_category("main.ts"), Category::Other);
assert_eq!(file_type_category("setup.msi"), Category::Archives);
assert_eq!(file_type_category("noext"), Category::Other);
assert_eq!(Category::ALL.len(), Category::COUNT);

// zone.rs
let c = Classifier::new(vec![
    zone(r"C:\Users\b\AppData\Local", Some(Category::Apps)),
    zone(r"C:\Users\b\AppData\Local\pnpm", Some(Category::Development)),
    zone(r"C:\Users\b\AppData\Local\Google\Chrome\User Data\*\Cache", Some(Category::Caches)),
]);
assert_eq!(c.zone_at(Path::new(r"c:\users\B\appdata\local\PNPM")).unwrap().category,
           Some(Category::Development));
assert!(c.zone_at(Path::new(r"C:\Users\b\AppData\Local\pnpm\store")).is_none());
assert_eq!(c.zone_at(Path::new(r"C:\Users\b\AppData\Local\Google\Chrome\User Data\Profile 2\Cache"))
            .unwrap().category, Some(Category::Caches));
assert!(c.zone_at(Path::new(r"C:\Users\b\AppData\Local\Google\Chrome\User Data\Profile 2")).is_none());
assert!(is_project_marker("package.json") && is_project_marker("App.csproj") && is_project_marker(".git"));
assert!(!is_project_marker("readme.md"));
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core category zone`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** Exact zone paths go in a `HashMap` keyed by the lowercased path; the few wildcard zones are checked one by one. Inheritance down the tree is the index builder's job (Task 6), not the classifier's.

- [ ] **Step 4: Run.** Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): categories, owners and the location classifier`.

---

### Task 4: Table of known locations

**Files:**
- Create: `crates/memoger-core/src/detect/mod.rs`, `crates/memoger-core/src/detect/locations.rs`

**Interfaces:**
- Consumes: `Env`, `Zone`, `Owner`, `OwnerKind`, `Category` from Task 3.
- Produces: `pub fn known_zones(env: &Env) -> Vec<Zone>` and `pub fn shared_stores(env: &Env) -> Vec<PathBuf>` (returns `{local}\pnpm\store`).

The table. `{drive}` is `env.system_drive`, `{user}` the profile, `{local}` and `{roaming}` the AppData folders.

| Path | Category | Owner name | Kind |
|---|---|---|---|
| `{windows}` | System | Windows | Windows |
| `{drive}System Volume Information`, `Recovery`, `$WinREAgent`, `$SysReset`, `Windows.old`, `$Windows.~BT`, `$Windows.~WS` | System | Windows | Windows |
| `{drive}$Recycle.Bin` | RecycleBin | Recycle Bin | Windows |
| each of `{program_files}`, `{program_data}`, `{local}`, `{roaming}`, `{user}\AppData\LocalLow` | Apps | none, `child_owner = true` | |
| `{user}\.cargo` | Development | Rust (cargo) | ToolCache |
| `{user}\.rustup` | Development | Rust toolchains | ToolCache |
| `{user}\.nuget\packages`, `{local}\NuGet` | Development | NuGet | ToolCache |
| `{user}\.gradle` | Development | Gradle | ToolCache |
| `{local}\npm-cache`, `{roaming}\npm` | Development | npm | ToolCache |
| `{local}\pnpm`, `{local}\pnpm-cache` | Development | pnpm | ToolCache |
| `{local}\Yarn` | Development | Yarn | ToolCache |
| `{local}\pip` | Development | pip | ToolCache |
| `{local}\Temp` | Caches | Temporary files | Windows |
| `{local}\CrashDumps` | Caches | Crash dumps | Windows |
| `{local}\Microsoft\Windows\WER` | Caches | Windows error reports | Windows |
| `{local}\Google\Chrome\User Data\*\Cache`, `\*\Code Cache`, `\*\GPUCache` | Caches | Chrome | Program |
| `{local}\Microsoft\Edge\User Data\*\Cache`, `\*\Code Cache`, `\*\GPUCache` | Caches | Edge | Program |
| `{local}\BraveSoftware\Brave-Browser\User Data\*\Cache`, `\*\Code Cache`, `\*\GPUCache` | Caches | Brave | Program |
| `{local}\Mozilla\Firefox\Profiles\*\cache2` | Caches | Firefox | Program |
| `{user}\Documents`, `Downloads`, `Desktop`, `Pictures`, `Videos`, `Music`, and `env.one_drive` | none (by file type) | You | You |

Owners in this table have `confirmed = true`.

- [ ] **Step 1: Write the failing tests** in `locations.rs`. `find(&z, path)` returns the zone with that exact path.

```rust
let env = Env::fake(r"C:\", r"C:\Users\b");
let z = known_zones(&env);
assert_eq!(find(&z, r"C:\Windows").category, Some(Category::System));
assert_eq!(find(&z, r"C:\$Recycle.Bin").category, Some(Category::RecycleBin));
assert_eq!(find(&z, r"C:\Users\b\AppData\Local\Temp").owner.as_ref().unwrap().name, "Temporary files");
assert_eq!(find(&z, r"C:\Users\b\AppData\Local\pnpm").category, Some(Category::Development));
assert_eq!(find(&z, r"C:\Users\b\.cargo").owner.as_ref().unwrap().name, "Rust (cargo)");
assert_eq!(find(&z, r"C:\Users\b\Downloads").category, None);
assert_eq!(find(&z, r"C:\Users\b\Downloads").owner.as_ref().unwrap().kind, OwnerKind::You);
assert!(find(&z, r"C:\Users\b\AppData\Local").child_owner);
assert_eq!(find(&z, r"C:\Users\b\AppData\Local\Mozilla\Firefox\Profiles\*\cache2").category,
           Some(Category::Caches));
// the browser profile around a cache is never a cache
assert!(!z.iter().any(|z| z.category == Some(Category::Caches)
    && z.path == Path::new(r"C:\Users\b\AppData\Local\Google\Chrome\User Data")));
assert_eq!(shared_stores(&env), vec![PathBuf::from(r"C:\Users\b\AppData\Local\pnpm\store")]);
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core locations`. Expected: FAIL to compile.

- [ ] **Step 3: Implement** the table as data: one array of rows, one loop that expands them against `env`.

- [ ] **Step 4: Check each tool's default path against that tool's documentation** and put the URL in a comment on its row. If the documentation differs from this table, the documentation wins: fix the row and its test.

- [ ] **Step 5: Run.** Expected: PASS.

- [ ] **Step 6: Commit** as `feat(core): table of known system, cache and toolchain locations`.

---

### Task 5: Installed programs and games

**Files:**
- Create: `crates/memoger-core/src/detect/programs.rs`, `crates/memoger-core/src/detect/games.rs`
- Modify: `crates/memoger-core/src/detect/mod.rs`

**Interfaces:**
- Produces:

```rust
// programs.rs
pub struct InstalledProgram { pub name: String, pub install_location: Option<PathBuf> }
pub fn read_installed_programs() -> Vec<InstalledProgram>;   // registry, never fails: errors give an empty list
pub fn program_zones(programs: &[InstalledProgram], env: &Env) -> Vec<Zone>;

// games.rs
pub fn parse_library_folders(vdf: &str) -> Vec<PathBuf>;
pub fn parse_app_manifest(acf: &str) -> Option<(String, String)>;   // (name, installdir)
pub fn parse_epic_item(json: &str) -> Option<(String, PathBuf)>;    // (DisplayName, InstallLocation)
pub fn game_zones(env: &Env) -> Vec<Zone>;                          // never fails

// detect/mod.rs
pub fn detect_zones(env: &Env) -> Vec<Zone>;   // known_zones + program_zones + game_zones
```

- [ ] **Step 1: Write the failing tests.**

```rust
// programs.rs
let env = Env::fake(r"C:\", r"C:\Users\b");
let p = |n: &str, l: &str| InstalledProgram { name: n.into(), install_location: Some(l.into()) };
let z = program_zones(&[
    p("Docker Desktop", r"C:\Program Files\Docker"),
    p("Broken A", r"C:\"),
    p("Broken B", r"C:\Program Files"),
    p("Broken C", r"C:\Windows"),
    p("Broken D", r"C:\Users\b"),
    InstalledProgram { name: "No location".into(), install_location: None },
], &env);
assert_eq!(z.len(), 1);
assert_eq!(z[0].category, Some(Category::Apps));
assert_eq!(z[0].owner, Some(Owner { name: "Docker Desktop".into(), kind: OwnerKind::Program, confirmed: true }));

// games.rs
let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
assert_eq!(parse_library_folders(vdf),
           vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]);
let acf = "\"AppState\"\n{\n\t\"appid\"\t\"730\"\n\t\"name\"\t\"Counter-Strike 2\"\n\t\"installdir\"\t\"Counter-Strike Global Offensive\"\n}";
assert_eq!(parse_app_manifest(acf),
           Some(("Counter-Strike 2".into(), "Counter-Strike Global Offensive".into())));
assert_eq!(parse_app_manifest("garbage"), None);
assert_eq!(parse_epic_item(r#"{"DisplayName":"Fortnite","InstallLocation":"C:\\Program Files\\Epic Games\\Fortnite"}"#),
           Some(("Fortnite".into(), PathBuf::from(r"C:\Program Files\Epic Games\Fortnite"))));
assert_eq!(parse_epic_item("{}"), None);
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core programs games`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.**
  - Programs: read `SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*` under HKLM (64-bit and `WOW6432Node`) and HKCU with `windows-registry`; take `DisplayName` and `InstallLocation`. `program_zones` drops a location that is missing, a drive root, a broad root from Task 4, the Windows folder or the user profile.
  - Steam: `SteamPath` from `HKCU\Software\Valve\Steam`, else `C:\Program Files (x86)\Steam`. Each library's `steamapps` is a Games zone owned by "Steam"; each `steamapps\common\<installdir>` is a Games zone owned by the game's name. Parse the VDF text by its quoted key and value pairs, with `\\` unescaped. No parser dependency.
  - Epic: every `*.item` in `{program_data}\Epic\EpicGamesLauncher\Data\Manifests`.
  - All game and program owners here are `confirmed = true`.

- [ ] **Step 4: Run.** Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): detect installed programs, Steam and Epic games`.

---

### Task 6: The index

**Files:**
- Create: `crates/memoger-core/src/index.rs`, `crates/memoger-core/src/fixtures.rs`

**Interfaces:**
- Consumes: `RawEntry` (Task 2); `Classifier`, `Zone`, `Owner`, `is_project_marker`, `PROJECT_SKIP_DIRS`, `SYSTEM_ROOT_FILES`, `file_type_category` (Task 3).
- Produces `fixtures.rs`, compiled only under `cfg(test)` or the cargo feature `fixtures`: `file(name: &str, id: u64, bytes: u64) -> RawEntry`, `dir(name: &str, id: u64) -> RawEntry`, `link(name: &str, target: &str) -> RawEntry`.
- Produces (all `Serialize`, camelCase; `NodeId` is also `Deserialize`):

```rust
pub struct NodeId(pub u32);
pub enum NodeKind { Dir, File, Link }
pub struct NodeInfo {
    pub id: NodeId, pub parent: Option<NodeId>, pub name: String, pub kind: NodeKind,
    pub disk_size: u64,      // file: its attributed bytes; dir: the sum of its subtree
    pub logical_size: u64,
    pub item_count: u64,     // dir: files in its subtree; file or link: 1
    pub created_ms: i64, pub modified_ms: i64, pub accessed_ms: i64,
    pub category: Category,  // dir: the category holding the most bytes below it
    pub owner: Option<Owner>,
    pub shared: bool,        // the file has other hard links in this scan
    pub link_target: Option<String>,
}
pub struct Totals {
    pub files: u64, pub dirs: u64, pub disk_bytes: u64,
    pub category_bytes: [u64; Category::COUNT],
    pub top_level: Vec<(String, u64)>,   // root's direct children, name and bytes
}
pub struct IndexBuilder { /* private */ }
impl IndexBuilder {
    pub fn new(root: PathBuf, classifier: Classifier) -> Self;
    pub fn root(&self) -> NodeId;
    /// Adds one directory's entries. Returns the child directories to walk next. Links are not returned.
    pub fn add_listing(&mut self, dir: NodeId, entries: Vec<RawEntry>) -> Vec<(NodeId, PathBuf)>;
    pub fn mark_unreadable(&mut self, dir: NodeId);
    pub fn totals(&self) -> Totals;                         // running; hard links first-seen
    pub fn finish(self, shared_stores: &[PathBuf]) -> Index;
}
pub struct Index { /* private */ }
impl Index {
    pub fn root(&self) -> NodeId;
    pub fn len(&self) -> usize;
    pub fn info(&self, id: NodeId) -> Option<NodeInfo>;
    pub fn path(&self, id: NodeId) -> Option<PathBuf>;      // exact, not lossy
    pub fn children(&self, id: NodeId) -> &[NodeId];
    pub fn category_bytes(&self, dir: NodeId) -> [u64; Category::COUNT];
    pub fn totals(&self) -> Totals;
    pub fn unreadable(&self) -> Vec<PathBuf>;
    pub fn files(&self) -> impl Iterator<Item = NodeId> + '_;
}
```

Rules the builder applies:
- A directory's zone is `classifier.zone_at(its path)` if there is one, otherwise its parent's. With `child_owner`, each direct child folder gets owner `Program(<folder name>, confirmed = false)`.
- Where no zone applies, or the zone's owner kind is `You`, a directory whose listing holds a project marker becomes a project root: category Development, owner `Project(<folder name>, confirmed = true)`. The nearest root above a file wins. Below a directory named in `PROJECT_SKIP_DIRS` no new root is created.
- A file takes its zone's category, or `file_type_category(name)` when the zone has none. At the root of the system drive, names in `SYSTEM_ROOT_FILES` are System.
- A link is one node of kind `Link` with `disk_size` 0. It is never walked.
- `finish`: for each `file_id` seen more than once, the bytes go to one name. A name under any of `shared_stores` wins; otherwise the smallest full path, compared case-insensitively. The bytes are the largest `disk_size` any of the names reported. Every name gets `shared = true`. Then folder totals are rebuilt bottom-up.

- [ ] **Step 1: Write the failing tests** in `index.rs`. They build `RawEntry` values with the `fixtures` helpers; no filesystem.

```rust
#[test] fn children_sum_to_parent_and_categories_sum_to_total()   // totals.disk_bytes == sum(category_bytes) == info(root).disk_size
#[test] fn hard_links_counted_once_and_attributed_to_store()      // C:\s\store\f and C:\p\node_modules\f share id 7, 100 bytes;
                                                                  // finish(&[C:\s\store]): store file 100, project file 0, both shared, total 100
#[test] fn without_a_store_first_path_wins()                      // C:\b\x added before C:\a\x, same id: C:\a\x holds the bytes
#[test] fn shared_bytes_use_the_largest_reported_size()           // names report 0 and 100: attributed 100
#[test] fn zone_is_inherited_and_deepest_wins()                   // Local = Apps, Local\pnpm = Development:
                                                                  // Local\pnpm\store\x.mp4 is Development; Local\Foo\x.mp4 is Apps, owner "Foo", confirmed false
#[test] fn project_root_is_found_and_not_inside_node_modules()    // C:\code\app has package.json: C:\code\app\src\a.rs is Development, owner "app";
                                                                  // C:\code\app\node_modules\left-pad\index.js is still owner "app"
#[test] fn nearest_project_root_wins()                            // C:\code\mono\packages\web has its own package.json: its files are owner "web"
#[test] fn no_projects_inside_a_program_location()                // C:\Program Files\Foo with package.json stays Apps, owner "Foo"
#[test] fn links_are_recorded_not_walked()                        // add_listing returns nothing for the link; kind Link, disk_size 0, link_target set
#[test] fn system_root_files_are_system()                         // C:\pagefile.sys is System; C:\code\pagefile.sys is Other
#[test] fn dir_category_is_the_largest_share()                    // 10 bytes of mp4 and 90 of png below it: Images
#[test] fn unreadable_directories_are_listed()                    // mark_unreadable(d): unreadable() == [path of d]
#[test] fn non_unicode_name_round_trips_in_path() {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let bad = OsString::from_wide(&[0xD800, 0x61]);               // unpaired surrogate, then 'a'
    // add a file with this name under C:\x, finish
    assert!(!info.name.is_empty());                               // lossy, for display
    assert_eq!(index.path(id).unwrap().file_name().unwrap().encode_wide().collect::<Vec<_>>(),
               vec![0xD800, 0x61]);
}
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core index`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** One flat arena of nodes with a child list per directory and a per-directory `[u64; Category::COUNT]`. Names are kept as `OsString` so `path()` is exact. Link identity is a map from `file_id` to the nodes that carry it. Mark it: `// ponytail: one map entry per file, about 200 MB at five million files; keep only ids seen twice if memory matters`.

- [ ] **Step 4: Run.** Expected: PASS, 13 tests.

- [ ] **Step 5: Commit** as `feat(core): index with categories, owners and hard links counted once`.

---

### Task 7: The scanner

**Files:**
- Create: `crates/memoger-core/src/scan.rs`, `crates/memoger-core/tests/scan.rs`, `crates/memoger-core/examples/scan.rs`

**Interfaces:**
- Consumes: `read_dir_raw`, `RawEntry` (Task 2); `Classifier` (Task 3); `IndexBuilder`, `Index`, `Totals` (Task 6).
- Produces:

```rust
pub struct ScanOptions { pub threads: usize, pub progress_every: Duration }
impl Default for ScanOptions { /* threads = available_parallelism, progress_every = 200 ms */ }
pub enum ScanError { Cancelled, RootUnreadable(io::Error) }
pub type DirReader = dyn Fn(&Path) -> io::Result<Vec<RawEntry>> + Sync;

pub fn scan(root: &Path, classifier: Classifier, shared_stores: &[PathBuf], opts: &ScanOptions,
            cancel: &AtomicBool, on_progress: &mut dyn FnMut(&Totals, &Path)) -> Result<Index, ScanError>;
/// Same as `scan` with the directory reader supplied. `scan` passes `read_dir_raw`.
pub fn scan_with(reader: &DirReader, root: &Path, classifier: Classifier, shared_stores: &[PathBuf],
                 opts: &ScanOptions, cancel: &AtomicBool,
                 on_progress: &mut dyn FnMut(&Totals, &Path)) -> Result<Index, ScanError>;
```

- [ ] **Step 1: Write the failing tests** in `tests/scan.rs`. `quiet()` is a no-op progress callback and `none()` a classifier with no zones.

```rust
#[test]
fn scans_tree_and_totals_match() {
    let t = tmp();
    write(&t.path().join("a.bin"), 65_536);
    write(&t.path().join("d1/b.bin"), 65_536);
    write(&t.path().join("d1/d2/c.bin"), 65_536);
    let i = scan(t.path(), none(), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut quiet()).unwrap();
    assert_eq!(i.totals().files, 3);
    assert!(i.totals().disk_bytes >= 196_608);
    assert_eq!(i.totals().disk_bytes, i.info(i.root()).unwrap().disk_size);
}

#[test]
fn does_not_follow_junctions() {
    let t = tmp();
    write(&t.path().join("real/a.bin"), 65_536);
    junction(&t.path().join("alias"), &t.path().join("real"));
    let i = scan(/* as above */).unwrap();
    assert_eq!(i.totals().files, 1);
}

#[test]
fn cancel_stops_the_scan() {
    let t = tmp(); write(&t.path().join("a.bin"), 1);
    let r = scan(t.path(), none(), &[], &ScanOptions::default(), &AtomicBool::new(true), &mut quiet());
    assert!(matches!(r, Err(ScanError::Cancelled)));
}

#[test]
fn missing_directory_is_recorded_not_fatal() {
    let t = tmp();
    write(&t.path().join("ok/a.bin"), 65_536);
    std::fs::create_dir(t.path().join("gone")).unwrap();
    let gone = t.path().join("gone");
    let reader = |p: &Path| if p == gone { Err(io::ErrorKind::NotFound.into()) } else { read_dir_raw(p) };
    let i = scan_with(&reader, t.path(), none(), &[], &ScanOptions::default(),
                      &AtomicBool::new(false), &mut quiet()).unwrap();
    assert_eq!(i.totals().files, 1);
    assert_eq!(i.unreadable(), vec![gone.clone()]);
}

#[test]
fn unreadable_root_is_an_error() {
    let r = scan(&tmp().path().join("nope"), none(), &[], &ScanOptions::default(),
                 &AtomicBool::new(false), &mut quiet());
    assert!(matches!(r, Err(ScanError::RootUnreadable(_))));
}

#[test]
fn scans_deep_tree_past_max_path() {
    // ten levels of 40-character names with one 65,536-byte file at the bottom
    assert_eq!(i.totals().files, 1);
}

#[test]
fn progress_is_reported() {
    // progress_every = 0; count callback calls; the last Totals seen has files == 3
}
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core --test scan`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** `rayon::scope` with one task per directory. Workers call the reader and send `(NodeId, io::Result<Vec<RawEntry>>)` over `std::sync::mpsc`. One collector thread owns the `IndexBuilder`, calls `add_listing` or `mark_unreadable`, spawns the returned directories, and calls `on_progress` no more often than `progress_every`. Workers check `cancel` before each read. Mark it: `// ponytail: directory walk; reading the NTFS master file table is the upgrade if this is too slow, and needs administrator rights`.

- [ ] **Step 4: Write `examples/scan.rs`.** Takes a path, runs `detect_zones(&Env::from_process())` and `scan`, and prints time to first progress, total time, files, folders, bytes per category and the count of unreadable folders.

- [ ] **Step 5: Run.** `cargo test -p memoger-core --test scan`: PASS, 7 tests. `cargo run -p memoger-core --release --example scan -- .` prints totals for the repository.

- [ ] **Step 6: Commit** as `feat(core): parallel scan with progress, cancel and unreadable folders`.

---

### Task 8: Drives and reconciliation

**Files:**
- Create: `crates/memoger-core/src/volume.rs`

**Interfaces:**
- Produces (`Serialize`, camelCase):

```rust
pub struct Drive { pub letter: char, pub label: String, pub total: u64, pub free: u64 }
pub fn fixed_ntfs_drives() -> Vec<Drive>;
pub fn usage(root: &Path) -> io::Result<(u64, u64)>;           // (total, free) of the volume holding root
pub struct Reconciliation { pub used: u64, pub scanned: u64, pub unaccounted: u64, pub unreadable: Vec<String> }
pub fn reconcile(used: u64, scanned: u64, unreadable: Vec<PathBuf>) -> Reconciliation;
pub fn last_access_flag_means_recorded(value: u32) -> bool;    // value & 1 == 0
pub fn last_access_recorded() -> bool;                          // reads NtfsDisableLastAccessUpdate; false if unreadable
```

- [ ] **Step 1: Write the failing tests.**

```rust
let r = reconcile(1_000, 900, vec![PathBuf::from(r"C:\System Volume Information")]);
assert_eq!((r.used, r.scanned, r.unaccounted), (1_000, 900, 100));
assert_eq!(r.unreadable, vec![r"C:\System Volume Information".to_string()]);
assert_eq!(reconcile(900, 1_000, vec![]).unaccounted, 0);      // never negative
assert!(last_access_flag_means_recorded(0x8000_0002));         // system managed, recording on
assert!(!last_access_flag_means_recorded(0x8000_0003));
assert!(last_access_flag_means_recorded(0));
assert!(!last_access_flag_means_recorded(1));
let d = fixed_ntfs_drives();
assert!(d.iter().any(|d| d.total > d.free && d.free > 0));
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core volume`. Expected: FAIL to compile.

- [ ] **Step 3: Implement** with `GetLogicalDrives`, `GetDriveTypeW` (`DRIVE_FIXED`), `GetVolumeInformationW` (file system `NTFS`) and `GetDiskFreeSpaceExW`. The registry value is under `HKLM\SYSTEM\CurrentControlSet\Control\FileSystem`.

- [ ] **Step 4: Run.** Expected: PASS.

- [ ] **Step 5: Commit** as `feat(core): drives, volume usage and reconciliation`.

---

### Task 9: The query engine

**Files:**
- Create: `crates/memoger-core/src/query.rs`
- Modify: `crates/memoger-core/src/fixtures.rs`

**Interfaces:**
- Consumes: `Index`, `NodeId`, `NodeInfo`, `Category` (Tasks 3 and 6).
- Produces (`Serialize` and `Deserialize`, camelCase; enums with data are tagged with `kind`):

```rust
pub enum Scope { Children { parent: NodeId }, Files, Groups { by: GroupBy } }
pub enum GroupBy { Category, Owner, FileType, AgeBand }
pub enum Sort { Size, Created, Modified, Accessed, Name, ItemCount }
pub enum AgeBand { ThisMonth, ThisYear, OneToThreeYears, Older }   // by modified date: under 30 days, under 365, under 1,095, the rest
pub struct Filter {
    pub category: Option<Category>, pub owner: Option<String>,
    pub file_type: Option<String>,          // lowercase extension, "" for none
    pub age_band: Option<AgeBand>, pub min_size: Option<u64>,
    pub created: Option<(i64, i64)>, pub modified: Option<(i64, i64)>,   // inclusive Unix ms
    pub text: Option<String>,
}
pub struct Query { pub scope: Scope, pub filter: Filter, pub sort: Sort, pub descending: bool,
                   pub offset: usize, pub limit: usize }
pub enum Row { Item(NodeInfo), Group { key: String, label: String, disk_size: u64, count: u64 } }
pub struct Page { pub total: usize, pub rows: Vec<Row> }
pub struct QueryEngine { /* private: the last flat result, keyed by the query without offset and limit */ }
impl QueryEngine { pub fn new() -> Self; pub fn run(&mut self, index: &Index, q: &Query, now_ms: i64) -> Page; }
```

Behaviour:
- `Children`: rows are the folder's direct children. Only `category` and `text` apply. With a category, a folder shows that category's bytes below it and is left out at zero. `text` matches the row's own name.
- `Files`: every file on the drive, all filters apply. `text` matches the file's name or the name of any folder above it, case-insensitively.
- `Groups`: one row per group over the files that pass the filter. `key` is what the interface puts back into `Filter` to open the group: the category name, the owner name, the extension, or the age band. Files with no owner form the group with key `""` and label "Unknown", and `owner: Some("")` in a filter selects them.
- `limit` is capped at 500.
- Every `Filter` field is optional on the wire (`#[serde(default)]`).

- [ ] **Step 1: Write the failing tests.** Add `pub fn sample_index(now_ms: i64) -> Index` to `fixtures.rs`. It builds this index through `IndexBuilder` with no zones; the tests use `now_ms` = 2026-12-23:

| Path | Bytes | Category | Modified |
|---|---|---|---|
| `C:\media\holiday.mp4` | 500 | Videos | 10 days ago |
| `C:\media\old.mp4` | 300 | Videos | 4 years ago |
| `C:\media\pic.png` | 50 | Images | 200 days ago |
| `C:\code\app\package.json` | 1 | Development | 10 days ago |
| `C:\code\app\node_modules\x\index.js` | 100 | Development | 2 years ago |

```rust
#[test] fn children_sorted_by_size()            // Children(root), Size desc: ["media" 850, "code" 101]; total == 2
#[test] fn paging_reports_the_full_total()      // Files, limit 2, offset 2: rows.len() == 2, total == 5
#[test] fn category_filter_in_children_scope()  // Children(root), category Videos: ["media" 800]; "code" is absent
#[test] fn files_sorted_by_created_ascending()
#[test] fn groups_by_category_sum_to_total()    // rows: development 101, images 50, videos 800; the sum == totals().disk_bytes
#[test] fn groups_by_file_type()                // keys include "mp4" (800, count 2), "png", "js", "json"
#[test] fn groups_by_age_band()                 // thisMonth 501, thisYear 50, oneToThreeYears 100, older 300
#[test] fn groups_by_owner()                    // key "app" holds 101
#[test] fn text_matches_a_folder_above()        // Files, text "MEDIA": 3 rows
#[test] fn min_size_and_modified_range()
#[test] fn limit_is_capped_at_500()

#[test] #[ignore]                               // cargo test --release -- --ignored
fn five_million_files_answer_within_a_second() {
    // 5,000,000 synthetic files in 50,000 folders; Files scope, Sort::Size, limit 200
    // first run() under 1 s; a second run() with offset 200 under 50 ms
}
```

- [ ] **Step 2: Run.** `cargo test -p memoger-core query`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** Flat results are a `Vec<NodeId>` sorted with `rayon`'s `par_sort_unstable_by` and cached until the query (ignoring paging) changes. For `text` in `Files` scope, first flag every folder whose own name matches or whose parent is flagged, then test each file's name and its parent's flag. Mark it: `// ponytail: text does not match across a path separator; build full paths if that is ever wanted`.

- [ ] **Step 4: Run.** `cargo test -p memoger-core query`: PASS. `cargo test -p memoger-core --release query -- --ignored`: PASS.

- [ ] **Step 5: Commit** as `feat(core): paged queries with sort, filter and grouping`.

---

### Task 10: Commands

**Files:**
- Create: `src-tauri/src/state.rs`, `src-tauri/src/dto.rs`, `src-tauri/src/ops.rs`, `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: everything public from `memoger-core`.
- Produces, for the interface (JSON, camelCase):

```rust
// dto.rs
pub struct ItemRef { pub scan: u32, pub node: u32 }
pub enum ScanRoot { Drive { letter: char }, Folder { item: ItemRef } }      // tagged with `kind`
pub struct ScanProgress { pub totals: Totals, pub current: String }
pub struct Summary { pub scan: u32, pub root: String, pub whole_drive: bool, pub totals: Totals,
                     pub reconciliation: Option<Reconciliation>,             // Some only for a whole drive
                     pub drive_total: u64, pub drive_free: u64, pub last_access_recorded: bool }
pub struct ItemDetail { pub info: NodeInfo, pub path: String, pub category_bytes: [u64; Category::COUNT] }
pub enum AppError { NoScan, StaleScan, ScanRunning, NotFound, NotAFolder, Cancelled, Io(String) }   // tagged with `kind`

// state.rs
pub struct AppState { /* private */ }
impl AppState {
    pub fn new() -> Self;
    pub fn load(&self, index: Index, root: PathBuf, whole_drive: bool) -> u32;   // returns the new scan id
}

// ops.rs — the logic; commands.rs only forwards to these
pub fn list_drives() -> Vec<Drive>;
pub fn start_scan(state: &AppState, root: ScanRoot, on_progress: &mut dyn FnMut(ScanProgress)) -> Result<u32, AppError>;
pub fn cancel_scan(state: &AppState);
pub fn get_summary(state: &AppState) -> Result<Summary, AppError>;
pub fn query_rows(state: &AppState, scan: u32, query: Query) -> Result<Page, AppError>;
pub fn get_item(state: &AppState, item: ItemRef) -> Result<ItemDetail, AppError>;
pub fn resolve_path(state: &AppState, item: ItemRef) -> Result<PathBuf, AppError>;
```

- Commands registered with Tauri, same names as `ops`: `list_drives`, `start_scan` (takes a `tauri::ipc::Channel<ScanProgress>` and runs on a blocking thread), `cancel_scan`, `get_summary`, `query_rows`, `get_item`, `open_in_explorer`. `open_in_explorer(item)` calls `resolve_path` and then `tauri_plugin_opener::reveal_item_in_dir`.

- [ ] **Step 1: Write the failing tests** in `ops.rs`. Enable `memoger-core`'s `fixtures` feature as a dev-dependency. `loaded()` returns an `AppState` holding `memoger_core::fixtures::sample_index` (Task 9) as scan 1.

```rust
#[test] fn stale_scan_id_is_rejected() {
    let s = loaded();
    assert!(matches!(query_rows(&s, 99, files_query()), Err(AppError::StaleScan)));
    assert!(matches!(get_item(&s, ItemRef { scan: 99, node: 0 }), Err(AppError::StaleScan)));
    assert!(matches!(resolve_path(&s, ItemRef { scan: 99, node: 0 }), Err(AppError::StaleScan)));
}
#[test] fn ids_from_before_a_rescan_stop_working()       // load() again: the new id differs and the old one is StaleScan
#[test] fn unknown_node_is_not_found()                   // node 9_999_999: NotFound
#[test] fn no_scan_yet()                                 // AppState::new(): get_summary is NoScan
#[test] fn second_scan_while_running_is_rejected()       // mark the state as scanning: start_scan is ScanRunning
#[test] fn unknown_drive_letter_is_rejected()            // ScanRoot::Drive { letter: '#' }: NotFound
#[test] fn folder_root_must_be_a_folder_of_this_scan()   // a file's ItemRef as the root: NotAFolder
#[test] fn summary_has_reconciliation_only_for_a_whole_drive()
#[test] fn resolve_path_returns_the_exact_path()         // the ref of holiday.mp4 gives C:\media\holiday.mp4
```

- [ ] **Step 2: Run.** `cargo test -p memoger ops`. Expected: FAIL to compile.

- [ ] **Step 3: Implement.** `start_scan` checks the drive letter against `fixed_ntfs_drives()`, runs `detect_zones` and `scan` (passing `shared_stores(&env)`), then `load`s the result. A whole-drive scan gets `reconcile(total - free, totals.disk_bytes, unreadable)`. `ScanError::Cancelled` becomes `AppError::Cancelled` and leaves the previous scan loaded.

- [ ] **Step 4: Run.** `cargo test -p memoger`: PASS, including the lockdown tests from Task 1.

- [ ] **Step 5: Commit** as `feat(app): seven commands that take ids and fixed choices`.

---

### Task 11: Main screen shell, scan flow and category tiles

**Files:**
- Create: `src/api.ts`, `src/types.ts`, `src/format.ts`, `src/useMemoger.ts`, `src/components/TopStrip.tsx`, `src/components/CategoryTiles.tsx`, `src/styles/tokens.css`, `src/styles/app.css`, `src/App.test.tsx`, `src/format.test.ts`
- Modify: `src/App.tsx`, `src/main.tsx`, `package.json`, `vite.config.ts`

**Interfaces:**
- Consumes: the seven commands and wire types from Task 10.
- Produces:

```ts
// api.ts — one function per command
listDrives(): Promise<Drive[]>
startScan(root: ScanRoot, onProgress: (p: ScanProgress) => void): Promise<number>
cancelScan(): Promise<void>
getSummary(): Promise<Summary>
queryRows(scan: number, query: Query): Promise<Page>
getItem(item: ItemRef): Promise<ItemDetail>
openInExplorer(item: ItemRef): Promise<void>

// format.ts
formatBytes(n: number): string     // 1023 -> "1023 B", 1536 -> "1.5 KB", 1_073_741_824 -> "1.0 GB", 2e12 -> "1.8 TB"
formatDate(ms: number): string     // local date, "23 Dec 2026"
share(part: number, whole: number): string   // "12%", "<1%" below one percent, "0%" at zero

// useMemoger.ts — the screen's state
useMemoger(): { drives, summary, progress, scanning, error, query, setQuery, selected, select,
                startScan, cancelScan }
```

`types.ts` mirrors the Rust wire types by hand. Category labels: System, Recycle Bin, Caches and temporary files, Games, Apps, Development, Videos, Images, Audio, Documents, Archives and installers, Other.

- [ ] **Step 1: Design pass.** Use the `frontend-design` skill for the main screen in spec section 8: top strip, category row, list, detail panel. The output is `tokens.css` (colour, type, spacing, radius, motion) and the layout in `app.css`. Bundled fonts only. The result must read as a polished paid app, per the spec.

- [ ] **Step 2: Add the test tooling.** Dev dependencies `vitest`, `jsdom`, `@testing-library/react`, `@testing-library/user-event`; a `test` script; `environment: "jsdom"` in `vite.config.ts`.

- [ ] **Step 3: Write the failing tests.** `src/App.test.tsx` mocks `./api` with `vi.mock`.

```ts
// format.test.ts
expect(formatBytes(1023)).toBe("1023 B");
expect(formatBytes(1536)).toBe("1.5 KB");
expect(formatBytes(1_073_741_824)).toBe("1.0 GB");
expect(share(5, 1000)).toBe("<1%");
expect(share(0, 1000)).toBe("0%");

// App.test.tsx
it("lists drives and starts a scan of the chosen one")
  // listDrives -> [{ letter: "C", ... }]; click "Scan C:";
  // startScan called with ({ kind: "drive", letter: "C" }, expect.any(Function))
it("shows live totals while scanning and a working Cancel")
  // call the captured onProgress with totals.files = 42; "42" is on screen; click Cancel; cancelScan called
it("shows the reconciliation line with all three figures")
  // used 1000, scanned 900, unaccounted 100: all three formatted figures are on screen,
  // and the unreadable paths are listed under Unaccounted
it("shows one tile per category with size and share, and a tile filters the list")
  // click "Videos": queryRows called with a query whose filter.category === "videos"
it("shows an error inline, not in a dialog")
  // startScan rejects with { kind: "scanRunning" }: role="alert" text is on screen; no role="dialog"
```

- [ ] **Step 4: Run.** `pnpm test`. Expected: FAIL.

- [ ] **Step 5: Implement.** While `scanning`, the tiles and the top-level folder sizes come from `progress.totals`. When `startScan` resolves, load the summary and enable the list. Empty categories still show a tile, at zero.

- [ ] **Step 6: Run.** `pnpm test`: PASS. `pnpm tauri dev`: scan the repository's own drive, watch the tiles fill, and check the reconciliation line.

- [ ] **Step 7: Show the owner a screenshot** of the main screen with real data. It is not a gate; carry on unless they object.

- [ ] **Step 8: Commit** as `feat(ui): main screen with scan flow, totals and category tiles`.

---

### Task 12: The list, its controls and the detail panel

**Files:**
- Create: `src/components/VirtualList.tsx`, `src/components/ItemList.tsx`, `src/components/ListControls.tsx`, `src/components/DetailPanel.tsx`, `src/components/ItemList.test.tsx`
- Modify: `src/App.tsx`, `src/styles/app.css`

**Interfaces:**
- Consumes: `useMemoger`, `api.ts`, `format.ts` from Task 11; `Query`, `Row`, `Page`, `ItemDetail` from Task 10.
- Produces:

```ts
// VirtualList.tsx — fixed row height, renders only the rows in view
<VirtualList count={total} rowHeight={36} renderRow={(i) => ReactNode} onNeedRows={(from, to) => void} />
```

- Row columns: size bar and size, name, category, owner, date modified, date created, last opened. The last-opened column exists only when `summary.lastAccessRecorded` is true, and its header reads "Last opened (approximate)".
- Controls: view (Folders, All files, Biggest files, Grouped), group by, sort and direction, filters (category, owner, minimum size, date range, text). Folders view sends `Children`; a filter other than category or text switches to All files. Biggest files is `Files` sorted by size, descending.
- Keyboard: Up and Down move the selection, Enter or Right opens a folder or group, Backspace or Left goes up one level, Home and End jump. The list is one tab stop.
- Detail panel: full path, category, owner (name, and "likely" when not confirmed), sizes, dates, link target for a link, "shared with other locations" for a shared file, and the button "Open in File Explorer". A folder also gets "Scan only this folder", which calls `startScan({ kind: "folder", item })`.

- [ ] **Step 1: Write the failing tests** in `ItemList.test.tsx`, with `./api` mocked.

```ts
it("renders only the rows in view")                  // total 10,000: fewer than 100 row elements in the DOM
it("requests the next page when scrolled near the end")   // scroll: queryRows called with offset 200, limit 200
it("moves with the keyboard")                        // ArrowDown twice selects the third row; Enter on a folder sends
                                                     // scope { kind: "children", parent: <its id> }; Backspace returns
it("changes sort and direction")                     // choose "Date created", ascending: query.sort === "created", descending === false
it("opening a group applies its key as a filter")    // group row key "mp4" under FileType: filter.fileType === "mp4", scope files
it("hides Last opened when Windows does not record it")
it("opens the selected item in File Explorer")       // click the button: openInExplorer called with { scan, node } of the selection
it("scans only the selected folder")                 // click the button on a folder: startScan called with { kind: "folder", item: { scan, node } }
it("clears the selection and reloads on a stale scan error")   // queryRows rejects { kind: "staleScan" }: getSummary is called again
```

- [ ] **Step 2: Run.** `pnpm test`. Expected: the new tests FAIL.

- [ ] **Step 3: Implement.** Pages of 200 rows, kept in a map by page number and dropped when the query changes. `VirtualList` is hand-written for a fixed row height; no list library.

- [ ] **Step 4: Check accessibility by hand** in `pnpm tauri dev`: every control reachable by Tab, focus always visible, the list usable without a mouse, and motion off under the Windows "animation effects" setting.

- [ ] **Step 5: Run.** `pnpm test`: PASS.

- [ ] **Step 6: Commit** as `feat(ui): drill-down list with sort, group, filter and detail panel`.

---

### Task 13: Acceptance on the real drive

**Files:**
- None, unless a measurement fails.

- [ ] **Step 1: Measure the scanner alone.** `cargo run -p memoger-core --release --example scan -- C:\`. Record time to first progress, total time, file and folder counts, and peak memory (Task Manager, "Peak working set").

- [ ] **Step 2: Check against the targets.** First progress within 5 s, full scan within 10 minutes, memory under 2 GB. **If the scan takes longer than 10 minutes, stop and report to the owner:** the fix is reading the master file table, which needs administrator rights and is their decision.

- [ ] **Step 3: Run the app** with `pnpm tauri dev --release` and scan C:. Check each of these and note the result:
  - The reconciliation line adds up, and "Unaccounted" lists the folders that refused access.
  - The twelve tiles sum to "scanned".
  - `C:\Windows` is far smaller than File Explorer's "Size" for it and close to its "Size on disk".
  - The pnpm store is Development, and a project's `node_modules` shows "shared with other locations" on its files.
  - A cloud file marked online-only counts as zero.
  - Sorting All files by size, and typing in the text filter, each answer in under 1 s.
  - "Open in File Explorer" selects the right item, including one under a path longer than 260 characters.

- [ ] **Step 4: Fix what failed** in the task that owns it, with a test that would have caught it.

- [ ] **Step 5: Report to the owner:** the measurements, the checklist, and the five largest things found on the drive. Step 2 of the spec ("Know what is safe") gets its own plan next.
