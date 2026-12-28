---
version: 1
slug: "src-app-tsx"
primary_target: "src/App.tsx"
related_targets: ["src/styles/fluent.css","src/components/Toolbar.tsx","src/components/FolderTree.tsx","src/components/StagingCollector.tsx","src/components/tabs/ChartsTab.tsx"]
---

# Surface Brief: cuadisk Desktop Shell & Workspace (`src/App.tsx`)

- **Scope:** Full desktop application UI (`src/App.tsx`, `src/styles/fluent.css`, `src/components/Toolbar.tsx`, `src/components/ScanTabs.tsx`, `src/components/FolderTree.tsx`, `src/components/RightWorkspace.tsx`, `src/components/StatusBar.tsx`, `src/components/StagingCollector.tsx`, `src/components/tabs/ChartsTab.tsx`, `src/components/tabs/*`).
- **Mode:** Operate
- **Audience & Job:** Windows 10/11 developers and power users auditing drive capacity, hunting large/duplicate files, and safely sweeping stale dev build artifacts.
- **Constraints:** Preserve all 10 tabs, all IPC contracts, all 49 existing Vitest tests (plus new tests), single-file portable `cuadisk.exe` with zero external CDN dependencies (self-hosted/system Fluent typography), Dark & Light modes, VI default + EN toggle, 60fps virtualized tables/trees.

## Direction contract

- **THESIS:** Replace the dull grey 2010 Ribbon/empty-void shell with a precision Windows 11 Modern Fluent desktop instrument that keeps TreeSize Pro's beloved 2-pane directory tree + proportional `%` bars while fusing DaisyDisk's interactive concentric Sunburst chart & bottom Staging Collector queue and SpaceFree's 3-tier Smart Safety Insights (`Safe` / `Review` / `System`).
- **OWN-WORLD:** Deep midnight-slate obsidian ground (`#0b0e14` dark / `#f4f6f9` light) with crisp layered Mica-tinted surfaces (`#111620`, `#171d2a`, `#1d2536`), razor-thin `1px` luminous-slate hairline seams, a restrained azure-cyan primary accent (`#38bdf8` / `#2563eb`), disciplined emerald/amber/crimson semantic state indicators (for Smart Safety Insights, MFT status, and destructive isolation), and crisp tabular numerals (`Cascadia Mono` / `Segoe UI Variable`).
- **STORY:** On launch, users immediately see total storage health across all local drives with segmented visual capacity bars, 1-click NTFS MFT scan buttons, and direct quick-entry cards for Dev Sweeper, Windows Bloat, and Snapshot/CSV import — zero dead void. Inside a scan, users navigate the TreeSize folder tree with inline `%` bars and instant 3-tier safety dots, switch seamlessly across Sunburst / Treemap / Pie / Bar charts and all 10 analytical tabs, queue junk items from any view into the bottom Staging Collector tray, watch reclaimable GB accumulate live, and clean everything in one safe pass.
- **FIRST VIEWPORT:** Uncluttered 2-tier top chrome (slim title/tab strip + focused command bar with Drive selector, primary `Quét` CTA, central smart Filter/Search input, and cleanly grouped View/Tools controls instead of a crowded Ribbon), opening into an immediate full-canvas Storage Overview (left drive rail with rich capacity bars + right overview deck with total capacity summary, 1-click drive/folder scan tiles, and Dev Sweeper / Windows Bloat / Duplicates entry points), transitioning seamlessly into the 2-pane TreeSize workspace + persistent collapsible bottom Staging Collector bar + crisp status bar.
- **FORM:** Pinned user direction — `seed: none (pinned)` ("Thiết kế theo phong cách Modern Fluent UI (Windows 11) hoặc macOS Native: Loại bỏ thanh Ribbon cồng kềnh... Kết hợp 2 chế độ xem song song: Cây thư mục có thanh tiến trình giống TreeSize + chuyển đổi linh hoạt giữa biểu đồ Sunburst như DaisyDisk và Treemap như SpaceSniffer + Tính năng Giỏ dọn dẹp (Staging / Collector) giống DaisyDisk + Nhãn cảnh báo/gợi ý thông minh 3 mức giống SpaceFree").
- **FINISH:** "unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance"
