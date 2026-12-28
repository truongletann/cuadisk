# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Windows 10/11 developers and power users who actively manage local SSD/HDD capacity, hunt down bloated folders and duplicate files, and regularly clear stale build artifacts (`node_modules`, `target/`, `.next`, `.venv`, `.gradle`, global caches). They already know TreeSize Pro and WizTree workflows inside out and expect zero friction.

## Product Purpose

`cuadisk` is a free, single-file portable Windows 10/11 desktop disk analyzer and developer build cleaner replacing expensive TreeSize Pro licenses while matching 100% of TreeSize Pro + WizTree local desktop features. Success means opening instantly into an informative storage overview (all drives' health/capacity, 1-click scan, direct shortcuts to Dev Sweeper and Windows Bloat) and transitioning smoothly into a razor-sharp, 60fps two-pane analysis workspace that handles multi-million-file volumes without lag or visual clutter.

## Positioning

Combines WizTree-class direct NTFS MFT scanning speed and 100% TreeSize Pro analytical depth (10 views, Live Tree Filter, 3-stage BLAKE3 duplicates with atomic NTFS hardlink deduplication, bulk Move/Copy/Zip, `.cdsnap` snapshot diffs, CSV/JSON/HTML export) with developer-native build artifact intelligence (project-marker verified Dev Sweeper with real source-activity staleness + read-only Windows Bloat inspector) inside one portable ~8 MB `.exe` with zero background services.

## Operating Context

- Desktop Windows 10/11 application (Tauri v2 + WebView2, minimum window `1100×680`, typical `1280×800` to `2560×1440` monitors).
- Launched directly as `cuadisk.exe`, via Windows Explorer right-click `"Scan with cuadisk"`, or via CLI (`cuadisk.exe D:\Projects`).
- Used for focused, high-frequency operational tasks: diagnosing sudden SSD exhaustion, comparing `.cdsnap` growth snapshots, batch-cleaning old project builds, deduplicating media/archives, and exporting reports.

## Capabilities and Constraints

- **All 10 workspace views preserved:** `Details`, `File View` (WizTree flat view), `Charts` (Canvas Treemap + Pie + Bar), `Extensions`, `Age of Files` (Modified/Created/Accessed), `Users` (on-demand Windows owner), `Search`, `Duplicates` (3-stage BLAKE3 + NTFS Hardlink), `Dev Sweeper`, `Windows Bloat`.
- **Core controls preserved:** Drive/Folder selector + multi-drive Combined Scan, Scan/Stop/Rescan, 1-click Admin MFT relaunch, Logical vs Allocated toggle, Unit selector (`Auto/GB/MB/KB`), Live Tree Filter, Multi-tab scans, Export/Import CSV, Snapshot Save/Compare (`+Δ/-Δ`), Settings (Portable mode, Explorer `HKCU` menu, Excludes, Dark/Light theme, VI/EN toggle).
- **Performance constraint:** Frontend never holds full multi-million-node trees; all tables/trees stay virtualized and paginated from Rust RAM.
- **Safety constraints:** Recycle Bin default (`Del`), explicit Permanent Delete confirmation (`Shift+Del`), all-copy duplicate warning, read-only Windows Bloat inspector.
- **Language:** Vietnamese default UI keeping familiar TreeSize/WizTree technical terms (`File View`, `Top Files`, `Extensions`, `Treemap`, `Dev Sweeper`, `Allocated`), with instant VI/EN switching.
- **Single-file packaging:** Embedded `dist/` inside standalone portable `cuadisk.exe` (~8 MB, zero external runtime/CDN dependencies — any custom fonts must be self-hosted/bundled locally).

## Brand Commitments

- Name: `cuadisk` (`https://core47.xyz/tools/cuadisk`).
- Tone: Direct, precise, trustworthy desktop utility in Vietnamese & English — zero marketing fluff, zero fake metrics, zero gamification.

## Evidence on Hand

- Full working Rust + Tauri v2 + React 19 backend & frontend codebase in `D:\Workspace\Personal\cuadisk` (153 Rust tests + 49 Vitest tests passing, `target/release/cuadisk.exe` verified).
- Incumbent UI screenshot showing the rejected look (washed-out flat grey void on launch, cramped unprioritized toolbar, low visual hierarchy).

## Product Principles

1. **Instant clarity at launch:** The first screen immediately shows total storage health across all local drives plus 1-click entry into scanning, Dev Sweeper, and Windows Bloat — never an empty void.
2. **Earned familiarity & precision:** Category-fluent TreeSize/WizTree users find every core tool in milliseconds; numbers align tabularly and data bars carry instant proportion.
3. **Clear action hierarchy:** Primary scan controls, view navigation, and secondary utilities (Export, Snapshot, Settings, Theme/Language) are visually grouped by frequency and importance.
4. **Safety visible in state:** Destructive actions, elevation status, active filters, snapshot read-only tabs, and background operations communicate state unmistakably.

## Accessibility & Inclusion

- High-contrast Dark and Light modes (>=4.5:1 text contrast, crisp tabular numerals, full Vietnamese diacritic legibility).
- Full keyboard navigation (`Up/Down/Left/Right`, `Enter`, `Backspace`, `Del`, `Shift+Del`, `F5`, `Ctrl+F`, `Ctrl+,`) and proper `aria-*` semantics across dialogs, menus, and grids.
