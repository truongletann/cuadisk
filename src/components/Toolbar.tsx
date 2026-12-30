import { useEffect, useId, useRef, useState, type RefObject } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import appIconUrl from "../assets/app-icon.png";
import {
  Camera,
  ChevronDown,
  ClipboardCopy,
  Download,
  FileCode,
  FileJson,
  FileSpreadsheet,
  FileText,
  Filter,
  FolderOpen,
  GitCompare,
  HardDrive,
  Info,
  Keyboard,
  Layers,
  LogOut,
  Menu,
  Moon,
  Play,
  RefreshCw,
  RotateCw,
  Save,
  Server,
  Settings,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Sun,
  Upload,
  X,
} from "lucide-react";
import {
  buildToolbarFilterSpec,
  isFilterSpecEmpty,
  type NodeKindFilter,
  type SizeUnitOption,
} from "../lib/filter";
import { buildTabLabel, formatBytes, formatDate } from "../lib/format";
import { t } from "../lib/i18n";
import {
  checkDiskAccess,
  compareSnapshot,
  exportReport,
  importCsvScan,
  isTauriRuntime,
  openDiskAccessSettings,
  openSnapshotTab,
  pickOpenFile,
  pickSaveFile,
  saveSettings,
  saveSnapshot,
} from "../lib/ipc";
import { getActiveTab, useAppStore } from "../store/appStore";
import type { ExportFormat, FilterSpec, FolderDeltaDto, UnitMode } from "../types/api";
import { formatDeltaBytes, formatDeltaCount } from "./gridHelpers";

export interface ToolbarProps {
  onScan: (targets?: string[]) => void;
  onStop: (scanId: string) => void;
  onRescan: (scanId: string) => void;
  onPickFolder: () => void;
  onRelaunchAdmin: () => void;
  onOpenDiskAccessSettings?: () => void;
  onRecheckDiskAccess?: () => void;
  onApplyFilter?: (scanId: string, filterSpec: FilterSpec) => void;
  onClearFilter?: (scanId: string) => void;
  onExportClick?: () => void;
  onSnapshotClick?: () => void;
  onSshClick?: () => void;
  onSettingsClick?: () => void;
  onAboutClick?: (tab?: "about" | "shortcuts" | "updates") => void;
  onOpenSnapshot?: () => void;
  onImportCsv?: () => void;
  dropdownOpenSignal?: number;
  filterInputRef?: RefObject<HTMLInputElement | null>;
}

function capacityLevel(percentUsed: number): "ok" | "warn" | "danger" {
  if (percentUsed >= 90) return "danger";
  if (percentUsed >= 75) return "warn";
  return "ok";
}

export function Toolbar({
  onScan,
  onStop,
  onRescan,
  onPickFolder,
  onRelaunchAdmin,
  onOpenDiskAccessSettings,
  onRecheckDiskAccess,
  onApplyFilter,
  onClearFilter,
  onExportClick,
  onSnapshotClick,
  onSshClick,
  onSettingsClick,
  onAboutClick,
  onOpenSnapshot,
  onImportCsv,
  dropdownOpenSignal = 0,
  filterInputRef,
}: ToolbarProps) {
  const drives = useAppStore((s) => s.drives);
  const selectedTargets = useAppStore((s) => s.selectedTargets);
  const toggleTarget = useAppStore((s) => s.toggleTarget);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const setSizeMode = useAppStore((s) => s.setSizeMode);
  const unit = useAppStore((s) => s.unit);
  const setUnit = useAppStore((s) => s.setUnit);
  const theme = useAppStore((s) => s.theme);
  const toggleTheme = useAppStore((s) => s.toggleTheme);
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const diskAccess = useAppStore((s) => s.diskAccess);
  const isElevated = useAppStore((s) => s.isElevated);
  const filterBarText = useAppStore((s) => s.filterBarText);
  const setFilterBarText = useAppStore((s) => s.setFilterBarText);
  const settingsSnapshotDefault = useAppStore((s) => s.settings.snapshotIncludeAllFiles);
  const activeTab = useAppStore(getActiveTab);

  const isMacOverlay = platform.titlebarStyle === "macosOverlay";
  const isCustomWindows = platform.titlebarStyle === "customWindows";
  const isMacShortcuts = platform.shortcutModifier === "⌘";
  const fdaGranted = diskAccess ? diskAccess.granted : isElevated;
  const settingsShortcutHint = isMacShortcuts ? "⌘," : `${platform.shortcutModifier}+,`;
  const rescanShortcutHint = isMacShortcuts ? "⌘R" : "F5";
  const settingsTooltip = isMacShortcuts
    ? t(locale, "toolbar.settingsHookDynamic", { mod: "⌘" })
    : t(locale, "toolbar.settingsHook");

  const handleOpenDiskAccess = () => {
    if (onOpenDiskAccessSettings) {
      onOpenDiskAccessSettings();
      return;
    }
    let openFn: typeof openDiskAccessSettings | null = null;
    try {
      openFn = typeof openDiskAccessSettings === "function" ? openDiskAccessSettings : null;
    } catch {
      openFn = null;
    }
    if (openFn) {
      void openFn().catch((err) => {
        if (isTauriRuntime()) {
          useAppStore
            .getState()
            .setToastError(`${t(locale, "fda.openSettingsFailed")}: ${String(err)}`);
        }
      });
    }
  };

  const handleRecheckDiskAccess = () => {
    if (onRecheckDiskAccess) {
      onRecheckDiskAccess();
      return;
    }
    let checkFn: typeof checkDiskAccess | null = null;
    try {
      checkFn = typeof checkDiskAccess === "function" ? checkDiskAccess : null;
    } catch {
      checkFn = null;
    }
    if (checkFn) {
      void checkFn()
        .then((status) => {
          const live = useAppStore.getState();
          live.setDiskAccess(status);
          live.setIsElevated(status.granted);
        })
        .catch(() => {});
    }
  };

  const [dropdownOpen, setDropdownOpen] = useState(false);
  const dropdownRef = useRef<HTMLDivElement>(null);

  const [appMenuOpen, setAppMenuOpen] = useState(false);
  const appMenuRef = useRef<HTMLDivElement>(null);

  const [advOpen, setAdvOpen] = useState(false);
  const [minSizeText, setMinSizeText] = useState("");
  const [minSizeUnit, setMinSizeUnit] = useState<SizeUnitOption>("mb");
  const [kindFilter, setKindFilter] = useState<NodeKindFilter>("all");
  const [regexText, setRegexText] = useState("");
  const advRef = useRef<HTMLDivElement>(null);
  const prevFilterActiveRef = useRef(false);
  const advMinSizeId = useId();
  const advRegexId = useId();

  const [snapshotOpen, setSnapshotOpen] = useState(false);
  const [includeAllFiles, setIncludeAllFiles] = useState(settingsSnapshotDefault);
  const [snapshotBusy, setSnapshotBusy] = useState(false);

  useEffect(() => {
    setIncludeAllFiles(settingsSnapshotDefault);
  }, [settingsSnapshotDefault]);
  const [topChangesOpen, setTopChangesOpen] = useState(false);
  const snapshotRef = useRef<HTMLDivElement>(null);
  const topChangesRef = useRef<HTMLDivElement>(null);
  const snapshotIncludeAllId = useId();

  const [exportOpen, setExportOpen] = useState(false);
  const [exportBusy, setExportBusy] = useState(false);
  const [copiedTsv, setCopiedTsv] = useState(false);
  const exportRef = useRef<HTMLDivElement>(null);
  const [isMaximized, setIsMaximized] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    try {
      const win = getCurrentWindow();
      void win.isMaximized().then((m) => {
        if (active) setIsMaximized(m);
      }).catch(() => {});
      void win.onResized(() => {
        void win.isMaximized().then((m) => {
          if (active) setIsMaximized(m);
        }).catch(() => {});
      }).then((fn) => {
        if (active) unlisten = fn;
        else fn();
      }).catch(() => {});
    } catch {
      // Ignore in non-window test mocks
    }
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const handleWinMinimize = () => {
    if (!isTauriRuntime()) return;
    try {
      void getCurrentWindow().minimize();
    } catch {}
  };

  const handleWinToggleMaximize = () => {
    if (!isTauriRuntime()) return;
    try {
      void getCurrentWindow().toggleMaximize();
    } catch {}
  };

  const handleWinClose = () => {
    if (!isTauriRuntime()) return;
    try {
      void getCurrentWindow().close();
    } catch {}
  };

  useEffect(() => {
    if (dropdownOpenSignal > 0) {
      setDropdownOpen(true);
    }
  }, [dropdownOpenSignal]);

  useEffect(() => {
    if (!appMenuOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (appMenuRef.current && !appMenuRef.current.contains(e.target as Node)) {
        setAppMenuOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setAppMenuOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [appMenuOpen]);

  useEffect(() => {
    if (!dropdownOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (dropdownRef.current && !dropdownRef.current.contains(e.target as Node)) {
        setDropdownOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setDropdownOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [dropdownOpen]);

  useEffect(() => {
    if (!advOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (advRef.current && !advRef.current.contains(e.target as Node)) {
        setAdvOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setAdvOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [advOpen]);

  const isScanning = activeTab?.status === "scanning";
  const canRescan = Boolean(activeTab && activeTab.status !== "scanning" && !activeTab.isSnapshot);
  const canScan = selectedTargets.length > 0;
  const canFilter = Boolean(activeTab && activeTab.status === "ready" && onApplyFilter);
  const canSnapshotAction = Boolean(activeTab && activeTab.status === "ready");
  const canExport = Boolean(activeTab && activeTab.status === "ready");
  const compareResult = activeTab?.compareResult ?? null;
  const filterActive = Boolean(activeTab?.summary?.hasFilter || activeTab?.activeFilter);

  useEffect(() => {
    if (!exportOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (exportRef.current && !exportRef.current.contains(e.target as Node)) {
        setExportOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setExportOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [exportOpen]);

  useEffect(() => {
    if (!snapshotOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (snapshotRef.current && !snapshotRef.current.contains(e.target as Node)) {
        setSnapshotOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setSnapshotOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [snapshotOpen]);

  useEffect(() => {
    if (!topChangesOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (topChangesRef.current && !topChangesRef.current.contains(e.target as Node)) {
        setTopChangesOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setTopChangesOpen(false);
      }
    }
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [topChangesOpen]);

  useEffect(() => {
    if (prevFilterActiveRef.current && !filterActive) {
      setRegexText("");
      setMinSizeText("");
      setMinSizeUnit("mb");
      setKindFilter("all");
      setAdvOpen(false);
    }
    prevFilterActiveRef.current = filterActive;
  }, [filterActive]);

  useEffect(() => {
    setAdvOpen(false);
    setExportOpen(false);
    setSnapshotOpen(false);
    setTopChangesOpen(false);
  }, [activeTab?.id]);

  const safeBaseName = (fallback: string) => {
    const cleaned = (activeTab?.label || fallback)
      .replace(/[^a-zA-Z0-9._-]+/g, "_")
      .replace(/^_+|_+$/g, "");
    return cleaned || "cuadisk";
  };

  const handleExportFile = async (
    format: Exclude<ExportFormat, "clipboardTsv">,
    suffix: string,
    filterName: string,
    filterExt: string,
  ) => {
    if (!activeTab || !canExport || exportBusy || !isTauriRuntime()) return;
    setExportBusy(true);
    try {
      const defaultName = `${safeBaseName("cuadisk")}${suffix}.${filterExt}`;
      const destPath = await pickSaveFile(defaultName, filterName, filterExt);
      if (!destPath) return;
      await exportReport({
        scanId: activeTab.scanId,
        scopeNodeId: activeTab.activeScopeId,
        format,
        destPath,
      });
      setExportOpen(false);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setExportBusy(false);
    }
  };

  const handleCopyTsv = async () => {
    if (!activeTab || !canExport || exportBusy || !isTauriRuntime()) return;
    setExportBusy(true);
    try {
      const tsv = await exportReport({
        scanId: activeTab.scanId,
        scopeNodeId: activeTab.activeScopeId,
        format: "clipboardTsv",
        destPath: null,
      });
      if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
        await navigator.clipboard.writeText(tsv);
      }
      setCopiedTsv(true);
      window.setTimeout(() => setCopiedTsv(false), 1600);
      setExportOpen(false);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setExportBusy(false);
    }
  };

  const handleImportCsv = async () => {
    if (exportBusy || !isTauriRuntime()) return;
    setExportBusy(true);
    try {
      const csvPath = await pickOpenFile("CSV", "csv");
      if (!csvPath) return;
      const summary = await importCsvScan(csvPath);
      useAppStore.getState().openCsvScanResult(summary);
      setExportOpen(false);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setExportBusy(false);
    }
  };

  const handleSaveSnapshot = async () => {
    if (!activeTab || !canSnapshotAction || snapshotBusy || !isTauriRuntime()) return;
    setSnapshotBusy(true);
    try {
      const defaultName = `${safeBaseName("snapshot")}-snapshot.cdsnap`;
      const destPath = await pickSaveFile(defaultName, "cuadisk Snapshot", "cdsnap");
      if (!destPath) return;
      await saveSnapshot(activeTab.scanId, destPath, includeAllFiles);
      setSnapshotOpen(false);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setSnapshotBusy(false);
    }
  };

  const handleOpenSnapshot = async () => {
    if (snapshotBusy || !isTauriRuntime()) return;
    setSnapshotBusy(true);
    try {
      const snapPath = await pickOpenFile("cuadisk Snapshot", "cdsnap");
      if (!snapPath) return;
      const result = await openSnapshotTab(snapPath);
      useAppStore.getState().openSnapshotResult(result);
      setSnapshotOpen(false);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setSnapshotBusy(false);
    }
  };

  const handleCompareSnapshot = async () => {
    if (!activeTab || !canSnapshotAction || snapshotBusy || !isTauriRuntime()) return;
    setSnapshotBusy(true);
    try {
      const baselinePath = await pickOpenFile("cuadisk Snapshot", "cdsnap");
      if (!baselinePath) return;
      const result = await compareSnapshot(baselinePath, activeTab.scanId);
      useAppStore.getState().setCompareResult(activeTab.id, result);
      setSnapshotOpen(false);
      setTopChangesOpen(true);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    } finally {
      setSnapshotBusy(false);
    }
  };

  const handleJumpToFolder = (item: FolderDeltaDto) => {
    if (!activeTab || item.nodeId === null) return;
    const store = useAppStore.getState();
    const parentId =
      activeTab.scopeParents[item.nodeId] ?? activeTab.summary?.rootId ?? 0;
    store.setScope(activeTab.id, item.nodeId, {
      parentId,
      path: item.fullPath,
    });
  };

  const handleClearCompare = () => {
    if (!activeTab) return;
    useAppStore.getState().clearCompareResult(activeTab.id);
    setTopChangesOpen(false);
  };
  const hasFilterInput = Boolean(
    filterBarText.trim() ||
      regexText.trim() ||
      minSizeText.trim() ||
      kindFilter !== "all" ||
      filterActive,
  );

  const submitLiveFilter = () => {
    if (!activeTab || !canFilter) return;
    const spec = buildToolbarFilterSpec({
      text: filterBarText,
      regex: regexText,
      minSizeText,
      minSizeUnit,
      kindFilter,
    });
    if (isFilterSpecEmpty(spec)) {
      onClearFilter?.(activeTab.scanId);
    } else {
      onApplyFilter?.(activeTab.scanId, spec);
    }
    setAdvOpen(false);
  };

  const handleClearLiveFilter = () => {
    setFilterBarText("");
    setRegexText("");
    setMinSizeText("");
    setMinSizeUnit("mb");
    setKindFilter("all");
    setAdvOpen(false);
    if (activeTab && filterActive) {
      onClearFilter?.(activeTab.scanId);
    }
  };

  const customTargets = selectedTargets.filter(
    (target) => !drives.some((d) => d.root.toLowerCase() === target.toLowerCase()),
  );

  const targetSummary =
    selectedTargets.length === 0
      ? t(locale, "toolbar.selectTarget")
      : selectedTargets.length === 1
        ? buildTabLabel(selectedTargets)
        : t(locale, "toolbar.selectedCount", { count: selectedTargets.length });

  return (
    <header
      className={
        isMacOverlay
          ? "fluent-toolbar fluent-titlebar macos-overlay-titlebar"
          : "fluent-toolbar fluent-titlebar"
      }
      role="toolbar"
      aria-label="cuadisk toolbar"
      data-tauri-drag-region
    >
      <img
        src={appIconUrl}
        alt=""
        aria-hidden="true"
        width={20}
        height={20}
        data-tauri-drag-region
        style={{
          width: 20,
          height: 20,
          borderRadius: 5,
          marginLeft: 2,
          marginRight: 2,
          flexShrink: 0,
          userSelect: "none",
        }}
      />
      <div className="relative" ref={appMenuRef}>
        <button
          type="button"
          className="fluent-btn fluent-btn-icon fluent-title-icon"
          title={t(locale, "menu.appMenu")}
          aria-label="Menu"
          aria-haspopup="menu"
          aria-expanded={appMenuOpen}
          onClick={() => setAppMenuOpen((open) => !open)}
        >
          <Menu size={15} />
        </button>

        {appMenuOpen && (
          <div
            className="fluent-popover"
            role="menu"
            aria-label={t(locale, "menu.appMenu")}
            style={{ width: 256, left: 0, right: "auto", padding: 5 }}
          >
            <div className="fluent-menu-section-label">{t(locale, "menu.scanSection")}</div>
            {drives.length > 0 && (
              <button
                type="button"
                role="menuitem"
                className="fluent-menu-item"
                onClick={() => {
                  setAppMenuOpen(false);
                  const allRoots = drives.map((d) => d.root);
                  useAppStore.getState().setSelectedTargets(allRoots);
                  onScan(allRoots);
                }}
              >
                <Layers size={13} style={{ color: "var(--accent-text)" }} />
                <span>{t(locale, "overview.scanAllDrives")}</span>
              </button>
            )}
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                onPickFolder();
              }}
            >
              <FolderOpen size={13} />
              <span>{t(locale, "action.browseFolder")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                onSshClick?.();
              }}
            >
              <Server size={13} style={{ color: "var(--accent-text)" }} />
              <span>{t(locale, "ssh.modalTitle")}</span>
            </button>

            <div className="fluent-menu-sep" role="separator" />
            <div className="fluent-menu-section-label">{t(locale, "menu.dataSection")}</div>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                if (onOpenSnapshot) {
                  onOpenSnapshot();
                } else {
                  void handleOpenSnapshot();
                }
              }}
            >
              <Camera size={13} />
              <span>{t(locale, "snapshot.open")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                if (onImportCsv) {
                  onImportCsv();
                } else {
                  void handleImportCsv();
                }
              }}
            >
              <Upload size={13} />
              <span>{t(locale, "export.importCsv")}</span>
            </button>

            <div className="fluent-menu-sep" role="separator" />
            <div className="fluent-menu-section-label">{t(locale, "menu.preferencesSection")}</div>
            {platform.elevationModel === "uacAdmin" ? (
              isElevated ? (
                <button type="button" role="menuitem" className="fluent-menu-item" disabled>
                  <ShieldCheck size={13} style={{ color: "var(--status-ok-text)" }} />
                  <span>{t(locale, "menu.alreadyAdmin")}</span>
                </button>
              ) : (
                <button
                  type="button"
                  role="menuitem"
                  className="fluent-menu-item"
                  onClick={() => {
                    setAppMenuOpen(false);
                    onRelaunchAdmin();
                  }}
                >
                  <ShieldAlert size={13} style={{ color: "var(--status-warn-text)" }} />
                  <span>{t(locale, "action.relaunchAdmin")}</span>
                </button>
              )
            ) : platform.elevationModel === "fullDiskAccess" ? (
              fdaGranted ? (
                <button type="button" role="menuitem" className="fluent-menu-item" disabled>
                  <ShieldCheck size={13} style={{ color: "var(--status-ok-text)" }} />
                  <span>{t(locale, "fda.menuGranted")}</span>
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    role="menuitem"
                    className="fluent-menu-item"
                    onClick={() => {
                      setAppMenuOpen(false);
                      handleOpenDiskAccess();
                    }}
                  >
                    <ShieldAlert size={13} style={{ color: "var(--status-warn-text)" }} />
                    <span>{t(locale, "fda.grantCta")}</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="fluent-menu-item"
                    onClick={() => {
                      setAppMenuOpen(false);
                      handleRecheckDiskAccess();
                    }}
                  >
                    <RefreshCw size={13} />
                    <span>{t(locale, "fda.recheck")}</span>
                  </button>
                </>
              )
            ) : null}
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                toggleTheme();
              }}
            >
              {theme === "dark" ? <Sun size={13} /> : <Moon size={13} />}
              <span>
                {theme === "dark" ? t(locale, "action.themeLight") : t(locale, "action.themeDark")}
              </span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                onSettingsClick?.();
              }}
            >
              <Settings size={13} />
              <span>{t(locale, "action.settings")}</span>
              <span className="fluent-menu-shortcut">{settingsShortcutHint}</span>
            </button>

            <div className="fluent-menu-sep" role="separator" />
            <div className="fluent-menu-section-label">{t(locale, "menu.helpSection")}</div>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                onAboutClick?.("shortcuts");
              }}
            >
              <Keyboard size={13} />
              <span>{t(locale, "menu.shortcuts")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                onAboutClick?.("updates");
              }}
            >
              <RefreshCw size={13} />
              <span>{t(locale, "menu.checkUpdates")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item"
              onClick={() => {
                setAppMenuOpen(false);
                onAboutClick?.("about");
              }}
            >
              <Info size={13} />
              <span>{t(locale, "menu.about")}</span>
            </button>

            <div className="fluent-menu-sep" role="separator" />
            <button
              type="button"
              role="menuitem"
              className="fluent-menu-item fluent-menu-item-danger"
              onClick={() => {
                setAppMenuOpen(false);
                handleWinClose();
              }}
            >
              <LogOut size={13} />
              <span>{platform.os === "macos" ? t(locale, "menu.quitMacos") : t(locale, "menu.exit")}</span>
              <span className="fluent-menu-shortcut">{platform.os === "macos" ? "⌘Q" : "Alt+F4"}</span>
            </button>
          </div>
        )}
      </div>

      <div className="relative" ref={dropdownRef}>
        <button
          type="button"
          className="fluent-btn fluent-target-btn"
          style={{ justifyContent: "space-between" }}
          onClick={() => setDropdownOpen((open) => !open)}
          aria-expanded={dropdownOpen}
          aria-haspopup="listbox"
        >
          <span className="flex items-center gap-1.5 overflow-hidden text-ellipsis">
            <HardDrive size={13} className="shrink-0" style={{ color: "var(--accent-text)" }} />
            <span className="overflow-hidden text-ellipsis">{targetSummary}</span>
          </span>
          <ChevronDown size={12} style={{ color: "var(--text-muted)" }} />
        </button>

        {dropdownOpen && (
          <div className="fluent-popover" role="listbox" aria-multiselectable="true">
            <div
              style={{
                padding: "3px 6px 6px",
                fontSize: 10.5,
                color: "var(--text-muted)",
                borderBottom: "1px solid var(--border-subtle)",
                marginBottom: 4,
              }}
            >
              {t(locale, "toolbar.combinedHint")}
            </div>

            {drives.length === 0 && customTargets.length === 0 && (
              <div
                style={{
                  padding: "8px 6px",
                  fontSize: 11.5,
                  color: "var(--text-muted)",
                }}
              >
                {t(locale, "empty.noDrives")}
              </div>
            )}

            <div className="flex flex-col gap-0.5" style={{ maxHeight: 280, overflowY: "auto" }}>
              {drives.map((drive) => {
                const checked = selectedTargets.some(
                  (item) => item.toLowerCase() === drive.root.toLowerCase(),
                );
                const used = Math.max(0, drive.totalBytes - drive.freeBytes);
                const usedPct =
                  drive.totalBytes > 0 ? Math.min(100, (used / drive.totalBytes) * 100) : 0;

                return (
                  <label
                    key={drive.root}
                    className="flex cursor-pointer flex-col gap-1 rounded px-2 py-1.5"
                    style={{
                      background: checked ? "var(--bg-row-selected)" : "transparent",
                    }}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="flex items-center gap-1.5 overflow-hidden">
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => toggleTarget(drive.root)}
                          style={{ accentColor: "var(--accent)", margin: 0 }}
                        />
                        <span style={{ fontWeight: 600 }}>{drive.root}</span>
                        {drive.label && (
                          <span
                            className="overflow-hidden text-ellipsis whitespace-nowrap"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            {drive.label}
                          </span>
                        )}
                      </span>
                      <span className="flex items-center gap-1 shrink-0">
                        <span className="fluent-badge">{drive.fsType || "FS"}</span>
                        {drive.mftEligible && (
                          <span className="fluent-badge fluent-badge-accent">
                            {t(locale, "badge.mftEligible")}
                          </span>
                        )}
                      </span>
                    </div>

                    <div className="fluent-capacity-track">
                      <div
                        className="fluent-capacity-fill"
                        data-level={capacityLevel(usedPct)}
                        style={{ width: `${usedPct}%` }}
                      />
                    </div>
                    <div
                      className="flex justify-between"
                      style={{ fontSize: 10.5, color: "var(--text-muted)" }}
                    >
                      <span className="num" style={{ textAlign: "left" }}>
                        {t(locale, "toolbar.freeOf", {
                          free: formatBytes(drive.freeBytes, unit),
                          total: formatBytes(drive.totalBytes, unit),
                        })}
                      </span>
                      <span className="num">{usedPct.toFixed(0)}%</span>
                    </div>
                  </label>
                );
              })}

              {customTargets.map((folder) => (
                <label
                  key={folder}
                  className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5"
                  style={{ background: "var(--bg-row-selected)" }}
                >
                  <input
                    type="checkbox"
                    checked
                    onChange={() => toggleTarget(folder)}
                    style={{ accentColor: "var(--accent)", margin: 0 }}
                  />
                  <FolderOpen size={13} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                  <span className="overflow-hidden text-ellipsis whitespace-nowrap" title={folder}>
                    {folder}
                  </span>
                </label>
              ))}
            </div>

            <div
              className="mt-1 flex items-center justify-between gap-2 pt-1.5"
              style={{ borderTop: "1px solid var(--border-subtle)" }}
            >
              <button
                type="button"
                className="fluent-btn"
                onClick={() => {
                  setDropdownOpen(false);
                  onPickFolder();
                }}
              >
                <FolderOpen size={13} />
                {t(locale, "action.browseFolder")}
              </button>
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                disabled={!canScan}
                onClick={() => {
                  setDropdownOpen(false);
                  onScan();
                }}
              >
                <Play size={12} />
                {t(locale, "action.scan")}
              </button>
            </div>
          </div>
        )}
      </div>

      <button
        type="button"
        className="fluent-btn fluent-btn-icon"
        title={t(locale, "action.browseFolder")}
        aria-label={t(locale, "action.browseFolder")}
        onClick={onPickFolder}
      >
        <FolderOpen size={13} />
      </button>

      {onSshClick && (
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          title={t(locale, "ssh.modalTitle")}
          aria-label={t(locale, "ssh.modalTitle")}
          onClick={onSshClick}
        >
          <Server size={13} style={{ color: "var(--accent-text)" }} />
        </button>
      )}

      <button
        type="button"
        className="fluent-btn fluent-btn-primary"
        disabled={!canScan}
        onClick={() => onScan()}
      >
        <Play size={12} />
        {t(locale, "action.scan")}
      </button>

      {isScanning && activeTab ? (
        <button
          type="button"
          className="fluent-btn fluent-btn-danger"
          onClick={() => onStop(activeTab.scanId)}
          aria-label={t(locale, "action.stop")}
          title={t(locale, "action.stop")}
        >
          <Square size={11} />
          {t(locale, "action.stop")}
        </button>
      ) : (
        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          disabled={!canRescan}
          aria-label={t(locale, "action.rescan")}
          title={`${t(locale, "action.rescan")} (${rescanShortcutHint})`}
          onClick={() => activeTab && onRescan(activeTab.scanId)}
        >
          <RotateCw size={13} />
        </button>
      )}

      {platform.elevationModel === "uacAdmin" ? (
        isElevated ? (
          <span
            className="fluent-btn fluent-btn-icon fluent-btn-ok"
            title={t(locale, "badge.adminMft")}
            aria-label={t(locale, "badge.adminMft")}
          >
            <ShieldCheck size={14} />
          </span>
        ) : (
          <button
            type="button"
            className="fluent-btn fluent-btn-icon fluent-btn-warn"
            onClick={onRelaunchAdmin}
            aria-label={t(locale, "action.relaunchAdmin")}
            title={t(locale, "action.relaunchAdmin")}
          >
            <ShieldAlert size={14} />
          </button>
        )
      ) : platform.elevationModel === "fullDiskAccess" ? (
        fdaGranted ? (
          <span
            className="fluent-btn fluent-btn-ok macos-fda-pill"
            title={t(locale, "fda.ready")}
            aria-label={t(locale, "fda.ready")}
          >
            <ShieldCheck size={13} />
            <span>{t(locale, "fda.ready")}</span>
          </span>
        ) : (
          <>
            <button
              type="button"
              className="fluent-btn fluent-btn-warn macos-fda-pill"
              onClick={handleOpenDiskAccess}
              aria-label={t(locale, "fda.grantCta")}
              title={t(locale, "fda.grantCta")}
            >
              <ShieldAlert size={13} />
              <span>{t(locale, "fda.grantCta")}</span>
            </button>
            <button
              type="button"
              className="fluent-btn fluent-btn-icon"
              onClick={handleRecheckDiskAccess}
              aria-label={t(locale, "fda.recheck")}
              title={t(locale, "fda.recheck")}
            >
              <RefreshCw size={12} />
            </button>
          </>
        )
      ) : null}

      <div className="fluent-divider" />

      <div className="fluent-segmented" role="group" aria-label="Size mode">
        <button
          type="button"
          className="fluent-segmented-item"
          data-active={sizeMode === "logical"}
          onClick={() => setSizeMode("logical")}
        >
          {t(locale, "size.logical")}
        </button>
        <button
          type="button"
          className="fluent-segmented-item"
          data-active={sizeMode === "allocated"}
          onClick={() => setSizeMode("allocated")}
        >
          {t(locale, "size.allocated")}
        </button>
      </div>

      <select
        className="fluent-select"
        aria-label="Unit"
        value={unit}
        onChange={(e) => setUnit(e.target.value as UnitMode)}
      >
        <option value="auto">{t(locale, "unit.auto")}</option>
        <option value="gb">{t(locale, "unit.gb")}</option>
        <option value="mb">{t(locale, "unit.mb")}</option>
        <option value="kb">{t(locale, "unit.kb")}</option>
      </select>

      <div className="relative flex items-center gap-1 flex-1 fluent-filter-group" ref={advRef}>
        <div className="relative flex-1">
          <Filter
            size={12}
            style={{
              position: "absolute",
              left: 8,
              top: "50%",
              transform: "translateY(-50%)",
              color: filterActive ? "var(--status-warn)" : "var(--text-muted)",
              pointerEvents: "none",
            }}
          />
          <input
            ref={filterInputRef}
            type="text"
            className="fluent-input"
            style={{
              paddingRight: hasFilterInput && canFilter ? 24 : 8,
              borderColor: filterActive ? "var(--status-warn)" : undefined,
            }}
            aria-label={t(locale, "toolbar.filterAria")}
            value={filterBarText}
            disabled={!canFilter}
            placeholder={t(locale, "toolbar.filterPlaceholder")}
            title={t(locale, "toolbar.filterHook")}
            onChange={(e) => setFilterBarText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && canFilter) {
                e.preventDefault();
                submitLiveFilter();
              }
            }}
          />
          {hasFilterInput && canFilter && (
            <button
              type="button"
              className="border-0 bg-transparent p-0 cursor-pointer flex items-center justify-center"
              style={{
                position: "absolute",
                right: 6,
                top: "50%",
                transform: "translateY(-50%)",
                color: "var(--text-muted)",
              }}
              aria-label={t(locale, "action.clearFilter")}
              title={t(locale, "action.clearFilter")}
              onClick={handleClearLiveFilter}
            >
              <X size={12} />
            </button>
          )}
        </div>

        <button
          type="button"
          className={
            filterActive
              ? "fluent-btn fluent-btn-icon fluent-btn-warn"
              : "fluent-btn fluent-btn-icon"
          }
          disabled={!canFilter}
          aria-label={t(locale, "toolbar.filterAdvanced")}
          title={t(locale, "toolbar.filterAdvanced")}
          aria-expanded={advOpen}
          onClick={() => setAdvOpen((open) => !open)}
        >
          <SlidersHorizontal size={12} />
        </button>

        {advOpen && canFilter && (
          <div
            role="dialog"
            aria-label={t(locale, "toolbar.filterAdvanced")}
            className="fluent-popover"
            style={{ left: "auto", right: 0, minWidth: 270, maxWidth: 320, padding: 10 }}
          >
            <div className="flex flex-col gap-2.5">
              <div className="flex flex-col gap-1">
                <label
                  htmlFor={advMinSizeId}
                  className="text-[10.5px]"
                  style={{ color: "var(--text-muted)" }}
                >
                  {t(locale, "search.minSizeLabel")}
                </label>
                <div className="flex items-center gap-1">
                  <input
                    id={advMinSizeId}
                    type="number"
                    min={0}
                    className="fluent-input-plain"
                    value={minSizeText}
                    onChange={(e) => setMinSizeText(e.target.value)}
                  />
                  <select
                    aria-label="Filter min size unit"
                    className="fluent-select"
                    style={{ height: 24 }}
                    value={minSizeUnit}
                    onChange={(e) => setMinSizeUnit(e.target.value as SizeUnitOption)}
                  >
                    <option value="kb">KB</option>
                    <option value="mb">MB</option>
                    <option value="gb">GB</option>
                  </select>
                </div>
              </div>

              <div className="flex flex-col gap-1">
                <span className="text-[10.5px]" style={{ color: "var(--text-muted)" }}>
                  {t(locale, "search.typeLabel")}
                </span>
                <div className="fluent-segmented" style={{ height: 24 }}>
                  {(
                    [
                      ["all", "search.typeAll"],
                      ["files", "search.typeFiles"],
                      ["folders", "search.typeFolders"],
                    ] as const
                  ).map(([val, key]) => (
                    <button
                      key={val}
                      type="button"
                      className="fluent-segmented-item flex-1"
                      style={{ height: 18 }}
                      data-active={kindFilter === val}
                      onClick={() => setKindFilter(val)}
                    >
                      {t(locale, key)}
                    </button>
                  ))}
                </div>
              </div>

              <div className="flex flex-col gap-1">
                <label
                  htmlFor={advRegexId}
                  className="text-[10.5px]"
                  style={{ color: "var(--text-muted)" }}
                >
                  {t(locale, "search.regexLabel")}
                </label>
                <input
                  id={advRegexId}
                  type="text"
                  className="fluent-input-plain"
                  placeholder={t(locale, "search.regexPlaceholder")}
                  value={regexText}
                  onChange={(e) => setRegexText(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      submitLiveFilter();
                    }
                  }}
                />
              </div>

              <div
                className="flex items-center justify-end gap-1.5 pt-2"
                style={{ borderTop: "1px solid var(--border-subtle)" }}
              >
                <button type="button" className="fluent-btn" onClick={handleClearLiveFilter}>
                  {t(locale, "action.clearFilter")}
                </button>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  onClick={submitLiveFilter}
                >
                  {t(locale, "toolbar.filterApply")}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>

      <div
        className="win-drag-spacer"
        data-tauri-drag-region
        onDoubleClick={handleWinToggleMaximize}
      />

      <div className="flex items-center gap-1 shrink-0">
        <div className="relative" ref={exportRef}>
          <button
            type="button"
            className="fluent-btn fluent-btn-icon"
            title={copiedTsv ? t(locale, "export.copied") : t(locale, "toolbar.exportHook")}
            aria-label={t(locale, "action.export")}
            aria-expanded={exportOpen}
            aria-haspopup="dialog"
            onClick={() => {
              onExportClick?.();
              setExportOpen((open) => !open);
            }}
          >
            <Download size={13} />
          </button>

          {exportOpen && (
            <div
              role="dialog"
              aria-label={t(locale, "export.title")}
              className="fluent-popover"
              style={{ left: "auto", right: 0, minWidth: 256, maxWidth: 310, padding: 8 }}
            >
              <div
                className="flex items-center justify-between pb-1.5 mb-1.5 text-[11px] font-semibold"
                style={{ borderBottom: "1px solid var(--border-subtle)" }}
              >
                <span>{t(locale, "export.title")}</span>
              </div>

              <div className="flex flex-col gap-1">
                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canExport || exportBusy}
                  onClick={() =>
                    void handleExportFile("csvExcelBom", "", "CSV (UTF-8 BOM)", "csv")
                  }
                >
                  <FileSpreadsheet size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "export.csvExcelBom")}</span>
                </button>

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canExport || exportBusy}
                  onClick={() =>
                    void handleExportFile("wizTreeCsv", "-wiztree", "WizTree CSV", "csv")
                  }
                >
                  <FileText size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "export.wizTreeCsv")}</span>
                </button>

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canExport || exportBusy}
                  onClick={() => void handleExportFile("json", "", "JSON", "json")}
                >
                  <FileJson size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "export.json")}</span>
                </button>

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canExport || exportBusy}
                  onClick={() =>
                    void handleExportFile("htmlReport", "-report", "HTML Report", "html")
                  }
                >
                  <FileCode size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "export.htmlReport")}</span>
                </button>

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canExport || exportBusy}
                  onClick={() => void handleCopyTsv()}
                >
                  <ClipboardCopy size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "export.clipboardTsv")}</span>
                </button>

                <div className="fluent-menu-sep" />

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={exportBusy}
                  onClick={() => void handleImportCsv()}
                >
                  <Upload size={13} style={{ color: "var(--status-warn)" }} />
                  <span>{t(locale, "export.importCsv")}</span>
                </button>
              </div>
            </div>
          )}
        </div>

        <div className="relative" ref={snapshotRef}>
          <button
            type="button"
            className={
              compareResult
                ? "fluent-btn fluent-btn-icon fluent-btn-warn"
                : "fluent-btn fluent-btn-icon"
            }
            title={t(locale, "toolbar.snapshotHook")}
            aria-label={t(locale, "action.snapshot")}
            aria-expanded={snapshotOpen}
            aria-haspopup="dialog"
            onClick={() => {
              onSnapshotClick?.();
              setSnapshotOpen((open) => !open);
            }}
          >
            <Camera size={13} />
          </button>

          {snapshotOpen && (
            <div
              role="dialog"
              aria-label={t(locale, "snapshot.title")}
              className="fluent-popover"
              style={{ left: "auto", right: 0, minWidth: 268, maxWidth: 320, padding: 8 }}
            >
              <div
                className="flex items-center justify-between pb-1.5 mb-1.5 text-[11px] font-semibold"
                style={{ borderBottom: "1px solid var(--border-subtle)" }}
              >
                <span>{t(locale, "snapshot.title")}</span>
              </div>

              <div className="flex flex-col gap-1.5">
                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canSnapshotAction || snapshotBusy}
                  onClick={() => void handleSaveSnapshot()}
                >
                  <Save size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "snapshot.save")}</span>
                </button>

                <label
                  htmlFor={snapshotIncludeAllId}
                  className="flex items-center gap-2 px-2 py-0.5 cursor-pointer text-[11px]"
                  style={{ color: "var(--text-secondary)" }}
                >
                  <input
                    id={snapshotIncludeAllId}
                    type="checkbox"
                    checked={includeAllFiles}
                    onChange={(e) => setIncludeAllFiles(e.target.checked)}
                    style={{ accentColor: "var(--accent)", margin: 0 }}
                  />
                  <span>{t(locale, "snapshot.includeAllFiles")}</span>
                </label>
                <div
                  className="px-2 text-[10px]"
                  style={{ color: "var(--text-muted)", marginTop: -2 }}
                >
                  {t(locale, "snapshot.compactHint")}
                </div>

                <div className="fluent-menu-sep" />

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={snapshotBusy}
                  onClick={() => void handleOpenSnapshot()}
                >
                  <FolderOpen size={13} style={{ color: "var(--accent-text)" }} />
                  <span>{t(locale, "snapshot.open")}</span>
                </button>

                <button
                  type="button"
                  className="fluent-menu-item"
                  disabled={!canSnapshotAction || snapshotBusy}
                  onClick={() => void handleCompareSnapshot()}
                >
                  <GitCompare size={13} style={{ color: "var(--status-warn)" }} />
                  <span>{t(locale, "snapshot.compare")}</span>
                </button>

                {compareResult && (
                  <>
                    <div className="fluent-menu-sep" />
                    <button
                      type="button"
                      className="fluent-menu-item fluent-menu-item-danger"
                      onClick={handleClearCompare}
                    >
                      <X size={13} />
                      <span>{t(locale, "snapshot.clearCompare")}</span>
                    </button>
                  </>
                )}
              </div>
            </div>
          )}
        </div>

        {compareResult && (
          <div className="relative" ref={topChangesRef}>
            <button
              type="button"
              className="fluent-btn fluent-btn-warn"
              style={{ height: 26, padding: "0 7px", fontSize: 11 }}
              aria-expanded={topChangesOpen}
              aria-haspopup="dialog"
              onClick={() => setTopChangesOpen((open) => !open)}
            >
              <GitCompare size={12} />
              <span>{t(locale, "snapshot.topChangesButton")}</span>
            </button>

            {topChangesOpen && (
              <div
                role="dialog"
                aria-label={t(locale, "snapshot.topChangesTitle")}
                className="fluent-popover"
                style={{ left: "auto", right: 0, minWidth: 330, maxWidth: 420, padding: 10 }}
              >
                <div
                  className="flex items-center justify-between gap-2 pb-2 mb-2"
                  style={{ borderBottom: "1px solid var(--border-subtle)" }}
                >
                  <div className="min-w-0">
                    <div className="text-[11.5px] font-semibold">
                      {t(locale, "snapshot.topChangesTitle")}
                    </div>
                    <div
                      className="text-[10.5px] truncate"
                      style={{ color: "var(--text-muted)" }}
                      title={compareResult.baselinePath}
                    >
                      {t(locale, "snapshot.baseline")}: {compareResult.baselineMeta.rootPath} (
                      {formatDate(compareResult.baselineMeta.createdAtSecs)})
                    </div>
                  </div>
                  <button
                    type="button"
                    className="fluent-btn"
                    style={{ height: 22, padding: "0 7px", fontSize: 11 }}
                    onClick={handleClearCompare}
                  >
                    <X size={11} />
                    {t(locale, "snapshot.clearCompare")}
                  </button>
                </div>

                <div className="flex flex-col gap-2" style={{ maxHeight: 340, overflowY: "auto" }}>
                  {compareResult.topGrowth.length > 0 && (
                    <div>
                      <div
                        className="text-[10.5px] font-semibold mb-1"
                        style={{ color: "var(--status-danger)" }}
                      >
                        {t(locale, "snapshot.topGrowth")}
                      </div>
                      <div className="flex flex-col gap-0.5">
                        {compareResult.topGrowth.map((item) => {
                          const delta =
                            sizeMode === "allocated" ? item.deltaAllocated : item.deltaLogical;
                          return (
                            <button
                              key={`grow-${item.fullPath}`}
                              type="button"
                              className="fluent-compare-row"
                              disabled={item.nodeId === null}
                              title={item.fullPath}
                              onClick={() => handleJumpToFolder(item)}
                            >
                              <span className="truncate flex-1">{item.path || item.fullPath}</span>
                              <span className="num delta-pos shrink-0">
                                {formatDeltaBytes(delta, unit)}
                              </span>
                              <span className="num delta-pos shrink-0" style={{ minWidth: 36 }}>
                                {formatDeltaCount(item.deltaFiles)}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {compareResult.topShrink.filter((item) => item.status === "shrunk").length > 0 && (
                    <div>
                      <div
                        className="text-[10.5px] font-semibold mb-1"
                        style={{ color: "var(--status-ok)" }}
                      >
                        {t(locale, "snapshot.topShrink")}
                      </div>
                      <div className="flex flex-col gap-0.5">
                        {compareResult.topShrink
                          .filter((item) => item.status === "shrunk")
                          .map((item) => {
                            const delta =
                              sizeMode === "allocated" ? item.deltaAllocated : item.deltaLogical;
                            return (
                              <button
                                key={`shrink-${item.fullPath}`}
                                type="button"
                                className="fluent-compare-row"
                                disabled={item.nodeId === null}
                                title={item.fullPath}
                                onClick={() => handleJumpToFolder(item)}
                              >
                                <span className="truncate flex-1">{item.path || item.fullPath}</span>
                                <span className="num delta-neg shrink-0">
                                  {formatDeltaBytes(delta, unit)}
                                </span>
                                <span className="num delta-neg shrink-0" style={{ minWidth: 36 }}>
                                  {formatDeltaCount(item.deltaFiles)}
                                </span>
                              </button>
                            );
                          })}
                      </div>
                    </div>
                  )}

                  {compareResult.removedFolders.length > 0 && (
                    <div>
                      <div
                        className="text-[10.5px] font-semibold mb-1"
                        style={{ color: "var(--text-secondary)" }}
                      >
                        {t(locale, "snapshot.removed")}
                      </div>
                      <div className="flex flex-col gap-0.5">
                        {compareResult.removedFolders.map((item) => {
                          const delta =
                            sizeMode === "allocated" ? item.deltaAllocated : item.deltaLogical;
                          return (
                            <div
                              key={`removed-${item.fullPath}`}
                              className="fluent-compare-row"
                              style={{ cursor: "default" }}
                              title={item.fullPath}
                            >
                              <span className="truncate flex-1">{item.path || item.fullPath}</span>
                              <span className="fluent-badge">
                                {t(locale, "snapshot.statusRemoved")}
                              </span>
                              <span className="num delta-neg shrink-0">
                                {formatDeltaBytes(delta, unit)}
                              </span>
                            </div>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {compareResult.topGrowth.length === 0 &&
                    compareResult.topShrink.length === 0 &&
                    compareResult.removedFolders.length === 0 && (
                      <div className="text-[11px] py-2" style={{ color: "var(--text-muted)" }}>
                        {t(locale, "snapshot.noChanges")}
                      </div>
                    )}
                </div>
              </div>
            )}
          </div>
        )}

        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          disabled={!onSettingsClick}
          title={settingsTooltip}
          aria-label={t(locale, "action.settings")}
          onClick={onSettingsClick}
        >
          <Settings size={13} />
        </button>

        <div className="fluent-divider" />

        <button
          type="button"
          className="fluent-btn fluent-btn-icon"
          title={theme === "dark" ? t(locale, "action.themeLight") : t(locale, "action.themeDark")}
          aria-label={
            theme === "dark" ? t(locale, "action.themeLight") : t(locale, "action.themeDark")
          }
          onClick={() => {
            toggleTheme();
            if (isTauriRuntime() && typeof saveSettings === "function" && useAppStore.getState().settingsLoaded) {
              void saveSettings(useAppStore.getState().settings).catch(() => {});
            }
          }}
        >
          {theme === "dark" ? <Sun size={13} /> : <Moon size={13} />}
        </button>

        {isCustomWindows && (
          <div className="win-caption-group" role="group" aria-label="Window controls">
            <button
              type="button"
              className="win-caption-btn"
              aria-label="Minimize"
              title="Minimize"
              onClick={handleWinMinimize}
            >
              <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
                <line x1="0" y1="5" x2="10" y2="5" stroke="currentColor" strokeWidth="1.1" />
              </svg>
            </button>
            <button
              type="button"
              className="win-caption-btn"
              aria-label={isMaximized ? "Restore" : "Maximize"}
              title={isMaximized ? "Restore" : "Maximize"}
              onClick={handleWinToggleMaximize}
            >
              {isMaximized ? (
                <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
                  <rect x="0.6" y="2.6" width="6.8" height="6.8" stroke="currentColor" strokeWidth="1.1" />
                  <path d="M2.6 2.6V0.6H9.4V7.4H7.4" stroke="currentColor" strokeWidth="1.1" />
                </svg>
              ) : (
                <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
                  <rect x="0.6" y="0.6" width="8.8" height="8.8" stroke="currentColor" strokeWidth="1.1" />
                </svg>
              )}
            </button>
            <button
              type="button"
              className="win-caption-btn win-caption-close"
              aria-label="Close"
              title="Close"
              onClick={handleWinClose}
            >
              <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
                <line x1="1" y1="1" x2="9" y2="9" stroke="currentColor" strokeWidth="1.15" />
                <line x1="9" y1="1" x2="1" y2="9" stroke="currentColor" strokeWidth="1.15" />
              </svg>
            </button>
          </div>
        )}
      </div>
    </header>
  );
}
