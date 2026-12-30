import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowRight,
  Camera,
  CopyCheck,
  FolderOpen,
  HardDrive,
  HardDriveDownload,
  Layers,
  RotateCw,
  Server,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Upload,
  X,
} from "lucide-react";
import appIconUrl from "./assets/app-icon.png";
import { AboutModal, type AboutModalTab } from "./components/AboutModal";
import { BottomTreemapDock } from "./components/BottomTreemapDock";
import { DrivesMiniDock } from "./components/DrivesMiniDock";
import { FolderTree } from "./components/FolderTree";
import { RightWorkspace } from "./components/RightWorkspace";
import { ScanTabs } from "./components/ScanTabs";
import { ScopeBar } from "./components/ScopeBar";
import { SettingsModal } from "./components/SettingsModal";
import { SshConnectModal } from "./components/SshConnectModal";
import { StagingCollector } from "./components/StagingCollector";
import { StatusBar } from "./components/StatusBar";
import { Toolbar } from "./components/Toolbar";
import { isFilterSpecEmpty } from "./lib/filter";
import {
  computeStorageTotals,
  deduplicateStoragePools,
  formatBytes,
  formatCount,
  formatDuration,
  formatScanMode,
} from "./lib/format";
import { t } from "./lib/i18n";
import {
  cancelScan,
  checkDiskAccess,
  clearTreeFilter,
  closeScan,
  getDrives,
  getInitialTargets,
  getPlatformCapabilities,
  importCsvScan,
  isElevated as fetchIsElevated,
  isTauriRuntime,
  loadSettings,
  onOpsProgress,
  onScanComplete,
  onScanError,
  onScanProgress,
  openDiskAccessSettings,
  openSnapshotTab,
  pickFolder,
  pickOpenFile,
  relaunchAsAdmin,
  rescanBranch,
  setTreeFilter,
  startScan,
  startSshScan,
  syncAutoBaseline,
} from "./lib/ipc";
import { normalizePathKey } from "./lib/path";
import { getActiveTab, useAppStore } from "./store/appStore";
import type { FilterSpec, SshTargetConfig } from "./types/api";

const MIN_LEFT_PANE_PX = 220;
const MAX_LEFT_PANE_PX = 760;
const DEFAULT_LEFT_PANE_PX = 360;

function capacityLevel(percentUsed: number): "ok" | "warn" | "danger" {
  if (percentUsed >= 90) return "danger";
  if (percentUsed >= 75) return "warn";
  return "ok";
}

function optionalIpc<T extends (...args: never[]) => unknown>(getter: () => T): T | null {
  try {
    const fn = getter();
    return typeof fn === "function" ? fn : null;
  } catch {
    return null;
  }
}

export default function App() {
  const theme = useAppStore((s) => s.theme);
  const density = useAppStore((s) => s.density);
  const rightPaneOpen = useAppStore((s) => s.rightPaneOpen);
  const treemapDockOpen = useAppStore((s) => s.treemapDockOpen);
  const activeView = useAppStore((s) => s.activeView);
  const locale = useAppStore((s) => s.locale);
  const platform = useAppStore((s) => s.platform);
  const diskAccess = useAppStore((s) => s.diskAccess);
  const drives = useAppStore((s) => s.drives);
  const isElevated = useAppStore((s) => s.isElevated);
  const selectedTargets = useAppStore((s) => s.selectedTargets);
  const unit = useAppStore((s) => s.unit);
  const toastError = useAppStore((s) => s.toastError);
  const setToastError = useAppStore((s) => s.setToastError);
  const activeTab = useAppStore(getActiveTab);

  const isMac = platform.os === "macos";
  const isMacShortcuts = platform.shortcutModifier === "⌘";
  const fdaGranted = diskAccess ? diskAccess.granted : isElevated;

  const storageTotals = useMemo(() => computeStorageTotals(drives), [drives]);

  const [dropdownOpenSignal, setDropdownOpenSignal] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [sshModalOpen, setSshModalOpen] = useState(false);
  const [aboutModalTab, setAboutModalTab] = useState<AboutModalTab | null>(null);
  const [dismissedFdaScanId, setDismissedFdaScanId] = useState<string | null>(null);
  const [leftPaneWidth, setLeftPaneWidth] = useState(DEFAULT_LEFT_PANE_PX);
  const [draggingSplit, setDraggingSplit] = useState(false);
  const splitContainerRef = useRef<HTMLDivElement | null>(null);
  const filterInputRef = useRef<HTMLInputElement | null>(null);
  const opClearTimerRef = useRef<number | null>(null);
  const initialTargetsHandledRef = useRef(false);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
  }, [theme]);

  useEffect(() => {
    document.documentElement.setAttribute("data-density", density);
  }, [density]);

  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const store = useAppStore.getState();

    const fetchPlatform = optionalIpc(() => getPlatformCapabilities);
    if (fetchPlatform) {
      fetchPlatform()
        .then((caps) => {
          if (!disposed) useAppStore.getState().setPlatform(caps);
        })
        .catch(() => {
          // Ignore non-fatal platform capabilities failure during startup
        });
    }

    const fetchDiskAccess = optionalIpc(() => checkDiskAccess);
    const fetchElevated = optionalIpc(() => fetchIsElevated);

    if (fetchDiskAccess) {
      fetchDiskAccess()
        .then((access) => {
          if (!disposed) {
            const live = useAppStore.getState();
            live.setDiskAccess(access);
            live.setIsElevated(access.granted);
          }
        })
        .catch(() => {
          if (!disposed && fetchElevated) {
            fetchElevated()
              .then((elevated) => {
                if (!disposed) useAppStore.getState().setIsElevated(elevated);
              })
              .catch(() => {
                // Ignore non-fatal elevation query failure during startup
              });
          }
        });
    } else if (fetchElevated) {
      fetchElevated()
        .then((elevated) => {
          if (!disposed) useAppStore.getState().setIsElevated(elevated);
        })
        .catch(() => {
          // Ignore non-fatal elevation query failure during startup
        });
    }

    getDrives()
      .then((list) => {
        if (!disposed) store.setDrives(list);
      })
      .catch((err) => {
        if (!disposed) store.setToastError(String(err));
      });

    const settingsPromise =
      typeof loadSettings === "function"
        ? loadSettings()
            .then((res) => {
              if (!disposed) {
                useAppStore.getState().setSettingsState(res);
              }
              return res.excludePatterns ?? [];
            })
            .catch((err) => {
              if (!disposed) store.setToastError(String(err));
              return useAppStore.getState().settings.excludePatterns;
            })
        : Promise.resolve(useAppStore.getState().settings.excludePatterns);

    const targetsPromise =
      typeof getInitialTargets === "function"
        ? getInitialTargets().catch(() => [] as string[])
        : Promise.resolve([] as string[]);

    Promise.all([settingsPromise, targetsPromise])
      .then(async ([excludes, targets]) => {
        if (disposed || targets.length === 0 || initialTargetsHandledRef.current) {
          return;
        }
        initialTargetsHandledRef.current = true;
        useAppStore.getState().setSelectedTargets(targets);
        try {
          const scanId = await startScan(targets, true, excludes);
          if (!disposed) {
            useAppStore.getState().openScanTab({ scanId, targets });
          }
        } catch (err) {
          if (!disposed) {
            useAppStore.getState().setToastError(String(err));
          }
        }
      })
      .catch(() => {});

    Promise.all([
      onScanProgress((ev) => useAppStore.getState().updateScanProgress(ev)),
      onScanComplete((summary) => {
        const st = useAppStore.getState();
        st.completeScan(summary);
        if (!summary.isSnapshot && typeof syncAutoBaseline === "function") {
          void syncAutoBaseline(summary.scanId)
            .then((res) => {
              if (disposed) return;
              const live = useAppStore.getState();
              if (res.status === "compared" && res.compareResult) {
                live.setCompareResult(summary.scanId, res.compareResult);
                live.setTabBaselineStatus(summary.scanId, "compared");
              } else if (res.status === "savedFirst") {
                live.setTabBaselineStatus(summary.scanId, "savedFirst");
              }
            })
            .catch(() => {
              // Non-fatal auto-baseline persistence error
            });
        }
      }),
      onScanError((ev) => useAppStore.getState().failScan(ev)),
      onOpsProgress((ev) => {
        useAppStore.getState().setActiveOp(ev);
        if (opClearTimerRef.current !== null) {
          window.clearTimeout(opClearTimerRef.current);
        }
        if (ev.total > 0 && ev.processed >= ev.total) {
          opClearTimerRef.current = window.setTimeout(() => {
            useAppStore.getState().setActiveOp(null);
            opClearTimerRef.current = null;
          }, 800);
        }
      }),
    ])
      .then((fns) => {
        if (disposed) {
          for (const fn of fns) fn();
        } else {
          unlisteners.push(...fns);
        }
      })
      .catch((err) => {
        if (!disposed) store.setToastError(String(err));
      });

    return () => {
      disposed = true;
      if (opClearTimerRef.current !== null) {
        window.clearTimeout(opClearTimerRef.current);
      }
      for (const fn of unlisteners) fn();
    };
  }, []);

  const handleScan = useCallback(
    async (explicitTargets?: string[]) => {
      const targets = explicitTargets ?? selectedTargets;
      if (targets.length === 0) return;
      if (!isTauriRuntime()) return;
      try {
        const excludes = useAppStore.getState().settings.excludePatterns;
        const scanId = await startScan(targets, true, excludes);
        useAppStore.getState().openScanTab({ scanId, targets });
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      }
    },
    [selectedTargets],
  );

  const handleSshScan = useCallback(async (config: SshTargetConfig) => {
    if (!isTauriRuntime()) return;
    try {
      const scanId = await startSshScan(config);
      const dest = config.user ? `${config.user}@${config.host}` : config.host;
      const cleanPath = config.remotePath.trim() || "/";
      useAppStore.getState().openScanTab({
        scanId,
        targets: [`ssh://${dest}:${cleanPath}`],
        isSsh: true,
        sshReadOnly: config.readOnly,
      });
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handleStop = useCallback(async (scanId: string) => {
    if (!isTauriRuntime()) return;
    try {
      await cancelScan(scanId);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handleRescan = useCallback(async (scanId: string) => {
    if (!isTauriRuntime()) return;
    useAppStore.getState().markTabScanning(scanId);
    try {
      const summary = await rescanBranch(scanId, 0);
      useAppStore.getState().completeScan(summary);
    } catch (err) {
      const message = String(err);
      const cancelled = message.toLowerCase().includes("cancelled");
      useAppStore.getState().failScan({
        scanId,
        cancelled,
        message,
      });
    }
  }, []);

  const handleCloseTab = useCallback(async (tabId: string, scanId: string) => {
    useAppStore.getState().closeTab(tabId);
    if (!isTauriRuntime()) return;
    try {
      await closeScan(scanId);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handlePickFolder = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const folder = await pickFolder();
      if (folder) {
        const store = useAppStore.getState();
        store.setSelectedTargets([folder]);
        await handleScan([folder]);
      }
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, [handleScan]);

  const handleOpenSnapshot = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const snapPath = await pickOpenFile("cuadisk Snapshot", "cdsnap");
      if (!snapPath) return;
      const result = await openSnapshotTab(snapPath);
      useAppStore.getState().openSnapshotResult(result);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handleImportCsv = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const csvPath = await pickOpenFile("CSV", "csv");
      if (!csvPath) return;
      const summary = await importCsvScan(csvPath);
      useAppStore.getState().openCsvScanResult(summary);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handleRelaunchAdmin = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      await relaunchAsAdmin();
    } catch (err) {
      useAppStore
        .getState()
        .setToastError(`${t(locale, "error.relaunchFailed")}: ${String(err)}`);
    }
  }, [locale]);

  const handleOpenDiskAccess = useCallback(async () => {
    const openSettings = optionalIpc(() => openDiskAccessSettings);
    if (!openSettings) return;
    try {
      await openSettings();
    } catch (err) {
      if (isTauriRuntime()) {
        useAppStore
          .getState()
          .setToastError(`${t(locale, "fda.openSettingsFailed")}: ${String(err)}`);
      }
    }
  }, [locale]);

  const handleRecheckDiskAccess = useCallback(async () => {
    const fetchDiskAccess = optionalIpc(() => checkDiskAccess);
    if (!fetchDiskAccess) return;
    try {
      const access = await fetchDiskAccess();
      const live = useAppStore.getState();
      live.setDiskAccess(access);
      live.setIsElevated(access.granted);
    } catch {
      // Non-fatal FDA recheck failure
    }
  }, []);

  const handleClearFilter = useCallback(async (scanId: string) => {
    if (!isTauriRuntime()) return;
    try {
      const summary = await clearTreeFilter(scanId);
      const store = useAppStore.getState();
      store.setFilterBarText("");
      store.setTabFilter(scanId, null);
      store.setTabSummary(scanId, summary);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const handleApplyFilter = useCallback(
    async (scanId: string, filterSpec: FilterSpec) => {
      if (!isTauriRuntime()) return;
      if (isFilterSpecEmpty(filterSpec)) {
        await handleClearFilter(scanId);
        return;
      }
      try {
        const summary = await setTreeFilter(scanId, filterSpec);
        const store = useAppStore.getState();
        store.setTabFilter(scanId, filterSpec);
        store.setTabSummary(scanId, summary);
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      }
    },
    [handleClearFilter],
  );

  const handleSplitterMouseDown = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      e.preventDefault();
      setDraggingSplit(true);
      const startX = e.clientX;
      const startWidth = leftPaneWidth;

      const onMove = (moveEv: MouseEvent) => {
        const containerWidth = splitContainerRef.current?.clientWidth ?? 1200;
        const maxAllowed = Math.min(MAX_LEFT_PANE_PX, Math.max(MIN_LEFT_PANE_PX, Math.floor(containerWidth * 0.65)));
        const next = Math.max(MIN_LEFT_PANE_PX, Math.min(maxAllowed, startWidth + (moveEv.clientX - startX)));
        setLeftPaneWidth(next);
      };

      const onUp = () => {
        setDraggingSplit(false);
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
      };

      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    },
    [leftPaneWidth],
  );

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        setSettingsOpen(true);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        if (filterInputRef.current && !filterInputRef.current.disabled) {
          filterInputRef.current.focus();
          filterInputRef.current.select();
        }
        return;
      }
      if (
        ((e.altKey && !e.ctrlKey && !e.metaKey) || (e.metaKey && !e.ctrlKey && !e.altKey)) &&
        e.key === "ArrowUp"
      ) {
        const tab = getActiveTab(useAppStore.getState());
        const rootId = tab?.summary?.rootId ?? 0;
        if (tab && tab.status === "ready" && tab.activeScopeId !== rootId) {
          e.preventDefault();
          const parentId = tab.scopeParents[tab.activeScopeId] ?? rootId;
          useAppStore.getState().setScope(tab.id, parentId);
        }
        return;
      }
      if (
        (e.key === "F5" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) ||
        ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r" && !e.altKey && !e.shiftKey)
      ) {
        e.preventDefault();
        const tab = getActiveTab(useAppStore.getState());
        if (tab && tab.status !== "scanning" && !tab.isSnapshot) {
          void handleRescan(tab.scanId);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleRescan]);

  const activeAccessDenied =
    activeTab?.summary?.accessDeniedCount ?? activeTab?.progress?.accessDeniedCount ?? 0;
  const showFdaBanner = Boolean(
    activeTab &&
      platform.elevationModel === "fullDiskAccess" &&
      !fdaGranted &&
      activeAccessDenied > 0 &&
      !activeTab.isSsh &&
      activeTab.mode !== "ssh" &&
      !activeTab.isSnapshot &&
      dismissedFdaScanId !== activeTab.scanId,
  );

  return (
    <div className="fluent-shell">
      <Toolbar
        onScan={(targets) => void handleScan(targets)}
        onStop={(scanId) => void handleStop(scanId)}
        onRescan={(scanId) => void handleRescan(scanId)}
        onPickFolder={() => void handlePickFolder()}
        onRelaunchAdmin={() => void handleRelaunchAdmin()}
        onOpenDiskAccessSettings={() => void handleOpenDiskAccess()}
        onRecheckDiskAccess={() => void handleRecheckDiskAccess()}
        onApplyFilter={(scanId, spec) => void handleApplyFilter(scanId, spec)}
        onClearFilter={(scanId) => void handleClearFilter(scanId)}
        onSshClick={() => setSshModalOpen(true)}
        onSettingsClick={() => setSettingsOpen(true)}
        onAboutClick={(tab = "about") => setAboutModalTab(tab)}
        onOpenSnapshot={() => void handleOpenSnapshot()}
        onImportCsv={() => void handleImportCsv()}
        dropdownOpenSignal={dropdownOpenSignal}
        filterInputRef={filterInputRef}
      />

      <ScanTabs
        onCloseTab={(tabId, scanId) => void handleCloseTab(tabId, scanId)}
        onNewScan={() => setDropdownOpenSignal((n) => n + 1)}
      />

      {toastError && (
        <div
          role="alert"
          className="flex items-center justify-between gap-2 px-3 py-1"
          style={{
            background: "var(--status-danger-bg)",
            borderBottom: "1px solid rgba(248, 113, 113, 0.35)",
            color: "var(--status-danger)",
            fontSize: 11.5,
          }}
        >
          <span className="overflow-hidden text-ellipsis whitespace-nowrap">{toastError}</span>
          <button
            type="button"
            className="fluent-tab-close"
            style={{ color: "inherit" }}
            onClick={() => setToastError(null)}
            aria-label="Dismiss error"
          >
            <X size={12} />
          </button>
        </div>
      )}

      <main className="fluent-workspace">
        {!activeTab ? (
          <div className="home-canvas">
            <div className="home-stage">
              {/* Top Identity & Quick Actions Header */}
              <header className="home-hero">
                <div className="flex items-center gap-3.5 min-w-0">
                  <img
                    src={appIconUrl}
                    alt=""
                    aria-hidden="true"
                    width={46}
                    height={46}
                    style={{ width: 46, height: 46, borderRadius: 12, flexShrink: 0 }}
                  />
                  <div className="min-w-0">
                    <div className="flex items-center gap-2.5 flex-wrap">
                      <h1 className="home-title">cuadisk</h1>
                      {platform.elevationModel === "uacAdmin" ? (
                        isElevated ? (
                          <span className="home-status-pill" data-state="ok">
                            <ShieldCheck size={12} />
                            {t(locale, "overview.adminReady")}
                          </span>
                        ) : (
                          <button
                            type="button"
                            className="home-status-pill"
                            data-state="warn"
                            onClick={() => void handleRelaunchAdmin()}
                            title={t(locale, "action.relaunchAdmin")}
                          >
                            <ShieldAlert size={12} />
                            {t(locale, "overview.elevateCta")}
                          </button>
                        )
                      ) : platform.elevationModel === "fullDiskAccess" ? (
                        fdaGranted ? (
                          <span className="home-status-pill" data-state="ok">
                            <ShieldCheck size={12} />
                            {t(locale, "fda.ready")}
                          </span>
                        ) : (
                          <span className="inline-flex items-center gap-1.5">
                            <button
                              type="button"
                              className="home-status-pill"
                              data-state="warn"
                              onClick={() => void handleOpenDiskAccess()}
                              title={t(locale, "fda.grantCta")}
                            >
                              <ShieldAlert size={12} />
                              {t(locale, "fda.grantCta")}
                            </button>
                            <button
                              type="button"
                              className="fluent-btn"
                              style={{ height: 24, padding: "0 8px", fontSize: 11 }}
                              onClick={() => void handleRecheckDiskAccess()}
                            >
                              <RotateCw size={11} />
                              {t(locale, "fda.recheck")}
                            </button>
                          </span>
                        )
                      ) : null}
                    </div>
                    <p className="home-subtitle">
                      {isMac ? t(locale, "overview.subtitleMacos") : t(locale, "overview.subtitle")}
                    </p>
                  </div>
                </div>

                <div className="flex items-center gap-2 flex-wrap shrink-0">
                  {drives.length > 0 && (
                    <button
                      type="button"
                      className="fluent-btn fluent-btn-primary"
                      style={{ height: 32, padding: "0 14px", fontSize: 12.5 }}
                      onClick={() => {
                        const firstTarget =
                          selectedTargets.length > 0 ? selectedTargets : [drives[0].root];
                        void handleScan(firstTarget);
                      }}
                    >
                      {t(locale, "overview.scanDriveCta")}{" "}
                      {selectedTargets[0] ?? drives[0].root}
                      <ArrowRight size={13} />
                    </button>
                  )}
                  <button
                    type="button"
                    className="fluent-btn"
                    style={{ height: 32, padding: "0 12px" }}
                    onClick={() => void handlePickFolder()}
                  >
                    <FolderOpen size={13} />
                    {t(locale, "action.browseFolder")}
                  </button>
                  <button
                    type="button"
                    className="fluent-btn"
                    style={{ height: 32, padding: "0 12px" }}
                    onClick={() => setSshModalOpen(true)}
                  >
                    <Server size={13} style={{ color: "var(--accent-text)" }} />
                    {t(locale, "ssh.connectNav")}
                  </button>
                </div>
              </header>

              {/* Primary Asymmetric Deck: Local Volumes + Visual Storage Ring */}
              <div className="home-grid">
                <section className="home-panel">
                  <div className="home-panel-head">
                    <span className="home-panel-title">{t(locale, "overview.volumesTitle")}</span>
                    <span className="num text-[11px]" style={{ color: "var(--text-muted)" }}>
                      {drives.length} {drives.length === 1 ? "volume" : "volumes"}
                    </span>
                  </div>

                  <div className="home-volumes-list">
                    {drives.length > 0 ? (
                      drives.map((drive, idx) => {
                        const used = Math.max(0, drive.totalBytes - drive.freeBytes);
                        const usedPct =
                          drive.totalBytes > 0 ? Math.min(100, (used / drive.totalBytes) * 100) : 0;
                        const drivePalette = ["#2563eb", "#06b6d4", "#10b981", "#f59e0b", "#8b5cf6"];
                        const accentColor = drivePalette[idx % drivePalette.length];

                        return (
                          <button
                            key={drive.root}
                            type="button"
                            className="home-volume-row"
                            onClick={() => {
                              useAppStore.getState().setSelectedTargets([drive.root]);
                              void handleScan([drive.root]);
                            }}
                          >
                            <div className="flex items-center justify-between gap-3">
                              <div className="flex items-center gap-2.5 min-w-0">
                                <span
                                  className="home-volume-icon"
                                  style={{ background: `${accentColor}1a`, color: accentColor }}
                                >
                                  <HardDrive size={15} />
                                </span>
                                <div className="min-w-0">
                                  <div className="flex items-center gap-2">
                                    <span className="font-semibold text-[13.5px]">{drive.root}</span>
                                    {drive.label && (
                                      <span
                                        className="text-[12.5px] truncate"
                                        style={{ color: "var(--text-secondary)" }}
                                      >
                                        {drive.label}
                                      </span>
                                    )}
                                    <span className="fluent-badge">{drive.fsType || "FS"}</span>
                                    {drive.mftEligible && (
                                      <span className="fluent-badge fluent-badge-accent">
                                        {t(locale, "badge.mftEligible")}
                                      </span>
                                    )}
                                  </div>
                                  <div
                                    className="num text-[11.5px] mt-0.5"
                                    style={{ color: "var(--text-muted)", textAlign: "left" }}
                                  >
                                    {formatBytes(used, unit)} used ·{" "}
                                    <strong style={{ color: "var(--text-primary)", fontWeight: 600 }}>
                                      {formatBytes(drive.freeBytes, unit)} free
                                    </strong>{" "}
                                    / {formatBytes(drive.totalBytes, unit)}
                                  </div>
                                </div>
                              </div>

                              <div className="flex items-center gap-3 shrink-0">
                                <span className="num text-[13px] font-bold">
                                  {usedPct.toFixed(0)}%
                                </span>
                                <span className="home-volume-cta">
                                  {t(locale, "overview.scanDriveCta")} <ArrowRight size={12} />
                                </span>
                              </div>
                            </div>

                            <div className="home-volume-track">
                              <div
                                className="home-volume-fill"
                                data-level={capacityLevel(usedPct)}
                                style={{
                                  width: `${Math.max(usedPct, 1.2)}%`,
                                  background:
                                    usedPct >= 90
                                      ? "var(--status-danger)"
                                      : usedPct >= 75
                                        ? "var(--status-warn)"
                                        : accentColor,
                                }}
                              />
                            </div>
                          </button>
                        );
                      })
                    ) : (
                      <div className="px-4 py-6 text-xs" style={{ color: "var(--text-muted)" }}>
                        {t(locale, "empty.noDrives")}
                      </div>
                    )}
                  </div>

                  <div className="home-panel-footer">
                    {drives.length > 1 && (
                      <button
                        type="button"
                        className="fluent-btn fluent-btn-accent-soft"
                        onClick={() => {
                          const allRoots = drives.map((d) => d.root);
                          useAppStore.getState().setSelectedTargets(allRoots);
                          void handleScan(allRoots);
                        }}
                      >
                        <Layers size={12} />
                        {t(locale, "overview.scanAllDrives")}
                      </button>
                    )}
                    <button
                      type="button"
                      className="fluent-btn"
                      onClick={() => void handleOpenSnapshot()}
                      title={t(locale, "snapshot.open")}
                    >
                      <Camera size={12} />
                      {t(locale, "snapshot.open")}
                    </button>
                    <button
                      type="button"
                      className="fluent-btn"
                      onClick={() => void handleImportCsv()}
                      title={t(locale, "export.importCsv")}
                    >
                      <Upload size={12} />
                      {t(locale, "export.importCsv")}
                    </button>
                  </div>
                </section>

                {/* Visual Storage Allocation Ring */}
                <section className="home-panel home-ring-panel">
                  <div className="home-panel-head">
                    <span className="home-panel-title">{t(locale, "overview.storageHealth")}</span>
                    <span className="num text-[11px]" style={{ color: "var(--text-muted)" }}>
                      {formatBytes(storageTotals.total, unit)}
                    </span>
                  </div>

                  <div className="home-ring-body">
                    {(() => {
                      const radius = 64;
                      const circumference = 2 * Math.PI * radius;
                      const drivePalette = ["#2563eb", "#06b6d4", "#10b981", "#f59e0b", "#8b5cf6"];
                      let offsetAcc = 0;
                      const segments = deduplicateStoragePools(drives).map((d, idx) => {
                        const used = Math.max(0, d.totalBytes - d.freeBytes);
                        const frac = storageTotals.total > 0 ? used / storageTotals.total : 0;
                        const length = Math.max(0, frac * circumference);
                        const seg = {
                          root: d.root,
                          used,
                          color: drivePalette[idx % drivePalette.length],
                          length,
                          offset: offsetAcc,
                        };
                        offsetAcc += length;
                        return seg;
                      });

                      return (
                        <>
                          <div className="home-ring-svg-wrap">
                            <svg
                              width={160}
                              height={160}
                              viewBox="0 0 160 160"
                              aria-label={t(locale, "overview.storageHealth")}
                            >
                              <circle
                                cx={80}
                                cy={80}
                                r={radius}
                                fill="none"
                                stroke="var(--bg-input)"
                                strokeWidth={14}
                              />
                              {segments.map((seg) =>
                                seg.length > 0.5 ? (
                                  <circle
                                    key={seg.root}
                                    cx={80}
                                    cy={80}
                                    r={radius}
                                    fill="none"
                                    stroke={seg.color}
                                    strokeWidth={14}
                                    strokeLinecap="butt"
                                    strokeDasharray={`${Math.max(0, seg.length - 1.5)} ${circumference}`}
                                    strokeDashoffset={-seg.offset}
                                    transform="rotate(-90 80 80)"
                                  />
                                ) : null,
                              )}
                            </svg>
                            <div className="home-ring-center">
                              <span className="num text-[22px] font-bold leading-none">
                                {storageTotals.usedPct.toFixed(1)}%
                              </span>
                              <span className="text-[10.5px] mt-1" style={{ color: "var(--text-muted)" }}>
                                {t(locale, "overview.usedSpace")}
                              </span>
                            </div>
                          </div>

                          <div className="home-ring-stats">
                            <div className="home-ring-stat">
                              <span className="text-[10.5px] uppercase tracking-wider font-semibold" style={{ color: "var(--text-muted)" }}>
                                {t(locale, "overview.usedSpace")}
                              </span>
                              <span className="num text-[15px] font-bold" style={{ color: "var(--accent-text)", textAlign: "left" }}>
                                {formatBytes(storageTotals.used, unit)}
                              </span>
                            </div>
                            <div className="home-ring-stat">
                              <span className="text-[10.5px] uppercase tracking-wider font-semibold" style={{ color: "var(--text-muted)" }}>
                                {t(locale, "overview.freeSpace")}
                              </span>
                              <span className="num text-[15px] font-bold" style={{ color: "var(--status-ok-text)", textAlign: "left" }}>
                                {formatBytes(storageTotals.free, unit)}
                              </span>
                            </div>
                          </div>

                          {segments.length > 0 && (
                            <div className="home-ring-legend">
                              {segments.map((seg) => (
                                <span key={seg.root} className="inline-flex items-center gap-1.5 text-[11.5px] num">
                                  <span
                                    style={{
                                      width: 8,
                                      height: 8,
                                      borderRadius: 999,
                                      background: seg.color,
                                      flexShrink: 0,
                                    }}
                                  />
                                  <span style={{ color: "var(--text-secondary)" }}>{seg.root}</span>
                                  <strong style={{ fontWeight: 600 }}>{formatBytes(seg.used, unit)}</strong>
                                </span>
                              ))}
                            </div>
                          )}
                        </>
                      );
                    })()}
                  </div>
                </section>
              </div>

              {/* Lower Balanced Command Deck: Quick Tools + Safety & Shortcuts */}
              <div className="home-grid">
                <section className="home-panel">
                  <div className="home-panel-head">
                    <span className="home-panel-title">{t(locale, "overview.quickTools")}</span>
                  </div>

                  <div className="overview-workbench-list" style={{ border: "none", borderRadius: 0 }}>
                    <button
                      type="button"
                      className="overview-workbench-row"
                      onClick={() => {
                        useAppStore.getState().setActiveView("devSweeper");
                        const target =
                          selectedTargets.length > 0
                            ? selectedTargets
                            : drives.length > 0
                              ? [drives[0].root]
                              : [];
                        if (target.length > 0) {
                          void handleScan(target);
                        } else {
                          void handlePickFolder();
                        }
                      }}
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <span
                          className="overview-tool-icon"
                          style={{ background: "var(--status-ok-bg)", color: "var(--status-ok-text)" }}
                        >
                          <Sparkles size={16} />
                        </span>
                        <div className="min-w-0">
                          <div className="font-semibold text-[13px]">{t(locale, "tab.devSweeper")}</div>
                          <p className="m-0 mt-0.5 text-[11.5px] truncate" style={{ color: "var(--text-secondary)" }}>
                            {t(locale, "overview.tool.devSweeperDesc")}
                          </p>
                        </div>
                      </div>
                      <span
                        className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold shrink-0"
                        style={{ color: "var(--status-ok-text)" }}
                      >
                        {t(locale, "overview.tool.open")} <ArrowRight size={13} />
                      </span>
                    </button>

                    <button
                      type="button"
                      className="overview-workbench-row"
                      onClick={() => {
                        useAppStore.getState().setActiveView("windowsBloat");
                        const target =
                          selectedTargets.length > 0
                            ? selectedTargets
                            : drives.length > 0
                              ? [drives[0].root]
                              : [];
                        if (target.length > 0) {
                          void handleScan(target);
                        } else {
                          void handlePickFolder();
                        }
                      }}
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <span
                          className="overview-tool-icon"
                          style={{ background: "var(--status-warn-bg)", color: "var(--status-warn-text)" }}
                        >
                          <HardDriveDownload size={16} />
                        </span>
                        <div className="min-w-0">
                          <div className="font-semibold text-[13px]">
                            {isMac ? t(locale, "tab.systemBloat") : t(locale, "tab.windowsBloat")}
                          </div>
                          <p className="m-0 mt-0.5 text-[11.5px] truncate" style={{ color: "var(--text-secondary)" }}>
                            {isMac
                              ? t(locale, "overview.tool.bloatDescMacos")
                              : t(locale, "overview.tool.bloatDesc")}
                          </p>
                        </div>
                      </div>
                      <span
                        className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold shrink-0"
                        style={{ color: "var(--status-warn-text)" }}
                      >
                        {t(locale, "overview.tool.open")} <ArrowRight size={13} />
                      </span>
                    </button>

                    <button
                      type="button"
                      className="overview-workbench-row"
                      onClick={() => {
                        useAppStore.getState().setActiveView("duplicates");
                        const target =
                          selectedTargets.length > 0
                            ? selectedTargets
                            : drives.length > 0
                              ? [drives[0].root]
                              : [];
                        if (target.length > 0) {
                          void handleScan(target);
                        } else {
                          void handlePickFolder();
                        }
                      }}
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <span
                          className="overview-tool-icon"
                          style={{ background: "var(--accent-subtle)", color: "var(--accent-text)" }}
                        >
                          <CopyCheck size={16} />
                        </span>
                        <div className="min-w-0">
                          <div className="font-semibold text-[13px]">{t(locale, "tab.duplicates")}</div>
                          <p className="m-0 mt-0.5 text-[11.5px] truncate" style={{ color: "var(--text-secondary)" }}>
                            {platform.dedupStrategy === "apfsClone"
                              ? t(locale, "overview.tool.duplicatesDescMacos")
                              : t(locale, "overview.tool.duplicatesDesc")}
                          </p>
                        </div>
                      </div>
                      <span
                        className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold shrink-0"
                        style={{ color: "var(--accent-text)" }}
                      >
                        {t(locale, "overview.tool.open")} <ArrowRight size={13} />
                      </span>
                    </button>
                  </div>
                </section>

                <section className="home-panel">
                  <div className="home-panel-head">
                    <span className="home-panel-title">{t(locale, "overview.safetyAndKeys")}</span>
                  </div>

                  <div className="p-3.5 flex flex-col gap-3">
                    <div className="flex flex-col gap-1.5 text-[11.5px]" style={{ color: "var(--text-secondary)" }}>
                      <span className="inline-flex items-center gap-2">
                        <span className="safety-dot" data-tier="safe" />
                        {t(locale, "safety.safe")}
                      </span>
                      <span className="inline-flex items-center gap-2">
                        <span className="safety-dot" data-tier="caution" />
                        {t(locale, "safety.caution")}
                      </span>
                      <span className="inline-flex items-center gap-2">
                        <span className="safety-dot" data-tier="system" />
                        {t(locale, "safety.system")}
                      </span>
                    </div>

                    <div
                      className="grid grid-cols-2 gap-x-4 gap-y-2 pt-3"
                      style={{ borderTop: "1px solid var(--border-subtle)" }}
                    >
                      <div className="overview-shortcut-row">
                        <span className="truncate">{t(locale, "overview.shortcut.filter")}</span>
                        <kbd className="fluent-kbd">{isMacShortcuts ? "⌘F" : "Ctrl+F"}</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span className="truncate">{t(locale, "overview.shortcut.upParent")}</span>
                        <kbd className="fluent-kbd">{isMacShortcuts ? "⌘↑" : "Alt+↑"}</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span className="truncate">{t(locale, "overview.shortcut.rescan")}</span>
                        <kbd className="fluent-kbd">{isMacShortcuts ? "⌘R" : "F5"}</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span className="truncate">{t(locale, "overview.shortcut.settings")}</span>
                        <kbd className="fluent-kbd">{isMacShortcuts ? "⌘," : "Ctrl+,"}</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span className="truncate">
                          {platform.trashName === "Trash"
                            ? t(locale, "overview.shortcut.trash")
                            : t(locale, "overview.shortcut.recycle")}
                        </span>
                        <kbd className="fluent-kbd">Del</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span className="truncate">{t(locale, "overview.shortcut.permanent")}</span>
                        <kbd className="fluent-kbd">Shift+Del</kbd>
                      </div>
                    </div>
                  </div>
                </section>
              </div>
            </div>
          </div>
        ) : activeTab.status === "scanning" ? (
          <div className="flex flex-1 flex-col items-center justify-center px-6 py-8">
            <h1 className="sr-only">cuadisk</h1>
            <div
              className="flex w-full max-w-lg flex-col gap-3 rounded p-4"
              style={{
                background: "var(--bg-surface-alt)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 font-semibold">
                  <span className="status-dot" data-state="scanning" />
                  <span>{t(locale, "scan.inProgress", { target: activeTab.label })}</span>
                </div>
                <span className="fluent-badge fluent-badge-accent">
                  {formatScanMode(activeTab.mode)}
                </span>
              </div>

              <div className="grid grid-cols-4 gap-2">
                <div
                  className="rounded px-2 py-1.5"
                  style={{ background: "var(--bg-input)", border: "1px solid var(--border-subtle)" }}
                >
                  <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                    {t(locale, "scan.files")}
                  </div>
                  <div className="num text-xs font-semibold" style={{ textAlign: "left" }}>
                    {formatCount(activeTab.progress?.filesScanned ?? 0)}
                  </div>
                </div>
                <div
                  className="rounded px-2 py-1.5"
                  style={{ background: "var(--bg-input)", border: "1px solid var(--border-subtle)" }}
                >
                  <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                    {t(locale, "scan.folders")}
                  </div>
                  <div className="num text-xs font-semibold" style={{ textAlign: "left" }}>
                    {formatCount(activeTab.progress?.foldersScanned ?? 0)}
                  </div>
                </div>
                <div
                  className="rounded px-2 py-1.5"
                  style={{ background: "var(--bg-input)", border: "1px solid var(--border-subtle)" }}
                >
                  <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                    {t(locale, "scan.scanned")}
                  </div>
                  <div className="num text-xs font-semibold" style={{ textAlign: "left" }}>
                    {formatBytes(activeTab.progress?.bytesScanned ?? 0, unit)}
                  </div>
                </div>
                <div
                  className="rounded px-2 py-1.5"
                  style={{ background: "var(--bg-input)", border: "1px solid var(--border-subtle)" }}
                >
                  <div style={{ fontSize: 10, color: "var(--text-muted)" }}>
                    {t(locale, "scan.elapsed")}
                  </div>
                  <div className="num text-xs font-semibold" style={{ textAlign: "left" }}>
                    {formatDuration(activeTab.progress?.elapsedMs ?? activeTab.elapsedMs)}
                  </div>
                </div>
              </div>

              {activeTab.progress && activeTab.progress.topChildren.length > 0 && (
                <div className="flex flex-col gap-1">
                  <div style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
                    {t(locale, "scan.topBranches")}
                  </div>
                  {activeTab.progress.topChildren.slice(0, 6).map((child) => {
                    const maxBytes = activeTab.progress?.topChildren[0]?.bytes || 1;
                    const pct = Math.min(100, (child.bytes / maxBytes) * 100);
                    return (
                      <div key={child.name} className="flex items-center gap-2 text-[11px]">
                        <span
                          className="overflow-hidden text-ellipsis whitespace-nowrap"
                          style={{ width: 150 }}
                        >
                          {child.name}
                        </span>
                        <div className="fluent-capacity-track flex-1">
                          <div className="fluent-capacity-fill" style={{ width: `${pct}%` }} />
                        </div>
                        <span className="num" style={{ width: 72, color: "var(--text-secondary)" }}>
                          {formatBytes(child.bytes, unit)}
                        </span>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        ) : activeTab.status === "error" || activeTab.status === "cancelled" ? (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 py-8">
            <h1 className="sr-only">cuadisk</h1>
            {activeTab.status === "cancelled" && (
              <span className="fluent-badge fluent-badge-warn">
                {t(locale, "status.incompleteScan")}
              </span>
            )}
            <div className="text-sm font-semibold" style={{ color: "var(--status-danger)" }}>
              {t(locale, activeTab.status === "cancelled" ? "scan.cancelled" : "scan.failed")}
            </div>
            {activeTab.errorMessage && (
              <div
                className="text-xs text-center max-w-lg"
                style={{ color: "var(--text-muted)", fontFamily: "var(--font-mono)" }}
              >
                {activeTab.errorMessage}
              </div>
            )}
            <div className="flex items-center gap-2 pt-1">
              <button
                type="button"
                className="fluent-btn fluent-btn-primary"
                onClick={() => {
                  if (activeTab.isSsh || activeTab.mode === "ssh") {
                    setSshModalOpen(true);
                  } else if (activeTab.targets.length > 0) {
                    void handleCloseTab(activeTab.id, activeTab.scanId).then(() =>
                      handleScan(activeTab.targets),
                    );
                  }
                }}
              >
                <RotateCw size={12} />
                {t(locale, "scan.retry")}
              </button>
              <button
                type="button"
                className="fluent-btn"
                onClick={() => void handleCloseTab(activeTab.id, activeTab.scanId)}
              >
                <X size={12} />
                {t(locale, "scan.closeTab")}
              </button>
            </div>
          </div>
        ) : (
          <div className="flex flex-1 flex-col min-h-0 min-w-0 overflow-hidden">
            <h1 className="sr-only">cuadisk</h1>
            {showFdaBanner && (
              <div
                role="status"
                aria-label={t(locale, "fda.ready")}
                className="macos-fda-banner"
              >
                <div className="flex items-center gap-2 min-w-0">
                  <ShieldAlert size={13} className="shrink-0" />
                  <span className="truncate">
                    {t(locale, "fda.accessDeniedTip", {
                      count: formatCount(activeAccessDenied),
                    })}
                  </span>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    className="fluent-btn fluent-btn-warn"
                    style={{ height: 22, padding: "0 8px", fontSize: 11 }}
                    onClick={() => void handleOpenDiskAccess()}
                  >
                    {t(locale, "fda.grantCta")}
                  </button>
                  <button
                    type="button"
                    className="fluent-btn"
                    style={{ height: 22, padding: "0 8px", fontSize: 11 }}
                    onClick={() => void handleRecheckDiskAccess()}
                  >
                    <RotateCw size={11} />
                    {t(locale, "fda.recheck")}
                  </button>
                  <button
                    type="button"
                    className="fluent-tab-close"
                    style={{ color: "inherit" }}
                    aria-label="Dismiss Full Disk Access notice"
                    onClick={() => setDismissedFdaScanId(activeTab.scanId)}
                  >
                    <X size={12} />
                  </button>
                </div>
              </div>
            )}
            <ScopeBar tab={activeTab} />

            <div ref={splitContainerRef} className="fluent-split">
              <div
                className="fluent-split-left"
                style={rightPaneOpen ? { width: leftPaneWidth } : { flex: 1, width: "100%" }}
              >
                <div className="flex-1 min-h-0 flex flex-col">
                  <FolderTree
                    key={activeTab.scanId}
                    tabId={activeTab.id}
                    scanId={activeTab.scanId}
                    rootId={activeTab.summary?.rootId ?? 0}
                    rootLabel={activeTab.rootPath || activeTab.label}
                    compareOverlay={activeTab.compareResult?.entries}
                  />
                </div>
                <DrivesMiniDock
                  onSelectDrive={(root) => {
                    const existing = useAppStore
                      .getState()
                      .tabs.find(
                        (tb) =>
                          !tb.isSnapshot &&
                          !tb.isSsh &&
                          tb.mode !== "ssh" &&
                          normalizePathKey(tb.rootPath) === normalizePathKey(root),
                      );
                    if (existing) {
                      useAppStore.getState().setActiveTab(existing.id);
                    } else {
                      useAppStore.getState().setSelectedTargets([root]);
                      void handleScan([root]);
                    }
                  }}
                />
              </div>

              {rightPaneOpen && (
                <>
                  <div
                    role="separator"
                    aria-orientation="vertical"
                    aria-label="Resize folder tree"
                    tabIndex={0}
                    className="fluent-splitter"
                    data-dragging={draggingSplit}
                    onMouseDown={handleSplitterMouseDown}
                    onKeyDown={(e) => {
                      if (e.key === "ArrowLeft") {
                        e.preventDefault();
                        setLeftPaneWidth((w) => Math.max(MIN_LEFT_PANE_PX, w - 20));
                      } else if (e.key === "ArrowRight") {
                        e.preventDefault();
                        setLeftPaneWidth((w) => Math.min(MAX_LEFT_PANE_PX, w + 20));
                      }
                    }}
                  />

                  <RightWorkspace
                    tabId={activeTab.id}
                    scanId={activeTab.scanId}
                    scopeNodeId={activeTab.activeScopeId}
                    rootId={activeTab.summary?.rootId ?? 0}
                  />
                </>
              )}
            </div>

            {treemapDockOpen && activeView !== "charts" && (
              <BottomTreemapDock
                tabId={activeTab.id}
                scanId={activeTab.scanId}
                scopeNodeId={activeTab.activeScopeId}
                rootId={activeTab.summary?.rootId ?? 0}
                scopePath={
                  activeTab.scopePaths[activeTab.activeScopeId] ??
                  activeTab.rootPath ??
                  activeTab.label
                }
              />
            )}
          </div>
        )}
      </main>

      <StagingCollector />

      <StatusBar onClearFilter={(scanId) => void handleClearFilter(scanId)} />

      <SettingsModal open={settingsOpen} onClose={() => setSettingsOpen(false)} />

      <AboutModal
        open={aboutModalTab !== null}
        initialTab={aboutModalTab ?? "about"}
        onClose={() => setAboutModalTab(null)}
        onOpenSettings={() => setSettingsOpen(true)}
      />

      <SshConnectModal
        open={sshModalOpen}
        onClose={() => setSshModalOpen(false)}
        onConnect={handleSshScan}
      />
    </div>
  );
}
