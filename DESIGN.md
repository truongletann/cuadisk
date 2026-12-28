---
name: cuadisk
description: Modern Fluent Obsidian & Porcelain desktop storage analyzer combining TreeSize Pro depth, DaisyDisk Sunburst & Staging Collector, and SpaceFree Smart Safety Insights.
colors:
  ground-obsidian: "#0b0f17"
  surface-obsidian: "#0f1420"
  surface-alt-obsidian: "#141b2a"
  elevated-obsidian: "#1a2335"
  ground-porcelain: "#f1f4f9"
  surface-porcelain: "#ffffff"
  surface-alt-porcelain: "#f7f9fc"
  ink-primary-dark: "#edf2f9"
  ink-secondary-dark: "#a9b6c9"
  ink-muted-dark: "#8394ad"
  ink-primary-light: "#0f172a"
  ink-secondary-light: "#334155"
  ink-muted-light: "#516178"
  azure-accent: "#38bdf8"
  azure-accent-ink: "#04131f"
  azure-accent-light: "#2563eb"
  safety-emerald: "#10b981"
  safety-amber: "#f59e0b"
  safety-crimson: "#f43f5e"
typography:
  display:
    fontFamily: "Segoe UI Variable Display, Segoe UI Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "22px"
    fontWeight: 700
    lineHeight: 1.25
    letterSpacing: "-0.025em"
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI Variable, Segoe UI, system-ui, -apple-system, sans-serif"
    fontSize: "12.5px"
    fontWeight: 400
    lineHeight: 1.4
    letterSpacing: "0em"
  label:
    fontFamily: "Segoe UI Variable Text, Segoe UI Variable, Segoe UI, system-ui, sans-serif"
    fontSize: "10.5px"
    fontWeight: 700
    lineHeight: 1.3
    letterSpacing: "0.06em"
  mono:
    fontFamily: "Cascadia Mono, Consolas, ui-monospace, monospace"
    fontSize: "12px"
    fontWeight: 600
    lineHeight: 1.35
    fontFeature: "\"tnum\" 1"
rounded:
  sm: "5px"
  md: "8px"
  lg: "12px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "20px"
  xl: "28px"
components:
  button-primary:
    backgroundColor: "{colors.azure-accent}"
    textColor: "{colors.azure-accent-ink}"
    rounded: "{rounded.sm}"
    height: "28px"
    padding: "0 11px"
  button-primary-hover:
    backgroundColor: "#56cbfa"
    textColor: "{colors.azure-accent-ink}"
  button-secondary:
    backgroundColor: "{colors.surface-alt-obsidian}"
    textColor: "{colors.ink-primary-dark}"
    rounded: "{rounded.sm}"
    height: "28px"
    padding: "0 10px"
  button-danger:
    backgroundColor: "{colors.safety-crimson}"
    textColor: "{colors.surface-porcelain}"
    rounded: "{rounded.sm}"
    height: "24px"
    padding: "0 9px"
  collector-dock:
    backgroundColor: "{colors.surface-alt-obsidian}"
    textColor: "{colors.ink-primary-dark}"
    height: "36px"
    padding: "0 12px"
  workbench-row:
    backgroundColor: "{colors.surface-obsidian}"
    textColor: "{colors.ink-primary-dark}"
    padding: "13px 16px"
---

# Design System: cuadisk

## Overview

**Creative North Star: "The Precision Storage Instrument"**

`cuadisk` is a Windows 10/11 desktop disk analyzer and developer build cleaner designed in Operate mode: high-density information hierarchy, crisp 60fps virtualized tables, and immediate visual clarity without the visual clutter of 2010-era Office Ribbons or flat lifeless grey voids. Every surface layers quietly over a deep Obsidian Dark ground (`#0b0f17`) or clean Porcelain Light ground (`#f1f4f9`), separated by razor-thin `1px` slate hairlines rather than muddy drop shadows.

Users stay grounded in TreeSize Pro's two-pane directory tree with inline proportional `%` bars while gaining DaisyDisk's interactive two-ring concentric Sunburst chart and collapsible bottom Cleanup Collector dock, paired with SpaceFree's three-tier Smart Safety Insights (`Safe`, `Caution`, `System`). Zero external CDNs or web-font fetches are used so `cuadisk.exe` runs 100% offline as a single portable Windows executable.

**Key Characteristics:**
- Uncluttered single-row 46px command bar replacing multi-tier Ribbon chrome.
- Full-canvas Launch Storage Overview with local drive rail, live capacity bars, Fluent command list, and keyboard shortcut reference.
- Virtualized 27px high-density grid rows with tabular monospace byte readouts (`Cascadia Mono`).
- Three-tier semantic safety dots (`#10b981` emerald, `#f59e0b` amber, `#f43f5e` crimson) across Tree, Details, File View, Sunburst legend, and Staging Collector.

## Colors

A restrained obsidian-and-porcelain neutral architecture anchored by a single luminous azure accent, reserving emerald, amber, and crimson strictly for safety classification and destructive boundaries.

### Primary
- **Azure Accent** (`#38bdf8` dark / `#2563eb` light): Active tab indicators, selected rows, focus rings, proportional directory `%` bars, and primary scan CTAs (`#0ea5e9` solid fill on dark).

### Neutral
- **Obsidian Ground** (`#0b0f17` dark / `#f1f4f9` light): Outer application shell and Mica backdrop.
- **Layered Surface** (`#0f1420` dark / `#ffffff` light): Primary panes, tree grid, analytical tabs, and overview panels.
- **Surface Alt** (`#141b2a` dark / `#f7f9fc` light): Command bar metric strip, collector dock bar, and hover states.
- **Primary Ink** (`#edf2f9` dark / `#0f172a` light): Directory names, primary headings, and numeric totals.
- **Secondary Ink** (`#a9b6c9` dark / `#334155` light): Descriptions, metadata columns, and inactive tab labels.
- **Muted Ink** (`#8394ad` dark / `#516178` light): Uppercase micro-labels, paths, and empty hints (WCAG AA >=5.4:1 contrast across surfaces).

### Semantic Safety & Status
- **Safety Emerald** (`#10b981` dark / `#059669` light): Safe-to-clean caches, temp folders, dev artifacts, and active NTFS MFT elevation.
- **Safety Amber** (`#f59e0b` dark / `#d97706` light): Caution review items (archives, installers, downloads, generic build folders) and high-capacity warnings (>=75%).
- **Safety Crimson** (`#f43f5e` dark / `#e11d48` light): Protected Windows system paths, critical capacity (>=90%), and permanent delete actions.

### Named Rules
**The Semantic Discipline Rule.** Emerald, amber, and crimson never appear as decorative flourishes; every instance communicates either a Smart Safety tier, drive capacity threshold, or irreversible deletion warning.

## Typography

**Display & UI Fonts:** `Segoe UI Variable Display` and `Segoe UI Variable Text` (falling back to `Segoe UI, system-ui, sans-serif`), paired with `Cascadia Mono` (falling back to `Consolas, ui-monospace, monospace`) strictly for byte sizes, percentages, file counts, file paths, and `<kbd>` shortcut chips. All system-native for zero-network portability.

### Hierarchy
- **Display** (`700`, `22px`, line-height `1.25`, tracking `-0.025em`): Launch Overview title (`cuadisk`).
- **Metric Value** (`700`, `19px`, `Cascadia Mono`, `tabular-nums`, tracking `-0.02em`): Storage capacity totals and engine readout.
- **Body / Grid Cell** (`400`–`600`, `12.5px`, line-height `1.4`): Directory tree rows, analytical tables, and descriptions.
- **Section Label** (`700`, `10.5px`, uppercase, tracking `0.06em`): Drive rail heading, metric captions, and workbench section headers.

## Layout

Desktop-first full-viewport shell (`100vw × 100vh`, `overflow: hidden`) designed for `1100px` minimum width up to ultrawide monitors:
- **Top Chrome:** 46px command bar (`fluent-toolbar`) + 32px multi-scan tab strip (`fluent-tab-bar` when tabs are open).
- **Launch Storage Overview:** 2-column split — 310px left local drive rail (`overview-rail`) + fluid right overview deck (`overview-deck`) with 28px horizontal padding and 20px vertical section rhythm.
- **Active Scan Workspace:** Flexible two-pane resizable split (`fluent-split`) with collapsible right panel (expanding the directory tree full width on narrow viewports or side-by-side project comparisons), 5px interactive splitter (`fluent-splitter`), switchable row density (`Compact 27px` / `Comfortable 34px`), two-way table↔chart hover highlight sync, and 10 right-hand analytical tabs grouped cleanly into Core Views (Details, File View, Charts) and Specialized Tools.
- **Bottom Chrome:** Collapsible 36px Staging Collector bar (`fluent-collector`) expanding up to a 240px Review Drawer with ancestor-deduplicated reclaimable totals, per-item deletion consequences, OneDrive cloud-only protection, and `Esc` dismissal, anchored above the 26px Status Bar (`fluent-statusbar`) showing Auto-Baseline comparison timestamps and access-denied folder counts.

## Elevation & Depth

Tonal surface stepping (`#0b0f17` → `#0f1420` → `#141b2a` → `#1a2335`) with crisp `1px` hairline borders (`rgba(148, 163, 184, 0.12)` dark / `rgba(15, 23, 42, 0.1)` light) replaces heavy drop shadows inside the workspace. Shadows are reserved exclusively for floating overlays.

**Shadow Vocabulary:**
- **Floating Popover (`--shadow-popover`):** `0 16px 40px rgba(0, 0, 0, 0.56), 0 2px 8px rgba(0, 0, 0, 0.38)` (dark) / `0 12px 32px rgba(15, 23, 42, 0.14), 0 2px 6px rgba(15, 23, 42, 0.08)` (light) — used on target selector popovers, context menus, and confirmation modals.
- **Top Surface Highlight (`--surface-highlight`):** `inset 0 1px 0 rgba(255, 255, 255, 0.045)` (dark) — crisp specular top edge on primary storage bar panels.

**The Single-Boundary Rule.** Workspace panes declare separation once with a `1px` hairline border and stepped surface tone — never stacking wide shadows under bordered grids.

## Shapes

Restrained Fluent geometry calibrated to control size:
- **Small Controls (`--radius-sm: 5px`):** Buttons, segmented toggles, filter inputs, badges, and collector rows.
- **Panels & Containers (`--radius-md: 8px`):** Overview workbench list, storage bar panel, info panels, and tool icon wells.
- **Floating Dialogs (`--radius-lg: 12px`):** Settings modal, bulk operation modal, and destructive confirmation dialogs.
- **Status & Safety Dots (`999px`):** 7px circular status and three-tier safety indicators.

## Components

### Command Bar (`fluent-toolbar`)
Single-row 46px Fluent bar housing the `cuadisk` brand chip, multi-drive target dropdown, `Scan` / `Stop` / `Rescan` controls, Admin MFT badge, `Size | Allocated` segmented switch, unit selector, live tree filter input + advanced filter popover, and right-aligned Export / Snapshot / Settings / Locale / Theme tools.

### Drive Rail & Workbench List (`overview-rail`, `overview-workbench-list`)
Left rail lists local volumes with `NTFS`/`MFT` badges and capacity bars (azure `<75%`, amber `>=75%`, crimson `>=90%`). Right deck pairs a 4-column tabular metric strip with a single-surface Fluent command list (`Dev Sweeper`, `Windows Bloat`, `Duplicates`), workflow summary, and `<kbd>` shortcut strip.

### Concentric Sunburst Chart (`ChartsTab`)
Two-ring interactive SVG radial layout (depth-1 inner ring `r=64..114`, depth-2 outer ring `r=118..154`, interactive center hub `r=60` showing active label/bytes/percent and click-to-ascend) paired with a synchronized legend featuring Smart Safety dots, drag-to-collector support, and 1-click stage buttons.

### Staging Collector Dock (`StagingCollector`)
DaisyDisk-inspired persistent bottom tray accepting HTML5 drag-and-drop (`application/x-cuadisk-staged`) and 1-click additions from ContextMenu and Charts legend. Deduplicates normalized Windows paths, refuses bare drive roots (`C:\`), displays live reclaimable total in tabular mono, executes batch Recycle Bin cleanup, and isolates Permanent Delete behind `ConfirmDeleteModal`.

### Smart Safety Dots (`safety-dot`)
Compact 7px semantic dots (`data-tier="safe|caution|system"`) with localized hover reasons (`assessPathSafety`) placed consistently beside folder/file names in `FolderTree`, `DetailsTab`, `FileViewTab`, `ChartsTab` legend, and `StagingCollector`.

## Do's and Don'ts

### Do:
- **Do** use `Cascadia Mono` with `font-variant-numeric: tabular-nums` (`.num`) for every byte size, percentage, count, and timestamp so columns align vertically during 60fps virtual scrolling.
- **Do** keep both Dark (`[data-theme="dark"]`) and Light (`[data-theme="light"]`) semantic tokens synchronized and verify >=4.5:1 text contrast on every surface.
- **Do** guard every permanent deletion flow (including Staging Collector batch permanent delete) behind `ConfirmDeleteModal` and block bare drive roots.
- **Do** use Lucide vector icons consistently rather than raw Unicode arrows or emoji glyphs.

### Don't:
- **Don't** introduce external font CDNs or network assets that break offline execution of portable `cuadisk.exe`.
- **Don't** reintroduce multi-row Office Ribbon chrome or equal-width marketing card grids into the Operate workspace.
- **Don't** use emerald, amber, or crimson outside Smart Safety tiers, drive capacity thresholds, and destructive actions.
- **Don't** render heavy drop shadows on inline panes or nested bordered cards inside grids.
