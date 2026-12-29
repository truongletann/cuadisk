# cuadisk Cross-Platform Refactor & Native macOS Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Refactor `cuadisk` into a clean cross-platform desktop application (Windows + macOS) in a single codebase with native APFS/macOS backend implementations, capability-driven UI/UX, and dual-platform CI/release packaging.

**Architecture:** Introduce a `platform/` adapter boundary inside `cuadisk-core` (`platform/windows/`, `platform/macos/`, and Unix-shared `platform/posix_common.rs` + `platform/path.rs`), keeping existing top-level modules as backward-compatible facades. Expose `PlatformCapabilities` and `DiskAccessStatus` over Tauri IPC so the React frontend adapts paths, safety rules, titlebar chrome (`Overlay` on macOS), Full Disk Access onboarding, System Bloat, and shortcuts without scattered OS hacks.

**Tech Stack:** Rust (Edition 2024, MSRV 1.92), Tauri 2.13, `tauri-plugin-dialog`, `libc`, `trash`, `rayon`, React 19, TypeScript, Tailwind CSS 4, Vite 8, Vitest 5, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-29-macos-native-platform-design.md`

## Global Constraints

- Rust Edition `2024`, MSRV `1.92`, Tauri `2.13`, React `19`, Vite `8`, Vitest `5`.
- Keep 100% of existing Windows behavior, all existing Rust tests, all 49 existing Vitest tests, and `.cdsnap` v1 snapshot readability intact.
- Keep existing Tauri IPC command names and camelCase JSON keys backward-compatible (add new platform-neutral commands and optional `#[serde(default, skip_serializing_if = "Option::is_none")]` fields without breaking existing payloads).
- Never elevate macOS GUI with `sudo`/root, never coerce POSIX `/...` paths into backslashes `\`, never write `settings.json` inside a `.app` bundle, never double-count APFS firmlinks (`/System/Volumes/Data`), and never open/materialize iCloud dataless files (`SF_DATALESS`).
- macOS close button (`⌘W`) exits cleanly; macOS uses minimal native top menu (`cuadisk` / `Edit` / `Window`) while keeping the in-window hamburger menu; release CI builds two separate macOS `.dmg` artifacts (`aarch64-apple-darwin` and `x86_64-apple-darwin`).
- All UI/UX edits follow the installed `impeccable` skill (`Operate` mode, `reference/craft-floor.md`, `PRODUCT.md`, `DESIGN.md`).

## Review Focus

1. **Root `/` path joining & normalization:** Joining children under `"/"` in `ScanStore::node_path()` or `src/lib/path.ts` must produce `"/Users/foo"` (never `"//Users/foo"` or `"\\Users\\foo"`), and normalizing `"/"` must preserve `"/"` rather than trimming to `""`. (Pinned in Task 1 & Task 7.)
2. **Protected macOS root deletion & symlink traversal:** Permanent deletion must refuse `"/"`, `"/System"`, `"/System/"`, `"/Users"`, `"/Users/."`, and `"/Volumes/<mount>"`, and must remove directory symlinks directly without recursing into their targets. (Pinned in Task 2.)
3. **Special characters in macOS filenames passed to OS launchers:** Paths with spaces, single quotes `'`, double quotes `"`, backslashes `\`, parentheses, or Vietnamese Unicode must be passed safely via argv (never interpolated into shell/AppleScript strings) in Finder reveal, Terminal open, SSH terminal, and Get Info. (Pinned in Task 4.)
4. **APFS already-cloned files & iCloud dataless files:** `NodeFlags::CLOUD_OFFLINE` (`SF_DATALESS`) files must never be hashed by Duplicate Finder, non-APFS volumes on macOS must refuse Copy-on-Write clone with a clear error, and already-cloned APFS pairs sharing physical extents must return `AlreadyLinked` (`freed_bytes == 0`) instead of re-cloning. (Pinned in Task 4.)
5. **Shared APFS containers & cross-OS snapshots:** Two APFS volumes sharing the same container (`storagePoolId: "disk3"`) must not double-count `storageTotals` in Overview, and a `.cdsnap` or `ScanStore` loaded from Windows paths on macOS (or POSIX paths on Windows) must still join child paths with its own separator. (Pinned in Task 1 & Task 7.)

---

## File Structure Map

### Rust Core (`crates/cuadisk-core/src/`)
- Create: `platform/mod.rs` — `PlatformOs`, `ElevationModel`, `DedupStrategy`, `TitlebarStyle`, `PlatformCapabilities`, `DiskAccessStatus`, `current_platform_capabilities()`.
- Create: `platform/path.rs` — `PathStyle`, OS/path-aware `normalize_display_target`, `normalize_cmp_key`, `is_root_shape`, `split_norm_path`, `is_protected_posix_root`.
- Create: `platform/posix_common.rs` — `#[cfg(unix)]` parallel POSIX walker (`walk_posix_targets`), `uid` owner resolver (`resolve_uid_owner`), `deduplicate_posix_hardlink_detailed`, `delete_permanent_posix`.
- Create: `platform/macos/mod.rs`, `scanner.rs`, `drives.rs`, `file_ops.rs`, `dedup.rs`, `bloat.rs`, `settings.rs`, `access.rs`.
- Create: `platform/windows/mod.rs` — Windows platform capabilities/access helpers (existing Win32 modules remain intact behind facades to minimize churn while keeping `platform::*` unified).
- Modify: `lib.rs`, `store.rs`, `scanner/mod.rs`, `scanner/ssh.rs`, `drives.rs`, `owners.rs`, `file_ops.rs`, `duplicates.rs`, `bloat.rs`, `sweeper.rs`, `settings.rs`.

### Tauri Shell & Packaging (`src-tauri/`, `.github/`)
- Modify: `Cargo.toml`, `crates/cuadisk-core/Cargo.toml`, `src-tauri/Cargo.toml`.
- Modify: `src-tauri/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/cli.rs`, `src-tauri/tauri.conf.json`.
- Create: `src-tauri/tauri.windows.conf.json`, `src-tauri/tauri.macos.conf.json`, `src-tauri/icons/icon.icns`.
- Create: `.github/workflows/ci.yml`, `.github/workflows/release.yml`.

### Frontend (`src/`)
- Create: `src/lib/path.ts`, `src/lib/path.test.ts`, `src/components/macosPlatform.test.tsx`.
- Modify: `src/types/api.ts`, `src/lib/ipc.ts`, `src/lib/safety.ts`, `src/lib/safety.test.ts`, `src/lib/format.ts`, `src/lib/i18n.ts`, `src/store/appStore.ts`.
- Modify: `src/App.tsx`, `src/components/Toolbar.tsx`, `src/components/SettingsModal.tsx`, `src/components/AboutModal.tsx`, `src/components/ContextMenu.tsx`, `src/components/SshConnectModal.tsx`, `src/components/tabs/WindowsBloatTab.tsx`, `src/components/tabs/DuplicatesTab.tsx`, `src/components/tabs/ChartsTab.tsx`, `src/styles/fluent.css`.

---

### Task 1: Platform Capabilities, OS-Aware Path Utilities & `ScanStore` POSIX/APFS Modes

**Files:**
- Create: `crates/cuadisk-core/src/platform/mod.rs`
- Create: `crates/cuadisk-core/src/platform/path.rs`
- Modify: `crates/cuadisk-core/src/lib.rs`
- Modify: `crates/cuadisk-core/src/store.rs:9-18,419-458`
- Modify: `crates/cuadisk-core/src/scanner/mod.rs:141-173`
- Modify: `crates/cuadisk-core/src/sweeper.rs:544-586`
- Modify: `crates/cuadisk-core/src/file_ops.rs:117-146`

**Interfaces:**
- Consumes: `ScanStore`, `NodeFlags`, `CoreError`, `CoreResult` from `cuadisk-core`.
- Produces:
  - `cuadisk_core::platform::{PlatformOs, ElevationModel, DedupStrategy, TitlebarStyle, PlatformCapabilities, DiskAccessStatus, current_platform_capabilities}`
  - `cuadisk_core::platform::path::{PathStyle, normalize_display_target, normalize_cmp_key, is_root_shape, split_norm_path, is_protected_posix_root}`
  - `ScanMode::Apfs` (`"apfs"`) and `ScanMode::Posix` (`"posix"`) in `store.rs`.

- [ ] **Step 1: Write failing unit tests for `platform/path.rs`, `PlatformCapabilities`, and `ScanStore::node_path` POSIX/cross-OS behavior**

Add unit tests in `crates/cuadisk-core/src/platform/path.rs` (testing `normalize_display_target("/") == "/"`, `normalize_display_target("/Users/alice/") == "/Users/alice"`, `normalize_display_target("/Users/alice/.") == "/Users/alice"`, `normalize_display_target("//Users//alice") == "/Users/alice"`, `normalize_display_target(r"C:\Users\alice\") == r"C:\Users\alice"`, `is_root_shape("/") == true`, `is_root_shape("/Volumes/MySSD") == true`, `is_root_shape("/Users/alice") == false`), in `crates/cuadisk-core/src/platform/mod.rs` (verifying camelCase JSON serialization of `PlatformCapabilities` & `DiskAccessStatus`), and in `crates/cuadisk-core/src/store.rs`:
- `node_path_handles_posix_root_and_combined_and_cross_os_snapshots`: builds `ScanStore::new("/", ScanMode::Apfs)` + child `"Users"` → `"/Users"` (NOT `"//Users"` and NOT `"\\Users"`), builds `ScanStore::new("Combined", ScanMode::Combined)` with `"/Users/alice"` + child `"Docs"` → `"/Users/alice/Docs"`, and verifies a Windows `ScanStore::new(r"C:\", ScanMode::NtfsMft)` still yields `r"C:\Users"` on Unix.

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test -p cuadisk-core --lib platform store::tests::node_path_handles_posix`
Expected: FAIL (missing `platform` module and `ScanMode::Apfs`/`Posix`).

- [ ] **Step 3: Implement `platform/mod.rs`, `platform/path.rs`, `ScanMode` variants, and delegate path helpers**

- Create `crates/cuadisk-core/src/platform/mod.rs` with the exact enums and structs from Spec §5.2 (`PlatformOs`, `ElevationModel`, `DedupStrategy`, `TitlebarStyle`, `PlatformCapabilities`, `DiskAccessStatus`) and `pub fn current_platform_capabilities() -> PlatformCapabilities` returning the Windows / macOS / Linux profiles via `#[cfg(...)]`.
- Create `crates/cuadisk-core/src/platform/path.rs` with `PathStyle::{Windows, Posix}`, `PathStyle::detect(raw)`, `normalize_display_target(raw)`, `normalize_cmp_key(raw)`, `split_norm_path(norm) -> (PathStyle, bool, Vec<&str>)`, `is_root_shape(raw)`, and `is_protected_posix_root(raw)` (blocking `/`, `/System`, `/usr`, `/bin`, `/sbin`, `/Users`, `/Applications`, `/Library`, `/private`, `/Volumes`, and direct `/Volumes/<name>` mount roots).
- Update `crates/cuadisk-core/src/store.rs`: add `ScanMode::Apfs` and `ScanMode::Posix`; update `node_path` separator to `'/'` when `matches!(self.scan_mode, ScanMode::Ssh | ScanMode::Apfs | ScanMode::Posix)` OR `base.starts_with('/')` (and ensure when `base` is `""` from `"/"`, output is `"/Users"` not `"//Users"`).
- Update `crates/cuadisk-core/src/scanner/mod.rs`, `sweeper.rs`, `file_ops.rs` to delegate `normalize_display_target`, `split_norm_path`, `normalize_cmp_key`, and `is_root_shape` to `crate::platform::path::*`.
- Export `pub mod platform;` and re-export `PlatformCapabilities`, `PlatformOs`, `ElevationModel`, `DedupStrategy`, `TitlebarStyle`, `DiskAccessStatus`, `current_platform_capabilities` in `crates/cuadisk-core/src/lib.rs`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core --lib platform store::tests scanner::tests sweeper::tests`
Expected: PASS (all existing + new POSIX/cross-OS path tests green).

- [ ] **Step 5: Commit**

```bash
git add crates/cuadisk-core/src/platform crates/cuadisk-core/src/lib.rs crates/cuadisk-core/src/store.rs crates/cuadisk-core/src/scanner/mod.rs crates/cuadisk-core/src/sweeper.rs crates/cuadisk-core/src/file_ops.rs
git commit -m "refactor(core): add platform capabilities, OS-aware path module, and APFS/POSIX ScanModes"
```

---

### Task 2: Portable Unix/POSIX Core (`platform/posix_common.rs` — Walker, Owners, Hardlink Dedup, Safe Delete)

**Files:**
- Modify: `Cargo.toml` (add `libc = "0.2"` to `[workspace.dependencies]`)
- Modify: `crates/cuadisk-core/Cargo.toml` (add `[target.'cfg(unix)'.dependencies] libc.workspace = true`)
- Create: `crates/cuadisk-core/src/platform/posix_common.rs`
- Modify: `crates/cuadisk-core/src/platform/mod.rs`
- Modify: `crates/cuadisk-core/src/scanner/mod.rs:174-233`
- Modify: `crates/cuadisk-core/src/owners.rs:45-86`
- Modify: `crates/cuadisk-core/src/duplicates.rs:551-571`
- Modify: `crates/cuadisk-core/src/file_ops.rs:46-71`

**Interfaces:**
- Consumes: `platform::path::{normalize_display_target, is_root_shape, is_protected_posix_root}`, `ScanStore`, `ScanOptions`, `ScanCancelToken`, `ScanProgress`, `BatchOpReport`, `HardlinkBatchOutcome`.
- Produces (`#[cfg(unix)]` in `platform::posix_common`):
  - `pub fn walk_posix_targets(opts: &ScanOptions, cancel: &ScanCancelToken, on_progress: impl Fn(ScanProgress) + Send + Sync) -> CoreResult<ScanStore>`
  - `pub fn walk_posix_dir_into(root: &Path, skip_predicate: &(dyn Fn(&str) -> bool + Send + Sync), ...)` (reusable fallback for macOS non-APFS mounts in Task 3)
  - `pub fn resolve_uid_owner(path: &Path, cache: &RwLock<HashMap<u32, String>>, lookup_count: &AtomicUsize) -> String`
  - `pub fn deduplicate_posix_hardlink_detailed(master_path: &str, duplicate_paths: &[String]) -> HardlinkBatchOutcome`
  - `pub fn delete_permanent_posix(paths: &[String], cancel: &ScanCancelToken, on_progress: &impl Fn(usize, u64, &str)) -> BatchOpReport`

- [ ] **Step 1: Write failing Unix tests in `crates/cuadisk-core/src/platform/posix_common.rs`**

Add `#[cfg(all(test, unix))]` tests covering:
- `posix_walker_scans_tree_with_allocated_sizes_excludes_symlinks_and_hardlinks`: creates temp dir with regular files, a hidden `.env` file, a symlink to an external dir (must record `NodeFlags::SYMLINK` with 0 bytes and NOT recurse), a hardlink pair (`nlink == 2`, second gets `NodeFlags::HARDLINK_DEDUPED`), and an excluded glob (`*.tmp`); verifies `ScanMode::Posix`, totals, and flags.
- `posix_walker_combined_multi_target_scan`: scans 2 temp dirs → `ScanMode::Combined`, `node_path` returns valid `/` paths.
- `posix_owner_resolves_current_uid_and_caches`: resolves temp file owner via `resolve_uid_owner`, asserts non-empty username (not `"(Unknown)"`) and cache hit on second call (`lookup_count == 1`).
- `posix_hardlink_dedup_links_atomically_and_detects_already_linked`: links duplicate file to master → same inode, `freed_bytes == file_len`, repeat call returns `AlreadyLinked` with `freed_bytes == 0`.
- `posix_permanent_delete_blocks_protected_roots_and_does_not_follow_dir_symlinks`: verifies deleting `"/"`, `"/System/"`, `"/Users/."`, `"/Volumes/MySSD"` all return errors; verifies deleting a symlink pointing to a populated directory removes ONLY the symlink and leaves the target directory untouched (Review Focus #2).

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core --lib posix_common`
Expected: FAIL (module not defined).

- [ ] **Step 3: Implement `platform/posix_common.rs` and wire non-Windows facades**

- Add `libc = "0.2"` to `Cargo.toml` and `[target.'cfg(unix)'.dependencies]` in `crates/cuadisk-core/Cargo.toml`.
- Implement `walk_posix_targets` using `rayon` work-stealing + `std::fs::read_dir` + `symlink_metadata`, computing `allocated_size = meta.blocks().saturating_mul(512)`, tracking `(meta.dev(), meta.ino())` in a `Mutex<HashSet<(u64, u64)>>` when `meta.nlink() > 1`, recording `st_dev` boundary so nested mounts aren't crossed, incrementing `access_denied_count` on `PermissionDenied`, supporting exclude globs and throttled progress callbacks.
- Implement `resolve_uid_owner` using `MetadataExt::uid()` + `libc::getpwuid_r` (with `ERANGE` retry buffer, fallback `format!("uid:{uid}")`, `PermissionDenied` → `"(Access Denied)"`).
- Implement `deduplicate_posix_hardlink_detailed` (verifies regular files, same `st_dev`, not symlink, same size, checks `ino == master_ino` → `AlreadyLinked`, creates sibling temp hardlink + `rename` with cleanup on failure).
- Implement `delete_permanent_posix` checking `is_root_shape` and `is_protected_posix_root` before deleting, and using `symlink_metadata` so directory symlinks are deleted via `remove_file` without recursing.
- Wire `scanner/mod.rs` (`#[cfg(all(unix, not(target_os = "macos")))]` calls `walk_posix_targets`), `owners.rs` (`#[cfg(unix)]` calls `resolve_uid_owner`), `duplicates.rs` (`#[cfg(all(unix, not(target_os = "macos")))]` calls `deduplicate_posix_hardlink_detailed`), and `file_ops.rs` (`DeleteMode::Permanent` on `#[cfg(unix)]` calls `delete_permanent_posix`).

- [ ] **Step 4: Run full core Rust test suite on Linux**

Run: `cargo test -p cuadisk-core --lib`
Expected: PASS (note: check any Windows-only tests in `drives.rs` / `scanner/mod.rs` and gate genuinely Windows-only assertions like `C:\` extended path tests with `#[cfg(windows)]` while adding Unix equivalents so `cargo test -p cuadisk-core` passes cleanly on BOTH Linux and Windows!).

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/cuadisk-core/Cargo.toml crates/cuadisk-core/src
git commit -m "feat(core): add portable POSIX walker, uid owner cache, hardlink dedup, and safe delete"
```

---

### Task 3: macOS Native APFS Scanner (`getattrlistbulk`) & Volume Enumeration (`getfsstat`)

**Files:**
- Create: `crates/cuadisk-core/src/platform/macos/mod.rs`
- Create: `crates/cuadisk-core/src/platform/macos/scanner.rs`
- Create: `crates/cuadisk-core/src/platform/macos/drives.rs`
- Modify: `crates/cuadisk-core/src/drives.rs:9-20,102-125`
- Modify: `crates/cuadisk-core/src/scanner/mod.rs`
- Modify: `crates/cuadisk-core/src/platform/mod.rs`

**Interfaces:**
- Consumes: `platform::posix_common::walk_posix_targets`, `platform::path::normalize_display_target`, `DriveInfo`, `ScanStore`, `ScanMode::Apfs`.
- Produces:
  - `DriveInfo.storage_pool_id: Option<String>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) in `drives.rs`.
  - Pure testable helpers compiled on all OSes (inside `platform::macos::scanner` / `drives` helper modules or `#[cfg(any(target_os = "macos", test))]`):
    - `should_skip_macos_scan_path(scan_root: &str, candidate_path: &str) -> bool`
    - `map_darwin_bsd_flags(bsd_flags: u32, name: &str, logical: u64, allocated: u64) -> NodeFlags`
    - `extract_apfs_pool_id(mnt_from: &str, fs_type: &str) -> Option<String>`
    - `should_include_macos_mount(mount_point: &str, fs_type: &str, flags: u32) -> bool`
  - Darwin implementations (`#[cfg(target_os = "macos")]`):
    - `platform::macos::scanner::scan_macos_targets(opts, cancel, on_progress) -> CoreResult<ScanStore>`
    - `platform::macos::drives::list_macos_drives() -> CoreResult<Vec<DriveInfo>>`
    - `platform::macos::drives::query_macos_cluster_size(path: &Path) -> u32`

- [ ] **Step 1: Write failing tests for macOS APFS rules, mount filtering, and `storage_pool_id`**

Add unit tests runnable on ALL OSes (Linux/Windows/macOS):
- `macos_scanner_skips_firmlink_double_count_and_virtual_mounts`: asserts `should_skip_macos_scan_path("/", "/System/Volumes/Data") == true`, `should_skip_macos_scan_path("/", "/System/Volumes/VM") == true`, `should_skip_macos_scan_path("/", "/Volumes") == true`, `should_skip_macos_scan_path("/", "/dev") == true`, while `should_skip_macos_scan_path("/", "/Users") == false`, `should_skip_macos_scan_path("/", "/Applications") == false`, and `should_skip_macos_scan_path("/Volumes/ExternalSSD", "/Volumes/ExternalSSD/Projects") == false`.
- `macos_bsd_flags_map_dataless_hidden_compressed_sparse`: asserts `SF_DATALESS` (`0x40000000`) sets `NodeFlags::CLOUD_OFFLINE`, `UF_HIDDEN` (`0x8000`) or leading `.` sets `NodeFlags::HIDDEN`, `UF_COMPRESSED` (`0x20`) sets `NodeFlags::COMPRESSED`.
- `macos_drives_filter_excludes_dmg_network_and_virtual_mounts`: asserts `should_include_macos_mount("/", "apfs", MNT_LOCAL) == true`, `should_include_macos_mount("/Volumes/SSD", "apfs", MNT_LOCAL) == true`, `should_include_macos_mount("/Volumes/Installer", "hfs", MNT_LOCAL | MNT_RDONLY) == false`, `should_include_macos_mount("/Volumes/NAS", "smbfs", 0) == false`, `should_include_macos_mount("/Volumes/.timemachine/abc", "apfs", MNT_LOCAL) == false`, `should_include_macos_mount("/System/Volumes/Data", "apfs", MNT_LOCAL) == false`.
- `extract_apfs_pool_id_groups_container_slices`: asserts `extract_apfs_pool_id("/dev/disk3s5", "apfs") == Some("disk3")`, `extract_apfs_pool_id("/dev/disk3s1s1", "apfs") == Some("disk3")`, `extract_apfs_pool_id("/dev/disk4s1", "exfat") == None`.
- Add `#[cfg(target_os = "macos")]` integration tests verifying `list_macos_drives()` returns `"/"` with `total_bytes > 0` and `scan_macos_targets` walks a tempdir producing `ScanMode::Apfs`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core --lib platform::macos`
Expected: FAIL (module not defined).

- [ ] **Step 3: Implement `platform/macos/scanner.rs`, `platform/macos/drives.rs`, and update `DriveInfo`**

- Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub storage_pool_id: Option<String>` to `DriveInfo` in `crates/cuadisk-core/src/drives.rs` and wire `#[cfg(target_os = "macos")]` to `platform::macos::drives::list_macos_drives` and `query_macos_cluster_size`.
- Implement `platform/macos/scanner.rs`:
  - Pure helper functions compiled unconditionally (`should_skip_macos_scan_path`, `map_darwin_bsd_flags`).
  - `#[cfg(target_os = "macos")]` `getattrlistbulk` parallel walker using `rayon`, `O_RDONLY | O_DIRECTORY | O_CLOEXEC`, 64 KiB buffer per dir read, requesting `ATTR_CMN_RETURNED_ATTRS | ATTR_CMN_NAME | ATTR_CMN_OBJTYPE | ATTR_CMN_FLAGS | ATTR_CMN_MODTIME | ATTR_CMN_CRTIME | ATTR_CMN_ACCTIME | ATTR_CMN_FILEID`, `ATTR_FILE_DATALENGTH | ATTR_FILE_ALLOCSIZE | ATTR_FILE_LINKCOUNT`. Sets `allocated_size = 0` when `SF_DATALESS` (`NodeFlags::CLOUD_OFFLINE`). Tracks `(dev, ino)` for `nlink > 1`. Falls back to `posix_common` on `ENOTSUP` for non-APFS/network mounts.
- Implement `platform/macos/drives.rs`:
  - Pure helper functions compiled unconditionally (`extract_apfs_pool_id`, `should_include_macos_mount`).
  - `#[cfg(target_os = "macos")]` `list_macos_drives()` calling `libc::getfsstat` (`MNT_NOWAIT`) and `statfs` for cluster size.
- Wire `scanner/mod.rs` so `#[cfg(target_os = "macos")]` dispatches to `platform::macos::scanner::scan_macos_targets`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/cuadisk-core/src/platform/macos crates/cuadisk-core/src/platform/mod.rs crates/cuadisk-core/src/drives.rs crates/cuadisk-core/src/scanner/mod.rs
git commit -m "feat(macos): add APFS getattrlistbulk scanner and getfsstat drive enumeration"
```

---

### Task 4: macOS File Ops, APFS `clonefile()` Dedup (with Extent Detection), Settings, Full Disk Access & Windows Platform Facade

**Files:**
- Modify: `Cargo.toml` (add `trash = "5"` to `[workspace.dependencies]`)
- Modify: `crates/cuadisk-core/Cargo.toml` (add `[target.'cfg(target_os = "macos")'.dependencies] trash.workspace = true`)
- Create: `crates/cuadisk-core/src/platform/macos/file_ops.rs`
- Create: `crates/cuadisk-core/src/platform/macos/dedup.rs`
- Create: `crates/cuadisk-core/src/platform/macos/settings.rs`
- Create: `crates/cuadisk-core/src/platform/macos/access.rs`
- Create: `crates/cuadisk-core/src/platform/windows/mod.rs`
- Modify: `crates/cuadisk-core/src/platform/macos/mod.rs`
- Modify: `crates/cuadisk-core/src/platform/mod.rs`
- Modify: `crates/cuadisk-core/src/file_ops.rs:46-112`
- Modify: `crates/cuadisk-core/src/duplicates.rs:260-360,551-571`
- Modify: `crates/cuadisk-core/src/scanner/ssh.rs:789-825`
- Modify: `crates/cuadisk-core/src/settings.rs:40-62`

**Interfaces:**
- Consumes: `platform::posix_common::delete_permanent_posix`, `BatchOpReport`, `HardlinkBatchOutcome`, `DiskAccessStatus`, `ElevationModel`, `CoreResult`.
- Produces:
  - Pure command-builder helpers (cross-platform unit-testable):
    - `build_reveal_in_finder_args(path: &str) -> Vec<String>` (`["-R", path]`)
    - `build_open_terminal_args(dir: &Path) -> Vec<String>` (`["-a", "Terminal", dir]`)
    - `build_get_info_osascript_args(path: &str) -> Vec<String>` (uses `on run argv` + `POSIX file (item 1 of argv) as alias` + passes `path` as separate argv!)
    - `build_ssh_terminal_osascript_args(ssh_args: &[String]) -> Vec<String>` (shell-quotes each ssh arg safely, passes command via `argv` to AppleScript `do script (item 1 of argv)`)
    - `resolve_macos_settings_path(home: Option<&OsStr>) -> PathBuf` (`$HOME/Library/Application Support/cuadisk/settings.json`)
  - Platform functions:
    - `platform::check_disk_access() -> DiskAccessStatus`
    - `platform::open_disk_access_settings() -> CoreResult<()>`
    - `platform::macos::dedup::{deduplicate_apfs_clone_detailed, files_share_apfs_extents}` (with `F_LOG2PHYS_EXT` extent comparison; refuses non-APFS volumes with `"APFS volume required for Copy-on-Write clone"`).
    - Stage-3 duplicate filter in `duplicates.rs` calling `files_share_apfs_extents` on `#[cfg(target_os = "macos")]` so already-cloned APFS files aren't reported as redundant duplicates.

- [ ] **Step 1: Write failing tests for macOS launchers (special chars), settings path, and dedup/Stage-3 filtering**

Add unit tests runnable on ALL OSes:
- `macos_launchers_pass_special_character_paths_via_argv_without_injection`: tests paths containing spaces, `'`, `"`, `\`, `(`, `)`, and Vietnamese Unicode (`"/Users/Tiến/My 'Docs' \"2026\" (1)\\test.txt"`) through `build_reveal_in_finder_args`, `build_get_info_osascript_args`, and `build_ssh_terminal_osascript_args` — verifying raw path appears as its own argv entry (never interpolated into AppleScript code string) (Review Focus #3).
- `macos_settings_path_uses_application_support_never_bundle_dir`: asserts `resolve_macos_settings_path(Some(OsStr::new("/Users/alice"))) == PathBuf::from("/Users/alice/Library/Application Support/cuadisk/settings.json")`.
- `duplicates_stage3_excludes_cloud_offline_nodes`: asserts `collect_duplicate_candidates` skips `NodeFlags::CLOUD_OFFLINE` files so iCloud dataless files are never opened or hashed (Review Focus #4).
- Add `#[cfg(target_os = "macos")]` tests in `platform/macos/dedup.rs`:
  - `apfs_clone_dedup_is_cow_and_detects_already_cloned`: creates 2 identical temp files on APFS, runs `deduplicate_apfs_clone_detailed` → `succeeded == 1, freed_bytes == len`; verifies `files_share_apfs_extents(a, b) == true`; runs again → `AlreadyLinked, freed_bytes == 0`; modifies file A and verifies file B content is UNCHANGED (true Copy-on-Write!).

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core --lib platform::macos`
Expected: FAIL (missing submodules).

- [ ] **Step 3: Implement `platform/macos/{file_ops,dedup,settings,access}.rs`, `platform/windows/mod.rs`, and wire facades**

- Add `trash = "5"` to `Cargo.toml` and `[target.'cfg(target_os = "macos")'.dependencies]` in `crates/cuadisk-core/Cargo.toml`.
- Implement `platform/macos/file_ops.rs` (`delete_paths` dispatching `DeleteMode::RecycleBin` → `trash::delete` and `DeleteMode::Permanent` → `delete_permanent_posix`; `open_in_explorer` → `open -R`; `open_terminal_at` → `open -a Terminal`; `show_properties_dialog` → `osascript` argv; `open_ssh_terminal_macos` → `osascript` argv).
- Implement `platform/macos/dedup.rs`:
  - `check_is_apfs(path)` via `libc::statfs` checking `f_fstypename == "apfs"`; non-APFS returns error `"APFS volume required for Copy-on-Write clone"`.
  - `files_share_apfs_extents(a: &Path, b: &Path) -> bool` using `libc::fcntl(fd, F_LOG2PHYS_EXT, &mut log2phys)` walking file extents from offset `0` to `len` and checking equal physical offsets & lengths (returning `false` on any error or mismatch).
  - `deduplicate_apfs_clone_detailed`: validates regular files, not `SF_DATALESS`, same `st_dev`, same size, checks `ino == master_ino || files_share_apfs_extents` → `AlreadyLinked` (`freed_bytes = 0`), else calls `libc::clonefile` to temp sibling + `rename`.
- Hook `files_share_apfs_extents` into Stage-3 grouping in `crates/cuadisk-core/src/duplicates.rs` under `#[cfg(target_os = "macos")]` so cloned pairs with identical physical extents are filtered out of duplicate groups.
- Implement `platform/macos/settings.rs` (`~/Library/Application Support/cuadisk/settings.json`; `is_portable_mode` always `false` on macOS) and `platform/macos/access.rs` (probes `/Library/Application Support/com.apple.TCC` read access without triggering prompts; `open_disk_access_settings` runs `open "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"`).
- Wire `file_ops.rs`, `duplicates.rs`, `scanner/ssh.rs`, `settings.rs`, and `platform/mod.rs`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/cuadisk-core
git commit -m "feat(macos): add Finder/Trash/Terminal ops, APFS clonefile dedup with extent checks, settings, and FDA probe"
```

---

### Task 5: macOS System Bloat Inspector & Dev Sweeper Global Caches

**Files:**
- Create: `crates/cuadisk-core/src/platform/macos/bloat.rs`
- Modify: `crates/cuadisk-core/src/platform/macos/mod.rs`
- Modify: `crates/cuadisk-core/src/bloat.rs:17-27,158-165`
- Modify: `crates/cuadisk-core/src/sweeper.rs:458-520`
- Modify: `crates/cuadisk-core/src/lib.rs`

**Interfaces:**
- Consumes: `BloatItemDto`, `BloatAction`, `ScanStore`, `platform::path::normalize_display_target`.
- Produces:
  - `BloatItemDto.size_label: Option<String>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) in `bloat.rs`.
  - `platform::macos::bloat::{MacosBloatRoots, inspect_macos_bloat_layout, inspect_macos_bloat, parse_tmutil_local_snapshots}`.
  - `cuadisk_core::bloat::{inspect_system_bloat, snapshot_system_bloat_from_store, inspect_system_bloat_from_cache}` (dispatches Windows bloat on Windows, macOS bloat on macOS).
  - `sweeper::macos_global_cache_specs(home: &Path) -> Vec<GlobalCacheSpec>` wired into `default_global_cache_specs()` on `#[cfg(target_os = "macos")]`.

- [ ] **Step 1: Write failing tests for macOS Bloat Inspector (`sizeLabel`, `tmutil` parsing, layout) and macOS Dev Sweeper global caches**

Add cross-platform unit tests in `crates/cuadisk-core/src/platform/macos/bloat.rs` and `crates/cuadisk-core/src/sweeper.rs`:
- `parse_tmutil_local_snapshots_counts_snapshot_lines`: feeds realistic `tmutil listlocalsnapshots /` output with 3 `com.apple.TimeMachine.*` lines + header → returns `3`; empty/header-only output → returns `0`.
- `inspect_macos_bloat_layout_reports_nonzero_dirs_and_timemachine_size_label`: populates a fake home tempdir (`DerivedData`, `Homebrew`, `Docker.raw`, `.Trash`), passes `tm_snapshot_count = 3` → asserts items sorted by bytes descending, `timemachine_snapshots` present with `bytes == 0`, `size_label == Some("3 snapshots · APFS purgeable")`, `safe_action == CopyCommand("tmutil thinlocalsnapshots / 10000000000 4")`, and normal byte items omit `sizeLabel` in serialized JSON.
- `macos_global_cache_specs_covers_expected_developer_paths`: asserts `macos_global_cache_specs(Path::new("/Users/alice"))` includes `~/Library/Caches/pip`, `~/Library/Caches/uv`, `~/Library/Caches/Homebrew`, `~/Library/pnpm/store`, `~/.npm/_cacache`, `~/.cargo/registry/cache`, `~/.gradle/caches`, `~/.nuget/packages`, and `~/Library/Developer/Xcode/DerivedData`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk-core --lib platform::macos::bloat sweeper::tests::macos_global_cache`
Expected: FAIL (not defined).

- [ ] **Step 3: Implement `platform/macos/bloat.rs`, update `bloat.rs` and `sweeper.rs`**

- Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub size_label: Option<String>` to `BloatItemDto` in `crates/cuadisk-core/src/bloat.rs` (set `size_label: None` in existing Windows and SSH bloat constructors).
- Implement `platform/macos/bloat.rs` with all 9 items from Spec §5.7, reusing `ScanStore` cached directory sizes first and falling back to on-disk measurement, plus `tmutil listlocalsnapshots /` invocation on `#[cfg(target_os = "macos")]` (with pure `parse_tmutil_local_snapshots(&str) -> usize`).
- Add `inspect_system_bloat` / `snapshot_system_bloat_from_store` / `inspect_system_bloat_from_cache` in `bloat.rs` (keeping `inspect_windows_bloat` re-exported for backward compatibility).
- Update `sweeper.rs` `default_global_cache_specs()` to return `macos_global_cache_specs(&home)` on `#[cfg(target_os = "macos")]` and keep Windows specs unchanged on `#[cfg(windows)]`.

- [ ] **Step 4: Run tests to verify pass**

Run: `cargo test -p cuadisk-core --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/cuadisk-core/src/platform/macos crates/cuadisk-core/src/bloat.rs crates/cuadisk-core/src/sweeper.rs crates/cuadisk-core/src/lib.rs
git commit -m "feat(macos): add macOS System Bloat inspector and macOS Dev Sweeper global caches"
```

---

### Task 6: Tauri Shell — `tauri-plugin-dialog`, macOS Menu & Exit Lifecycle, and New IPC Commands

**Files:**
- Modify: `Cargo.toml` (add `tauri-plugin-dialog = "2"` to `[workspace.dependencies]`)
- Modify: `src-tauri/Cargo.toml` (add `tauri-plugin-dialog.workspace = true`)
- Modify: `src-tauri/src/lib.rs:46-135`
- Modify: `src-tauri/src/commands.rs:747-1215,2940-3025`
- Modify: `src-tauri/src/cli.rs:11-17`

**Interfaces:**
- Consumes: `cuadisk_core::platform::{current_platform_capabilities, check_disk_access, open_disk_access_settings}`, `cuadisk_core::bloat::{inspect_system_bloat, ...}`, `tauri_plugin_dialog::DialogExt`.
- Produces (Tauri IPC commands registered in `tauri::generate_handler!`):
  - `get_platform_capabilities() -> PlatformCapabilities`
  - `check_disk_access() -> DiskAccessStatus`
  - `open_disk_access_settings() -> CoreResult<()>`
  - `get_system_bloat(scan_id: Option<String>) -> CoreResult<Vec<BloatItemDto>>` (plus existing `get_windows_bloat` alias)
  - `launch_system_tool(tool: String) -> CoreResult<()>` (plus existing `launch_windows_tool` alias)
  - Cross-platform `pick_folder`, `pick_save_file`, `pick_open_file` powered by `tauri-plugin-dialog`.

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/commands.rs` for system tool allowlist (Windows + macOS) and capabilities command**

Add unit tests in `src-tauri/src/commands.rs`:
- `parse_allowed_system_tool_accepts_windows_and_macos_allowlists`: verifies `"cleanmgr.exe"`, `"ms-settings:storagesense"`, `"sysdm.cpl"`, `"macos-storage-settings"`, and `"macos-fda-settings"` parse into allowed variants, while arbitrary strings (`"sh -c rm"`, `"/bin/bash"`) return `CoreError::InvalidInput`.
- `get_platform_capabilities_returns_valid_os_profile`: asserts `path_separator` is `"/"` on Unix and `"\\"` on Windows, `supports_system_bloat` matches OS.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cuadisk --lib parse_allowed_system_tool`
Expected: FAIL (function/variants not defined).

- [ ] **Step 3: Implement Tauri shell upgrades**

- Add `tauri-plugin-dialog = "2"` to `Cargo.toml` and `src-tauri/Cargo.toml`; initialize `.plugin(tauri_plugin_dialog::init())` in `src-tauri/src/lib.rs`.
- Replace `open_folder_dialog` / `open_save_file_dialog` / `open_file_dialog` Win32 COM implementations in `src-tauri/src/commands.rs` with `app: AppHandle` + `app.dialog().file()...blocking_pick_folder()` / `blocking_save_file()` / `blocking_pick_file()` inside `spawn_blocking`, mapping `FilePath::Path(p)` to `Some(p.to_string_lossy().into_owned())`.
- Add `get_platform_capabilities`, `check_disk_access`, `open_disk_access_settings`, `get_system_bloat`, and `launch_system_tool` commands; update `is_elevated` to delegate to `cuadisk_core::platform::check_disk_access().granted`; expand tool allowlist with `AllowedSystemTool::MacosStorageSettings` (`open "x-apple.systempreferences:com.apple.settings.Storage"`) and `AllowedSystemTool::MacosFdaSettings` (`open "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"`).
- In `src-tauri/src/lib.rs`:
  - Guard `settings.always_elevate` relaunch behind `current_platform_capabilities().elevation_model == ElevationModel::UacAdmin`.
  - Under `#[cfg(target_os = "macos")]`, attach a minimal native top menu bar (`cuadisk` with About/Hide/Quit, `Edit` with Undo/Redo/Cut/Copy/Paste/Select All, `Window` with Minimize/Zoom/Close) via `tauri::menu::MenuBuilder` + `SubmenuBuilder`, and bind window close (`WindowEvent::CloseRequested`) to cleanly cancel scans and `app_handle.exit(0)` so closing the red button exits the process cleanly.
- Update `cli.rs` `about` string to `"Fast cross-platform disk analyzer & dev cleaner"`.

- [ ] **Step 4: Run Rust workspace tests**

Run: `cargo test --workspace --lib`
Expected: PASS (all `cuadisk-core` + `cuadisk` unit tests compile & pass on Linux!). Note: if `tauri-plugin-dialog` requires Linux GTK/webkit system libraries on this VM to link `src-tauri`, verify `cargo check -p cuadisk` and report/install any missing `libwebkit2gtk`/`libgtk-3-dev` packages via `apt-get` if needed.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock src-tauri
git commit -m "feat(tauri): add tauri-plugin-dialog, platform capabilities IPC, and macOS menu/close lifecycle"
```

---

### Task 7: Frontend Platform Capabilities, Centralized `src/lib/path.ts`, macOS Safety Rules & APFS Container Deduplication

**Files:**
- Create: `src/lib/path.ts`
- Create: `src/lib/path.test.ts`
- Modify: `src/types/api.ts:1-75,350-380`
- Modify: `src/lib/ipc.ts:50-80,235-255`
- Modify: `src/lib/safety.ts`
- Modify: `src/lib/safety.test.ts`
- Modify: `src/lib/format.ts:85-130`
- Modify: `src/store/appStore.ts`
- Modify: `src/components/tabs/ChartsTab.tsx:508-525`
- Modify: `src/App.tsx:70-120,250-360`

**Interfaces:**
- Consumes: Tauri commands `get_platform_capabilities`, `check_disk_access`, `open_disk_access_settings`, `get_system_bloat`, `launch_system_tool`.
- Produces:
  - `src/types/api.ts`: `PlatformOs`, `ElevationModel`, `DedupStrategy`, `TitlebarStyle`, `PlatformCapabilities`, `DiskAccessStatus`, `ScanMode` (`"apfs" | "posix"`), `DriveInfo.storagePoolId?`, `BloatItemDto.sizeLabel?`.
  - `src/lib/path.ts`: `detectPathStyle(path)`, `normalizePathKey(path)`, `joinPath(base, child)`, `parentPath(path)`, `isRootPath(path)`, `basename(path)`, `isDescendantPath(ancestorKey, childKey)`.
  - `useAppStore`: `platform: PlatformCapabilities`, `diskAccess: DiskAccessStatus | null`, `setPlatform`, `setDiskAccess`, `DEFAULT_WINDOWS_PLATFORM`, `MACOS_PLATFORM_PRESET` (exported helper for tests).

- [ ] **Step 1: Write failing Vitest tests for `src/lib/path.ts`, macOS `safety.ts`, and `storagePoolId` deduplication**

Create `src/lib/path.test.ts` asserting:
- `joinPath("/", "Users") === "/Users"` (no double slash `"//Users"`, Review Focus #1)
- `joinPath("/Users/alice", "Projects") === "/Users/alice/Projects"`
- `joinPath("C:\\", "Users") === "C:\\Users"`
- `normalizePathKey("/Users/Alice/") === "/users/alice"` and `normalizePathKey("/") === "/"`
- `isRootPath("/") === true`, `isRootPath("C:\\") === true`, `isRootPath("/Users") === false`
- `parentPath("/Users/alice") === "/Users"`, `parentPath("/Users") === "/"`, `parentPath("/") === "/"`
Add tests to `src/lib/safety.test.ts` asserting:
- `classifySafety("/System/Library/CoreServices", true)` → `"danger"`
- `classifySafety("/Users/alice/Library/Developer/Xcode/DerivedData", true)` → `"safe"`
- `classifySafety("/Users/alice/Library/Caches/Homebrew", true)` → `"safe"`
- `classifySafety("/Applications/Xcode.app", true)` → `"caution"`
Add test in `src/lib/appShell.test.ts` (or `src/lib/path.test.ts`) for `computeStorageTotals(drives)` helper asserting two APFS volumes sharing `storagePoolId: "disk3"` (each reporting 500 GB total / 200 GB free) sum to 500 GB total / 200 GB free (NOT 1000 GB), plus an external drive without `storagePoolId` (1000 GB) totals 1500 GB (Review Focus #5).

- [ ] **Step 2: Run Vitest to verify tests fail**

Run: `npm test -- src/lib/path.test.ts src/lib/safety.test.ts` (install `npm ci` first if `node_modules` is absent).
Expected: FAIL (`src/lib/path.ts` does not exist and macOS safety rules missing).

- [ ] **Step 3: Implement `src/lib/path.ts`, types/IPC, macOS safety rules, store capabilities, and `storagePoolId` deduplication**

- Update `src/types/api.ts` and `src/lib/ipc.ts` with `PlatformCapabilities`, `DiskAccessStatus`, `getPlatformCapabilities()`, `checkDiskAccess()`, `openDiskAccessSettings()`, `getSystemBloat()`, `launchSystemTool()`.
- Create `src/lib/path.ts` implementing OS-aware path utilities; refactor `src/store/appStore.ts`, `src/lib/format.ts` (`formatScanMode` adding `"apfs"` → `"APFS"` and `"posix"` → `"POSIX"`, `formatParentPath` using `src/lib/path.ts`), `src/components/tabs/ChartsTab.tsx`, and `src/App.tsx` to use `src/lib/path.ts`.
- Expand POSIX branch of `src/lib/safety.ts` with the macOS Danger/Caution/Safe rules from Spec §5.9.
- Add `platform` (defaulting to Windows profile so all 49 existing tests remain green) and `diskAccess` to `useAppStore`; load them in parallel during boot in `src/App.tsx`.
- Extract pure `computeStorageTotals(drives: DriveInfo[])` used by `App.tsx` that deduplicates by `storagePoolId` when present.

- [ ] **Step 4: Run typecheck and Vitest**

Run: `npm run typecheck && npm test`
Expected: PASS (all existing + new unit tests green).

- [ ] **Step 5: Commit**

```bash
git add src/types/api.ts src/lib/ src/store/appStore.ts src/components/tabs/ChartsTab.tsx src/App.tsx
git commit -m "feat(ui): add platform capabilities, OS-aware path utilities, macOS safety rules, and APFS pool deduplication"
```

---

### Task 8: Frontend macOS Native UI/UX Craft (with `impeccable`)

**Files:**
- Modify: `src/lib/i18n.ts`
- Modify: `src/styles/fluent.css`
- Modify: `src/components/Toolbar.tsx`
- Modify: `src/App.tsx`
- Modify: `src/components/SettingsModal.tsx`
- Modify: `src/components/AboutModal.tsx`
- Modify: `src/components/ContextMenu.tsx`
- Modify: `src/components/SshConnectModal.tsx`
- Modify: `src/components/tabs/WindowsBloatTab.tsx`
- Modify: `src/components/tabs/DuplicatesTab.tsx`
- Create: `src/components/macosPlatform.test.tsx`

**Interfaces:**
- Consumes: `useAppStore((s) => s.platform)`, `useAppStore((s) => s.diskAccess)`, `openDiskAccessSettings()`, `checkDiskAccess()`, `BloatItemDto.sizeLabel`.
- Produces: Capability-driven macOS UI/UX across titlebar, overview, settings, context menu, duplicates, system bloat, and SSH modal — verified against `impeccable`'s `reference/craft-floor.md` + `DESIGN.md`.

- [ ] **Step 1: Load `impeccable` `reference/craft-floor.md` and `reference/operate.md` before UI edits**

Read `impeccable` references (`get_skill_resources` for `reference/craft-floor.md` and `reference/operate.md`) + `DESIGN.md` so all macOS chrome, typography, contrast, and spacing follow the Obsidian & Porcelain design system cleanly.

- [ ] **Step 2: Write failing Vitest component tests in `src/components/macosPlatform.test.tsx`**

Test with `useAppStore.getState().setPlatform(MACOS_PLATFORM_PRESET)`:
- `toolbar_uses_macos_overlay_and_hides_windows_caption_buttons`: asserts `.macos-overlay-titlebar` class is applied, Windows Minimize/Maximize/Close buttons are NOT rendered, and Full Disk Access button is rendered (calling `openDiskAccessSettings` on click when not granted; showing granted badge when `diskAccess.granted === true`).
- `settings_modal_hides_windows_only_controls_on_macos`: asserts `Always Elevate`, `Explorer Context Menu`, and `Portable Mode` are NOT rendered when `supportsMft`/`supportsExplorerMenu`/`supportsPortableMode` are `false`, while Theme, Density, Snapshot default, and Excludes ARE rendered.
- `bloat_tab_renders_macos_title_and_size_label_for_timemachine_snapshots`: mocks `getSystemBloat` returning `xcode_derived_data` (`bytes: 5_000_000_000`) + `timemachine_snapshots` (`bytes: 0, sizeLabel: "3 snapshots · APFS purgeable"`); asserts header shows macOS System Bloat title, total excludes `0` snapshot bytes cleanly, and Time Machine card renders `"3 snapshots · APFS purgeable"` instead of `"0 B"`.
- `context_menu_and_duplicates_use_macos_terminology`: asserts `"Reveal in Finder"` / `"Mở trong Finder"`, `"Move to Trash"` / `"Chuyển vào Thùng rác"`, `"Get Info"`, and `"APFS Clone (Copy-on-Write)"` on macOS.

- [ ] **Step 3: Run Vitest to verify tests fail**

Run: `npm test -- src/components/macosPlatform.test.tsx`
Expected: FAIL.

- [ ] **Step 4: Implement macOS-adaptive UI/UX across components and `fluent.css`**

- Add Vietnamese & English i18n keys in `src/lib/i18n.ts` for macOS labels (`Finder`, `Trash`, `Get Info`, `Full Disk Access`, `Grant Full Disk Access`, `Recheck`, `APFS Clone (Copy-on-Write)`, `macOS System Bloat`, and all 9 `bloat.explain.macos*` keys).
- Update `src/styles/fluent.css`: add `.macos-overlay-titlebar { padding-left: 76px; }`, refine macOS font stack (`-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable Text", ...` and `"SF Mono", "Cascadia Mono", ui-monospace, monospace`), polish subtle WebKit scrollbars.
- Update `Toolbar.tsx` & `App.tsx`:
  - Apply `.macos-overlay-titlebar` and omit the right-side Windows caption button cluster when `platform.titlebarStyle === "macosOverlay"`.
  - Switch elevation badge/CTA between `uacAdmin` ("Enable Admin MFT" / "Admin MFT Active") and `fullDiskAccess` ("Grant Full Disk Access" + Recheck / "Full Disk Access" ready badge) and show an actionable FDA tip when `accessDeniedCount > 0` on macOS.
  - Display `⌘` vs `Ctrl` shortcut hints from `platform.shortcutModifier`.
- Update `SettingsModal.tsx` & `AboutModal.tsx`: gate Windows-only options via `platform.supportsMft`, `platform.supportsExplorerMenu`, `platform.supportsPortableMode`; show Full Disk Access status on macOS in `AboutModal`.
- Update `WindowsBloatTab.tsx` (call `getSystemBloat` / `launchSystemTool`, display OS-appropriate title and `item.sizeLabel ?? formatBytes(item.bytes, unit)`), `DuplicatesTab.tsx` (`APFS Clone (Copy-on-Write)` label & tooltip), `ContextMenu.tsx` (`Finder`, `Trash`, `Get Info`), and `SshConnectModal.tsx` (`~/.ssh/id_ed25519` placeholder on POSIX).

- [ ] **Step 5: Run full frontend checks**

Run: `npm run typecheck && npm test && npm run build`
Expected: PASS (0 TS errors, all existing + new Vitest tests green, clean production Vite build).

- [ ] **Step 6: Commit**

```bash
git add src/
git commit -m "feat(ui): adapt titlebar, Full Disk Access, System Bloat, and macOS labels via PlatformCapabilities"
```

---

### Task 9: macOS Packaging Config, `.icns` Icon, Dual-Platform CI/Release & Docs

**Files:**
- Modify: `src-tauri/tauri.conf.json`
- Create: `src-tauri/tauri.windows.conf.json`
- Create: `src-tauri/tauri.macos.conf.json`
- Create: `src-tauri/icons/icon.icns`
- Create: `.github/workflows/ci.yml`
- Create: `.github/workflows/release.yml`
- Modify: `README.md`
- Modify: `PRODUCT.md`

**Interfaces:**
- Consumes: Working cross-platform workspace (`cuadisk-core`, `src-tauri`, `src/`).
- Produces: Ready-to-run Tauri configs for both Windows (`--config src-tauri/tauri.windows.conf.json`) and macOS (`--config src-tauri/tauri.macos.conf.json`), valid `icon.icns`, automated CI on `ubuntu-latest` + `windows-latest` + `macos-latest`, and release workflow publishing Windows installer + two separate macOS `.dmg` builds (`aarch64-apple-darwin` and `x86_64-apple-darwin`).

- [ ] **Step 1: Generate `src-tauri/icons/icon.icns` and validate ICNS binary format**

Generate `src-tauri/icons/icon.icns` from `src-tauri/icons/icon.png` (or `src/assets/app-icon.png`) containing standard Apple icon chunks (`ic07` 128px, `ic08` 256px, `ic09` 512px, `ic10` 1024px PNG payloads) with valid `icns` magic header and exact byte lengths.
Verify with Python/Node check that magic bytes == `b"icns"`, total declared length == file size, and all embedded PNG chunks decode cleanly.

- [ ] **Step 2: Split Tauri configs (`tauri.conf.json`, `tauri.windows.conf.json`, `tauri.macos.conf.json`)**

- `src-tauri/tauri.conf.json`: keep shared `productName`, `version`, `identifier`, `build`, base `app.windows[0]` dimensions/resizable/shadow, `security.csp`, and shared PNG `bundle.icon` entries + cross-platform `shortDescription`.
- `src-tauri/tauri.windows.conf.json`: set `app.windows[0].decorations: false`, `bundle.targets: ["nsis"]`, `bundle.icon` including `icons/icon.ico`, and `bundle.windows.nsis`.
- `src-tauri/tauri.macos.conf.json`: set `app.windows[0].decorations: true`, `titleBarStyle: "Overlay"`, `hiddenTitle: true`, `bundle.targets: ["dmg", "app"]`, `bundle.icon` including `icons/icon.icns`, `bundle.macOS.minimumSystemVersion: "13.0"`.
- Validate all three JSON files parse cleanly against Tauri v2 schema structure.

- [ ] **Step 3: Create `.github/workflows/ci.yml` and `.github/workflows/release.yml`**

- `ci.yml`: matrix over `ubuntu-latest`, `windows-latest`, `macos-latest` running `npm ci`, `npm run typecheck`, `npm test`, `cargo test --workspace` (on Ubuntu: `cargo test -p cuadisk-core` + `cargo check --workspace` if GUI deps installed).
- `release.yml` (triggered on `v*` tags + `workflow_dispatch`):
  - Job `build-windows` (`windows-latest`): builds NSIS installer via `tauri-apps/tauri-action` with `--config src-tauri/tauri.windows.conf.json`.
  - Job `build-macos` (`macos-latest`, strategy matrix `[aarch64-apple-darwin, x86_64-apple-darwin]`): installs target via `rustup target add`, builds `.dmg` via `tauri-apps/tauri-action` with `--config src-tauri/tauri.macos.conf.json --target ${{ matrix.target }}`, wires optional `APPLE_CERTIFICATE` / `APPLE_SIGNING_IDENTITY` / `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID` env vars so unsigned/ad-hoc builds work out of the box and signed/notarized builds activate automatically when secrets are configured.

- [ ] **Step 4: Update `README.md` and `PRODUCT.md` for Windows + macOS support and run final verification**

- Document macOS build commands (`npx tauri dev --config src-tauri/tauri.macos.conf.json`, `npx tauri build --config src-tauri/tauri.macos.conf.json`), Full Disk Access note, and Windows build commands.
- Run final verification suite:
  - `npm run typecheck && npm test && npm run build`
  - `cargo test --workspace`
  - Validate JSON/YAML syntax on `src-tauri/tauri*.conf.json` and `.github/workflows/*.yml`.

- [ ] **Step 5: Commit**

```bash
git add src-tauri/tauri*.conf.json src-tauri/icons/icon.icns .github/workflows README.md PRODUCT.md
git commit -m "build(macos): add macOS Tauri config, icon.icns, dual-platform CI/release workflows, and docs"
```
