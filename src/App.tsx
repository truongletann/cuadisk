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
  ShieldCheck,
  Sparkles,
  Upload,
  X,
} from "lucide-react";
import appIconUrl from "./assets/app-icon.png";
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
import { formatBytes, formatCount, formatDuration, formatScanMode } from "./lib/format";
import { t } from "./lib/i18n";
import {
  cancelScan,
  clearTreeFilter,
  closeScan,
  getDrives,
  getInitialTargets,
  importCsvScan,
  isElevated as fetchIsElevated,
  isTauriRuntime,
  loadSettings,
  onOpsProgress,
  onScanComplete,
  onScanError,
  onScanProgress,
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

export default function App() {
  const theme = useAppStore((s) => s.theme);
  const density = useAppStore((s) => s.density);
  const rightPaneOpen = useAppStore((s) => s.rightPaneOpen);
  const treemapDockOpen = useAppStore((s) => s.treemapDockOpen);
  const activeView = useAppStore((s) => s.activeView);
  const locale = useAppStore((s) => s.locale);
  const drives = useAppStore((s) => s.drives);
  const isElevated = useAppStore((s) => s.isElevated);
  const selectedTargets = useAppStore((s) => s.selectedTargets);
  const unit = useAppStore((s) => s.unit);
  const toastError = useAppStore((s) => s.toastError);
  const setToastError = useAppStore((s) => s.setToastError);
  const activeTab = useAppStore(getActiveTab);

  const storageTotals = useMemo(() => {
    let total = 0;
    let free = 0;
    for (const d of drives) {
      total += Math.max(0, d.totalBytes);
      free += Math.max(0, d.freeBytes);
    }
    const used = Math.max(0, total - free);
    const usedPct = total > 0 ? Math.min(100, (used / total) * 100) : 0;
    return { total, free, used, usedPct };
  }, [drives]);

  const [dropdownOpenSignal, setDropdownOpenSignal] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [sshModalOpen, setSshModalOpen] = useState(false);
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

    fetchIsElevated()
      .then((elevated) => {
        if (!disposed) store.setIsElevated(elevated);
      })
      .catch(() => {
        // Ignore non-fatal elevation query failure during startup
      });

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
      if (e.altKey && e.key === "ArrowUp" && !e.ctrlKey && !e.metaKey) {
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
        e.key === "F5" &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        !e.shiftKey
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

  return (
    <div className="fluent-shell">
      <Toolbar
        onScan={(targets) => void handleScan(targets)}
        onStop={(scanId) => void handleStop(scanId)}
        onRescan={(scanId) => void handleRescan(scanId)}
        onPickFolder={() => void handlePickFolder()}
        onRelaunchAdmin={() => void handleRelaunchAdmin()}
        onApplyFilter={(scanId, spec) => void handleApplyFilter(scanId, spec)}
        onClearFilter={(scanId) => void handleClearFilter(scanId)}
        onSshClick={() => setSshModalOpen(true)}
        onSettingsClick={() => setSettingsOpen(true)}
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
          <div className="overview-shell">
            <aside className="overview-rail">
              <div className="overview-section-head">
                <span>{t(locale, "overview.localDrives")}</span>
                <span className="num">{drives.length}</span>
              </div>

              <div className="overview-rail-body">
                {drives.length > 0 ? (
                  drives.map((drive) => {
                    const used = Math.max(0, drive.totalBytes - drive.freeBytes);
                    const usedPct =
                      drive.totalBytes > 0 ? Math.min(100, (used / drive.totalBytes) * 100) : 0;

                    return (
                      <button
                        key={drive.root}
                        type="button"
                        className="fluent-drive-tile"
                        onClick={() => {
                          useAppStore.getState().setSelectedTargets([drive.root]);
                          void handleScan([drive.root]);
                        }}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="flex items-center gap-2 font-semibold text-[13px]">
                            <HardDrive size={15} style={{ color: "var(--accent)" }} />
                            <span>{drive.root}</span>
                            {drive.label && (
                              <span
                                className="font-normal overflow-hidden text-ellipsis whitespace-nowrap"
                                style={{ color: "var(--text-secondary)" }}
                              >
                                {drive.label}
                              </span>
                            )}
                          </span>
                          <span className="flex items-center gap-1">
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
                          className="flex items-center justify-between"
                          style={{ fontSize: 11.5, color: "var(--text-secondary)" }}
                        >
                          <span className="num" style={{ textAlign: "left" }}>
                            {t(locale, "overview.usedLabel", { used: formatBytes(used, unit) })}
                          </span>
                          <span className="num" style={{ color: "var(--text-muted)" }}>
                            {t(locale, "toolbar.freeOf", {
                              free: formatBytes(drive.freeBytes, unit),
                              total: formatBytes(drive.totalBytes, unit),
                            })}{" "}
                            · {usedPct.toFixed(0)}%
                          </span>
                        </div>
                      </button>
                    );
                  })
                ) : (
                  <div
                    className="rounded px-3 py-4 text-xs"
                    style={{
                      background: "var(--bg-surface-alt)",
                      border: "1px solid var(--border-subtle)",
                      color: "var(--text-muted)",
                    }}
                  >
                    {t(locale, "empty.noDrives")}
                  </div>
                )}

                <div
                  className="mt-1 flex flex-col gap-2 pt-3"
                  style={{ borderTop: "1px solid var(--border-subtle)" }}
                >
                  {drives.length > 1 && (
                    <button
                      type="button"
                      className="fluent-btn fluent-btn-primary w-full"
                      onClick={() => {
                        const allRoots = drives.map((d) => d.root);
                        useAppStore.getState().setSelectedTargets(allRoots);
                        void handleScan(allRoots);
                      }}
                    >
                      <Layers size={13} />
                      {t(locale, "overview.scanAllDrives")}
                    </button>
                  )}
                  <button
                    type="button"
                    className="fluent-btn w-full"
                    onClick={() => void handlePickFolder()}
                  >
                    <FolderOpen size={13} />
                    {t(locale, "action.browseFolder")}
                  </button>
                  <button
                    type="button"
                    className="fluent-btn w-full"
                    onClick={() => setSshModalOpen(true)}
                  >
                    <Server size={13} style={{ color: "var(--accent-text)" }} />
                    {t(locale, "ssh.modalTitle")}
                  </button>
                  <div className="grid grid-cols-2 gap-1.5">
                    <button
                      type="button"
                      className="fluent-btn w-full"
                      onClick={() => void handleOpenSnapshot()}
                      title={t(locale, "snapshot.open")}
                    >
                      <Camera size={12} />
                      Snapshot
                    </button>
                    <button
                      type="button"
                      className="fluent-btn w-full"
                      onClick={() => void handleImportCsv()}
                      title={t(locale, "export.importCsv")}
                    >
                      <Upload size={12} />
                      CSV
                    </button>
                  </div>
                </div>
              </div>
            </aside>

            <section className="overview-deck">
              <div className="overview-header">
                <div className="flex items-center gap-3">
                  <img
                    src={appIconUrl}
                    alt=""
                    aria-hidden="true"
                    width={40}
                    height={40}
                    style={{ width: 40, height: 40, borderRadius: 10, flexShrink: 0 }}
                  />
                  <div>
                    <h1 className="overview-title">cuadisk</h1>
                    <p className="overview-subtitle">{t(locale, "overview.subtitle")}</p>
                  </div>
                </div>
                <div className="flex items-center gap-2">
                  {drives.length > 0 && (
                    <button
                      type="button"
                      className="fluent-btn fluent-btn-primary"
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
                </div>
              </div>

              <div className="overview-metrics-strip">
                <div className="overview-metric">
                  <div className="overview-metric-label">{t(locale, "overview.totalCapacity")}</div>
                  <div className="overview-metric-val">{formatBytes(storageTotals.total, unit)}</div>
                </div>
                <div className="overview-metric">
                  <div className="overview-metric-label">{t(locale, "overview.usedSpace")}</div>
                  <div className="overview-metric-val" style={{ color: "var(--accent-text)" }}>
                    {formatBytes(storageTotals.used, unit)}
                  </div>
                </div>
                <div className="overview-metric">
                  <div className="overview-metric-label">{t(locale, "overview.freeSpace")}</div>
                  <div className="overview-metric-val" style={{ color: "var(--status-ok-text)" }}>
                    {formatBytes(storageTotals.free, unit)}
                  </div>
                </div>
                <div className="overview-metric">
                  <div className="overview-metric-label">{t(locale, "overview.scanEngine")}</div>
                  <div
                    className="overview-metric-val"
                    style={{
                      color: isElevated ? "var(--status-ok-text)" : "var(--status-warn-text)",
                    }}
                  >
                    {isElevated ? "NTFS MFT" : "Win32 · MFT"}
                  </div>
                </div>
              </div>

              <div className="overview-content">
                {drives.length > 0 && storageTotals.total > 0 && (
                  <div className="overview-storage-bar-card">
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className="text-[11px] font-bold uppercase tracking-wider"
                        style={{ color: "var(--text-muted)" }}
                      >
                        {t(locale, "overview.title")}
                      </span>
                      <span className="num text-xs font-semibold" style={{ color: "var(--accent-text)" }}>
                        {storageTotals.usedPct.toFixed(1)}% ·{" "}
                        {formatBytes(storageTotals.used, unit)} / {formatBytes(storageTotals.total, unit)}
                      </span>
                    </div>
                    <div className="overview-segmented-bar">
                      {drives.map((d, idx) => {
                        const used = Math.max(0, d.totalBytes - d.freeBytes);
                        const segPct = (used / storageTotals.total) * 100;
                        const colors = ["#38bdf8", "#818cf8", "#34d399", "#f59e0b", "#fb7185"];
                        return (
                          <div
                            key={d.root}
                            title={`${d.root} ${d.label ?? ""}: ${formatBytes(used, unit)}`}
                            style={{
                              width: `${Math.max(segPct, 0.5)}%`,
                              background: colors[idx % colors.length],
                              borderRadius: 4,
                            }}
                          />
                        );
                      })}
                    </div>
                    <div className="flex flex-wrap items-center gap-4 text-[11.5px]" style={{ color: "var(--text-secondary)" }}>
                      {drives.map((d, idx) => {
                        const used = Math.max(0, d.totalBytes - d.freeBytes);
                        const colors = ["#38bdf8", "#818cf8", "#34d399", "#f59e0b", "#fb7185"];
                        return (
                          <span key={d.root} className="inline-flex items-center gap-1.5 num">
                            <span
                              style={{
                                width: 8,
                                height: 8,
                                borderRadius: 2,
                                background: colors[idx % colors.length],
                                display: "inline-block",
                              }}
                            />
                            {d.root} {formatBytes(used, unit)}
                          </span>
                        );
                      })}
                    </div>
                  </div>
                )}

                <div>
                  <div
                    className="mb-2.5 text-[11px] font-bold uppercase tracking-wider"
                    style={{ color: "var(--text-muted)" }}
                  >
                    {t(locale, "overview.quickTools")}
                  </div>
                  <div className="overview-workbench-list">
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
                          <div className="font-semibold text-[13px]">{t(locale, "tab.windowsBloat")}</div>
                          <p className="m-0 mt-0.5 text-[11.5px] truncate" style={{ color: "var(--text-secondary)" }}>
                            {t(locale, "overview.tool.bloatDesc")}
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
                            {t(locale, "overview.tool.duplicatesDesc")}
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
                </div>

                <div className="overview-bottom-split">
                  <div className="overview-info-panel">
                    <div
                      className="text-[11px] font-bold uppercase tracking-wider"
                      style={{ color: "var(--text-muted)" }}
                    >
                      {t(locale, "overview.workflowTitle")}
                    </div>
                    <p className="m-0 text-[12px] leading-relaxed" style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "overview.workflowSunburst")}
                    </p>
                    <p className="m-0 text-[12px] leading-relaxed" style={{ color: "var(--text-secondary)" }}>
                      {t(locale, "overview.workflowCollector")}
                    </p>
                  </div>

                  <div className="overview-info-panel">
                    <div
                      className="text-[11px] font-bold uppercase tracking-wider"
                      style={{ color: "var(--text-muted)" }}
                    >
                      {t(locale, "overview.shortcutsTitle")}
                    </div>
                    <div className="flex flex-col gap-2">
                      <div className="overview-shortcut-row">
                        <span>{t(locale, "overview.shortcut.filter")}</span>
                        <kbd className="fluent-kbd">Ctrl + F</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span>{t(locale, "overview.shortcut.upParent")}</span>
                        <kbd className="fluent-kbd">Alt + ↑</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span>{t(locale, "overview.shortcut.rescan")}</span>
                        <kbd className="fluent-kbd">F5</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span>{t(locale, "overview.shortcut.settings")}</span>
                        <kbd className="fluent-kbd">Ctrl + ,</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span>{t(locale, "overview.shortcut.recycle")}</span>
                        <kbd className="fluent-kbd">Del</kbd>
                      </div>
                      <div className="overview-shortcut-row">
                        <span>{t(locale, "overview.shortcut.permanent")}</span>
                        <kbd className="fluent-kbd">Shift + Del</kbd>
                      </div>
                    </div>
                  </div>
                </div>

                <div className="overview-safety-legend">
                  <span className="inline-flex items-center gap-1.5 font-semibold" style={{ color: "var(--text-primary)" }}>
                    <ShieldCheck size={14} style={{ color: "var(--accent)" }} />
                    {t(locale, "safety.heading")}
                  </span>
                  <span className="inline-flex items-center gap-1.5">
                    <span className="safety-dot" data-tier="safe" />
                    {t(locale, "safety.safe")}
                  </span>
                  <span className="inline-flex items-center gap-1.5">
                    <span className="safety-dot" data-tier="caution" />
                    {t(locale, "safety.caution")}
                  </span>
                  <span className="inline-flex items-center gap-1.5">
                    <span className="safety-dot" data-tier="system" />
                    {t(locale, "safety.system")}
                  </span>
                </div>
              </div>
            </section>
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
                          tb.rootPath.replace(/\\+$/, "").toLowerCase() ===
                            root.replace(/\\+$/, "").toLowerCase(),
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

      <SshConnectModal
        open={sshModalOpen}
        onClose={() => setSshModalOpen(false)}
        onConnect={handleSshScan}
      />
    </div>
  );
}
