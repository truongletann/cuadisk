import { Filter, X } from "lucide-react";
import { formatBytes, formatCount, formatDuration, formatScanMode } from "../lib/format";
import { t } from "../lib/i18n";
import { getActiveTab, useAppStore } from "../store/appStore";

export interface StatusBarProps {
  onClearFilter?: (scanId: string) => void;
}

export function StatusBar({ onClearFilter }: StatusBarProps) {
  const activeTab = useAppStore(getActiveTab);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const locale = useAppStore((s) => s.locale);
  const activeOp = useAppStore((s) => s.activeOp);

  const engineLabel = activeTab ? formatScanMode(activeTab.mode) : t(locale, "status.noScan");
  const elapsedMs = activeTab?.summary?.elapsedMs ?? activeTab?.elapsedMs ?? 0;
  const totalFiles =
    activeTab?.summary?.totalFiles ?? activeTab?.progress?.filesScanned ?? 0;
  const totalFolders =
    activeTab?.summary?.totalFolders ?? activeTab?.progress?.foldersScanned ?? 0;
  const totalBytes = activeTab?.summary
    ? sizeMode === "allocated"
      ? activeTab.summary.totalAllocatedBytes
      : activeTab.summary.totalLogicalBytes
    : (activeTab?.progress?.bytesScanned ?? 0);
  const filterActive = Boolean(activeTab?.summary?.hasFilter || activeTab?.activeFilter);

  return (
    <footer className="fluent-statusbar" role="status" aria-live="polite">
      <span className="flex items-center gap-1.5">
        <span style={{ color: "var(--text-muted)" }}>{t(locale, "status.engine")}:</span>
        <span
          className={
            activeTab?.mode === "ntfsMft"
              ? "fluent-badge fluent-badge-accent"
              : "fluent-badge"
          }
        >
          {engineLabel}
        </span>
      </span>

      {activeTab && (
        <>
          <span className="fluent-status-sep" />
          <span className="num" style={{ textAlign: "left" }}>
            {t(locale, "status.duration")}: {formatDuration(elapsedMs)}
          </span>
          <span className="fluent-status-sep" />
          <span className="num" style={{ textAlign: "left" }}>
            {t(locale, "status.files", { count: formatCount(totalFiles) })}
          </span>
          <span className="fluent-status-sep" />
          <span className="num" style={{ textAlign: "left" }}>
            {t(locale, "status.folders", { count: formatCount(totalFolders) })}
          </span>
        </>
      )}

      {filterActive && activeTab && (
        <>
          <span className="fluent-status-sep" />
          <span className="fluent-badge fluent-badge-warn">
            <Filter size={10} />
            {t(locale, "badge.filterActive")}
            {onClearFilter && (
              <button
                type="button"
                className="ml-0.5 inline-flex items-center border-0 bg-transparent p-0 text-inherit cursor-pointer"
                aria-label={t(locale, "action.clearFilter")}
                title={t(locale, "action.clearFilter")}
                onClick={() => onClearFilter(activeTab.scanId)}
              >
                <X size={10} />
              </button>
            )}
          </span>
        </>
      )}

      {activeTab && activeTab.selectedNodeIds.length > 0 && (
        <>
          <span className="fluent-status-sep" />
          <span className="num" style={{ textAlign: "left", color: "var(--accent-text)" }}>
            {t(locale, "status.selected", {
              count: formatCount(activeTab.selectedNodeIds.length),
              size: formatBytes(activeTab.selectedBytes, unit),
            })}
          </span>
        </>
      )}

      {activeOp && (
        <>
          <span className="fluent-status-sep" />
          <span className="num" style={{ textAlign: "left", color: "var(--status-warn)" }}>
            {t(
              locale,
              activeOp.operation === "move"
                ? "status.moving"
                : activeOp.operation === "copy"
                  ? "status.copying"
                  : activeOp.operation === "zip"
                    ? "status.zipping"
                    : "status.deleting",
              {
                processed: activeOp.processed,
                total: activeOp.total,
              },
            )}
          </span>
        </>
      )}

      {activeTab && (
        <span className="ml-auto flex items-center gap-1.5">
          <span style={{ color: "var(--text-muted)" }}>
            {t(locale, sizeMode === "allocated" ? "size.allocated" : "size.logical")}:
          </span>
          <strong className="num" style={{ color: "var(--text-primary)" }}>
            {formatBytes(totalBytes, unit)}
          </strong>
        </span>
      )}
    </footer>
  );
}
