import { useCallback, useEffect, useRef, useState } from "react";
import {
  BarChart3,
  Clock,
  FileText,
  FolderOpen,
  FolderTree,
  HardDrive,
  PieChart,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import { ScanTabs } from "./components/ScanTabs";
import { StatusBar } from "./components/StatusBar";
import { Toolbar } from "./components/Toolbar";
import { formatBytes, formatCount, formatDuration, formatScanMode } from "./lib/format";
import { t } from "./lib/i18n";
import {
  cancelScan,
  clearTreeFilter,
  closeScan,
  getDrives,
  isElevated as fetchIsElevated,
  isTauriRuntime,
  onOpsProgress,
  onScanComplete,
  onScanError,
  onScanProgress,
  pickFolder,
  relaunchAsAdmin,
  rescanBranch,
  startScan,
} from "./lib/ipc";
import { getActiveTab, useAppStore } from "./store/appStore";
import type { ViewTab } from "./types/api";

const VIEW_TABS: Array<{ id: ViewTab; labelKey: string; Icon: typeof FolderTree }> = [
  { id: "details", labelKey: "tab.details", Icon: FolderTree },
  { id: "fileView", labelKey: "tab.fileView", Icon: FileText },
  { id: "charts", labelKey: "tab.charts", Icon: PieChart },
  { id: "extensions", labelKey: "tab.extensions", Icon: BarChart3 },
  { id: "age", labelKey: "tab.age", Icon: Clock },
  { id: "search", labelKey: "tab.search", Icon: Search },
  { id: "devSweeper", labelKey: "tab.devSweeper", Icon: Sparkles },
];

function capacityLevel(percentUsed: number): "ok" | "warn" | "danger" {
  if (percentUsed >= 90) return "danger";
  if (percentUsed >= 75) return "warn";
  return "ok";
}

export default function App() {
  const theme = useAppStore((s) => s.theme);
  const locale = useAppStore((s) => s.locale);
  const drives = useAppStore((s) => s.drives);
  const selectedTargets = useAppStore((s) => s.selectedTargets);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const activeView = useAppStore((s) => s.activeView);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const toastError = useAppStore((s) => s.toastError);
  const setToastError = useAppStore((s) => s.setToastError);
  const activeTab = useAppStore(getActiveTab);

  const [dropdownOpenSignal, setDropdownOpenSignal] = useState(0);
  const opClearTimerRef = useRef<number | null>(null);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
  }, [theme]);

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

    Promise.all([
      onScanProgress((ev) => useAppStore.getState().updateScanProgress(ev)),
      onScanComplete((summary) => useAppStore.getState().completeScan(summary)),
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
        const scanId = await startScan(targets, true, []);
        useAppStore.getState().openScanTab({ scanId, targets });
      } catch (err) {
        useAppStore.getState().setToastError(String(err));
      }
    },
    [selectedTargets],
  );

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
      store.setTabFilter(scanId, null);
      store.setTabSummary(scanId, summary);
    } catch (err) {
      useAppStore.getState().setToastError(String(err));
    }
  }, []);

  const currentViewMeta = VIEW_TABS.find((tab) => tab.id === activeView) ?? VIEW_TABS[0];

  return (
    <div className="fluent-shell">
      <Toolbar
        onScan={(targets) => void handleScan(targets)}
        onStop={(scanId) => void handleStop(scanId)}
        onRescan={(scanId) => void handleRescan(scanId)}
        onPickFolder={() => void handlePickFolder()}
        onRelaunchAdmin={() => void handleRelaunchAdmin()}
        dropdownOpenSignal={dropdownOpenSignal}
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
          <div className="flex flex-1 flex-col items-center justify-center px-6 py-8">
            <div style={{ width: "100%", maxWidth: 680 }}>
              <div className="mb-4 flex items-end justify-between gap-4">
                <div>
                  <h1 className="m-0 text-xl font-semibold tracking-tight">cuadisk</h1>
                  <p className="m-0 mt-0.5 text-xs" style={{ color: "var(--text-muted)" }}>
                    {t(locale, "app.tagline")}
                  </p>
                </div>
                <button
                  type="button"
                  className="fluent-btn"
                  onClick={() => void handlePickFolder()}
                >
                  <FolderOpen size={13} />
                  {t(locale, "action.browseFolder")}
                </button>
              </div>

              <div
                className="mb-2 text-xs font-medium"
                style={{ color: "var(--text-secondary)" }}
              >
                {t(locale, "empty.title")}
              </div>

              {drives.length > 0 ? (
                <div className="grid grid-cols-2 gap-2">
                  {drives.map((drive) => {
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
                          <span className="flex items-center gap-1.5 font-semibold">
                            <HardDrive size={14} style={{ color: "var(--accent-text)" }} />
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
                          style={{ fontSize: 11, color: "var(--text-muted)" }}
                        >
                          <span className="num" style={{ textAlign: "left" }}>
                            {t(locale, "toolbar.freeOf", {
                              free: formatBytes(drive.freeBytes, unit),
                              total: formatBytes(drive.totalBytes, unit),
                            })}
                          </span>
                          <span className="num">{usedPct.toFixed(0)}%</span>
                        </div>
                      </button>
                    );
                  })}
                </div>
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

              <p className="mt-3 text-[11px]" style={{ color: "var(--text-muted)" }}>
                {t(locale, "empty.subtitle")}
              </p>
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
          <div className="flex flex-1 flex-col items-center justify-center gap-2 px-6 py-8">
            <h1 className="sr-only">cuadisk</h1>
            <div className="text-sm font-semibold" style={{ color: "var(--status-danger)" }}>
              {t(locale, activeTab.status === "cancelled" ? "scan.cancelled" : "scan.failed")}
            </div>
            {activeTab.errorMessage && (
              <div className="text-xs" style={{ color: "var(--text-muted)" }}>
                {activeTab.errorMessage}
              </div>
            )}
          </div>
        ) : (
          <div className="flex flex-1 flex-col min-h-0">
            <h1 className="sr-only">cuadisk</h1>
            <div className="fluent-viewbar" role="tablist" aria-label="Analysis views">
              {VIEW_TABS.map(({ id, labelKey, Icon }) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={activeView === id}
                  className="fluent-viewtab"
                  data-active={activeView === id}
                  onClick={() => setActiveView(id)}
                >
                  <Icon size={12} />
                  {t(locale, labelKey)}
                </button>
              ))}
            </div>

            <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6">
              <div className="text-xs font-semibold" style={{ color: "var(--text-primary)" }}>
                {t(locale, "scan.scopeRoot")}: {activeTab.rootPath}
              </div>
              <div className="num text-xs" style={{ color: "var(--text-secondary)" }}>
                {formatBytes(
                  activeTab.summary
                    ? sizeMode === "allocated"
                      ? activeTab.summary.totalAllocatedBytes
                      : activeTab.summary.totalLogicalBytes
                    : 0,
                  unit,
                )}{" "}
                · {t(locale, "status.files", { count: formatCount(activeTab.summary?.totalFiles ?? 0) })}{" "}
                ·{" "}
                {t(locale, "status.folders", {
                  count: formatCount(activeTab.summary?.totalFolders ?? 0),
                })}
              </div>
              <div className="text-[11px]" style={{ color: "var(--text-muted)" }}>
                {t(locale, "scan.readyPlaceholder", { view: t(locale, currentViewMeta.labelKey) })}
              </div>
            </div>
          </div>
        )}
      </main>

      <StatusBar onClearFilter={(scanId) => void handleClearFilter(scanId)} />
    </div>
  );
}
