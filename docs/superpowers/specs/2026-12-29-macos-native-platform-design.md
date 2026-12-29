# cuadisk Cross-Platform Refactor & Native macOS Architecture Design

- **Date:** 2026-12-29
- **Status:** Draft (pending user approval)
- **Scope:** Refactor `cuadisk` into a clean cross-platform architecture (Windows + macOS) inside the existing monorepo, making macOS/APFS a first-class native citizen without forcing Win32/NTFS assumptions onto macOS or regressing Windows.

---

## 1. Intent & Why

`cuadisk` currently ships as a fast, feature-complete Windows 10/11 desktop disk analyzer and developer cleaner (Tauri v2 + React 19 + Rust). While its Win32 crate dependencies are already gated behind `#[cfg(windows)]`, the surrounding domain abstractions still encode Windows assumptions: backslash path separators (`\`), drive-letter roots (`C:\`), NTFS MFT vs Win32 scanning, UAC Administrator elevation, Windows Explorer Registry context menus, Windows Bloat items, and custom right-side window chrome (`decorations: false`).

The goal is to support **both Windows and macOS from a single codebase** where **macOS feels and performs natively** — using APFS-aware scanning (`getattrlistbulk`), native volume enumeration (`/Volumes`), APFS Copy-on-Write deduplication (`clonefile`), macOS Trash/Finder/Terminal/Get Info integration, Full Disk Access onboarding, macOS System Bloat inspection, macOS developer cache sweeping, and a macOS `Overlay` titlebar with `⌘` shortcuts — rather than bolting macOS stubs onto Win32-shaped abstractions.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
1. **Clean Platform Boundary:** Introduce a dedicated `platform/` module in `cuadisk-core` with clear `platform/windows/` and `platform/macos/` implementations (plus `platform/posix_common.rs` shared Unix helpers testable on Linux CI), behind stable OS-agnostic APIs.
2. **Capability-Driven Frontend:** Expose a `PlatformCapabilities` DTO from Rust to React so UI behavior (path separator, titlebar chrome, elevation vs Full Disk Access UX, Finder vs Explorer labels, Trash vs Recycle Bin, APFS Clone vs NTFS Hardlink, System Bloat presentation, keyboard shortcut hints) adapts declaratively with zero scattered OS hacks.
3. **First-Class macOS/APFS Scanner:**
   - High-speed parallel directory traversal on Darwin using `getattrlistbulk()` (with a portable POSIX `std::fs` + `rayon` fallback for non-Darwin Unix / Linux unit testing).
   - Accurate `allocated_size` (`st_blocks * 512`).
   - Safe APFS root/firmlink handling (no double-counting `/System/Volumes/Data` when scanning `/`).
   - Hardlink deduplication tracking via `(st_dev, st_ino)` for `st_nlink > 1`.
   - iCloud dataless file detection (`SF_DATALESS` → `NodeFlags::CLOUD_OFFLINE`, `allocated_size = 0`) without triggering cloud downloads.
4. **Native macOS OS Integrations:**
   - Volume discovery via `getfsstat`/`statfs` (`/` + `/Volumes/*`, filtering pseudo/system sub-mounts).
   - Move to Trash via native macOS Trash API (`trash` crate / `NSFileManager`, supporting Put Back) and permanent delete.
   - Reveal in Finder (`open -R`), Open Terminal (`open -a Terminal`, plus SSH terminal via AppleScript), Get Info (`osascript`).
   - File owner lookup via `MetadataExt::uid()` + cached `getpwuid_r`.
   - Copy-on-Write duplicate deduplication via APFS `clonefile()` (atomic replace, falling back to atomic `hard_link` on non-APFS Unix volumes).
   - Settings persisted at `~/Library/Application Support/cuadisk/settings.json`.
   - Full Disk Access (FDA) probe + 1-click System Settings deep link (`x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles`).
5. **macOS-Relevant Bloat & Dev Sweeper:**
   - macOS System Bloat Inspector (read-only): Xcode DerivedData, CoreSimulator Devices, iOS DeviceSupport, APFS Local Time Machine Snapshots, Docker Desktop `Docker.raw`, Homebrew Cache, User Caches, User Trash, VM Swap.
   - macOS global dev caches in Dev Sweeper (`pip`, `uv`, `Homebrew`, `pnpm`, `npm`, `cargo`, `gradle`, `nuget`, `Xcode DerivedData`).
6. **Cross-Platform Native Dialogs & Packaging:**
   - Replace hand-rolled Win32 COM open/save/folder dialogs in `src-tauri/src/commands.rs` with `tauri-plugin-dialog` (native `NSOpenPanel`/`NSSavePanel` on macOS and native dialogs on Windows) while keeping existing IPC commands intact.
   - Platform-specific Tauri config (`tauri.windows.conf.json`, `tauri.macos.conf.json`), `icon.icns`, `.dmg` + `.app` bundling, and GitHub Actions CI building both Windows and macOS artifacts.
7. **Zero Windows Regressions:** Keep 100% of existing Windows features, 153 Rust tests, 49 Vitest tests, and `.cdsnap` snapshot file compatibility intact.

### Non-Goals
- Rewriting the UI in SwiftUI / AppKit (Tauri v2 + React 19 remains shared).
- Mac App Store sandboxing (incompatible with arbitrary full-disk scanning; distributed directly via `.dmg`).
- Finder Quick Action / macOS Services extension in this phase (deferred to a follow-up).
- Linux desktop GUI packaging/installers (POSIX core tests run on Linux CI, but GUI shipping targets are Windows and macOS).
- Requiring Apple Developer paid signing credentials to build dev/CI artifacts (CI will support optional signing/notarization secrets when configured, and produce unsigned/ad-hoc `.dmg` builds cleanly otherwise).

### Anti-Goals
- **Never** elevate or relaunch the macOS GUI app with `sudo`/root privileges.
- **Never** coerce POSIX paths (`/Users/...`) into backslash form (`\Users\...`) or lowercase them blindly for storage.
- **Never** trigger iCloud Drive file materialization/downloads during scanning, bloat inspection, or BLAKE3 duplicate hashing.
- **Never** double-count APFS firmlinked directories (`/System/Volumes/Data` vs `/Users`, `/Applications`, `/Library`).
- **Never** write `settings.json` inside a macOS `.app` bundle (breaks code signature and fails on read-only mounts).

---

## 3. Constraints

- **Development Environment:** Primary remote development environment is Linux (`Ubuntu 24.04`). All platform-agnostic Rust code, POSIX walker/owner/dedup logic, React UI, and unit tests can be compiled and tested locally on Linux; Darwin-specific syscalls (`getattrlistbulk`, `clonefile`, `getfsstat`, `SF_DATALESS`, macOS Trash) and `.dmg` bundling must be compiled and verified on macOS (user's Mac or GitHub Actions `macos-latest`).
- **Toolchain:** Rust Edition 2024, MSRV 1.92, Tauri `2.13`, React `19`, Vite `8`, Vitest `5`.
- **Compatibility:**
  - Existing `.cdsnap` snapshots (version 1, postcard + zstd) must remain readable on both OSes.
  - Existing Tauri IPC command names and DTO camelCase keys must remain backward-compatible so existing Windows code paths and frontend unit tests continue passing while new platform-neutral APIs are introduced cleanly.

---

## 4. Approaches Considered

1. **Approach 1 — Clean `platform/` module inside `cuadisk-core` + `PlatformCapabilities` for Frontend (Selected):**
   - Keeps the clean 2-crate workspace (`cuadisk-core` + `src-tauri`).
   - Isolates all OS-specific implementations into `platform/windows/` and `platform/macos/` (plus `platform/posix_common.rs`) behind unified OS-agnostic contracts.
   - Frontend reads `PlatformCapabilities` at startup to adapt chrome, paths, safety rules, labels, and shortcuts.
   - *Trade-off:* Touches multiple files across backend and frontend during initial reorganization, but yields clean long-term maintainability without multi-crate boilerplate.
2. **Approach 2 — Separate workspace crates (`cuadisk-core`, `cuadisk-win`, `cuadisk-macos`):**
   - Enforces compile-time separation via separate crates and traits.
   - *Why not selected:* Requires heavy trait plumbing and relocating most of the 153 existing Rust unit tests across crates — unnecessary overhead for a two-platform desktop app of this size.
3. **Approach 3 — Inline `#[cfg(target_os = "macos")]` patches inside existing Windows-named files:**
   - Fastest initial diff.
   - *Why not selected:* Preserves Win32-centric framing (`win32_walker`, `WindowsBloatTab`, `open_explorer`, `is_elevated`) and interleaves OS `#[cfg]` blocks inside every module, directly conflicting with the user's goal of a clean native macOS architecture.

---

## 5. Detailed Design

### 5.1 Backend Module Layout (`crates/cuadisk-core/src/`)

```text
crates/cuadisk-core/src/
├── platform/
│   ├── mod.rs                # PlatformCapabilities, PlatformOs, DiskAccessStatus, unified dispatch
│   ├── path.rs               # PathStyle (Windows | Posix), OS-aware normalization/join/root checks
│   ├── posix_common.rs       # #[cfg(unix)] shared POSIX walker, uid owner cache, hardlink dedup
│   ├── windows/
│   │   ├── mod.rs
│   │   ├── access.rs         # UAC token elevation check + ShellExecuteW("runas")
│   │   ├── bloat.rs          # Existing Windows bloat inspector (moved cleanly from bloat.rs)
│   │   ├── dedup.rs          # Existing Win32 NTFS hardlink dedup (moved from duplicates.rs)
│   │   ├── drives.rs         # Existing Win32 drive enumeration
│   │   ├── explorer_menu.rs  # Existing HKCU Explorer context menu
│   │   ├── file_ops.rs       # Existing Win32 delete/Recycle Bin/Explorer/Terminal/Properties
│   │   ├── owners.rs         # Existing Win32 SID owner lookup
│   │   └── settings.rs       # %APPDATA% + portable marker settings path
│   └── macos/
│       ├── mod.rs
│       ├── access.rs         # Full Disk Access (FDA) probe + System Settings deep link
│       ├── bloat.rs          # macOS System Bloat inspector (Xcode, TM snapshots, Docker.raw, etc.)
│       ├── dedup.rs          # APFS clonefile() CoW dedup + POSIX hard_link fallback
│       ├── drives.rs         # getfsstat / statfs volume enumeration (/ + /Volumes/*)
│       ├── file_ops.rs       # Native Trash (trash crate), Finder open -R, Terminal, Get Info
│       ├── owners.rs         # Delegates to posix_common uid + getpwuid_r cache
│       ├── scanner.rs        # Darwin getattrlistbulk parallel walker + firmlink/dataless guards
│       └── settings.rs       # ~/Library/Application Support/cuadisk/settings.json
├── scanner/
│   ├── mod.rs                # Dispatches to MFT/Win32 on Windows, APFS/POSIX on macOS/Unix
│   ├── mft_parser.rs         # Unchanged (pure Rust parser, unit-tested on all OSes)
│   ├── mft_reader.rs         # #[cfg(windows)] raw NTFS MFT reader
│   ├── win32_walker.rs       # #[cfg(windows)] Win32 walker
│   └── ssh.rs                # Agentless OpenSSH scanner + cross-platform open_ssh_terminal
└── (existing facades: bloat.rs, drives.rs, duplicates.rs, file_ops.rs, owners.rs, settings.rs,
     sweeper.rs, store.rs, query.rs, filter.rs, snapshot.rs, export.rs)
```

Existing top-level modules (`drives.rs`, `file_ops.rs`, `owners.rs`, `bloat.rs`, `settings.rs`, `explorer_menu.rs`) remain as clean facades exposing DTOs and delegating to `platform::*`, preserving all public `cuadisk_core::*` exports and tests.

---

### 5.2 Platform Capabilities Contract

Exposed via a new Tauri command `get_platform_capabilities` (and callable in `cuadisk-core`):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlatformOs {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ElevationModel {
    UacAdmin,
    FullDiskAccess,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DedupStrategy {
    NtfsHardlink,
    ApfsClone,
    PosixHardlink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TitlebarStyle {
    CustomWindows,
    MacosOverlay,
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilities {
    pub os: PlatformOs,
    pub path_separator: String,           // "\\" on Windows, "/" on macOS/Linux
    pub titlebar_style: TitlebarStyle,
    pub elevation_model: ElevationModel,
    pub dedup_strategy: DedupStrategy,
    pub supports_mft: bool,
    pub supports_explorer_menu: bool,
    pub supports_portable_mode: bool,
    pub supports_system_bloat: bool,
    pub file_manager_name: String,        // "Explorer" | "Finder" | "Files"
    pub trash_name: String,               // "Recycle Bin" | "Trash"
    pub shortcut_modifier: String,        // "Ctrl" | "⌘"
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskAccessStatus {
    pub granted: bool,
    pub model: ElevationModel,
    pub can_open_settings: bool,
    pub detail: Option<String>,
}
```

---

### 5.3 `ScanMode`, `ScanStore`, and OS-Aware Path Handling

1. **Extend `ScanMode` (`store.rs` + `src/types/api.ts`):**
   ```rust
   pub enum ScanMode {
       NtfsMft,
       Win32,
       Apfs,       // macOS Darwin getattrlistbulk walker
       Posix,      // Portable Unix walker (fallback & Linux testing)
       Combined,
       ImportedCsv,
       Ssh,
   }
   ```
2. **Separator resolution in `ScanStore::node_path()`:**
   - Use `'/'` when `matches!(self.scan_mode, ScanMode::Ssh | ScanMode::Apfs | ScanMode::Posix)` OR when `base.starts_with('/')` (covers `Combined` scans of multiple macOS folders/volumes and `ImportedCsv` exports from POSIX paths).
   - Special-case root `/` so joining `base = ""` (from `"/".trim_end_matches('/')`) + `part = "Users"` produces `"/Users"` (already works with `out.push('/'); out.push_str(part)`!).
   - Keep `'\'` for Windows paths (`C:\...`, `\\server\share\...`).
3. **Unified `platform/path.rs`:**
   - Introduce `PathStyle::detect(raw: &str) -> PathStyle`:
     - If `raw` starts with `/` → `PathStyle::Posix`.
     - If `raw` starts with `\\` or `[A-Za-z]:` → `PathStyle::Windows`.
     - Otherwise default to `PathStyle::current()` (`Windows` on `cfg(windows)`, `Posix` on `cfg(unix)`).
   - `normalize_display_target(raw: &str)`:
     - On `Posix`: trim whitespace, collapse duplicate slashes (`//` → `/`), trim trailing `/` unless the path is `"/"`, strip trailing `/.`. Never convert `/` to `\`.
     - On `Windows`: preserve existing extended-prefix stripping, `C:` → `C:\`, UNC handling.
   - `normalize_cmp_key(raw: &str)` and `is_root_shape(raw: &str)` in `file_ops.rs`:
     - On `Posix`: `/` is root; reject deleting `/` or `/Volumes/<mount>` root mountpoints if attempting recursive deletion; preserve path separator `/`. On macOS default case-insensitive APFS, compare case-insensitively only where needed for descendant safety checks (`is_same_or_descendant_dir`), while keeping original case in all displayed/stored paths.
     - On `Windows`: unchanged.

---

### 5.4 macOS/APFS Scanner (`platform/macos/scanner.rs` & `platform/posix_common.rs`)

#### Fast Path on macOS (`#[cfg(target_os = "macos")]`)
- Uses `libc::getattrlistbulk()` on open directory file descriptors (`open(dir, O_RDONLY | O_DIRECTORY | O_CLOEXEC)`) with a reusable 64–128 KiB stack/thread-local buffer per worker thread inside a `rayon` work-stealing pool.
- Requested attributes per entry:
  - `ATTR_CMN_RETURNED_ATTRS`
  - `ATTR_CMN_NAME`
  - `ATTR_CMN_OBJTYPE` (`VDIR`, `VREG`, `VLNK`, etc.)
  - `ATTR_CMN_FLAGS` (BSD flags: `UF_HIDDEN`, `SF_DATALESS`, `UF_COMPRESSED`, `UF_IMMUTABLE`)
  - `ATTR_CMN_MODTIME`, `ATTR_CMN_CRTIME`, `ATTR_CMN_ACCTIME`
  - `ATTR_CMN_FILEID`, `ATTR_CMN_DEVID` (or parent `fstat` dev)
  - `ATTR_FILE_DATALENGTH` (logical size), `ATTR_FILE_ALLOCSIZE` (physical allocated bytes)
  - `ATTR_FILE_LINKCOUNT` (for hardlink dedup tracking)
- Sets `ScanMode::Apfs` when running on macOS.

#### Critical macOS/APFS Safety & Accuracy Rules
1. **No APFS Firmlink Double-Counting:**
   - On macOS 10.15+, `/` (Signed System Volume) firmlinks `/Users`, `/Applications`, `/Library`, `/private/var`, etc. into `/System/Volumes/Data`.
   - When scanning `/` (or any ancestor of `/System/Volumes`), **explicitly skip**:
     - `/System/Volumes/Data` (prevents counting all user & app data twice!)
     - `/System/Volumes/VM`, `/System/Volumes/Preboot`, `/System/Volumes/Update`, `/System/Volumes/Hardware`, `/System/Volumes/xarts`, `/System/Volumes/iSCPreboot`, `/System/Volumes/Recovery`
     - `/dev`, `/Volumes`, `/net`, `/home`
   - When the user explicitly targets `/Volumes/ExternalSSD`, scan that mountpoint normally (recording its `root_dev` and skipping nested sub-mounts where `entry_dev != root_dev`).
   - When scanning `/`, allow crossing **only** from root SSV device into the paired Data volume device via firmlinks (identified cleanly by skipping `/System/Volumes/*` and `/Volumes` while permitting firmlinked paths under `/`), and still block crossing into unrelated external/network mounts.
2. **Symlinks:** Never follow symlinks (`VLNK` → record entry with `NodeFlags::SYMLINK`, `logical_size = 0`, `allocated_size = 0`, do not recurse).
3. **iCloud Dataless Files (`SF_DATALESS` = `0x40000000`):**
   - Detect via `ATTR_CMN_FLAGS` (no file open required, so iCloud is never triggered!).
   - Mark `NodeFlags::CLOUD_OFFLINE`, set `allocated_size = 0`, preserve `logical_size`.
   - Ensure `duplicates.rs` (`collect_duplicate_candidates`) explicitly skips nodes with `NodeFlags::CLOUD_OFFLINE` so hashing never downloads iCloud files.
4. **Hardlinks:** Track seen `(dev, ino)` in a concurrent/sharded set for regular files with `nlink > 1`; subsequent occurrences get `NodeFlags::HARDLINK_DEDUPED` (which `ScanStore::add_node` already zeroes for `allocated_size`).
5. **Hidden & Flags Mapping:**
   - Leading `.` or `UF_HIDDEN` → `NodeFlags::HIDDEN`.
   - `UF_COMPRESSED` → `NodeFlags::COMPRESSED`.
   - `UF_IMMUTABLE` / `SF_IMMUTABLE` or read-only permissions → `NodeFlags::READONLY`.
   - `allocated_size < logical_size` (and non-empty, non-dataless, non-compressed) → `NodeFlags::SPARSE`.
6. **Access Denied Tracking:** Increment `access_denied_count` whenever `open()` / `read_dir()` fails with `EACCES` or `EPERM` (very useful on macOS to immediately inform users when Full Disk Access is missing!).
7. **Multi-target Combined Scan:** Identical to Windows `win32_walker`: if `opts.targets.len() > 1`, build a `ScanMode::Combined` store with one top-level branch per target.

#### Portable POSIX Walker (`platform/posix_common.rs`, `#[cfg(unix)]`)
- Used on Linux (for full local/CI unit & integration testing of POSIX scanning, exclude globs, progress callbacks, cancellation, combined scans, hardlinks, `access_denied_count`) and as a fallback if `getattrlistbulk` returns `ENOTSUP` on a non-APFS/network filesystem mounted on macOS (e.g., SMB/NFS/exFAT).
- Uses `std::fs::read_dir` + `symlink_metadata` + `MetadataExt::blocks() * 512` inside `rayon`.

---

### 5.5 macOS Drives Enumeration (`platform/macos/drives.rs`)

- Calls `libc::getfsstat` (`MNT_NOWAIT`) to list mounted filesystems.
- **Filtering rules *(Architect's Call)*:**
  - Always include `/` (display label: volume name derived from `statfs`/volume metadata or `"Macintosh HD"` fallback; `fs_type`: e.g. `"APFS"`).
  - Include mounts whose path starts with `/Volumes/` **only when** `MNT_LOCAL` is set and `MNT_RDONLY` is NOT set (excluding mounted `.dmg` installers, SMB/NFS network shares, Time Machine local snapshot mounts `/Volumes/.timemachine/*`, and `/Volumes/Recovery`). Users can still scan network shares or mounted `.dmg` images on demand via Browse Folder.
  - Exclude virtual/system filesystems: `devfs`, `autofs`, `nullfs`, `lifs` pseudo-mounts, and any mount under `/System/Volumes/*` or `/private/var/vm`.
- **Shared APFS container deduplication *(Architect's Call)*:**
  - Add optional `storage_pool_id: Option<String>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) to `DriveInfo`.
  - On macOS, extract the physical/container BSD disk prefix from `f_mntfromname` (e.g. `/dev/disk3s5` → `"disk3"`). On Windows, leave `None` (each drive letter counts independently).
  - In `src/App.tsx`, Overview `storageTotals` deduplicates by `storagePoolId` when present so two APFS volumes sharing the same physical SSD container are never double-counted.
- Capacity reporting:
  - `total_bytes = f_blocks * f_bsize`
  - `free_bytes = f_bavail * f_bsize` (reflects immediately available non-root space).
  - `cluster_size = f_bsize as u32` (fallback 4096).
  - `mft_eligible = false`.

---

### 5.6 macOS File Operations, Owners, Dedup, Settings & Full Disk Access

1. **Delete (`platform/macos/file_ops.rs`):**
   - `DeleteMode::RecycleBin`: use `trash::delete(path)` (on macOS uses `NSFileManager` / Finder backend so files land in `~/.Trash` with proper Put Back metadata and collision renaming).
   - `DeleteMode::Permanent`: remove symlinks directly (`remove_file`), files with `remove_file`, directories with `remove_dir_all` (guarded by `is_root_shape` + protected macOS root check so `/`, `/System`, `/Users` cannot be deleted accidentally).
2. **Reveal in Finder (`open_in_explorer` facade):**
   - `Command::new("open").arg("-R").arg(path).spawn()`.
3. **Open Terminal (`open_terminal_at` & `open_ssh_terminal`):**
   - Local: resolve parent directory if `path` is a file, then `Command::new("open").args(["-a", "Terminal", &dir]).spawn()`.
   - SSH: invoke `osascript` telling `Terminal` to `do script "<shell-escaped ssh command>"` and `activate`.
4. **Show Properties / Get Info (`show_properties_dialog`):**
   - Invoke `osascript` with an AppleScript passed via `-e` and path passed via `argv` (`on run argv ... POSIX file (item 1 of argv) as alias ... open information window`) — passing the path via `argv` avoids any AppleScript string-injection bugs with quotes or backslashes in filenames!
5. **Owners (`platform/posix_common.rs`):**
   - Replace `SidOwnerCache` internals on `#[cfg(unix)]` with `RwLock<HashMap<u32, String>>`: read `std::fs::symlink_metadata(path)` → `meta.uid()` → lookup cached username via `libc::getpwuid_r` (fallback `uid:<id>`, `EACCES`/`EPERM` → `"(Access Denied)"`).
6. **APFS Copy-on-Write Dedup (`platform/macos/dedup.rs`):**
   - Validate master & each duplicate: exist, regular files (not dir/symlink), not same `(st_dev, st_ino)`, not `SF_DATALESS`, same `st_dev`, identical size.
   - **Require APFS on macOS *(Architect's Call)*:** Check filesystem type via `statfs`. If `f_fstypename != "apfs"`, **refuse** with a clear error (`"APFS volume required for Copy-on-Write clone"`) rather than silently downgrading to a hardlink when the UI promises Copy-on-Write safety. (Portable POSIX hardlink dedup remains in `platform/posix_common.rs` for Linux/Unix unit tests.)
   - **Detect already-cloned files *(Architect's Call)*:** Before cloning (and during Duplicate Finder Stage 3 on macOS), compare physical block mapping via `fcntl(fd, F_LOG2PHYS_EXT)` on the file's extents (starting at offset 0 and checking contiguous/matching physical offsets for the file size). If master and duplicate already share physical APFS extents, treat them as already deduplicated (`AlreadyLinked`, `freed_bytes = 0`) and exclude already-cloned pairs from duplicate re-flagging so repeat rescans never report bogus savings or re-clone needlessly.
   - **Atomic CoW replace:** Create unique temp sibling `.cuadisk_clone_<pid>_<seq>`, call `libc::clonefile(master_cstr, temp_cstr, 0)`, then atomically `rename(temp, dup)` (cleanup temp on failure). Because APFS clones share data extents via copy-on-write, disk usage drops immediately AND later edits to one file will NOT corrupt the other.
   - Return the same `HardlinkBatchOutcome` / `BatchOpReport` contract (preserving exact IPC compatibility with `dedup_hardlink`).
7. **Settings Path (`platform/macos/settings.rs`):**
   - Resolve to `$HOME/Library/Application Support/cuadisk/settings.json` (fallback to `$XDG_CONFIG_HOME/cuadisk/settings.json` on Linux).
   - `is_portable_mode()` always returns `false` on macOS.
8. **Full Disk Access (`platform/macos/access.rs`):**
   - Probe: attempt to read directory `/Library/Application Support/com.apple.TCC` (or open `/Library/Application Support/com.apple.TCC/TCC.db` read-only). On macOS, this check requires Full Disk Access and returns `EPERM` without triggering any intrusive TCC popup when FDA is not granted, and succeeds when FDA is granted.
   - `open_disk_access_settings()`: run `open "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"`.

---

### 5.7 macOS System Bloat & Dev Sweeper

#### macOS System Bloat Inspector (`platform/macos/bloat.rs`)
Read-only inspector returning `Vec<BloatItemDto>` (exact same DTO used by Windows Bloat and Linux SSH Bloat, extended with optional `size_label: Option<String>` with `#[serde(default, skip_serializing_if = "Option::is_none")]` *(Architect's Call)*):

| ID | Title | Path / Source | Size Display | Safe Action |
|---|---|---|---|---|
| `xcode_derived_data` | Xcode DerivedData | `~/Library/Developer/Xcode/DerivedData` | Byte size | `OpenPath` |
| `xcode_simulators` | CoreSimulator Devices | `~/Library/Developer/CoreSimulator/Devices` | Byte size | `CopyCommand("xcrun simctl delete unavailable")` |
| `xcode_device_support` | iOS/watchOS DeviceSupport | `~/Library/Developer/Xcode/iOS DeviceSupport` | Byte size | `OpenPath` |
| `timemachine_snapshots` | APFS Local Time Machine Snapshots | `tmutil listlocalsnapshots /` (listed if ≥1 snapshot) | `bytes: 0`, `sizeLabel: "<N> snapshots · APFS purgeable"` (shown as label instead of `"0 B"`, excluded from byte total sum) | `CopyCommand("tmutil thinlocalsnapshots / 10000000000 4")` |
| `docker_raw` | Docker Desktop Virtual Disk (`Docker.raw`) | `~/Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw` | Byte size | `CopyCommand("docker system prune")` |
| `homebrew_cache` | Homebrew Download Cache | `~/Library/Caches/Homebrew` | Byte size | `CopyCommand("brew cleanup --prune=all")` |
| `user_caches` | User Application Caches | `~/Library/Caches` | Byte size | `OpenPath` |
| `user_trash` | User Trash (`~/.Trash`) | `~/.Trash` | Byte size | `OpenPath` |
| `vm_swap` | macOS VM Swap & Sleep Image | `/private/var/vm` (`swapfile*`, `sleepimage`) | Byte size | `LaunchTool("macos-storage-settings")` → `open "x-apple.systempreferences:com.apple.settings.Storage"` |

- Sizes reuse the in-memory `ScanStore` first (when the active local scan already covers those paths) and fall back to fast on-disk lookup otherwise, matching the lock-free snapshot pattern already used in `bloat.rs`.
- `launch_system_tool` / `launch_windows_tool` allowlist expands cleanly per platform:
  - Windows: `cleanmgr.exe`, `ms-settings:storagesense`, `sysdm.cpl`.
  - macOS: `macos-storage-settings` (`x-apple.systempreferences:com.apple.settings.Storage`), `macos-fda-settings` (`x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles`).

#### Dev Sweeper (`sweeper.rs`)
- In-store project artifact detection (`node_modules`, `target`, `.next`, `.venv`, `build`, `dist`, `.gradle`, etc.) is already OS-agnostic once `walk_store_subpath` uses `PathStyle` instead of hardcoding `\`.
- Global caches (`default_global_cache_specs()`) dispatch by platform:
  - Windows: unchanged (`%LOCALAPPDATA%` / `%USERPROFILE%` paths).
  - macOS:
    - `~/Library/Caches/pip` (`pip-cache`)
    - `~/Library/Caches/uv` (`uv-cache`)
    - `~/Library/Caches/Homebrew` (`homebrew-cache`)
    - `~/Library/pnpm/store` (`pnpm-store`)
    - `~/.npm/_cacache` (`npm-cache`)
    - `~/.cargo/registry/cache` (`cargo-cache`)
    - `~/.gradle/caches` (`gradle-caches`)
    - `~/.nuget/packages` (`nuget-packages`)
    - `~/Library/Developer/Xcode/DerivedData` (`xcode-derived-data`)

---

### 5.8 Tauri Shell (`src-tauri`), Native Dialogs, Menu, Packaging & CI

1. **Native File/Folder Dialogs:**
   - Add `tauri-plugin-dialog` to `src-tauri/Cargo.toml` and initialize `.plugin(tauri_plugin_dialog::init())` in `src-tauri/src/lib.rs`.
   - Re-implement `pick_folder`, `pick_save_file`, `pick_open_file` in `src-tauri/src/commands.rs` using `app.dialog().file()...blocking_pick_folder()` / `blocking_save_file()` / `blocking_pick_file()` inside `spawn_blocking`, removing the ~200 lines of hand-rolled Win32 COM dialog code (`CoInitializeEx`, `IFileOpenDialog`, `IFileSaveDialog`).
2. **macOS Top Menu Bar & Window-Close Lifecycle *(User Decision)*:**
   - On `#[cfg(target_os = "macos")]`, attach a minimal native top menu bar via `tauri::menu` containing only standard `cuadisk` (About, Hide, Quit `⌘Q`), `Edit` (Undo, Redo, Cut, Copy, Paste, Select All — required so clipboard shortcuts work properly inside WKWebView inputs), and `Window` (Minimize, Zoom, Close `⌘W`). All app actions (Settings, Open Snapshot, Import CSV, About) remain in the in-window hamburger menu for 1:1 parity with Windows.
   - Clicking the red Close button (or pressing `⌘W`) **exits the process cleanly** (matching Windows behavior and cancelling active scans rather than staying alive headless in the Dock).
3. **Tauri Commands:**
   - Add:
     - `get_platform_capabilities() -> PlatformCapabilities`
     - `check_disk_access() -> DiskAccessStatus`
     - `open_disk_access_settings() -> CoreResult<()>`
     - `get_system_bloat(scan_id: Option<String>) -> CoreResult<Vec<BloatItemDto>>` (keeps `get_windows_bloat` registered as alias for compatibility)
     - `launch_system_tool(tool: String) -> CoreResult<()>` (keeps `launch_windows_tool` registered as alias)
   - Keep `is_elevated`: on macOS returns `check_disk_access().granted`; `relaunch_as_admin` remains Windows-only (never called by macOS UI).
4. **Startup Behavior (`src-tauri/src/lib.rs`):**
   - Skip `always_elevate` relaunch logic when `ElevationModel != UacAdmin`.
   - CLI headless mode (`cli.rs`) works identically on macOS (`/Applications/cuadisk.app/Contents/MacOS/cuadisk --scan /Users/... --export-json out.json`).
5. **Tauri Config Split & Icons:**
   - `src-tauri/tauri.conf.json`: shared config (`productName`, `identifier`, `build`, base window size/minSize, shared PNG icons).
   - `src-tauri/tauri.windows.conf.json`: `decorations: false`, `targets: ["nsis"]`, `icon.ico`, NSIS installer settings.
   - `src-tauri/tauri.macos.conf.json`: `decorations: true`, `titleBarStyle: "Overlay"`, `hiddenTitle: true`, `targets: ["dmg", "app"]`, `icons/icon.icns`, `macOS.minimumSystemVersion: "13.0"`.
   - Generate `src-tauri/icons/icon.icns` from the existing high-res app icon and include it in the repo.
6. **GitHub Actions CI/Release (`.github/workflows/ci.yml` & `.github/workflows/release.yml`) *(User Decision)*:**
   - CI runs `npm run typecheck`, `npm test`, `cargo test --workspace` on `windows-latest`, `macos-latest`, and `ubuntu-latest`.
   - Release builds Windows NSIS/portable `.exe` on `windows-latest` and **two separate macOS `.dmg` artifacts** (`aarch64-apple-darwin` for Apple Silicon and `x86_64-apple-darwin` for Intel Macs) on `macos-latest`, with optional Apple code-signing & notarization activated automatically when `APPLE_CERTIFICATE` / `APPLE_ID` secrets exist.

---

### 5.9 Frontend Refactor (`src/`) & `impeccable` UI/UX Craft

All frontend adjustments follow the installed **`impeccable`** skill (`Operate` mode, `reference/craft-floor.md`, existing `PRODUCT.md` and `DESIGN.md` Obsidian & Porcelain system) to keep visual hierarchy, spacing, typography, and contrast razor-sharp on macOS WKWebView without drifting from `cuadisk`'s identity.

1. **Store & Boot (`src/store/appStore.ts`, `src/App.tsx`):**
   - Add `platform: PlatformCapabilities` and `diskAccess: DiskAccessStatus | null` to `appStore`.
   - Default `platform` in non-Tauri/test environments stays Windows-compatible so all 49 existing Vitest tests pass without breakage; new tests explicitly cover macOS capabilities.
   - On Tauri boot, call `getPlatformCapabilities()` and `checkDiskAccess()` in parallel with `loadSettings()` and `getDrives()`.
2. **Centralized Path Utilities (`src/lib/path.ts`):**
   - `detectPathStyle(path)`, `normalizePathKey(path)`, `joinPath(base, child)`, `parentPath(path)`, `isRootPath(path)`, `basename(path)`.
   - Replace all inline `.replace(/\//g, "\\")` / `C:\` assumptions in `appStore.ts`, `format.ts`, `ChartsTab.tsx`, `App.tsx`, and `safety.ts`.
3. **Safety Classifier (`src/lib/safety.ts`):**
   - Expand POSIX branch for macOS:
     - **Danger (OS protected):** `/`, `/System`, `/usr`, `/bin`, `/sbin`, `/private/etc`, `/private/var/db`, `/private/var/vm`, `/Library/SystemExtensions`, `/Library/Extensions`.
     - **Caution (App/User data):** `/Applications`, `/Library`, `~/Library/Application Support`, `~/Library/Containers`, `~/Documents`, `~/Desktop`, `~/Pictures`.
     - **Safe (Caches/Artifacts):** `~/Library/Caches`, `~/Library/Logs`, `~/Library/Developer/Xcode/DerivedData`, `~/.Trash`, `/tmp`, `/private/tmp`, `node_modules`, `target`, `.venv`, `.next`, `dist`, `build`, `__pycache__`.
4. **Titlebar Chrome (`src/components/Toolbar.tsx`, `src/styles/fluent.css`):**
   - When `platform.titlebarStyle === "macosOverlay"`:
     - Add `.macos-overlay-titlebar` class (`padding-left: 76px`) so native red/yellow/green traffic lights sit cleanly on the left with zero overlap.
     - Hide the custom Windows right-side Minimize / Maximize / Close button group.
     - Keep `data-tauri-drag-region` and double-click zoom intact.
   - When `platform.titlebarStyle === "customWindows"`: unchanged.
5. **Elevation / Full Disk Access UI (`Toolbar.tsx`, `App.tsx`, `SettingsModal.tsx`):**
   - Windows (`uacAdmin`): existing "Enable Admin MFT" / "Admin MFT Active", "Always Elevate" checkbox, "Explorer Context Menu" checkbox, Portable Mode badge.
   - macOS (`fullDiskAccess`):
     - If `!diskAccess.granted`: show subtle amber pill **"Grant Full Disk Access"** on overview & toolbar → opens macOS Privacy Settings via `openDiskAccessSettings()`, plus a "Recheck" action (and tip banner when `accessDeniedCount > 0` during a scan).
     - If `diskAccess.granted`: show green **"Full Disk Access"** ready badge.
     - In `SettingsModal.tsx`: hide Windows-only `Always Elevate`, `Explorer Context Menu`, and Portable Mode sections when their capability flags are `false`.
6. **Keyboard Shortcuts & Labels (`App.tsx`, `i18n.ts`, `ContextMenu.tsx`, `DuplicatesTab.tsx`, `WindowsBloatTab.tsx`):**
   - Accept `(e.metaKey || e.ctrlKey)` for shortcut modifiers (`F`, `,`, `R`, `1–9`, etc.) and render `⌘` vs `Ctrl` based on `platform.shortcutModifier`.
   - Use capability-driven i18n strings for:
     - `Open in Explorer` → `Reveal in Finder` (VI: `Mở trong Finder`)
     - `Move to Recycle Bin` → `Move to Trash` (VI: `Chuyển vào Thùng rác`)
     - `Properties` → `Get Info` (VI: `Thông tin (Get Info)`)
     - `Windows Bloat` → `System Bloat` (VI: `Dọn hệ thống` — displaying macOS Bloat on macOS, Windows Bloat on Windows, Linux Server Bloat on SSH tabs; rendering `item.sizeLabel` when present)
     - `NTFS Hardlink` → `APFS Clone (Copy-on-Write)` on macOS (`DuplicatesTab.tsx`)
     - SSH identity key placeholder: `~/.ssh/id_ed25519` on macOS vs `C:\Users\You\.ssh\id_ed25519` on Windows.
   - Typography (`fluent.css`): ensure `-apple-system, BlinkMacSystemFont, "SF Pro Text"` renders crisply on macOS alongside Segoe UI on Windows (`SF Mono` / `ui-monospace` for tabular numbers).

---

## 6. Verification & Testing Strategy

- **Linux (local & CI):**
  - `cargo test --workspace` covering `platform/path.rs`, `platform/posix_common.rs` (POSIX walker, exclude globs, symlinks, hardlinks, combined scans, `access_denied_count`, `uid` owner resolution, POSIX hardlink dedup), `ScanStore` POSIX/APFS separator handling, macOS bloat DTO formatting, Dev Sweeper POSIX subpath lookup, snapshot round-trips.
  - `npm run typecheck && npm test` covering all 49 existing Windows tests + new Vitest suites for macOS `PlatformCapabilities`, `src/lib/path.ts`, macOS `safety.ts` rules, `Overlay` titlebar rendering, FDA CTA, Settings modal capability gating, and `⌘` keyboard shortcuts.
- **macOS (`macos-latest` GitHub Actions + user's Mac):**
  - `cargo test --workspace` running Darwin-specific tests: `getattrlistbulk` walker on tempdir (verifying `allocated_size`, hidden/symlink/hardlink flags, firmlink exclusion helper), `list_drives()` returning `/` with `total_bytes > 0`, `clonefile()` CoW dedup verifying copy-on-write independence (editing one file after dedup does NOT mutate the other!), `trash` delete, `settings.rs` path under `~/Library/Application Support/cuadisk/`.
  - `tauri build --config src-tauri/tauri.macos.conf.json` producing `.app` and `.dmg`.
- **Windows (`windows-latest` GitHub Actions):**
  - Full `cargo test --workspace`, `npm test`, and `tauri build --config src-tauri/tauri.windows.conf.json` confirming zero regressions.

---

## 7. Left to the Builder

- Exact compatible crate versions for `libc`, `trash`, and `tauri-plugin-dialog` with Tauri `2.13` and MSRV `1.92`.
- Exact `getattrlistbulk` buffer size (64–128 KiB) and progress callback throttling interval (matching the existing ~50–100 ms cadence).
- Fine-tuning left traffic-light inset (`72–80px`) and macOS WebKit scrollbar/font polish once visually inspected on macOS.
- Generating `src-tauri/icons/icon.icns` (via script or `iconutil` on macOS) from existing high-resolution icon assets.
- Exact AppleScript error message formatting if Automation permission for Finder/Terminal is denied by the user.
