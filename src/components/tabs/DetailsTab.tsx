import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ArrowDown,
  ArrowUp,
  ArrowUpLeft,
  Copy,
  File,
  Folder,
  FolderInput,
  Loader2,
} from "lucide-react";
import { formatBytes, formatCount, formatDate, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { getTreeChildren } from "../../lib/ipc";
import { assessPathSafety } from "../../lib/safety";
import { useAppStore } from "../../store/appStore";
import { COLLECTOR_DRAG_MIME, encodeStagedDragPayload } from "../StagingCollector";
import type { NodeRowDto, SortColumn, SortDir } from "../../types/api";
import { BulkOpsModal } from "../BulkOpsModal";
import { ConfirmDeleteModal, ContextMenu, useNodeOperations } from "../ContextMenu";
import {
  ROW_HEIGHT,
  activeRowBytes,
  computeMultiSelect,
  isEditableTarget,
  observeViewportRect,
  startColumnResize,
  sumSelectedBytes,
} from "../gridHelpers";

export interface DetailsTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId: number;
}

interface ColDef {
  key: SortColumn;
  labelKey: string;
  defaultWidth: number;
  minWidth: number;
  align: "left" | "right";
}

const COLUMNS: ColDef[] = [
  { key: "name", labelKey: "col.name", defaultWidth: 260, minWidth: 120, align: "left" },
  { key: "size", labelKey: "col.size", defaultWidth: 92, minWidth: 68, align: "right" },
  { key: "allocated", labelKey: "col.allocated", defaultWidth: 92, minWidth: 68, align: "right" },
  { key: "percent", labelKey: "col.percent", defaultWidth: 74, minWidth: 54, align: "right" },
  { key: "files", labelKey: "col.files", defaultWidth: 68, minWidth: 50, align: "right" },
  { key: "folders", labelKey: "col.folders", defaultWidth: 68, minWidth: 50, align: "right" },
  { key: "modified", labelKey: "col.modified", defaultWidth: 126, minWidth: 94, align: "left" },
  { key: "attributes", labelKey: "col.attributes", defaultWidth: 74, minWidth: 54, align: "left" },
  { key: "compression", labelKey: "col.compression", defaultWidth: 82, minWidth: 60, align: "right" },
];

const PAGE_SIZE = 500;

export function DetailsTab({ tabId, scanId, scopeNodeId, rootId }: DetailsTabProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const density = useAppStore((s) => s.density);
  const rowHeight = density === "comfortable" ? 34 : ROW_HEIGHT;
  const tabMeta = useAppStore((s) => s.tabs.find((tab) => tab.id === tabId) ?? null);
  const dataVersion = tabMeta?.dataVersion ?? 0;
  const isSshTab = Boolean(tabMeta && (tabMeta.mode === "ssh" || tabMeta.isSsh));
  const isSnapshotTab = Boolean(tabMeta?.isSnapshot);
  const rootPath = tabMeta?.rootPath ?? "";
  const scopeParents = tabMeta?.scopeParents;
  const scopePaths = tabMeta?.scopePaths;

  const [sortBy, setSortBy] = useState<SortColumn>("size");
  const [sortDir, setSortDir] = useState<SortDir>("desc");
  const [rows, setRows] = useState<NodeRowDto[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [selectedIds, setSelectedIds] = useState<number[]>([]);
  const [colWidths, setColWidths] = useState<Record<string, number>>(() => {
    const initial: Record<string, number> = {};
    for (const col of COLUMNS) initial[col.key] = col.defaultWidth;
    return initial;
  });

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const anchorRef = useRef<number | null>(null);
  const fetchGenRef = useRef(0);

  const ops = useNodeOperations({
    tabId,
    scanId,
    rootId,
    onAfterDelete: () => {
      setSelectedIds([]);
      anchorRef.current = null;
    },
  });

  const loadPage = useCallback(
    async (offset: number, append: boolean, gen: number) => {
      setLoading(true);
      try {
        const page = await getTreeChildren({
          scanId,
          parentId: scopeNodeId,
          sortBy,
          sortDir,
          sizeMode,
          offset,
          limit: PAGE_SIZE,
        });
        if (gen !== fetchGenRef.current) return;
        const dirMeta = page.items
          .filter((item) => item.isDir)
          .map((item) => ({
            nodeId: item.nodeId,
            parentId: item.parentId,
            path: item.path,
          }));
        if (dirMeta.length > 0) {
          useAppStore.getState().registerNodeMeta(tabId, dirMeta);
        }
        setRows((prev) => (append ? [...prev, ...page.items] : page.items));
        setTotal(page.total);
      } catch (err) {
        if (gen === fetchGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      } finally {
        if (gen === fetchGenRef.current) {
          setLoading(false);
        }
      }
    },
    [scanId, scopeNodeId, sortBy, sortDir, sizeMode, tabId],
  );

  useEffect(() => {
    setSelectedIds([]);
    anchorRef.current = null;
  }, [scanId, scopeNodeId]);

  useEffect(() => {
    const gen = ++fetchGenRef.current;
    void loadPage(0, false, gen);
  }, [loadPage, dataVersion]);

  // Keep StatusBar selection bytes accurate if sizeMode toggles.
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

  const navigateUp = useCallback(() => {
    if (scopeNodeId === rootId) return;
    const knownParent = scopeParents?.[scopeNodeId];
    const nextScope =
      knownParent !== undefined && knownParent !== scopeNodeId ? knownParent : rootId;
    useAppStore.getState().setScope(tabId, nextScope);
  }, [rootId, scopeNodeId, scopeParents, tabId]);

  const handleSort = (col: ColDef) => {
    if (sortBy === col.key) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortBy(col.key);
      setSortDir(col.align === "right" ? "desc" : "asc");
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

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (isEditableTarget(event.target)) return;

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
      event.preventDefault();
      applySelection(rows.map((r) => r.nodeId));
      return;
    }

    if (event.key === "Backspace" && scopeNodeId !== rootId) {
      event.preventDefault();
      navigateUp();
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

    if (event.key === "Enter" && selectedRows.length === 1 && selectedRows[0].isDir) {
      event.preventDefault();
      useAppStore.getState().setScope(tabId, selectedRows[0].nodeId, {
        parentId: selectedRows[0].parentId,
        path: selectedRows[0].path,
      });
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

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 10,
    initialRect: { width: 900, height: 600 },
    observeElementRect: observeViewportRect,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [rowHeight, virtualizer]);

  const totalWidth = useMemo(
    () => COLUMNS.reduce((acc, col) => acc + (colWidths[col.key] ?? col.defaultWidth), 0),
    [colWidths],
  );

  const remaining = Math.max(0, total - rows.length);
  const currentScopePath =
    scopeNodeId === rootId ? rootPath : (scopePaths?.[scopeNodeId] ?? rootPath);

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      <div className="fluent-pane-bar">
        <button
          type="button"
          className="fluent-btn"
          style={{ height: 22, padding: "0 7px", fontSize: 11 }}
          disabled={scopeNodeId === rootId}
          onClick={navigateUp}
        >
          <ArrowUpLeft size={12} />
          {t(locale, "details.up")}
        </button>
        <span
          className="truncate text-[11px]"
          style={{ color: "var(--text-secondary)", fontFamily: "var(--font-mono)" }}
          title={currentScopePath}
        >
          {currentScopePath}
        </span>
        <span className="ml-auto flex items-center gap-1.5 text-[11px]" style={{ color: "var(--text-muted)" }}>
          {!isSshTab && (
            <>
              <button
                type="button"
                className="fluent-btn"
                style={{ height: 22, fontSize: 11 }}
                disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
                onClick={() => ops.requestBulkMove(selectedRows)}
              >
                <FolderInput size={11} />
                {t(locale, "search.bulkMove")}
              </button>
              <button
                type="button"
                className="fluent-btn"
                style={{ height: 22, fontSize: 11 }}
                disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
                onClick={() => ops.requestBulkCopy(selectedRows)}
              >
                <Copy size={11} />
                {t(locale, "search.bulkCopy")}
              </button>
              <button
                type="button"
                className="fluent-btn"
                style={{ height: 22, fontSize: 11 }}
                disabled={selectedRows.length === 0 || ops.isDeleting || isSnapshotTab}
                onClick={() => ops.requestBulkZip(selectedRows)}
              >
                <Archive size={11} />
                {t(locale, "search.bulkZip")}
              </button>
              <span className="fluent-status-sep" />
            </>
          )}
          {loading && <Loader2 size={12} className="animate-spin" />}
          <span className="num">
            {t(locale, "details.shownOf", {
              shown: formatCount(rows.length),
              total: formatCount(total),
            })}
          </span>
        </span>
      </div>

      <div
        className="fluent-grid-wrap"
        role="table"
        aria-label={t(locale, "tab.details")}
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
              <div
                className="px-4 py-8 text-center text-xs"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "details.empty")}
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
                      draggable={row.nodeId !== rootId}
                      onDragStart={(e) => {
                        if (row.nodeId === rootId) return;
                        const dragTargets = selectedSet.has(row.nodeId) ? selectedRows : [row];
                        const staged = dragTargets
                          .filter((r) => r.nodeId !== rootId)
                          .map((r) => ({
                            scanId,
                            nodeId: r.nodeId,
                            name: r.name,
                            path: r.path,
                            bytes: activeRowBytes(r, sizeMode),
                            isDir: r.isDir,
                            flags: r.flags,
                            extension: r.extension,
                          }));
                        e.dataTransfer.effectAllowed = "copy";
                        e.dataTransfer.setData(COLLECTOR_DRAG_MIME, encodeStagedDragPayload(staged));
                      }}
                      onDoubleClick={() => {
                        if (row.isDir) {
                          useAppStore.getState().setScope(tabId, row.nodeId, {
                            parentId: row.parentId,
                            path: row.path,
                          });
                        }
                      }}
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
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.name }}
                        title={row.path}
                      >
                        {row.isDir ? (
                          <Folder
                            size={13}
                            style={{ color: "var(--status-warn)", marginRight: 6, flexShrink: 0 }}
                          />
                        ) : (
                          <File
                            size={13}
                            style={{ color: "var(--text-muted)", marginRight: 6, flexShrink: 0 }}
                          />
                        )}
                        {(() => {
                          const safety = assessPathSafety({
                            name: row.name,
                            path: row.path,
                            isDir: row.isDir,
                            flags: row.flags,
                            extension: row.extension,
                          });
                          return safety ? (
                            <span
                              className="safety-dot"
                              data-tier={safety.tier}
                              title={t(locale, safety.reasonKey)}
                              style={{ marginRight: 5 }}
                            />
                          ) : null;
                        })()}
                        <span className="fluent-grid-cell-text">{row.name}</span>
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
                        style={{ width: colWidths.percent }}
                      >
                        <span className="pct-cell-wrap w-full">
                          <span
                            className="pct-cell-bar tree-pct-bar"
                            data-level={pctWidth >= 75 ? "danger" : pctWidth >= 45 ? "warn" : "accent"}
                            aria-hidden="true"
                            style={{ width: `${pctWidth}%` }}
                          />
                          <span className="pct-cell-label">{formatPercent(row.percentOfParent)}</span>
                        </span>
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: colWidths.files, color: "var(--text-secondary)" }}
                      >
                        {row.isDir ? formatCount(row.fileCount) : "—"}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: colWidths.folders, color: "var(--text-secondary)" }}
                      >
                        {row.isDir ? formatCount(row.folderCount) : "—"}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.modified, color: "var(--text-secondary)" }}
                      >
                        {formatDate(row.mtimeSecs)}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        style={{
                          width: colWidths.attributes,
                          color: "var(--text-muted)",
                          fontFamily: "var(--font-mono)",
                        }}
                      >
                        {row.attributes || "—"}
                      </div>

                      <div
                        role="cell"
                        className="fluent-grid-cell"
                        data-align="right"
                        style={{ width: colWidths.compression, color: "var(--text-secondary)" }}
                      >
                        {formatPercent(row.compressionPercent)}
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
                  onClick={() => void loadPage(rows.length, true, fetchGenRef.current)}
                >
                  {t(locale, "details.loadMore", { remaining: formatCount(remaining) })}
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
