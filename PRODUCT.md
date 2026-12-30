# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop (Windows 10/11 & macOS 13+, Tauri v2 + React 19)

## Users

Windows 10/11 and macOS 13+ (Apple Silicon & Intel) developers and power users who actively manage local SSD/HDD capacity, hunt down bloated folders and duplicate files, and regularly clear stale build artifacts (`node_modules`, `target/`, `.next`, `.venv`, `.gradle`, Xcode DerivedData, Homebrew/global caches). They already know TreeSize Pro, WizTree, and DaisyDisk workflows inside out and expect zero friction and native OS ergonomics.

## Product Purpose

`cuadisk` is a free, native cross-platform Windows 10/11 and macOS desktop disk analyzer and developer build cleaner replacing expensive TreeSize Pro / DaisyDisk licenses while matching 100% of their local desktop analytical depth. Success means opening instantly into an informative storage overview (all local drives/APFS volumes' health and capacity, 1-click scan, direct shortcuts to Dev Sweeper and System Bloat) and transitioning smoothly into a razor-sharp, 60fps two-pane analysis workspace that handles multi-million-file volumes without lag or visual clutter.

## Positioning

Combines native-speed scanning engines (**direct NTFS MFT Reader** + multi-threaded Win32 walker on Windows; **APFS-aware `getattrlistbulk` parallel walker** with firmlink deduplication and iCloud `SF_DATALESS` safety on macOS) and 100% TreeSize Pro analytical depth (10 views, Live Tree Filter, 3-stage BLAKE3 duplicates with **atomic NTFS hardlink** on Windows and **APFS `clonefile()` Copy-on-Write clone** on macOS, bulk Move/Copy/Zip, cross-platform `.cdsnap` snapshot diffs, CSV/JSON/HTML export, agentless Linux SSH scanning) with developer-native build artifact intelligence (project-marker verified Dev Sweeper + read-only Windows/macOS/Linux System Bloat inspectors) — packaged as an NSIS installer or portable ~8 MB `.exe` on Windows and native Apple Silicon + Intel `.dmg` bundles on macOS with zero background services.

## Operating Context

- Desktop Windows 10/11 (Tauri v2 + WebView2, custom frameless Fluent chrome) and macOS 13+ (Tauri v2 + WKWebView, native `Overlay` titlebar with traffic lights and minimal native menu bar), minimum window `1000×640`, typical `1280×800` to `2560×1440` displays.
- Launched directly via `cuadisk.exe` / `cuadisk.app`, Windows Explorer right-click `"Scan with cuadisk"`, or CLI (`cuadisk D:\Projects` on Windows, `/Applications/cuadisk.app/Contents/MacOS/cuadisk ~/Projects` on macOS).
- Used for focused, high-frequency operational tasks: diagnosing sudden SSD exhaustion, comparing `.cdsnap` growth snapshots, batch-cleaning old project builds, deduplicating media/archives safely with Copy-on-Write / hardlinks, and exporting reports.

## Capabilities and Constraints

- **All 10 workspace views preserved across Windows & macOS:** `Details`, `File View` (flat file view), `Charts` (Sunburst + Canvas Treemap), `Extensions`, `Age of Files` (Modified/Created/Accessed), `Users` (on-demand Windows SID or POSIX UID owner), `Search`, `Duplicates` (3-stage BLAKE3 + NTFS Hardlink on Windows / APFS `clonefile()` CoW Clone on macOS), `Dev Sweeper`, `System Bloat` (Windows Bloat / macOS System Bloat / Linux SSH Bloat).
- **Capability-driven OS adaptation (`PlatformCapabilities`):**
  - Windows: Drive/Folder selector + multi-drive Combined Scan, 1-click Admin MFT relaunch (UAC), Portable mode (`cuadisk.portable`), Explorer `HKCU` context menu, Recycle Bin, Explorer, Properties, `Ctrl` shortcuts.
  - macOS: APFS volume discovery (`/` + local `/Volumes/*`, shared APFS container pool deduplication), Full Disk Access probe & 1-click System Settings deep link (never `sudo`), Finder (`Reveal in Finder`), native macOS Trash (with Put Back), Terminal, Get Info, `Overlay` titlebar, `⌘` shortcuts, `~/Library/Application Support/cuadisk/settings.json`.
  - Shared: Scan/Stop/Rescan, Logical vs Allocated toggle, Unit selector (`Auto/GB/MB/KB`), Live Tree Filter, Multi-tab scans, Cleanup Collector, Export/Import CSV, Snapshot Save/Compare (`+Δ/-Δ`), Excludes, Dark/Light theme, VI/EN toggle.
- **Performance constraint:** Frontend never holds full multi-million-node trees; all tables/trees stay virtualized and paginated from Rust RAM.
- **Safety constraints:** Recycle Bin / Trash default (`Del`), explicit Permanent Delete confirmation (`Shift+Del`), all-copy duplicate warning, read-only System Bloat inspector, zero cloud materialization for OneDrive placeholders and iCloud `SF_DATALESS` files, APFS firmlink double-count prevention.
- **Language:** Vietnamese default UI keeping familiar TreeSize/WizTree/macOS technical terms (`File View`, `Extensions`, `Treemap`, `Dev Sweeper`, `Allocated`, `Finder`, `Trash`, `APFS Clone`), with instant VI/EN switching.
- **Packaging:** Self-contained `dist/` embedded in Rust/Tauri binaries (zero external runtime/CDN dependencies). Windows ships via `tauri.windows.conf.json` (NSIS installer + portable `cuadisk.exe`); macOS ships via `tauri.macos.conf.json` (separate `aarch64-apple-darwin` and `x86_64-apple-darwin` `.dmg` / `.app` bundles with `icon.icns` and optional Apple code signing & notarization).

## Brand Commitments

- Name: `cuadisk` (`https://core47.xyz/tools/cuadisk`).
- Tone: Direct, precise, trustworthy desktop utility in Vietnamese & English — zero marketing fluff, zero fake metrics, zero gamification.

## Evidence on Hand

- Cross-platform Rust + Tauri v2 + React 19 monorepo (`crates/cuadisk-core`, `src-tauri`, `src/`) with `platform/windows/`, `platform/macos/`, and `platform/posix_common.rs` modules behind unified OS-agnostic APIs.
- Automated multi-OS GitHub Actions CI (`ubuntu-latest`, `windows-latest`, `macos-latest`) and dual-platform Release workflow (Windows NSIS + macOS Apple Silicon & Intel `.dmg`).

## Product Principles

1. **Instant clarity at launch:** The first screen immediately shows total storage health across all local drives/APFS pools plus 1-click entry into scanning, Dev Sweeper, and System Bloat — never an empty void.
2. **Earned familiarity & precision:** Category-fluent TreeSize/WizTree/DaisyDisk users find every core tool in milliseconds; numbers align tabularly and data bars carry instant proportion.
3. **Native platform respect:** Windows feels natively Fluent and portable; macOS feels natively macOS (`Overlay` titlebar, Finder/Trash/APFS CoW/Full Disk Access) — never Win32 concepts awkwardly forced onto macOS.
4. **Safety visible in state:** Destructive actions, elevation / Full Disk Access status, active filters, snapshot read-only tabs, and background operations communicate state unmistakably.

## Accessibility & Inclusion

- High-contrast Dark and Light modes (>=4.5:1 text contrast, crisp tabular numerals, full Vietnamese diacritic legibility).
- Full keyboard navigation (`Up/Down/Left/Right`, `Enter`, `Backspace`, `Del`, `Shift+Del`, `F5`, `Ctrl+F`/`⌘F`, `Ctrl+,`/`⌘,`) and proper `aria-*` semantics across dialogs, menus, and grids.
