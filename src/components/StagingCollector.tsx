import { useCallback, useMemo, useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Folder,
  File as FileIcon,
  Layers,
  Trash2,
  X,
} from "lucide-react";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { deleteNodes } from "../lib/ipc";
import { assessPathSafety } from "../lib/safety";
import { getActiveTab, useAppStore, type StagedCleanupItem } from "../store/appStore";
import type { DeleteMode } from "../types/api";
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
      (x): x is StagedCleanupItem =>
        Boolean(x) &&
        typeof x.path === "string" &&
        typeof x.name === "string" &&
        typeof x.scanId === "string" &&
        typeof x.bytes === "number",
    );
  } catch {
    return [];
  }
}

export function StagingCollector() {
  const locale = useAppStore((s) => s.locale);
  const unit = useAppStore((s) => s.unit);
  const stagedItems = useAppStore((s) => s.stagedItems);
  const stagedExpanded = useAppStore((s) => s.stagedExpanded);
  const activeTab = useAppStore((s) => getActiveTab(s));
  const unstageItem = useAppStore((s) => s.unstageItem);
  const clearStagedItems = useAppStore((s) => s.clearStagedItems);
  const setStagedExpanded = useAppStore((s) => s.setStagedExpanded);
  const stageItems = useAppStore((s) => s.stageItems);
  const setToastError = useAppStore((s) => s.setToastError);
  const setActiveOp = useAppStore((s) => s.setActiveOp);

  const [dragOver, setDragOver] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmPermanent, setConfirmPermanent] = useState(false);

  const totalBytes = useMemo(
    () => stagedItems.reduce((acc, it) => acc + Math.max(0, it.bytes), 0),
    [stagedItems],
  );

  const runBatchDelete = useCallback(
    async (mode: DeleteMode) => {
      if (stagedItems.length === 0 || busy) {
        return;
      }
      setBusy(true);
      setToastError(null);

      // Group staged items by scanId so each ScanStore updates cleanly
      const byScan = new Map<string, StagedCleanupItem[]>();
      for (const item of stagedItems) {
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
            failedPaths.add(errPath.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase());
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

        // Remove succeeded items from the collector; keep failed items visible for user review
        for (const it of stagedItems) {
          const norm = it.path.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
          if (!failedPaths.has(norm)) {
            unstageItem(it.path);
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
    [busy, setActiveOp, setToastError, stagedItems, unstageItem],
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
                size: formatBytes(totalBytes, unit),
              })}
            </span>
          )}
        </div>

        {stagedItems.length > 0 && (
          <div className="flex items-center gap-2 flex-shrink-0">
            <button
              type="button"
              className="fluent-btn fluent-btn-ghost"
              style={{ height: 24, padding: "0 8px", fontSize: 11.5 }}
              disabled={busy}
              onClick={() => clearStagedItems()}
            >
              {t(locale, "collector.clear")}
            </button>

            <button
              type="button"
              className="fluent-btn fluent-btn-primary"
              style={{ height: 24, padding: "0 10px", fontSize: 11.5 }}
              disabled={busy}
              onClick={() => void runBatchDelete("recycleBin")}
            >
              <Trash2 size={12} />
              {t(locale, "collector.recycleAll", { count: stagedItems.length })}
            </button>

            <span className="fluent-divider" style={{ height: 14 }} />

            <button
              type="button"
              className="fluent-btn fluent-btn-danger"
              style={{ height: 24, padding: "0 9px", fontSize: 11.5 }}
              disabled={busy}
              onClick={() => setConfirmPermanent(true)}
            >
              {t(locale, "collector.permanentAll")}
            </button>
          </div>
        )}
      </div>

      {stagedExpanded && stagedItems.length > 0 && (
        <div className="fluent-collector-tray">
          {stagedItems.map((item) => {
            const safety = assessPathSafety({
              name: item.name,
              path: item.path,
              isDir: item.isDir,
              flags: item.flags,
              extension: item.extension,
            });
            return (
              <div key={item.path} className="fluent-collector-row">
                {item.isDir ? (
                  <Folder size={13} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                ) : (
                  <FileIcon size={13} style={{ color: "var(--text-secondary)", flexShrink: 0 }} />
                )}
                {safety && (
                  <span
                    className="safety-dot"
                    data-tier={safety.tier}
                    title={t(locale, safety.reasonKey)}
                  />
                )}
                <span className="font-medium flex-shrink-0" style={{ maxWidth: 200 }}>
                  {item.name}
                </span>
                <span
                  className="overflow-hidden text-ellipsis whitespace-nowrap flex-1"
                  style={{ color: "var(--text-muted)", fontFamily: "var(--font-mono)", fontSize: 11 }}
                  title={item.path}
                >
                  {item.path}
                </span>
                <span className="num flex-shrink-0" style={{ width: 78, color: "var(--text-secondary)" }}>
                  {formatBytes(item.bytes, unit)}
                </span>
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
            );
          })}
        </div>
      )}

      {confirmPermanent && (
        <ConfirmDeleteModal
          targets={stagedItems.map((it) => ({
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
