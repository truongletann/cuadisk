# cuadisk — Design Document

Date: 2026-12-28
Repository: `D:\Workspace\Personal\cuadisk`
Status: Approved (100% Desktop WizTree + TreeSize Pro Parity + Dev Sweeper)

---

## 1. Intent & Why

The user currently uses **TreeSize** on Windows and is deeply familiar with its full interface and paid (TreeSize Pro) workflow, but finds TreeSize Pro too expensive. They want **cuadisk**: a free, fast, personal replacement for Windows 10/11 distributed as a single lightweight executable (`cuadisk.exe`) with no background services and no paid tiers.

The user explicitly requires **100% desktop feature parity** with **TreeSize Pro + WizTree** (no stripped-down "85% version"), combined with a clean, high-density Windows 11 Fluent UI inspired by TreeSize Pro, plus developer-first upgrades (**Dev Sweeper** and **Windows Bloat Inspector**).

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
1. **100% Desktop Parity with TreeSize Pro + WizTree:**
   - Familiar 2-pane layout: resizable **Left Folder Tree** (inline proportional `%` bars + customizable columns including Size, Allocated, % of Parent, Files, Folders, Modified/Created/Accessed, Attributes, Compression %) + **Right Analytical Workspace** (`Details`, WizTree `File View`, `Charts` [Treemap + Pie + Bar], `Extensions`, `Age of Files`, `Users`, `Search`, `Duplicates`, `Dev Sweeper`, `Windows Bloat`).
   - **Live Tree Filter:** Filter the entire folder tree and all right-pane views in real time (`*.mp4;*.mkv`, `-*.tmp`, regex, size, age, attributes) with dynamic per-folder size recalculation.
   - **Multi-Root / Multi-Drive Scanning:** Scan a single drive/folder, open multiple independent scan tabs, or combine multiple drives/folders into one unified scan root, with user-configurable **Exclude Lists**.
   - **Bulk File Operations:** Delete to Recycle Bin (`Del`), Permanent Delete (`Shift+Del`), **Move** (flatten or preserve directory structure), **Copy**, **Archive to `.zip`**, and **NTFS Hardlink Deduplication**.
   - **Full Export / Import & Snapshots:** Export to **CSV** (UTF-8 BOM for Excel & WizTree-compatible CSV), **JSON**, self-contained **HTML report**, and **Clipboard**; import WizTree/cuadisk CSV as a virtual scan; save/compare `.cdsnap` snapshots (`+Δ / -Δ` growth diff).
   - **Windows Explorer Integration & CLI:** Optional `"Scan with cuadisk"` Explorer context menu (clean `HKCU` registry toggle, no installer required) and CLI arguments for quick GUI launch or headless report export.
2. **WizTree-Class Scan Speed:** Direct **NTFS MFT** volume parsing when running elevated on local NTFS drives (scanning a 1 TB drive in seconds), with seamless automatic fallback to a high-speed multi-threaded Win32 walker when non-elevated or scanning non-NTFS volumes (FAT32, exFAT, ReFS, SMB/UNC network shares, or a single subfolder).
3. **Accurate Windows Disk Accounting:** Track both **Logical Size** and **Allocated Size on Disk** (handling NTFS compression, sparse files, and OneDrive cloud placeholders), deduplicate **hardlinks** in allocated totals, and safely handle **junctions/symlinks/reparse points** and **long paths (`\\?\`, >260 chars)**.
4. **Smart Dev Sweeper & Windows Bloat Inspector:** Project-aware detection of stale developer build artifacts (`node_modules`, `target/`, `.next`, `.turbo`, `.wrangler`, `.venv`, `__pycache__`, `dist/`, `build/`, `.gradle`, `bin/`+`obj/`, etc.) plus global dev caches, alongside a read-only inspector for major Windows space hogs (`WSL2 .vhdx`, `hiberfil.sys`, `pagefile.sys`, `%TEMP%`, Windows Update cache, `WinSxS`).
5. **Single-File Portability:** Release build compiles into a single portable `cuadisk.exe` (~6–12 MB) with zero background services and zero installer dependency.

### Non-Goals
- Cross-platform support (macOS/Linux) — Windows 10/11 x86_64 only.
- **Enterprise server-only remote connectors** from TreeSize Enterprise: Amazon S3, Azure Blob, SharePoint, SSH/SFTP, WebDAV, Active Directory domain reporting, SQL Server database storage, and scheduled SMTP email reports. *(Local/LAN SMB/UNC paths work out of the box via the Win32 scanner.)*
- Always-on background indexing daemons or scheduled automatic deletion.
- Directly deleting protected Windows OS files from the Windows Bloat inspector (advisory + official tools/commands only).

### Anti-Goals (Failure Conditions)
- **UI freeze or lag on 1M–3M+ file drives:** Sending full directory trees over IPC to the WebView or rendering unvirtualized DOM lists.
- **Unsafe deletion or hardlinking:** Following an NTFS junction/symlink into its target during recursive delete, permanently deleting without explicit confirmation, or losing file data if a hardlink replacement is interrupted.
- **Misleading disk numbers:** Double-counting hardlinks in allocated disk totals, counting OneDrive cloud-only placeholders as local disk usage, or ignoring NTFS sparse/compressed allocation.
- **Bloated or un-native feel:** Loose web-dashboard whitespace instead of a crisp, dense Windows 11 desktop tool; requiring installers or extra runtimes beyond Windows 10/11's built-in WebView2.

---

## 3. Constraints

- **Target OS:** Windows 10 (1903+ with WebView2 Runtime) and Windows 11, x86_64.
- **Available Local Toolchains:** Rust `1.100.0` (Cargo, MSVC target) and Node `v24.19.0` (npm).
- **Packaging:** Single portable release binary (`cuadisk.exe`, LTO + strip, frontend assets embedded via Tauri v2, statically linked WebView2Loader). Target size: ~6–12 MB.
- **Elevation / UAC Behavior *(Agent's call)*:** Launches as a standard user with no forced UAC prompt so startup is immediate. When scanning a local NTFS drive without Admin rights, displays a prominent 1-click **"Relaunch as Administrator (NTFS MFT fast scan)"** banner/button (plus an optional Settings toggle to always request elevation).
- **Config & Portable Storage *(Agent's call)*:** Stores preferences (`settings.json`) and exclude rules in `%APPDATA%\cuadisk` by default, or alongside `cuadisk.exe` if a `cuadisk.portable` file exists in the same directory.
- **UI Language *(Agent's call)*:** Vietnamese default UI keeping familiar TreeSize/WizTree terms readable (`File View`, `Top Files`, `Extensions`, `Treemap`, `Dev Sweeper`, `Allocated`), with instant **VI / EN** toggle.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
| :--- | :--- | :--- | :--- |
| **1. Rust + Tauri v2 (WebView2)** | 100% Rust core (MFT reader, parallel Win32 walker, in-memory arena tree, live filter engine, BLAKE3 duplicates, hardlink dedup, Dev Sweeper, shell/export ops) + dense Windows 11 Fluent React/TypeScript UI on WebView2. | Single `.exe` (~6–12 MB). Fast to deliver full 100% TreeSize Pro + WizTree UI fidelity (virtualized multi-column trees/grids, Canvas Treemap, Pie/Bar charts, Dark/Light Fluent themes, smooth Vietnamese IME). Trade-off: ~0.4–0.7s cold start and ~45–65 MB WebView2 RAM overhead. | **Selected by user** |
| **2. Rust + `egui` / `eframe`** | Pure Rust immediate-mode GPU UI, no WebView. | ~5–8 MB `.exe`, <0.2s startup, very low RAM, GPU Treemap. Trade-off: less native Windows desktop feel; dense multi-column TreeListView, column resizing/reordering, charts, and Vietnamese IME require heavy custom work. | Rejected |
| **3. Rust + Raw Win32 Native UI** | Pure Rust calling Win32 TreeView/ListView APIs directly. | Smallest `.exe` (~2–4 MB) and native Win32 widgets. Trade-off: 3–4× UI engineering and maintenance cost for DPI scaling, Dark Mode, charts, and Treemap. | Rejected |

*(Electron, Python, and C#/WPF were eliminated up front due to >120 MB bundle size, packaging overhead, or missing local SDK / single-file weight.)*

---

## 5. Architecture & Technical Design

### 5.1 Rust-Owned In-Memory Arena (`ScanStore`) *(Agent's call)*
To guarantee 60fps UI responsiveness on drives with 1M–3M+ files, the frontend **never** receives or holds the full tree. All scan state lives inside Rust:

- **Compact Arena Storage:** `Vec<Node>` indexed by `NodeId(u32)` (~56–68 bytes/node), backed by a contiguous UTF-8 name slab and an interned `ExtensionId(u16)` table. Target RAM footprint: ~80–120 MB per 1M files.
- **Per-Node Fields:** `parent: NodeId`, `first_child: NodeId`, `next_sibling: NodeId`, `name_span`, `ext_id`, `frn: u64` (MFT File Reference Number, `0` when unavailable), `flags` (dir, reparse/junction, symlink, hidden, system, readonly, archive, compressed, sparse, cloud_offline, hardlink_deduped, tombstoned), `logical_size: u64`, `allocated_size: u64`, `mtime_secs: i64`, `ctime_secs: i64`, `atime_secs: i64`, `file_count: u32`, `folder_count: u32`, `max_mtime_secs: i64`.
- **Post-Scan Aggregation:** Single bottom-up pass computes recursive `logical_size`, `allocated_size`, `file_count`, `folder_count`, and `max_mtime_secs` for every folder, plus caches root-level extension histograms and age buckets.
- **Live Filter Overlay (`FilterOverlay`):** When a **Live Tree Filter** is active, Rust evaluates the filter predicate in parallel over the arena and populates a lightweight per-node overlay (`matched: BitVec`, `filtered_size: Vec<u64>`, `filtered_allocated: Vec<u64>`, `filtered_files: Vec<u32>`) without mutating base scan totals. Clearing the filter drops the overlay immediately in O(1).
- **Live In-Place Mutation:** Deleting, moving, or hardlink-deduplicating files through cuadisk updates `ScanStore` in place (tombstoning removed nodes, adjusting ancestor totals, and refreshing active overlays) so the UI reflects freed bytes immediately without a full rescan.
- **Multi-Tab & Multi-Root Scans:** Users can keep multiple open scan tabs (each owning an isolated `ScanStore` that frees RAM immediately on close) OR launch a **Combined Scan** merging multiple drives/folders under a virtual `[Combined Scan]` root.

### 5.2 Dual Scanner Engine
1. **Engine A — Direct NTFS MFT Reader (Elevated + Local NTFS Volume):**
   - Opens volume handle `\\.\X:`, queries `FSCTL_GET_NTFS_VOLUME_DATA`, reads MFT extents sequentially in large aligned chunks via `FSCTL_GET_RETRIEVAL_POINTERS` / volume reads.
   - Parses `FILE` records with USA (Update Sequence Array) fixup validation: extracts `$STANDARD_INFORMATION` (created/modified/accessed timestamps, Win32 attributes), `$FILE_NAME` (parent FRN, name preferring Win32 namespace over DOS 8.3), `$DATA` (resident size vs non-resident logical & allocated/compressed/sparse size), and `$REPARSE_POINT`.
   - Reconstructs parent-child links via FRNs; unlinked NTFS system metadata (`$MFT`, `$LogFile`, `$Bitmap`, `$UsnJrnl`) is grouped under a `[NTFS Metadata]` virtual folder so drive totals match Windows Properties closely.
   - Deduplicates hardlinks by FRN so `allocated_size` is counted once per underlying file while every link remains visible in the tree.
2. **Engine B — Multi-Threaded Win32 Walker (Standard User / Non-NTFS / Subfolder / SMB-UNC):**
   - Parallel work-stealing traversal using `FindFirstFileExW` (`FindExInfoBasic`, `FIND_FIRST_EX_LARGE_FETCH`) with `\\?\` (or `\\?\UNC\`) long-path prefixes.
   - Applies user-configured **Exclude List** (path prefixes / glob patterns) before descending into excluded directories.
   - Fast `allocated_size` calculation: rounds `logical_size` up to volume cluster size for normal files (zero extra syscalls); calls `GetCompressedFileSizeW` only when `FILE_ATTRIBUTE_COMPRESSED` or `FILE_ATTRIBUTE_SPARSE_FILE` is set.
   - Handles reparse points safely: never recurses into junctions/symlinks; flags OneDrive cloud-only placeholders (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` / `FILE_ATTRIBUTE_OFFLINE`) with `allocated_size = 0`.
3. **Progressive Streaming Updates:** Both engines emit throttled progress events (~100ms) with scan mode (`NTFS MFT` vs `Win32 Multi-thread`), files/folders scanned, bytes discovered, elapsed time, and live top-level branch sizes.

### 5.3 IPC & 60fps UI Contract *(Agent's call)*
Frontend interacts with `ScanStore` exclusively through windowed, paginated Tauri commands:
- `get_drives()` — logical drives with filesystem type, total/used/free bytes, MFT eligibility.
- `start_scan(targets: Vec<String>, prefer_mft, exclude_rules)` / `cancel_scan(scan_id)` / `rescan_branch(scan_id, node_id)` / `close_scan(scan_id)`.
- `set_tree_filter(scan_id, filter_spec)` / `clear_tree_filter(scan_id)` — computes/clears `FilterOverlay` in Rust.
- `get_tree_children(scan_id, parent_id, sort_by, sort_dir, offset, limit)` — virtualized tree & `Details` view.
- `get_file_view(scan_id, scope_node_id, query, sort_by, sort_dir, offset, limit)` — WizTree-style flat all-files view (also powers `Top Files` preset).
- `get_extensions_summary(scan_id, scope_node_id, size_mode)` & `get_age_distribution(scan_id, scope_node_id, date_field, size_mode)`.
- `compute_charts(scan_id, scope_node_id, size_mode, top_n)` — Pie/Bar series data.
- `compute_treemap(scan_id, scope_node_id, width, height, size_mode, max_rects)` — squarified layout rectangles computed in Rust for 60fps HTML5 `<canvas>` rendering.
- `start_owner_scan(scan_id, scope_node_id)` — lazy Windows Owner (`Users` tab) scan with progress & cancellation.
- `search_nodes(scan_id, scope_node_id, search_spec, sort_by, offset, limit)`.
- `start_duplicate_scan(scan_id, scope_node_id, dup_spec)` & `dedup_hardlink(scan_id, groups)`.
- `get_dev_sweeper_items(scan_id, scope_node_id, stale_days, include_global_caches)`.
- `get_windows_bloat(scan_id)` — non-destructive Windows bloat summary.
- `file_ops` — `delete_items(recycle_bin | permanent)`, `move_items(dest, preserve_structure, conflict_policy)`, `copy_items(...)`, `zip_items(dest_zip, delete_originals)`, `open_explorer`, `open_terminal`, `show_properties`.
- `export_report(scan_id, scope_node_id, format: csv | wiztree_csv | json | html | clipboard, dest_path)` & `import_csv_scan(path)`.
- `save_snapshot(scan_id, dest_path, include_all_files)` & `compare_snapshot(baseline_path, current_scan_id)`.
- `settings` — Explorer context menu (`HKCU`) toggle, elevation preference, exclude list, extension groups, theme, language.

### 5.4 User Interface Design (Dense Windows 11 Fluent × TreeSize Pro)
- **Visual Direction:** Compact, high-density Windows 11 desktop aesthetic (not a spacious web dashboard): crisp `Segoe UI Variable` typography, `tabular-nums` right-aligned numeric columns, subtle Mica/surface layering in Dark & Light modes, 24–28px table row density, full keyboard navigation (`Up/Down/Left/Right`, `Enter`, `Del`, `Shift+Del`, `F5`, `Ctrl+F`, `Ctrl+C`), and resizable splitters/columns with persisted layout.
- **Top Ribbon / Compact Toolbar:**
  - Drive/Folder picker (with inline drive capacity bars + Multi-select option) + `Scan / Stop` + `Rescan` + `Admin MFT` status/relaunch badge.
  - Scan Tabs bar (`C:\`, `D:\`, `[Combined]`, imported CSV/Snapshot tabs).
  - Quick controls: `Size` / `Allocated` toggle, Unit (`Auto / GB / MB / KB`), **Live Tree Filter** bar (quick `Include` / `Exclude` patterns + advanced filter popover), `Export`, `Snapshot / Compare`, `Settings` (Theme / VI-EN / Explorer Context Menu / Excludes).
- **Main Split Workspace:**
  - **Left Pane (Folder Tree — resizable):** Virtualized expandable directory tree with TreeSize-style proportional `%` bar behind every row. Customizable columns: `Name`, `Size`, `Allocated`, `% of Parent`, `Files`, `Folders`, `Modified`, `Created`, `Accessed`, `Attributes`, `Compression %`, plus `+Δ / -Δ` columns automatically shown in Snapshot Compare mode. Clicking any folder scopes all right-pane views.
  - **Right Pane (Full Tabbed Analysis Workspace):**
    1. `Details` — Virtualized child folder & file grid for the selected branch, multi-select, inline `%` bar.
    2. `File View` — WizTree-style flat view of **all files** in scope (default sorted largest first = instant `Top Files`), with inline include/exclude filter (`*.mp4;*.mkv`, `-*.tmp`), quick size/extension chips, and multi-select actions.
    3. `Charts` — Switchable **Treemap** (60fps HTML5 `<canvas>`, extension-group colors, hover tooltip, double-click zoom, tree sync) + **Pie Chart** + **Bar Chart** (TreeSize Pro parity).
    4. `Extensions` — Extension summary table + horizontal bar chart + customizable extension groups + drill-down file list.
    5. `Age of Files` — Configurable age buckets selectable by `Last Modified`, `Created`, or `Last Accessed` date + bar chart + drill-down.
    6. `Users` — On-demand Windows File Owner breakdown (SID → `DOMAIN\User`), bar chart + drill-down.
    7. `Search` — TreeSize File Search with one-click presets (*Largest Files*, *Oldest Files*, *Temporary Files*, *Duplicates*, *Custom*) and multi-criteria filter builder + bulk actions (`Delete`, `Move`, `Copy`, `Zip`).
    8. `Duplicates` — Scoped 3-stage BLAKE3 duplicate finder with group view, smart-select rules (`Keep newest`, `Keep oldest`, `Keep shortest path`, `Keep in folder...`), and `Delete` / `Move` / **Hardlink Deduplicate** actions.
    9. `Dev Sweeper` — Project-grouped cleaner with stale-age filter (`All`, `> 14d`, `> 30d`, `> 90d`), category pills, global dev caches section, reclaimable size counter, and batch delete.
    10. `Windows Bloat` — Read-only diagnostic cards for Windows space hogs with plain-language explanations and safe action shortcuts.
- **Bottom Status Bar:** Active engine (`NTFS MFT` vs `Win32 Multi-thread`), scan duration, active filter indicator, total files/folders in scope, selected items count & total size.

### 5.5 Feature Deep-Dives

#### Dev Sweeper *(Agent's call on rules & safety)*
- **Project-Marker Verification:** Artifact folders are matched alongside sibling project markers to prevent false positives on ordinary folders named `dist` or `build`:
  - `node_modules` → `package.json`
  - `target` → `Cargo.toml` (or Maven `pom.xml`)
  - `.next`, `.nuxt`, `.svelte-kit`, `.turbo`, `.parcel-cache`, `.wrangler`, `dist`, `build` → `package.json` / `wrangler.toml` / `wrangler.jsonc` / `vite.config.*`
  - `.venv`, `venv`, `__pycache__`, `.pytest_cache`, `.mypy_cache` → `pyproject.toml` / `requirements.txt` / `*.py`
  - `.gradle`, `build` → `build.gradle` / `build.gradle.kts` / `settings.gradle*`
  - `bin` + `obj` → `*.csproj` / `*.fsproj`
- **Last Source Activity Date:** Computes the latest `mtime` across project files **excluding** matched artifact directories, so stale age reflects actual coding activity.
- **Global Dev Caches:** Separate collapsible group (unchecked by default) covering `%LOCALAPPDATA%\npm-cache`, `%LOCALAPPDATA%\pnpm\store`, `%USERPROFILE%\.cargo\registry\cache`, `%LOCALAPPDATA%\pip\cache`, `%LOCALAPPDATA%\uv\cache`, `%USERPROFILE%\.nuget\packages`, `%USERPROFILE%\.gradle\caches`.
- **No Nested Double-Counting:** Stops artifact matching inside an already-matched artifact root (e.g., nested `node_modules`).

#### Duplicate Finder & Hardlink Deduplication *(Agent's call on safety)*
- **3-Stage Pipeline (on-demand, cancelable):**
  1. Group non-zero, non-reparse files in scope by exact `logical_size` (`>= min_size`, default `1 MB`, configurable down to `1 B`); deduplicate files already sharing the same NTFS FRN; discard unique sizes.
  2. Parallel partial BLAKE3 hash of first 4 KB + last 4 KB (for files `> 8 KB`); discard unique partial hashes.
  3. Parallel full streaming BLAKE3 on remaining candidates with live progress.
- **Smart Selection Safety:** Auto-select presets always keep at least 1 copy unchecked; attempting to delete every copy in a group shows a clear warning requiring explicit override.
- **Safe NTFS Hardlink Deduplication:** Only allowed for duplicates on the **same NTFS volume** (verified by volume serial). For each replaced duplicate, creates a temporary hardlink to the kept master (`CreateHardLinkW`) in the target directory, swaps atomically (`ReplaceFileW` / rollback on failure), and updates `ScanStore` (`hardlink_deduped` flag, reducing `allocated_size` immediately).

#### Bulk Move / Copy / Zip & Safe Deletion *(Agent's call)*
- **Default Delete:** Moves items to Windows Recycle Bin via Win32 `IFileOperation` (fast batching, long-path safe, clear warning if exceeding Recycle Bin limit).
- **Permanent Delete:** Always requires an explicit confirmation modal showing item count, total size, and path preview.
- **Junction / Symlink Protection:** Recursive delete checks reparse attributes before entering any directory — junctions/symlinks have only the link removed (`RemoveDirectoryW`), never their targets.
- **Bulk Move / Copy / Zip:** Runs asynchronously on Rust worker threads with live progress, cancellation, per-item error summary, conflict policy (`Skip` / `Auto-rename` / `Overwrite`), and TreeSize-style option to **Preserve relative folder hierarchy** or **Flatten** into destination. Zip uses streaming compression with optional post-verify deletion (unchecked by default).

#### Export / Import, Snapshots, Explorer Menu & CLI *(Agent's call)*
- **Exports:**
  - `CSV (Excel)` — UTF-8 with BOM, full columns.
  - `WizTree CSV` — compatible column layout (`File Name,Size,Allocated,Modified,Attributes,Files,Folders`) supporting both export and re-import into a read-only virtual tab.
  - `JSON` — structured tree or flat table export.
  - `HTML Report` — single self-contained printable/shareable report with summary bar charts and top folders/files.
  - `Clipboard` — tab-separated copy of current selection or table.
- **Snapshots (`.cdsnap`):** zstd-compressed binary format (`postcard`) storing scan metadata + hierarchy (default: all folders + files `>= 1 MB`, toggleable to full file list). Compare mode diffs Baseline vs Live Scan (or Snapshot B) and adds inline `+Δ / -Δ` columns and a "Top Growth" view.
- **Explorer Context Menu:** Settings toggle cleanly adds/removes `HKCU\Software\Classes\Drive\shell\cuadisk`, `Directory\shell\cuadisk`, and `Directory\Background\shell\cuadisk` pointing to current `cuadisk.exe` path (zero admin required, cleanly uninstalled on toggle off).
- **CLI Modes:**
  - `cuadisk.exe D:\Projects` or `cuadisk.exe C:\ D:\` → opens GUI and immediately scans the specified target(s).
  - `cuadisk.exe --scan D:\ --export-csv out.csv` (also `--export-wiztree-csv`, `--export-json`, `--export-html`, `--save-snapshot`, `--exclude <glob>`) → runs headless and exits with status code `0` on success.

#### Windows Bloat Inspector *(Agent's call)*
- Non-destructive inspection of `hiberfil.sys`, `pagefile.sys`, `swapfile.sys`, `$Recycle.Bin`, `%TEMP%`, `C:\Windows\Temp`, `C:\Windows\SoftwareDistribution\Download`, `C:\Windows\WinSxS`, and WSL2 `ext4.vhdx` / Docker WSL `.vhdx` files.
- Displays size, plain-language explanation, and safe actions (open Storage Sense / Disk Cleanup, open `%TEMP%`, copy safe commands like `dism /online /cleanup-image /startcomponentcleanup`, `powercfg /h off`, `wsl --shutdown`).

---

## 6. Phased Delivery Plan *(Agent's call)*

All 100% of desktop features are included in the plan and delivered across three clean, shippable milestones:

- **Milestone 1 — Core Engine & TreeSize/WizTree Foundation:**
  - Tauri v2 + Rust scaffold + single-`.exe` release profile.
  - `ScanStore` flat arena + `FilterOverlay` + Dual Scanner Engine (NTFS MFT Reader + Multi-Threaded Win32 Walker, single & multi-root, exclude list) + Admin relaunch.
  - Dense Windows 11 Fluent × TreeSize Pro 2-pane UI: Left virtualized Tree (inline `%` bars + customizable columns), Multi-tab scans, Live Tree Filter, `Details`, WizTree `File View`, `Charts` (Treemap + Pie + Bar), `Extensions`, `Age of Files` (Modified/Created/Accessed), `Search`, `Dev Sweeper`.
  - Safe Delete (Recycle Bin + Permanent w/ junction protection) & native Windows Shell actions (`Explorer`, `Terminal`, `Copy Path`, `Properties`, `Rescan Branch`).
- **Milestone 2 — Pro Power Features:**
  - 3-stage BLAKE3 `Duplicates` finder + smart-select presets + safe **NTFS Hardlink Deduplication**.
  - Bulk **Move / Copy / Archive to `.zip`** (with preserve-structure & conflict policies).
  - `Users` tab (on-demand Windows file owner breakdown).
  - `.cdsnap` Snapshot Save & Compare (`+Δ / -Δ` inline tree columns + Top Growth view).
  - `Windows Bloat` inspector panel.
- **Milestone 3 — Export, Integration & Polish:**
  - Full Export (`CSV`, `WizTree CSV`, `JSON`, `HTML`, `Clipboard`) + Import CSV into virtual scan tab.
  - Windows Explorer `"Scan with cuadisk"` (`HKCU`) toggle + CLI modes (GUI target launch & headless export).
  - Complete VI/EN i18n, Dark/Light Fluent theme refinement, keyboard shortcuts polish, and cleaned-up `README.md` (fixing existing control-character typos).

---

## 7. What's Left to the Builder

- Exact frontend libraries inside Tauri v2 (recommended: React + TypeScript + Vite + Tailwind CSS + `@tanstack/react-virtual` + lightweight SVG/Canvas charts).
- Exact Rust crate versions (`tauri` 2.x, `windows` crate for Win32/MFT/IFileOperation/Security APIs, `rayon`, `blake3`, `zstd`, `postcard`, `zip`, `clap`, etc.) and internal crate/module organization.
- Exact Fluent color tokens, icon set, and micro-interaction polish within the dense Windows 11 desktop aesthetic.
- Automated unit/integration tests (MFT record parser & USA fixup tests, Win32 walker hardlink/junction/long-path/exclude tests, Live Tree Filter overlay tests, Dev Sweeper marker & stale-date tests, 3-stage duplicate & hardlink rollback tests, snapshot diff & CSV round-trip tests).
