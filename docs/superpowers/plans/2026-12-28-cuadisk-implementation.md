# cuadisk Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `cuadisk`, a single-file portable Windows 10/11 desktop disk analyzer and dev cleaner achieving 100% local desktop feature parity with TreeSize Pro + WizTree plus Dev Sweeper and Windows Bloat Inspector.

**Architecture:** Cargo workspace separating a pure Rust systems engine (`crates/cuadisk-core`) from a thin Tauri v2 Windows shell (`src-tauri`) and a dense Windows 11 Fluent React/TypeScript UI (`src`). All multi-million-node scan trees, live filter overlays, duplicate hashing, and treemap layouts stay inside Rust RAM; the WebView queries paginated windows over IPC for 60fps UI responsiveness.

**Tech Stack:** Rust `1.100.0` (`x86_64-pc-windows-msvc`), Tauri v2, `windows` crate (Win32/NTFS MFT/`IFileOperation`/Security/Registry), `rayon`, `blake3`, `zstd`, `postcard`, `zip`, `clap`, `serde`; Node `v24.19.0`, Vite, React 19, TypeScript, Tailwind CSS v4, `@tanstack/react-virtual`, Vitest.

**Spec:** [2026-12-28-cuadisk-design.md](file:///D:/Workspace/Personal/cuadisk/docs/superpowers/specs/2026-12-28-cuadisk-design.md)

## Global Constraints

- Target OS: Windows 10 (1903+ with WebView2 Runtime) and Windows 11, x86_64 only.
- Local toolchains: Rust `1.100.0` (`x86_64-pc-windows-msvc`), Node `v24.19.0` (`npm 11.17.0`).
- Packaging: single portable release `cuadisk.exe` (~6–12 MB; `lto = true`, `strip = true`, embedded frontend assets, statically linked WebView2Loader, zero background services, zero installer required).
- Startup elevation: launches as standard user without UAC prompt; 1-click Admin relaunch for NTFS MFT fast scan (plus optional Settings toggle).
- Portable storage: `%APPDATA%\cuadisk\settings.json` by default, or next to `cuadisk.exe` when `cuadisk.portable` exists alongside the binary.
- UI language: Vietnamese default keeping familiar TreeSize/WizTree technical terms (`File View`, `Top Files`, `Extensions`, `Treemap`, `Dev Sweeper`, `Allocated`), with instant VI/EN toggle.
- Performance contract: frontend never receives full directory trees; all tree/list/search views are virtualized and paginated from Rust RAM.

## Review Focus

1. **NTFS Junction / Cyclic Symlink Loop & Destructive Delete:** A folder with a junction pointing to another directory or an ancestor must never cause infinite traversal, and Permanent Delete must remove only the junction link (`RemoveDirectoryW`), leaving the target untouched. *(Pinned in Task 3 & Task 7)*
2. **Corrupt / Truncated NTFS MFT Record or Bad USA Fixup:** Raw volume MFT reads hitting zeroed records, invalid `"FILE"` magic, or mismatched Update Sequence Array signatures must skip cleanly with a warning counter instead of panicking. *(Pinned in Task 4)*
3. **Long Paths (>260 chars) & Vietnamese/Unicode Filenames:** Deep `node_modules` paths exceeding `MAX_PATH` and Vietnamese diacritics must work without error across Win32 traversal, deletion, `.zip` archiving, and UTF-8 BOM CSV export/import. *(Pinned in Task 3, Task 7, Task 17)*
4. **Cross-Volume or Locked-File NTFS Hardlink Deduplication:** Attempting hardlink dedup across different volumes or on a file locked by another process must never delete the duplicate copy; locked targets must roll back cleanly with per-item error reporting. *(Pinned in Task 12)*
5. **Deleting All Duplicate Copies & Mutating Store Under Active Live Tree Filter:** Smart-select presets must keep ≥1 copy and all-copy deletion must require explicit override; deleting nodes while `FilterOverlay` is active must update both base totals and overlay counts using saturating arithmetic without panicking. *(Pinned in Task 2 & Task 12)*

---

## File Map

- `Cargo.toml` — Cargo workspace (`crates/cuadisk-core`, `src-tauri`) + size-optimized `[profile.release]`.
- `crates/cuadisk-core/src/`:
  - `lib.rs` — crate root, `CoreError`, `CoreResult`.
  - `store.rs` — `ScanStore` flat arena, `Node`, `NodeId`, `NodeFlags`, `ExtensionTable`, aggregation, live mutation.
  - `filter.rs` — `FilterSpec`, `FilterOverlay` parallel evaluator & live recalculation.
  - `drives.rs` — logical drive enumeration, filesystem type, cluster size, MFT eligibility.
  - `scanner/mod.rs`, `scanner/win32_walker.rs`, `scanner/mft_parser.rs`, `scanner/mft_reader.rs` — dual scan engine, exclude list, multi-root combine.
  - `query.rs` — paginated tree children, WizTree `File View`, `Extensions`, `Age`, `Charts` (Pie/Bar), squarified `Treemap`, `Search`.
  - `sweeper.rs` — project-marker Dev Sweeper + global dev caches.
  - `file_ops.rs` — Recycle Bin (`IFileOperation`), junction-safe Permanent Delete, Bulk Move/Copy/Zip, shell openers.
  - `duplicates.rs` — 3-stage BLAKE3 pipeline, smart-select, atomic NTFS hardlink dedup.
  - `owners.rs` — lazy Windows File Owner (`Users` tab) scanner.
  - `snapshot.rs` — `.cdsnap` zstd+postcard save/load & diff engine.
  - `bloat.rs` — read-only Windows Bloat inspector.
  - `export.rs` — CSV (Excel BOM & WizTree), JSON, HTML, Clipboard export + CSV import.
  - `settings.rs` — portable/AppData `settings.json`, excludes, extension groups.
  - `explorer_menu.rs` — `HKCU` Windows Explorer `"Scan with cuadisk"` toggle.
- `src-tauri/src/` — `main.rs` (CLI + GUI entry), `lib.rs` (app state + Admin relaunch), `commands.rs` (typed IPC).
- `src/` — React 19 + TypeScript + Tailwind v4 dense Windows 11 Fluent × TreeSize Pro UI (`types/api.ts`, `lib/*`, `store/appStore.ts`, `styles/fluent.css`, `components/*`, `components/tabs/*`).

---

## Milestone 1 — Core Engine & TreeSize/WizTree Foundation

### Task 1: Cargo Workspace & Tauri v2 + React/Vite Scaffold

**Files:**
- Create: `Cargo.toml`
- Create: `crates/cuadisk-core/Cargo.toml`, `crates/cuadisk-core/src/lib.rs`
- Create: `src-tauri/Cargo.toml`, `src-tauri/build.rs`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src-tauri/src/main.rs`, `src-tauri/src/lib.rs`
- Create: `package.json`, `tsconfig.json`, `vite.config.ts`, `vitest.config.ts`, `index.html`, `src/main.tsx`, `src/App.tsx`, `src/App.test.tsx`

**Interfaces:**
- Consumes: local `rustc 1.100.0`, `cargo`, `node v24.19.0`, `npm 11.17.0`.
- Produces:
  - `cuadisk_core::{CoreError, CoreResult}`
  - Runnable Cargo workspace (`cargo test -p cuadisk-core`, `cargo check -p cuadisk`) and Vitest suite (`npm test`).

- [ ] **Step 1: Create workspace manifests and stub `crates/cuadisk-core/src/lib.rs` with failing smoke test**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crate_exposes_version_and_error() {
        assert_eq!(APP_NAME, "cuadisk");
        let err = CoreError::NotFound("x".into());
        assert!(err.to_string().contains("x"));
    }
}
```

- [ ] **Step 2: Run Cargo test to verify workspace resolves and test fails before implementation**

Run: `cargo test -p cuadisk-core`
Expected: FAIL (`APP_NAME` / `CoreError` not yet defined)

- [ ] **Step 3: Implement `APP_NAME`, `CoreError` (via `thiserror`), `CoreResult<T>`, plus minimal Tauri v2 `src-tauri` and Vite + React 19 + Tailwind v4 + Vitest frontend scaffold**

Configure `[profile.release]` in root `Cargo.toml` with `opt-level = 3`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`. Configure `src-tauri/tauri.conf.json` for single portable Windows exe (`productName: "cuadisk"`, `identifier: "xyz.core47.cuadisk"`, minimum window `1100x680`).

- [ ] **Step 4: Run Rust and frontend checks**

Run: `npm install; cargo test -p cuadisk-core; cargo check -p cuadisk; npm test`
Expected: All PASS (exit code 0)

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/cuadisk-core src-tauri package.json package-lock.json tsconfig.json vite.config.ts vitest.config.ts index.html src
git commit -m "chore: scaffold Cargo workspace, cuadisk-core, Tauri v2, and React frontend"
```

---

### Task 2: `ScanStore` Flat Arena, Aggregation, Live Mutation & `FilterOverlay`

**Files:**
- Create: `crates/cuadisk-core/src/store.rs`
- Create: `crates/cuadisk-core/src/filter.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`

**Interfaces:**
- Consumes: `CoreError`, `CoreResult`.
- Produces:
  - `NodeId(pub u32)` (`NodeId::NONE = u32::MAX`)
  - `NodeFlags` (`DIR`, `REPARSE`, `SYMLINK`, `HIDDEN`, `SYSTEM`, `READONLY`, `ARCHIVE`, `COMPRESSED`, `SPARSE`, `CLOUD_OFFLINE`, `HARDLINK_DEDUPED`, `TOMBSTONED`)
  - `Node` (parent, first_child, next_sibling, name_span, ext_id, frn, flags, logical_size, allocated_size, mtime_secs, ctime_secs, atime_secs, file_count, folder_count, max_mtime_secs)
  - `ScanStore::{new, add_node, finalize_aggregation, node_path, children_of, tombstone_subtree, apply_filter, clear_filter, active_filter, effective_sizes}`
  - `FilterSpec`, `FilterOverlay`

- [ ] **Step 1: Write failing unit tests for arena aggregation, live mutation under active filter, and Review Focus #5**

```rust
#[test]
fn aggregates_recursive_sizes_and_recalculates_on_tombstone_with_active_filter() {
    let mut store = ScanStore::new("D:\\root", ScanMode::Win32);
    let sub = store.add_node(store.root_id(), "sub", NodeFlags::DIR, 0, 0, 100, 100, 100, 0);
    let mp4 = store.add_node(sub, "clip.mp4", NodeFlags::empty(), 500, 512, 200, 100, 200, 0);
    let txt = store.add_node(sub, "note.txt", NodeFlags::empty(), 50, 64, 150, 100, 150, 0);
    store.finalize_aggregation();
    assert_eq!(store.node(store.root_id()).logical_size, 550);
    assert_eq!(store.node(store.root_id()).file_count, 2);

    store.apply_filter(FilterSpec { include_globs: vec!["*.mp4".into()], ..Default::default() }).unwrap();
    assert_eq!(store.effective_sizes(store.root_id()), (500, 512, 1));

    store.tombstone_subtree(mp4);
    assert_eq!(store.node(store.root_id()).logical_size, 50);
    assert_eq!(store.effective_sizes(store.root_id()), (0, 0, 0));
    // Re-tombstoning or clearing filter must never underflow
    store.tombstone_subtree(mp4);
    store.clear_filter();
    assert_eq!(store.effective_sizes(store.root_id()), (50, 64, 1));
    let _ = txt;
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core store::tests`
Expected: FAIL (module/types not defined)

- [ ] **Step 3: Implement `store.rs` and `filter.rs`**

Use contiguous `String` name slab (`u32` offset + `u16` len) and lowercase interned `ExtensionTable` (`u16` `ExtensionId`) to keep `Node` compact. `FilterSpec` supports semicolon-delimited include/exclude globs (`*.mp4;*.mkv`, `-*.tmp`), optional regex, min/max size, date range (`mtime`/`ctime`/`atime`), required/excluded `NodeFlags`, and files-only/folders-only toggles. `FilterOverlay` computes parallel match bits + bottom-up filtered `(logical, allocated, file_count)` without mutating base nodes; `tombstone_subtree` updates both base ancestors and active `FilterOverlay` via `saturating_sub`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core store filter`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/store.rs crates/cuadisk-core/src/filter.rs crates/cuadisk-core/src/lib.rs
git commit -m "feat(core): add ScanStore flat arena, live mutation, and FilterOverlay"
```

---

### Task 3: Drive Enumeration & Multi-Threaded Win32 Walker

**Files:**
- Create: `crates/cuadisk-core/src/drives.rs`
- Create: `crates/cuadisk-core/src/scanner/mod.rs`
- Create: `crates/cuadisk-core/src/scanner/win32_walker.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`

**Interfaces:**
- Consumes: `ScanStore`, `NodeFlags`, `NodeId`, `windows` crate Win32 FileSystem APIs.
- Produces:
  - `DriveInfo { root, label, fs_type, total_bytes, free_bytes, cluster_size, mft_eligible }`
  - `list_drives() -> CoreResult<Vec<DriveInfo>>`
  - `ScanMode { NtfsMft, Win32, Combined, ImportedCsv }`
  - `ScanOptions { targets: Vec<String>, prefer_mft: bool, exclude_patterns: Vec<String> }`
  - `ScanProgress { mode, files_scanned, folders_scanned, bytes_scanned, elapsed_ms, top_children }`
  - `ScanCancelToken` (`Arc<AtomicBool>`)
  - `scan_targets(opts: &ScanOptions, cancel: &ScanCancelToken, on_progress: impl Fn(ScanProgress) + Send + Sync) -> CoreResult<ScanStore>`

- [ ] **Step 1: Write failing tests covering multi-root combine, exclude list, >260-char Vietnamese paths (Review Focus #3), and junction non-recursion (Review Focus #1)**

```rust
#[test]
fn walker_handles_long_unicode_paths_excludes_and_does_not_recurse_junctions() {
    let tmp = tempfile::tempdir().unwrap();
    let keep_dir = tmp.path().join("Thư mục Tiếng Việt").join("a".repeat(120)).join("b".repeat(120));
    std::fs::create_dir_all(to_extended_path(&keep_dir)).unwrap();
    std::fs::write(to_extended_path(&keep_dir.join("tệp_dữ_liệu.bin")), vec![1u8; 4096]).unwrap();

    let ignored = tmp.path().join("ignored_cache");
    std::fs::create_dir_all(&ignored).unwrap();
    std::fs::write(ignored.join("skip.bin"), vec![2u8; 8192]).unwrap();

    // Create real Windows NTFS junction pointing back to tmp root (cycle!)
    let junc = tmp.path().join("cycle_junction");
    create_test_junction(&junc, tmp.path());

    let opts = ScanOptions {
        targets: vec![tmp.path().to_string_lossy().into()],
        prefer_mft: false,
        exclude_patterns: vec!["*ignored_cache*".into()],
    };
    let store = scan_targets(&opts, &ScanCancelToken::new(), |_| {}).unwrap();
    assert_eq!(store.node(store.root_id()).file_count, 1);
    assert_eq!(store.node(store.root_id()).logical_size, 4096);
    assert!(store.children_of(store.root_id()).any(|id| store.name(id) == "cycle_junction" && store.node(id).flags.contains(NodeFlags::REPARSE)));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core scanner::win32_walker`
Expected: FAIL

- [ ] **Step 3: Implement `drives.rs`, `scanner/win32_walker.rs`, and `scanner/mod.rs`**

Use `FindFirstFileExW` (`FindExInfoBasic`, `FIND_FIRST_EX_LARGE_FETCH`) with `\\?\` / `\\?\UNC\` prefixing, rayon/work-stealing parallel directory queue, cluster-rounded allocation with lazy `GetCompressedFileSizeW` only on `COMPRESSED | SPARSE`, OneDrive offline check (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_OFFLINE` → `allocated = 0`), exclude glob check before descending, and multi-target `[Combined Scan]` root construction.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core drives scanner`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/drives.rs crates/cuadisk-core/src/scanner crates/cuadisk-core/src/lib.rs
git commit -m "feat(core): add Win32 drive enumeration and parallel long-path Win32 walker"
```

---

### Task 4: Direct NTFS MFT Binary Parser & Elevated Volume Reader

**Files:**
- Create: `crates/cuadisk-core/src/scanner/mft_parser.rs`
- Create: `crates/cuadisk-core/src/scanner/mft_reader.rs`
- Modify: `crates/cuadisk-core/src/scanner/mod.rs`

**Interfaces:**
- Consumes: `ScanStore`, `NodeFlags`, `ScanCancelToken`, `ScanProgress`.
- Produces:
  - `ParsedMftRecord { frn: u64, parent_frn: u64, name: String, is_dir: bool, flags: NodeFlags, logical_size: u64, allocated_size: u64, mtime_secs: i64, ctime_secs: i64, atime_secs: i64, links: Vec<(u64, String)> }`
  - `parse_mft_record(raw: &mut [u8], sector_size: usize) -> Result<Option<ParsedMftRecord>, MftParseWarning>`
  - `scan_ntfs_mft(drive_letter: char, exclude_patterns: &[String], cancel: &ScanCancelToken, on_progress: &(impl Fn(ScanProgress) + Send + Sync)) -> CoreResult<ScanStore>`

- [ ] **Step 1: Write failing unit tests for synthetic MFT record parsing (USA fixup, Win32 over DOS filename, resident vs non-resident `$DATA`, hardlink FRN dedup, and corrupt/truncated records for Review Focus #2)**

```rust
#[test]
fn parses_valid_file_record_and_skips_corrupt_usa_without_panicking() {
    let mut good = build_synthetic_mft_record(42, 5, "video.mkv", 1_048_576, 1_052_672, /*usa_ok=*/ true);
    let rec = parse_mft_record(&mut good, 512).unwrap().unwrap();
    assert_eq!(rec.frn, 42);
    assert_eq!(rec.parent_frn, 5);
    assert_eq!(rec.name, "video.mkv");
    assert_eq!(rec.logical_size, 1_048_576);
    assert_eq!(rec.allocated_size, 1_052_672);

    let mut bad_usa = build_synthetic_mft_record(43, 5, "corrupt.bin", 100, 100, /*usa_ok=*/ false);
    assert!(matches!(parse_mft_record(&mut bad_usa, 512), Err(MftParseWarning::BadFixup)));

    let mut zeroed = vec![0u8; 1024];
    assert!(parse_mft_record(&mut zeroed, 512).unwrap().is_none());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core scanner::mft_parser`
Expected: FAIL

- [ ] **Step 3: Implement `mft_parser.rs` and `mft_reader.rs`, and wire MFT-first-with-automatic-Win32-fallback in `scanner/mod.rs`**

`mft_reader.rs` opens `\\.\X:`, reads `FSCTL_GET_NTFS_VOLUME_DATA`, queries MFT extents via `FSCTL_GET_RETRIEVAL_POINTERS` on `\\.\X:\$MFT` (or reads contiguous chunks from MFT LCN), parses records in parallel chunks via `mft_parser::parse_mft_record`, deduplicates `allocated_size` across hardlink entries sharing an FRN (`HARDLINK_DEDUPED` on secondary links), attaches unlinked NTFS metadata records under `[NTFS Metadata]`, and returns `CoreError::AccessDenied` when non-elevated so `scan_targets` seamlessly falls back to `win32_walker`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core scanner`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/scanner
git commit -m "feat(core): add NTFS MFT binary parser and elevated volume scanner with Win32 fallback"
```

---

### Task 5: Query, Analytics, Charts & Squarified Treemap Engine

**Files:**
- Create: `crates/cuadisk-core/src/query.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`

**Interfaces:**
- Consumes: `ScanStore`, `FilterSpec`, `NodeId`, `NodeFlags`.
- Produces:
  - `SizeMode { Logical, Allocated }`, `DateField { Modified, Created, Accessed }`, `SortColumn`, `SortDir`, `PageResult<T>`
  - `NodeRowDto`, `ExtensionBucketDto`, `AgeBucketDto`, `ChartSliceDto`, `TreemapRectDto`
  - `get_tree_children(store, parent, sort, dir, size_mode, offset, limit) -> PageResult<NodeRowDto>`
  - `get_file_view(store, scope, inline_query, sort, dir, size_mode, offset, limit) -> PageResult<NodeRowDto>`
  - `get_extensions_summary(store, scope, size_mode) -> Vec<ExtensionBucketDto>`
  - `get_age_distribution(store, scope, date_field, size_mode, now_secs) -> Vec<AgeBucketDto>`
  - `compute_charts(store, scope, size_mode, top_n) -> Vec<ChartSliceDto>`
  - `compute_treemap(store, scope, width, height, size_mode, max_rects) -> Vec<TreemapRectDto>`
  - `search_nodes(store, scope, spec, sort, dir, size_mode, offset, limit) -> PageResult<NodeRowDto>`

- [ ] **Step 1: Write failing tests for WizTree File View, Age date-field switching, Squarified Treemap bounds, and Search presets**

```rust
#[test]
fn query_file_view_age_buckets_and_treemap_stay_within_bounds() {
    let store = build_sample_store(); // 5 files across extensions & ages
    let fv = get_file_view(&store, store.root_id(), Some("*.mp4;*.mkv -*sample*"), SortColumn::Size, SortDir::Desc, SizeMode::Logical, 0, 50);
    assert_eq!(fv.total, 2);
    assert!(fv.items[0].logical_size >= fv.items[1].logical_size);

    let ages_mod = get_age_distribution(&store, store.root_id(), DateField::Modified, SizeMode::Logical, 1_800_000_000);
    let ages_cre = get_age_distribution(&store, store.root_id(), DateField::Created, SizeMode::Logical, 1_800_000_000);
    assert_eq!(ages_mod.len(), 8);
    assert_ne!(ages_mod[0].bytes, ages_cre[0].bytes);

    let rects = compute_treemap(&store, store.root_id(), 800.0, 600.0, SizeMode::Logical, 200);
    assert!(!rects.is_empty());
    for r in &rects {
        assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 800.5 && r.y + r.h <= 600.5);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core query::tests`
Expected: FAIL

- [ ] **Step 3: Implement `query.rs`**

Implement all 7 query functions respecting active `FilterOverlay` whenever present. `compute_treemap` implements Bruls-Huizing-van Wijk squarified layout returning flat rectangles tagged with `extension_group` (`video`, `archive`, `code`, `image`, `audio`, `disk_image`, `document`, `other`). `get_age_distribution` uses the exact 8 buckets from the spec (`<7d`, `7-30d`, `1-3m`, `3-6m`, `6-12m`, `1-2y`, `2-5y`, `>5y`).

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core query`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/query.rs crates/cuadisk-core/src/lib.rs
git commit -m "feat(core): add paginated tree/file queries, extensions, age, charts, treemap, and search"
```

---

### Task 6: Project-Aware Dev Sweeper Engine

**Files:**
- Create: `crates/cuadisk-core/src/sweeper.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`

**Interfaces:**
- Consumes: `ScanStore`, `NodeId`.
- Produces:
  - `DevArtifactDto { node_id, project_name, project_path, artifact_path, kind, logical_size, allocated_size, last_source_activity_secs, stale_days, is_global_cache }`
  - `find_dev_artifacts(store: &ScanStore, scope: NodeId, now_secs: i64, min_stale_days: u32, include_global_caches: bool) -> Vec<DevArtifactDto>`

- [ ] **Step 1: Write failing tests for marker verification, false-positive rejection, nested `node_modules` non-duplication, and source-only `last_source_activity_secs`**

```rust
#[test]
fn detects_verified_artifacts_skips_unmarked_dist_and_nested_node_modules() {
    // Project A has package.json (mtime 40d ago) + node_modules (mtime 1d ago) + nested node_modules/pkg/node_modules
    // Plain folder B has dist/ without package.json -> MUST NOT match
    let store = build_dev_sweeper_fixture();
    let hits = find_dev_artifacts(&store, store.root_id(), NOW_SECS, 30, false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].kind, "node_modules");
    assert!(hits[0].stale_days >= 40); // computed from src/package.json, NOT artifact mtime
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core sweeper::tests`
Expected: FAIL

- [ ] **Step 3: Implement `sweeper.rs`**

Match exact marker rules from Spec Section 5.5 (`node_modules`→`package.json`, `target`→`Cargo.toml`/`pom.xml`, `.next`/`.nuxt`/`.svelte-kit`/`.turbo`/`.parcel-cache`/`.wrangler`/`dist`/`build`→JS/wrangler/vite markers, `.venv`/`venv`/`__pycache__`/`.pytest_cache`/`.mypy_cache`→Python markers, `.gradle`/`build`→Gradle markers, `bin`+`obj`→`*.csproj`/`*.fsproj`). Stop descending into already-matched artifact roots. When `include_global_caches` is true, also inspect `%LOCALAPPDATA%\npm-cache`, `pnpm\store`, `pip\cache`, `uv\cache`, `%USERPROFILE%\.cargo\registry\cache`, `.nuget\packages`, `.gradle\caches`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core sweeper`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/sweeper.rs crates/cuadisk-core/src/lib.rs
git commit -m "feat(core): add project-marker Dev Sweeper and global cache detector"
```

---

### Task 7: Safe Deletion (Recycle Bin + Junction-Safe Permanent Delete) & Shell Helpers

**Files:**
- Create: `crates/cuadisk-core/src/file_ops.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`

**Interfaces:**
- Consumes: `ScanStore`, `NodeId`, `windows` crate (`IFileOperation`, `ShellExecuteW`, `ShellExecuteExW`).
- Produces:
  - `DeleteMode { RecycleBin, Permanent }`
  - `BatchOpReport { succeeded: usize, freed_bytes: u64, errors: Vec<(String, String)> }`
  - `delete_paths(paths: &[String], mode: DeleteMode, cancel: &ScanCancelToken, on_progress: impl Fn(usize, u64, &str)) -> BatchOpReport`
  - `open_in_explorer(path: &str) -> CoreResult<()>`
  - `open_terminal_at(path: &str) -> CoreResult<()>`
  - `show_properties_dialog(path: &str) -> CoreResult<()>`

- [ ] **Step 1: Write failing tests for junction-safe permanent delete (Review Focus #1) and long-path Unicode delete (Review Focus #3)**

```rust
#[test]
fn permanent_delete_removes_junction_only_without_touching_target_files() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("important_data");
    std::fs::create_dir_all(&target).unwrap();
    let secret = target.join("keep.txt");
    std::fs::write(&secret, b"must survive").unwrap();

    let wrapper = tmp.path().join("wrapper");
    std::fs::create_dir_all(&wrapper).unwrap();
    let junc = wrapper.join("link_to_important");
    create_test_junction(&junc, &target);

    let report = delete_paths(&[wrapper.to_string_lossy().into()], DeleteMode::Permanent, &ScanCancelToken::new(), |_, _, _| {});
    assert_eq!(report.errors.len(), 0);
    assert!(!wrapper.exists());
    assert!(secret.exists());
    assert_eq!(std::fs::read(&secret).unwrap(), b"must survive");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core file_ops::tests`
Expected: FAIL

- [ ] **Step 3: Implement `file_ops.rs` (Delete + Shell helpers)**

Recycle Bin uses COM `IFileOperation` with `FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOFX_RECYCLEONDELETE` (batched for speed, long-path safe). Permanent Delete walks iteratively with `\\?\`, clears `READONLY` attribute if needed, and calls `RemoveDirectoryW` directly on any `FILE_ATTRIBUTE_REPARSE_POINT` directory without descending.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core file_ops`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/file_ops.rs crates/cuadisk-core/src/lib.rs
git commit -m "feat(core): add IFileOperation Recycle Bin, junction-safe permanent delete, and shell actions"
```

---

### Task 8: Tauri IPC Bridge, Admin Elevation Relaunch & Fluent App Shell

**Files:**
- Create: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`
- Create: `src/types/api.ts`, `src/lib/ipc.ts`, `src/lib/format.ts`, `src/lib/i18n.ts`, `src/store/appStore.ts`, `src/styles/fluent.css`
- Create: `src/components/Toolbar.tsx`, `src/components/ScanTabs.tsx`, `src/components/StatusBar.tsx`
- Modify: `src/App.tsx`

**Interfaces:**
- Consumes: `cuadisk_core` (`drives`, `scanner`, `store`, `filter`, `query`, `sweeper`, `file_ops`).
- Produces:
  - Tauri commands: `is_elevated`, `relaunch_as_admin`, `get_drives`, `start_scan`, `cancel_scan`, `rescan_branch`, `close_scan`, `set_tree_filter`, `clear_tree_filter`, `get_tree_children`, `get_file_view`, `get_extensions_summary`, `get_age_distribution`, `compute_charts`, `compute_treemap`, `search_nodes`, `get_dev_sweeper_items`, `delete_nodes`, `open_explorer`, `open_terminal`, `show_properties`.
  - Frontend `useAppStore` (multi-tab state, active scope, size mode, unit, theme, VI/EN i18n) and Fluent shell.

- [ ] **Step 1: Write failing Vitest unit tests for `formatBytes`, VI/EN i18n fallback, and multi-tab store state**

```ts
test('formatBytes supports Auto/GB/MB/KB and Vietnamese default i18n keeps TreeSize terms', () => {
  expect(formatBytes(1_073_741_824, 'auto')).toBe('1.00 GB');
  expect(formatBytes(1_073_741_824, 'mb')).toBe('1,024.0 MB');
  expect(t('vi', 'tab.fileView')).toBe('File View');
  expect(t('vi', 'tab.devSweeper')).toBe('Dev Sweeper');
  expect(t('en', 'action.scan')).toBe('Scan');
});
```

- [ ] **Step 2: Run Vitest to verify failure**

Run: `npm test`
Expected: FAIL

- [ ] **Step 3: Implement `src-tauri/src/commands.rs`, `is_elevated`/`relaunch_as_admin` (`ShellExecuteW` `"runas"`), and the dense Windows 11 Fluent shell (`Toolbar`, `ScanTabs`, `StatusBar`, Dark/Light CSS tokens)**

Ensure `delete_nodes` removes paths on a background thread and updates `ScanStore::tombstone_subtree` immediately on success.

- [ ] **Step 4: Run Rust and frontend checks**

Run: `cargo check -p cuadisk; npm test; npm run build`
Expected: All PASS

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src src
git commit -m "feat(app): wire Tauri IPC commands, Admin MFT relaunch, and Fluent desktop shell"
```

---

### Task 9: Virtualized TreeSize Folder Tree, `Details`, `File View` & Context Menu

**Files:**
- Create: `src/components/FolderTree.tsx`
- Create: `src/components/RightWorkspace.tsx`
- Create: `src/components/ContextMenu.tsx`
- Create: `src/components/tabs/DetailsTab.tsx`
- Create: `src/components/tabs/FileViewTab.tsx`
- Modify: `src/App.tsx`

**Interfaces:**
- Consumes: `ipc.getTreeChildren`, `ipc.getFileView`, `ipc.deleteNodes`, `ipc.openExplorer`, `ipc.openTerminal`, `ipc.showProperties`, `ipc.rescanBranch`.
- Produces: Resizable 2-pane split layout, virtualized expandable tree with inline `%` bars & customizable columns, `DetailsTab`, WizTree `FileViewTab`, reusable `ContextMenu` (`Del` Recycle Bin, `Shift+Del` Permanent confirmation modal).

- [ ] **Step 1: Write failing component tests for inline `%` bar calculation, keyboard `Del`/`Shift+Del` confirmation guard, and `FileViewTab` filter query dispatch**

```tsx
test('Shift+Del opens explicit confirmation modal before permanent delete', async () => {
  // render DetailsTab with mocked IPC, trigger Shift+Delete on selected row
  // assert deleteNodes is NOT called until user clicks Confirm button
});
```

- [ ] **Step 2: Run Vitest to verify failure**

Run: `npm test`
Expected: FAIL

- [ ] **Step 3: Implement `FolderTree`, `RightWorkspace`, `DetailsTab`, `FileViewTab`, and `ContextMenu`**

Use `@tanstack/react-virtual` (26px dense rows, `tabular-nums`, inline proportional `%` background bar, resizable column headers, drag-resizable split divider). `FileViewTab` defaults to `Size DESC` (`Top Files`) with inline include/exclude filter box (`*.mp4;*.mkv`, `-*.tmp`) and quick size/type chips.

- [ ] **Step 4: Run tests and production build**

Run: `npm test; npm run build`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add src/components src/App.tsx
git commit -m "feat(ui): add virtualized TreeSize FolderTree, Details, WizTree File View, and ContextMenu"
```

---

### Task 10: `Charts` (60fps Canvas Treemap + Pie + Bar), `Extensions` & `Age of Files` Tabs

**Files:**
- Create: `src/components/tabs/ChartsTab.tsx`
- Create: `src/components/tabs/ExtensionsTab.tsx`
- Create: `src/components/tabs/AgeTab.tsx`
- Modify: `src/components/RightWorkspace.tsx`

**Interfaces:**
- Consumes: `ipc.computeTreemap`, `ipc.computeCharts`, `ipc.getExtensionsSummary`, `ipc.getAgeDistribution`, `ipc.getFileView`.
- Produces: Interactive `<canvas>` Treemap (DPI-scaled, hover tooltip, click-select, double-click zoom synced to left tree) + SVG Pie & Bar charts, `ExtensionsTab` with drill-down, `AgeTab` with `Modified`/`Created`/`Accessed` selector & drill-down.

- [ ] **Step 1: Write failing tests for Treemap canvas hit-testing helper and `AgeTab` date-field switcher**

```ts
test('hitTestTreemap returns deepest rectangle under cursor and AgeTab switches dateField', () => {
  const hit = hitTestTreemap([{ nodeId: 7, x: 10, y: 10, w: 100, h: 50, label: 'a.mp4', size: 100, group: 'video' }], 25, 25);
  expect(hit?.nodeId).toBe(7);
});
```

- [ ] **Step 2: Run Vitest to verify failure**

Run: `npm test`
Expected: FAIL

- [ ] **Step 3: Implement `ChartsTab`, `ExtensionsTab`, and `AgeTab`**

Use `ResizeObserver` + debounced `computeTreemap` IPC and `devicePixelRatio`-scaled HTML5 `<canvas>` so Treemap stays crisp and 60fps.

- [ ] **Step 4: Run tests and build**

Run: `npm test; npm run build`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add src/components/tabs src/components/RightWorkspace.tsx
git commit -m "feat(ui): add 60fps Canvas Treemap, Pie/Bar Charts, Extensions, and Age of Files tabs"
```

---

### Task 11: `Search` Tab, `Dev Sweeper` Tab & Live Tree Filter Bar

**Files:**
- Create: `src/components/tabs/SearchTab.tsx`
- Create: `src/components/tabs/DevSweeperTab.tsx`
- Modify: `src/components/Toolbar.tsx`, `src/components/RightWorkspace.tsx`

**Interfaces:**
- Consumes: `ipc.searchNodes`, `ipc.getDevSweeperItems`, `ipc.setTreeFilter`, `ipc.clearTreeFilter`, `ipc.deleteNodes`.
- Produces: TreeSize Search tab (presets: *Largest*, *Oldest*, *Temp*, *Custom* + multi-rule builder), `DevSweeperTab` (stale-age pills `All/>14d/>30d/>90d`, project grouping, global cache collapsible section unchecked by default, batch clean with reclaimable total), and Toolbar Live Tree Filter bar.

- [ ] **Step 1: Write failing tests for Dev Sweeper selection total calculation and Live Tree Filter toolbar toggle**

```tsx
test('DevSweeperTab keeps global caches unchecked by default and sums checked reclaimable bytes', () => {
  // verify initial checked state and live reclaimable total update on checkbox toggle
});
```

- [ ] **Step 2: Run Vitest to verify failure**

Run: `npm test`
Expected: FAIL

- [ ] **Step 3: Implement `SearchTab`, `DevSweeperTab`, and wire Live Tree Filter in `Toolbar`**

- [ ] **Step 4: Run tests and build**

Run: `npm test; npm run build`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add src/components
git commit -m "feat(ui): add TreeSize Search, Dev Sweeper tab, and Live Tree Filter wiring"
```

---

## Milestone 2 — Pro Power Features

### Task 12: 3-Stage BLAKE3 Duplicate Finder & Atomic NTFS Hardlink Deduplication

**Files:**
- Create: `crates/cuadisk-core/src/duplicates.rs`
- Create: `src/components/tabs/DuplicatesTab.tsx`
- Modify: `crates/cuadisk-core/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/RightWorkspace.tsx`

**Interfaces:**
- Consumes: `ScanStore`, `ScanCancelToken`, `blake3`, `windows` (`CreateHardLinkW`, `ReplaceFileW`, `GetVolumeInformationByHandleW`).
- Produces:
  - `DuplicateGroup { hash_hex: String, file_size: u64, node_ids: Vec<NodeId>, paths: Vec<String> }`
  - `SmartSelectRule { KeepNewest, KeepOldest, KeepShortestPath, KeepInFolder(String) }`
  - `find_duplicates(store, scope, min_size, cancel, on_progress) -> CoreResult<Vec<DuplicateGroup>>`
  - `smart_select(groups: &[DuplicateGroup], store: &ScanStore, rule: &SmartSelectRule) -> Vec<NodeId>`
  - `deduplicate_hardlink(master_path: &str, duplicate_paths: &[String]) -> BatchOpReport`

- [ ] **Step 1: Write failing tests for 3-stage pipeline, smart-select ≥1-copy safety (Review Focus #5), and cross-volume/locked-file hardlink rollback (Review Focus #4)**

```rust
#[test]
fn finds_exact_duplicates_keeps_at_least_one_and_hardlinks_safely_with_locked_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.bin");
    let b = tmp.path().join("b.bin");
    let c = tmp.path().join("c_diff_tail.bin");
    let mut data = vec![7u8; 16_384];
    std::fs::write(&a, &data).unwrap();
    std::fs::write(&b, &data).unwrap();
    data[16_383] = 9;
    std::fs::write(&c, &data).unwrap();

    // Scan + find_duplicates -> 1 group with [a, b], never c
    // smart_select -> selects exactly 1 of [a, b], leaving >= 1 kept
    // deduplicate_hardlink(a, [b]) -> b now shares same file index / FRN as a
    // Locked file test: open exclusive handle on b2 -> dedup reports error and preserves b2 bytes intact
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core duplicates`
Expected: FAIL

- [ ] **Step 3: Implement `duplicates.rs`, wire Tauri commands, and build `DuplicatesTab.tsx`**

Hardlink dedup checks volume serial match first, creates a temp hardlink `.cuadisk_hl_<rand>` in the duplicate's parent directory via `CreateHardLinkW`, swaps atomically via `ReplaceFileW` (cleaning up temp file on error so the original is never lost), and marks the node `HARDLINK_DEDUPED` in `ScanStore`. UI blocks deleting all copies in a group unless user confirms an explicit warning modal.

- [ ] **Step 4: Run Rust and frontend tests**

Run: `cargo test -p cuadisk-core duplicates; cargo check -p cuadisk; npm test`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/duplicates.rs crates/cuadisk-core/src/lib.rs src-tauri/src src/components
git commit -m "feat: add 3-stage BLAKE3 duplicate finder and atomic NTFS hardlink deduplication"
```

---

### Task 13: Bulk Move, Copy & Streaming `.zip` Archiving

**Files:**
- Modify: `crates/cuadisk-core/src/file_ops.rs`
- Create: `src/components/BulkOpsModal.tsx`
- Modify: `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/tabs/SearchTab.tsx`, `src/components/tabs/FileViewTab.tsx`, `src/components/tabs/DetailsTab.tsx`

**Interfaces:**
- Consumes: `ScanStore`, `ScanCancelToken`, `zip` crate.
- Produces:
  - `ConflictPolicy { Skip, AutoRename, Overwrite }`, `StructureMode { Flatten, PreserveRelative(String) }`
  - `bulk_transfer(paths, dest_dir, is_move, structure, conflict, cancel, on_progress) -> BatchOpReport`
  - `bulk_zip(paths, dest_zip, structure, delete_originals_after_verify, cancel, on_progress) -> BatchOpReport`

- [ ] **Step 1: Write failing tests for Move with `PreserveRelative`, `AutoRename` conflict policy, and `.zip` archive verification**

```rust
#[test]
fn bulk_move_preserves_structure_and_zip_archives_cleanly() {
    // Source: root/sub/a.txt and root/other/a.txt
    // bulk_transfer(..., PreserveRelative(root), AutoRename) -> dest/sub/a.txt & dest/other/a.txt
    // bulk_zip -> valid zip readable with both entries intact
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core file_ops::tests::bulk_`
Expected: FAIL

- [ ] **Step 3: Implement `bulk_transfer`, `bulk_zip`, IPC commands, and `BulkOpsModal.tsx`**

When `delete_originals_after_verify` is enabled on `bulk_zip`, re-open and verify zip central directory entries match before deleting originals (unchecked by default in UI). Update `ScanStore` in place after successful Move/delete.

- [ ] **Step 4: Run tests and build**

Run: `cargo test -p cuadisk-core file_ops; cargo check -p cuadisk; npm test`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/file_ops.rs src-tauri/src src/components
git commit -m "feat: add bulk Move, Copy, and streaming Zip archiving with structure preservation"
```

---

### Task 14: On-Demand `Users` (Windows File Owner) Breakdown

**Files:**
- Create: `crates/cuadisk-core/src/owners.rs`
- Create: `src/components/tabs/UsersTab.tsx`
- Modify: `crates/cuadisk-core/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/RightWorkspace.tsx`

**Interfaces:**
- Consumes: `ScanStore`, `ScanCancelToken`, `windows` (`GetNamedSecurityInfoW`, `LookupAccountSidW`).
- Produces:
  - `OwnerBucketDto { owner: String, logical_size: u64, allocated_size: u64, file_count: u32, percent: f32 }`
  - `scan_owners(store, scope, cancel, on_progress) -> CoreResult<Vec<OwnerBucketDto>>`

- [ ] **Step 1: Write failing test resolving real owner of a temp directory file on Windows**

```rust
#[test]
fn resolves_current_windows_user_as_owner_of_temp_file() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("owned.txt"), b"hello").unwrap();
    let store = scan_targets(&ScanOptions { targets: vec![tmp.path().to_string_lossy().into()], prefer_mft: false, exclude_patterns: vec![] }, &ScanCancelToken::new(), |_| {}).unwrap();
    let buckets = scan_owners(&store, store.root_id(), &ScanCancelToken::new(), |_| {}).unwrap();
    assert_eq!(buckets.len(), 1);
    assert!(!buckets[0].owner.is_empty());
    assert_eq!(buckets[0].file_count, 1);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core owners`
Expected: FAIL

- [ ] **Step 3: Implement `owners.rs` (with SID→name `HashMap` cache so `LookupAccountSidW` runs once per distinct SID), IPC command, and `UsersTab.tsx`**

- [ ] **Step 4: Run tests**

Run: `cargo test -p cuadisk-core owners; cargo check -p cuadisk; npm test`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/owners.rs crates/cuadisk-core/src/lib.rs src-tauri/src src/components
git commit -m "feat: add on-demand Windows file owner breakdown (Users tab)"
```

---

### Task 15: `.cdsnap` Snapshot Save & Compare Engine (`+Δ / -Δ`)

**Files:**
- Create: `crates/cuadisk-core/src/snapshot.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/FolderTree.tsx`, `src/components/Toolbar.tsx`

**Interfaces:**
- Consumes: `ScanStore`, `zstd`, `postcard`.
- Produces:
  - `SnapshotMeta { version: u16, root_path: String, created_at_secs: i64, scan_mode: ScanMode, total_logical: u64, total_allocated: u64, include_all_files: bool }`
  - `DiffStatus { New, Removed, Grown, Shrunk, Unchanged }`
  - `FolderDeltaDto { path: String, delta_logical: i64, delta_allocated: i64, delta_files: i64, status: DiffStatus }`
  - `save_snapshot(store: &ScanStore, dest: &Path, include_all_files: bool) -> CoreResult<SnapshotMeta>`
  - `load_snapshot(src: &Path) -> CoreResult<(SnapshotMeta, ScanStore)>`
  - `compare_stores(baseline: &ScanStore, current: &ScanStore) -> SnapshotDiff`

- [ ] **Step 1: Write failing round-trip save/load and diff tests (`New`, `Removed`, `Grown`, `Shrunk`)**

```rust
#[test]
fn snapshot_roundtrip_and_diff_detects_growth_and_removals() {
    let tmp = tempfile::tempdir().unwrap();
    let snap_path = tmp.path().join("base.cdsnap");
    let base = build_snapshot_store_v1();
    let curr = build_snapshot_store_v2(); // folder A grew +2MB, folder B removed, folder C added
    save_snapshot(&base, &snap_path, true).unwrap();
    let (_meta, loaded) = load_snapshot(&snap_path).unwrap();
    let diff = compare_stores(&loaded, &curr);
    assert_eq!(diff.status_for("A"), Some(DiffStatus::Grown));
    assert_eq!(diff.status_for("B"), Some(DiffStatus::Removed));
    assert_eq!(diff.status_for("C"), Some(DiffStatus::New));
    assert_eq!(diff.top_growth(5)[0].path, "A");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core snapshot`
Expected: FAIL

- [ ] **Step 3: Implement `snapshot.rs`, Tauri Save/Compare commands, inline `+Δ / -Δ` columns in `FolderTree.tsx`, and Top Growth popover in `Toolbar.tsx`**

Default `include_all_files = false` saves all directories + files `>= 1 MB` (compact `.cdsnap`), with checkbox option for full file list.

- [ ] **Step 4: Run tests**

Run: `cargo test -p cuadisk-core snapshot; cargo check -p cuadisk; npm test`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/snapshot.rs crates/cuadisk-core/src/lib.rs src-tauri/src src/components
git commit -m "feat: add zstd .cdsnap snapshot save/load and inline +/- delta compare mode"
```

---

### Task 16: Read-Only `Windows Bloat` Inspector

**Files:**
- Create: `crates/cuadisk-core/src/bloat.rs`
- Create: `src/components/tabs/WindowsBloatTab.tsx`
- Modify: `crates/cuadisk-core/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/RightWorkspace.tsx`

**Interfaces:**
- Consumes: `ScanStore` (optional fast lookup when scanning `C:\`), Win32 file metadata lookup.
- Produces:
  - `BloatAction { OpenPath(String), LaunchTool(String), CopyCommand(String) }`
  - `BloatItemDto { id, title, path, bytes, explanation_key, safe_action: BloatAction }`
  - `inspect_windows_bloat(store: Option<&ScanStore>) -> Vec<BloatItemDto>`

- [ ] **Step 1: Write failing unit test checking bloat detector identifies configured paths without ever modifying or deleting them**

```rust
#[test]
fn inspects_known_bloat_entries_and_provides_safe_commands() {
    let items = inspect_bloat_paths_for_test(&temp_mock_windows_layout());
    assert!(items.iter().any(|i| i.id == "hiberfil" && i.bytes == 4096));
    assert!(items.iter().any(|i| i.id == "wsl_vhdx" && matches!(i.safe_action, BloatAction::CopyCommand(_))));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core bloat`
Expected: FAIL

- [ ] **Step 3: Implement `bloat.rs` (hiberfil, pagefile, swapfile, `$Recycle.Bin`, `%TEMP%`, `C:\Windows\Temp`, `SoftwareDistribution\Download`, `WinSxS`, WSL2/Docker `.vhdx`), Tauri command, and `WindowsBloatTab.tsx`**

- [ ] **Step 4: Run tests**

Run: `cargo test -p cuadisk-core bloat; cargo check -p cuadisk; npm test`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/bloat.rs crates/cuadisk-core/src/lib.rs src-tauri/src src/components
git commit -m "feat: add read-only Windows Bloat inspector tab with safe cleanup guidance"
```

---

## Milestone 3 — Export, Integration & Polish

### Task 17: Export (`CSV`, `WizTree CSV`, `JSON`, `HTML`, `Clipboard`) & CSV Import

**Files:**
- Create: `crates/cuadisk-core/src/export.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/Toolbar.tsx`

**Interfaces:**
- Consumes: `ScanStore`, `NodeId`, `FilterOverlay`.
- Produces:
  - `ExportFormat { CsvExcelBom, WizTreeCsv, Json, HtmlReport, ClipboardTsv }`
  - `export_scan(store: &ScanStore, scope: NodeId, format: ExportFormat, dest: Option<&Path>) -> CoreResult<String>`
  - `import_wiztree_csv(path: &Path) -> CoreResult<ScanStore>`

- [ ] **Step 1: Write failing tests for UTF-8 BOM Vietnamese CSV round-trip (Review Focus #3), WizTree CSV import into virtual `ScanStore`, and self-contained HTML report**

```rust
#[test]
fn exports_utf8_bom_wiztree_csv_with_vietnamese_and_reimports_into_store() {
    let tmp = tempfile::tempdir().unwrap();
    let csv_path = tmp.path().join("export.csv");
    let store = build_unicode_sample_store(); // includes "Tài liệu/Báo cáo.pdf"
    export_scan(&store, store.root_id(), ExportFormat::WizTreeCsv, Some(&csv_path)).unwrap();
    let raw = std::fs::read(&csv_path).unwrap();
    assert_eq!(&raw[0..3], &[0xEF, 0xBB, 0xBF]); // UTF-8 BOM for Excel

    let imported = import_wiztree_csv(&csv_path).unwrap();
    assert_eq!(imported.node(imported.root_id()).logical_size, store.node(store.root_id()).logical_size);

    let html_path = tmp.path().join("report.html");
    export_scan(&store, store.root_id(), ExportFormat::HtmlReport, Some(&html_path)).unwrap();
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("Báo cáo.pdf") && html.contains("<html"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core export`
Expected: FAIL

- [ ] **Step 3: Implement `export.rs` (proper RFC 4180 CSV escaping, UTF-8 BOM, WizTree header compatibility, self-contained HTML with inline SVG bars), IPC commands, and Export/Import menu in `Toolbar.tsx`**

- [ ] **Step 4: Run tests**

Run: `cargo test -p cuadisk-core export; cargo check -p cuadisk; npm test`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/export.rs crates/cuadisk-core/src/lib.rs src-tauri/src src/components/Toolbar.tsx
git commit -m "feat: add CSV/WizTree-CSV/JSON/HTML/Clipboard export and CSV import"
```

---

### Task 18: Portable Settings, Explorer `HKCU` Context Menu, CLI Modes, Polish & Single-`.exe` Build

**Files:**
- Create: `crates/cuadisk-core/src/settings.rs`
- Create: `crates/cuadisk-core/src/explorer_menu.rs`
- Create: `src/components/SettingsModal.tsx`
- Modify: `crates/cuadisk-core/src/lib.rs`, `src-tauri/src/main.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src/components/Toolbar.tsx`, `README.md`

**Interfaces:**
- Consumes: `cuadisk_core::{scanner, export, snapshot}`, `clap`, `windows` Registry APIs.
- Produces:
  - `AppSettings { language, theme, always_elevate, exclude_patterns, extension_groups, explorer_menu_enabled, snapshot_include_all_files }`
  - `resolve_settings_path(exe_dir: &Path) -> PathBuf`, `load_settings`, `save_settings`
  - `set_explorer_context_menu(enabled: bool, exe_path: &Path) -> CoreResult<()>` (writes/removes `HKCU\Software\Classes\{Drive,Directory,Directory\Background}\shell\cuadisk`)
  - CLI modes in `src-tauri/src/main.rs`: GUI launch (`cuadisk.exe D:\Projects`) and headless mode (`cuadisk.exe --scan D:\ --export-csv out.csv | --export-wiztree-csv | --export-json | --export-html | --save-snapshot | --exclude`).

- [ ] **Step 1: Write failing tests for portable `cuadisk.portable` settings resolution and CLI argument parsing**

```rust
#[test]
fn portable_marker_switches_settings_directory_next_to_exe() {
    let tmp = tempfile::tempdir().unwrap();
    let appdata_path = resolve_settings_path(tmp.path());
    assert!(!appdata_path.starts_with(tmp.path()));

    std::fs::write(tmp.path().join("cuadisk.portable"), b"").unwrap();
    let portable_path = resolve_settings_path(tmp.path());
    assert_eq!(portable_path, tmp.path().join("settings.json"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core settings`
Expected: FAIL

- [ ] **Step 3: Implement `settings.rs`, `explorer_menu.rs`, `SettingsModal.tsx`, CLI dispatch in `src-tauri/src/main.rs`, keyboard shortcuts polish, and fix control-character typos in `README.md`**

In `src-tauri/src/main.rs`: detect headless CLI flags before booting Tauri WebView; attach parent console (`AttachConsole(ATTACH_PARENT_PROCESS)`) only in headless mode so GUI launch never flashes a console window.

- [ ] **Step 4: Run full verification suite and single-file release build**

Run: `cargo test --workspace; npm test; npm run build; cargo build --release -p cuadisk`
Expected: All tests PASS; single portable binary exists at `target/release/cuadisk.exe` (~6–12 MB, zero sidecar DLLs required) and `target/release/cuadisk.exe --scan docs --export-json target/smoke.json` exits `0` and produces valid JSON.

- [ ] **Step 5: Commit**

```powershell
git add crates/cuadisk-core/src/settings.rs crates/cuadisk-core/src/explorer_menu.rs crates/cuadisk-core/src/lib.rs src-tauri/src src/components README.md
git commit -m "feat: add portable settings, Explorer HKCU menu, CLI modes, and finalize release build"
```
