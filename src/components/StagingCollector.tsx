import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  Cloud,
  File as FileIcon,
  Folder,
  FolderOpen,
  Layers,
  Trash2,
  X,
} from "lucide-react";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { deleteNodes, getDrives, isTauriRuntime, openExplorer } from "../lib/ipc";
import { isDescendantPath, normalizePathKey } from "../lib/path";
import { analyzeStagedItems, assessPathSafety } from "../lib/safety";
import { getActiveTab, useAppStore, type StagedCleanupItem } from "../store/appStore";
import { NODE_FLAGS, type DeleteMode } from "../types/api";
import { ConfirmDeleteModal } from "./ContextMenu";

export const COLLECTOR_DRAG_MIME = "application/x-cuadisk-staged";

export function encodeStagedDragPayload(items: StagedCleanupItem[]): string {
  return JSON.stringify(items);
}

export function decodeStagedDragPayload(raw: string): StagedCleanupItem[] {
  try {
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (it): it is StagedCleanupItem =>
        Boolean(it) &&
        typeof it.scanId === "string" &&
        typeof it.path === "string" &&
        typeof it.name === "string" &&
        typeof it.bytes === "number",
    );
  } catch {
    return [];
  }
}

export function StagingCollector() {
  const locale = useAppStore((s) => s.locale);
  const unit = useAppStore((s) => s.unit);
  const platform = useAppStore((s) => s.platform);
  const activeTab = useAppStore(getActiveTab);
  const stagedItems = useAppStore((s) => s.stagedItems);
  const stagedExpanded = useAppStore((s) => s.stagedExpanded);
  const stageItems = useAppStore((s) => s.stageItems);
  const unstageItem = useAppStore((s) => s.unstageItem);
  const clearStagedItems = useAppStore((s) => s.clearStagedItems);
  const setStagedExpanded = useAppStore((s) => s.setStagedExpanded);
  const setToastError = useAppStore((s) => s.setToastError);
  const setActiveOp = useAppStore((s) => s.setActiveOp);

  const openLocationLabel =
    platform.fileManagerName === "Finder"
      ? t(locale, "collector.revealFinder")
      : t(locale, "collector.openLocation");
  const cloudBlockedLabel =
    platform.fileManagerName === "Finder"
      ? t(locale, "collector.cloudBlockedMacos")
      : t(locale, "collector.cloudBlocked");

  const [dragOver, setDragOver] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmPermanent, setConfirmPermanent] = useState(false);

  const tabs = useAppStore((s) => s.tabs);
  const analysis = useMemo(() => analyzeStagedItems(stagedItems), [stagedItems]);
  const { hasSshItems, hasLockedSshItems } = useMemo(() => {
    let ssh = false;
    let locked = false;
    for (const item of stagedItems) {
      const tab = tabs.find((tb) => tb.scanId === item.scanId);
      if (tab && (tab.mode === "ssh" || tab.isSsh)) {
        ssh = true;
        if (tab.sshReadOnly ?? true) {
          locked = true;
        }
      }
    }
    return { hasSshItems: ssh, hasLockedSshItems: locked };
  }, [stagedItems, tabs]);

  // Close the Review drawer on Esc (unless permanent confirm modal is open)
  useEffect(() => {
    if (!stagedExpanded || confirmPermanent) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setStagedExpanded(false);
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [confirmPermanent, setStagedExpanded, stagedExpanded]);

  const runBatchDelete = useCallback(
    async (mode: DeleteMode) => {
      if (busy || analysis.deletableItems.length === 0) return;
      setBusy(true);
      setActiveOp({
        opId: "collector-batch",
        scanId: analysis.deletableItems[0]?.scanId ?? "",
        operation: "delete",
        processed: 0,
        total: analysis.deletableItems.length,
        freedBytes: 0,
        currentPath: analysis.deletableItems[0]?.path ?? "",
      });

      // Group ancestor-deduplicated, non-cloud items by scanId
      const byScan = new Map<string, StagedCleanupItem[]>();
      for (const item of analysis.deletableItems) {
        const list = byScan.get(item.scanId) ?? [];
        list.push(item);
        byScan.set(item.scanId, list);
      }

      const failedPaths = new Set<string>();
      const errors: string[] = [];

      try {
        const store = useAppStore.getState();
        for (const [scanId, items] of byScan.entries()) {
          const nodeIds: number[] = [];
          const extraPaths: string[] = [];
          for (const it of items) {
            if (it.nodeId !== null && it.nodeId !== undefined) {
              nodeIds.push(it.nodeId);
            } else {
              extraPaths.push(it.path);
            }
          }

          const res = await deleteNodes({
            scanId,
            nodeIds,
            extraPaths,
            mode,
          });
          for (const [errPath, msg] of res.report.errors) {
            failedPaths.add(normalizePathKey(errPath));
            errors.push(`${errPath}: ${msg}`);
          }

          const tab = store.tabs.find((tb) => tb.scanId === scanId);
          if (tab) {
            if (res.summary) {
              store.setTabSummary(tab.id, res.summary);
            }
            store.bumpDataVersion(tab.id);
          }
        }

        // Remove succeeded items (and any children covered by them); keep failed or cloud-protected items visible
        for (const it of stagedItems) {
          const flags = it.flags ?? 0;
          if ((flags & NODE_FLAGS.CLOUD_OFFLINE) !== 0) {
            continue;
          }
          const norm = normalizePathKey(it.path);
          const coveredParentFailed = Array.from(failedPaths).some(
            (fp) => norm === fp || isDescendantPath(fp, norm),
          );
          if (!coveredParentFailed) {
            unstageItem(it.path);
          }
        }

        // Re-measure actual free disk space after cleanup completes
        if (isTauriRuntime()) {
          try {
            const refreshedDrives = await getDrives();
            useAppStore.getState().setDrives(refreshedDrives);
          } catch {
            // Non-fatal drive refresh error
          }
        }

        if (errors.length > 0) {
          setToastError(errors.slice(0, 3).join(" · "));
        }
      } catch (err) {
        setToastError(err instanceof Error ? err.message : String(err));
      } finally {
        setBusy(false);
        setConfirmPermanent(false);
        setActiveOp(null);
      }
    },
    [analysis.deletableItems, busy, setActiveOp, setToastError, stagedItems, unstageItem],
  );

  // Only show the dock when a scan tab is open or items are already staged
  if (!activeTab && stagedItems.length === 0) {
    return null;
  }

  return (
    <section
      className="fluent-collector"
      data-drag-over={dragOver}
      aria-label={t(locale, "collector.title")}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes(COLLECTOR_DRAG_MIME)) {
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
          if (!dragOver) setDragOver(true);
        }
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setDragOver(false);
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        setDragOver(false);
        const raw = e.dataTransfer.getData(COLLECTOR_DRAG_MIME);
        if (!raw) return;
        const parsed = decodeStagedDragPayload(raw);
        if (parsed.length > 0) {
          stageItems(parsed);
        }
      }}
    >
      {stagedExpanded && stagedItems.length > 0 && (
        <div
          className="fluent-collector-tray"
          role="region"
          aria-label={t(locale, "collector.review", { count: stagedItems.length })}
        >
          <div className="fluent-collector-notice-bar">
            <span style={{ color: "var(--text-secondary)" }}>
              {t(locale, "collector.estimateNote")}
            </span>
            <div className="flex flex-wrap items-center gap-2">
              {analysis.coveredByMap.size > 0 && (
                <span className="fluent-badge fluent-badge-accent">
                  {t(locale, "collector.ancestorNotice")}
                </span>
              )}
              {analysis.hasCloudItems && (
                <span className="fluent-badge fluent-badge-warn">
                  <Cloud size={11} />
                  {t(locale, "collector.cloudNotice", { count: analysis.cloudCount })}
                </span>
              )}
              {analysis.hasHardlinkItems && (
                <span className="fluent-badge fluent-badge-warn">
                  <AlertTriangle size={11} />
                  {t(locale, "collector.hardlinkNotice")}
                </span>
              )}
            </div>
          </div>

          {stagedItems.map((item) => {
            const norm = normalizePathKey(item.path);
            const coveredBy = analysis.coveredByMap.get(norm);
            const isCloud = ((item.flags ?? 0) & NODE_FLAGS.CLOUD_OFFLINE) !== 0;
            const itemTab = tabs.find((tb) => tb.scanId === item.scanId);
            const isItemSsh = Boolean(
              itemTab
                ? itemTab.mode === "ssh" || itemTab.isSsh
                : activeTab && (activeTab.mode === "ssh" || activeTab.isSsh),
            );
            const safety = assessPathSafety({
              name: item.name,
              path: item.path,
              isDir: item.isDir,
              flags: item.flags,
              extension: item.extension,
            });
            const consequenceText = t(
              locale,
              safety?.consequenceKey ?? "safety.consequence.general",
            );

            return (
              <div
                key={item.path}
                className="fluent-collector-row"
                data-covered={Boolean(coveredBy)}
                data-cloud={isCloud}
              >
                <div className="flex items-start gap-2 min-w-0 flex-1">
                  <span className="mt-0.5 flex-shrink-0">
                    {isCloud ? (
                      <Cloud size={13} style={{ color: "var(--accent-text)" }} />
                    ) : item.isDir ? (
                      <Folder size={13} style={{ color: "var(--accent-text)" }} />
                    ) : (
                      <FileIcon size={13} style={{ color: "var(--text-secondary)" }} />
                    )}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2 flex-wrap">
                      {safety && (
                        <span
                          className="safety-dot"
                          data-tier={safety.tier}
                          title={t(locale, safety.reasonKey)}
                        />
                      )}
                      <span className="font-semibold text-[12px] truncate" style={{ maxWidth: 220 }}>
                        {item.name}
                      </span>
                      <span
                        className="truncate text-[11px]"
                        style={{
                          color: "var(--text-muted)",
                          fontFamily: "var(--font-mono)",
                          maxWidth: 360,
                        }}
                        title={item.path}
                      >
                        {item.path}
                      </span>
                      {coveredBy && (
                        <span className="fluent-badge fluent-badge-accent">
                          {t(locale, "collector.coveredBy", { parent: coveredBy })}
                        </span>
                      )}
                      {isCloud && (
                        <span className="fluent-badge fluent-badge-warn">
                          {cloudBlockedLabel}
                        </span>
                      )}
                    </div>
                    <div
                      className="text-[11px] mt-0.5"
                      style={{ color: "var(--text-secondary)" }}
                    >
                      {consequenceText}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-2 flex-shrink-0">
                  <span
                    className="num text-[11.5px]"
                    style={{
                      width: 80,
                      color: coveredBy ? "var(--text-muted)" : "var(--text-primary)",
                      textDecoration: coveredBy ? "line-through" : "none",
                    }}
                  >
                    {formatBytes(item.bytes, unit)}
                  </span>
                  {!isItemSsh && (
                    <button
                      type="button"
                      className="fluent-btn fluent-btn-icon"
                      style={{ width: 22, height: 22 }}
                      title={openLocationLabel}
                      aria-label={openLocationLabel}
                      onClick={() => {
                        if (isTauriRuntime()) {
                          void openExplorer(item.path);
                        }
                      }}
                    >
                      <FolderOpen size={11} />
                    </button>
                  )}
                  <button
                    type="button"
                    className="fluent-tab-close"
                    aria-label={t(locale, "collector.removeItem", { name: item.name })}
                    disabled={busy}
                    onClick={() => unstageItem(item.path)}
                  >
                    <X size={12} />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      <div className="fluent-collector-bar">
        <div className="flex items-center gap-2.5 min-w-0">
          <button
            type="button"
            className="fluent-btn fluent-btn-ghost"
            style={{ height: 24, padding: "0 6px", gap: 6 }}
            disabled={stagedItems.length === 0}
            aria-label={
              stagedExpanded ? t(locale, "collector.collapse") : t(locale, "collector.expand")
            }
            onClick={() => setStagedExpanded(!stagedExpanded)}
          >
            <Layers size={13} style={{ color: "var(--accent)" }} />
            <span className="font-semibold" style={{ color: "var(--text-primary)" }}>
              {t(locale, "collector.title")}
            </span>
            {stagedItems.length > 0 &&
              (stagedExpanded ? <ChevronDown size={13} /> : <ChevronUp size={13} />)}
          </button>

          {dragOver ? (
            <span className="text-xs font-medium" style={{ color: "var(--accent-text)" }}>
              {t(locale, "collector.dropHint")}
            </span>
          ) : stagedItems.length === 0 ? (
            <span
              className="overflow-hidden text-ellipsis whitespace-nowrap"
              style={{ fontSize: 11.5, color: "var(--text-muted)" }}
            >
              {t(locale, "collector.empty")}
            </span>
          ) : (
            <span className="fluent-badge fluent-badge-accent num">
              {t(locale, "collector.reclaimSummary", {
                count: stagedItems.length,
                size: formatBytes(analysis.deletableBytes, unit),
              })}
            </span>
          )}
        </div>

        {stagedItems.length > 0 && (
          <div className="flex items-center gap-2 flex-shrink-0">
            <button
              type="button"
              className="fluent-btn"
              style={{ height: 24, padding: "0 9px", fontSize: 11.5 }}
              disabled={busy}
              onClick={() => setStagedExpanded(!stagedExpanded)}
            >
              {t(locale, "collector.review", { count: stagedItems.length })}
            </button>

            <button
              type="button"
              className="fluent-btn fluent-btn-ghost"
              style={{ height: 24, padding: "0 8px", fontSize: 11.5 }}
              disabled={busy}
              onClick={() => clearStagedItems()}
            >
              {t(locale, "collector.clear")}
            </button>

            {!hasSshItems && (
              <>
                <button
                  type="button"
                  className="fluent-btn fluent-btn-primary"
                  style={{ height: 24, padding: "0 10px", fontSize: 11.5 }}
                  disabled={busy || analysis.deletableItems.length === 0}
                  onClick={() => void runBatchDelete("recycleBin")}
                >
                  <Trash2 size={12} />
                  {t(
                    locale,
                    platform.trashName === "Trash" ? "collector.trashAll" : "collector.recycleAll",
                    { count: analysis.deletableItems.length },
                  )}
                </button>

                <span className="fluent-divider" style={{ height: 14 }} />
              </>
            )}

            <button
              type="button"
              className="fluent-btn fluent-btn-danger"
              style={{ height: 24, padding: "0 9px", fontSize: 11.5 }}
              disabled={busy || analysis.deletableItems.length === 0 || hasLockedSshItems}
              title={hasLockedSshItems ? t(locale, "ssh.unlockToDeleteHint") : undefined}
              onClick={() => setConfirmPermanent(true)}
            >
              {t(locale, "collector.permanentAll")}
            </button>
          </div>
        )}
      </div>

      {confirmPermanent && (
        <ConfirmDeleteModal
          targets={analysis.deletableItems.map((it) => ({
            nodeId: it.nodeId,
            path: it.path,
            logicalSize: it.bytes,
            allocatedSize: it.bytes,
          }))}
          busy={busy}
          onCancel={() => setConfirmPermanent(false)}
          onConfirm={() => void runBatchDelete("permanent")}
        />
      )}
    </section>
  );
}
