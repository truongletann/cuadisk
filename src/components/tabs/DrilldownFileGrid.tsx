import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, ArrowUp, File, Loader2, X } from "lucide-react";
import { formatBytes, formatCount, formatDate, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { useAppStore } from "../../store/appStore";
import type { NodeRowDto, SortColumn, SortDir } from "../../types/api";
import { BulkOpsModal } from "../BulkOpsModal";
import { ConfirmDeleteModal, ContextMenu, useNodeOperations } from "../ContextMenu";
import {
  ROW_HEIGHT,
  computeMultiSelect,
  isEditableTarget,
  observeViewportRect,
  startColumnResize,
  sumSelectedBytes,
} from "../gridHelpers";

export interface DrilldownFileGridProps {
  tabId: string;
  scanId: string;
  rootId: number;
  title: string;
  rows: NodeRowDto[];
  total: number;
  loading: boolean;
  sortBy: SortColumn;
  sortDir: SortDir;
  onSortChange: (col: SortColumn, dir: SortDir) => void;
  onLoadMore: () => void;
  onClose: () => void;
  ariaLabel?: string;
}

interface ColDef {
  key: SortColumn;
  labelKey: string;
  defaultWidth: number;
  minWidth: number;
  align: "left" | "right";
}

const COLUMNS: ColDef[] = [
  { key: "name", labelKey: "col.name", defaultWidth: 200, minWidth: 110, align: "left" },
  { key: "path", labelKey: "col.path", defaultWidth: 290, minWidth: 140, align: "left" },
  { key: "size", labelKey: "col.size", defaultWidth: 90, minWidth: 68, align: "right" },
  { key: "allocated", labelKey: "col.allocated", defaultWidth: 90, minWidth: 68, align: "right" },
  { key: "percent", labelKey: "col.percent", defaultWidth: 72, minWidth: 52, align: "right" },
  { key: "modified", labelKey: "col.modified", defaultWidth: 124, minWidth: 94, align: "left" },
];

export function DrilldownFileGrid({
  tabId,
  scanId,
  rootId,
  title,
  rows,
  total,
  loading,
  sortBy,
  sortDir,
  onSortChange,
  onLoadMore,
  onClose,
  ariaLabel,
}: DrilldownFileGridProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const density = useAppStore((s) => s.density);
  const rowHeight = density === "comfortable" ? 34 : ROW_HEIGHT;

  const [selectedIds, setSelectedIds] = useState<number[]>([]);
  const [colWidths, setColWidths] = useState<Record<string, number>>(() => {
    const initial: Record<string, number> = {};
    for (const col of COLUMNS) initial[col.key] = col.defaultWidth;
    return initial;
  });

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const anchorRef = useRef<number | null>(null);

  const ops = useNodeOperations({
    tabId,
    scanId,
    rootId,
    onAfterDelete: () => {
      setSelectedIds([]);
      anchorRef.current = null;
    },
  });

  useEffect(() => {
    setSelectedIds([]);
    anchorRef.current = null;
  }, [title]);

  useEffect(() => {
    if (selectedIds.length === 0) return;
    useAppStore
      .getState()
      .setSelection(tabId, selectedIds, sumSelectedBytes(rows, selectedIds, sizeMode));
  }, [sizeMode, rows, selectedIds, tabId]);

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const selectedRows = useMemo(
    () => rows.filter((row) => selectedSet.has(row.nodeId)),
    [rows, selectedSet],
  );

  const applySelection = useCallback(
    (nextIds: number[]) => {
      setSelectedIds(nextIds);
      useAppStore
        .getState()
        .setSelection(tabId, nextIds, sumSelectedBytes(rows, nextIds, sizeMode));
    },
    [rows, sizeMode, tabId],
  );

  const handleSort = (col: ColDef) => {
    if (sortBy === col.key) {
      onSortChange(col.key, sortDir === "asc" ? "desc" : "asc");
    } else {
      onSortChange(col.key, col.align === "right" ? "desc" : "asc");
    }
  };

  const handleRowClick = (event: ReactMouseEvent, index: number) => {
    const { nextIds, nextAnchor } = computeMultiSelect(
      event,
      index,
      rows,
      selectedIds,
      anchorRef.current,
    );
    anchorRef.current = nextAnchor;
    applySelection(nextIds);
  };

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 8,
    initialRect: { width: 860, height: 320 },
    observeElementRect: observeViewportRect,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [rowHeight, virtualizer]);

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (isEditableTarget(event.target)) return;

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
      event.preventDefault();
      applySelection(rows.map((r) => r.nodeId));
      return;
    }

    if (event.key === "Delete" && selectedRows.length > 0) {
      event.preventDefault();
      if (event.shiftKey) {
        ops.requestPermanentDelete(selectedRows);
      } else {
        ops.requestRecycleBin(selectedRows);
      }
      return;
    }

    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (rows.length === 0) return;
      event.preventDefault();
      const currentIdx = anchorRef.current ?? -1;
      const nextIdx =
        event.key === "ArrowDown"
          ? Math.min(rows.length - 1, currentIdx + 1)
          : Math.max(0, currentIdx <= 0 ? 0 : currentIdx - 1);
      anchorRef.current = nextIdx;
      applySelection([rows[nextIdx].nodeId]);
      virtualizer.scrollToIndex(nextIdx);
    }
  };

  const totalWidth = useMemo(
    () => COLUMNS.reduce((acc, col) => acc + (colWidths[col.key] ?? col.defaultWidth), 0),
    [colWidths],
  );
  const remaining = Math.max(0, total - rows.length);

  return (
    <div
      className="flex flex-1 flex-col min-h-0 min-w-0"
      style={{ borderTop: "1px solid var(--border-strong)" }}
    >
      <div className="fluent-pane-bar">
        <span className="font-semibold truncate" style={{ color: "var(--text-primary)" }}>
          {title}
        </span>
        <span className="ml-auto flex items-center gap-2 text-[11px]" style={{ color: "var(--text-muted)" }}>
          {loading && <Loader2 size={12} className="animate-spin" />}
          <span className="num">
            {t(locale, "fileView.shownOf", {
              shown: formatCount(rows.length),
              total: formatCount(total),
            })}
          </span>
          <button
            type="button"
            className="fluent-btn fluent-btn-icon"
            style={{ height: 20, width: 20 }}
            title={t(locale, "drill.close")}
            aria-label={t(locale, "drill.close")}
            onClick={() => {
              useAppStore.getState().setSelection(tabId, [], 0);
              onClose();
            }}
          >
            <X size={12} />
          </button>
        </span>
      </div>

      <div
        className="fluent-grid-wrap"
        role="table"
        aria-label={ariaLabel ?? title}
        tabIndex={0}
        onKeyDown={handleKeyDown}
      >
        <div ref={scrollRef} className="fluent-grid-scroll">
          <div style={{ minWidth: totalWidth }}>
            <div className="fluent-grid-header" role="row">
              {COLUMNS.map((col) => {
                const width = colWidths[col.key] ?? col.defaultWidth;
                const activeSort = sortBy === col.key;
                return (
                  <div
                    key={col.key}
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align={col.align}
                    style={{ width }}
                    onClick={() => handleSort(col)}
                  >
                    <span className="truncate">{t(locale, col.labelKey)}</span>
                    {activeSort &&
                      (sortDir === "asc" ? <ArrowUp size={10} /> : <ArrowDown size={10} />)}
                    <div
                      className="fluent-col-resizer"
                      onClick={(e) => e.stopPropagation()}
                      onMouseDown={(e) =>
                        startColumnResize(e, width, col.minWidth, (nextWidth) =>
                          setColWidths((prev) => ({ ...prev, [col.key]: nextWidth })),
                        )
                      }
                    />
                  </div>
                );
              })}
            </div>

            {rows.length === 0 && !loading ? (
              <div className="px-4 py-6 text-center text-xs" style={{ color: "var(--text-muted)" }}>
                {t(locale, "drill.empty")}
              </div>
            ) : (
              <div
                style={{
                  height: `${virtualizer.getTotalSize()}px`,
                  width: "100%",
                  position: "relative",
                }}
              >
                {virtualizer.getVirtualItems().map((vRow) => {
                  const row = rows[vRow.index];
                  if (!row) return null;
                  const isSelected = selectedSet.has(row.nodeId);
                  const pctWidth = Math.min(100, Math.max(0, row.percentOfParent));

                  return (
                    <div
                      key={row.nodeId}
                      role="row"
                      data-node-id={row.nodeId}
                      data-selected={isSelected}
                      className="fluent-grid-row"
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        height: `${vRow.size}px`,
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      onClick={(e) => handleRowClick(e, vRow.index)}
                      onContextMenu={(e) => {
                        const alreadySelected = selectedSet.has(row.nodeId);
                        const targets = alreadySelected ? selectedRows : [row];
                        if (!alreadySelected) {
                          anchorRef.current = vRow.index;
                          applySelection([row.nodeId]);
                        }
                        ops.openContextMenu(e, row, targets);
                      }}
                    >
                      <div
                        className="tree-pct-bar"
                        aria-hidden="true"
                        style={{ width: `${pctWidth}%` }}
                      />

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.name }}
                        title={row.name}
                      >
                        <File
                          size={13}
                          style={{ color: "var(--text-muted)", marginRight: 6, flexShrink: 0 }}
                        />
                        <span className="fluent-grid-cell-text">{row.name}</span>
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.path, color: "var(--text-secondary)" }}
                        title={row.path}
                      >
                        <span className="fluent-grid-cell-text">{row.path}</span>
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: colWidths.size,
                          fontWeight: sizeMode === "logical" ? 600 : 400,
                        }}
                      >
                        {formatBytes(row.logicalSize, unit)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{
                          width: colWidths.allocated,
                          fontWeight: sizeMode === "allocated" ? 600 : 400,
                          color: "var(--text-secondary)",
                        }}
                      >
                        {formatBytes(row.allocatedSize, unit)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: colWidths.percent, color: "var(--text-secondary)" }}
                      >
                        {formatPercent(row.percentOfParent)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.modified, color: "var(--text-secondary)" }}
                      >
                        {formatDate(row.mtimeSecs)}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            {remaining > 0 && (
              <div className="flex justify-center py-2">
                <button
                  type="button"
                  className="fluent-btn"
                  disabled={loading}
                  onClick={onLoadMore}
                >
                  {t(locale, "fileView.loadMore", { remaining: formatCount(remaining) })}
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      <ContextMenu
        menu={ops.contextMenu}
        rootId={rootId}
        onClose={ops.closeContextMenu}
        onOpenExplorer={ops.handleOpenExplorer}
        onOpenTerminal={ops.handleOpenTerminal}
        onCopyPath={ops.handleCopyPath}
        onShowProperties={ops.handleShowProperties}
        onRescanFolder={ops.handleRescanFolder}
        onMove={ops.requestBulkMove}
        onCopy={ops.requestBulkCopy}
        onZip={ops.requestBulkZip}
        onRecycleBin={ops.requestRecycleBin}
        onDeletePermanent={ops.requestPermanentDelete}
      />

      <ConfirmDeleteModal
        targets={ops.pendingDelete}
        busy={ops.isDeleting}
        onCancel={ops.cancelPermanentDelete}
        onConfirm={ops.confirmPermanentDelete}
      />

      <BulkOpsModal
        mode={ops.bulkMode}
        tabId={tabId}
        scanId={scanId}
        rootPath={ops.rootPath}
        targets={ops.bulkTargets}
        onClose={ops.closeBulkModal}
        onComplete={ops.handleBulkComplete}
      />
    </div>
  );
}
