import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ArrowDown,
  ArrowUp,
  Copy,
  File,
  FolderInput,
  Loader2,
  Search,
  X,
} from "lucide-react";
import { formatBytes, formatCount, formatDate, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import { getFileView } from "../../lib/ipc";
import { assessPathSafety } from "../../lib/safety";
import { useAppStore } from "../../store/appStore";
import type { NodeRowDto, SortColumn, SortDir } from "../../types/api";
import { BulkOpsModal } from "../BulkOpsModal";
import { ConfirmDeleteModal, ContextMenu, useNodeOperations } from "../ContextMenu";
import { COLLECTOR_DRAG_MIME, encodeStagedDragPayload } from "../StagingCollector";
import {
  ROW_HEIGHT,
  activeRowBytes,
  computeMultiSelect,
  isEditableTarget,
  observeViewportRect,
  startColumnResize,
  sumSelectedBytes,
} from "../gridHelpers";

export interface FileViewTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

type SizeChipKey = "100mb" | "1gb";
type ExtChipKey = "video" | "archive" | "iso";

const SIZE_CHIPS: Array<{ key: SizeChipKey; labelKey: string; minBytes: number }> = [
  { key: "100mb", labelKey: "fileView.chip100mb", minBytes: 100 * 1024 * 1024 },
  { key: "1gb", labelKey: "fileView.chip1gb", minBytes: 1024 * 1024 * 1024 },
];

const EXT_CHIPS: Array<{ key: ExtChipKey; labelKey: string; globs: string }> = [
  {
    key: "video",
    labelKey: "fileView.chipVideo",
    globs: "*.mp4;*.mkv;*.avi;*.mov;*.wmv;*.flv;*.webm;*.m4v;*.mpg;*.mpeg;*.m2ts;*.mts;*.3gp;*.ogv",
  },
  {
    key: "archive",
    labelKey: "fileView.chipArchive",
    globs: "*.zip;*.rar;*.7z;*.tar;*.gz;*.bz2;*.xz;*.zst;*.tgz;*.lz4;*.cab;*.arj",
  },
  {
    key: "iso",
    labelKey: "fileView.chipIso",
    globs: "*.iso;*.img;*.vhd;*.vhdx;*.vmdk;*.vdi;*.qcow2;*.dmg;*.wim;*.esd",
  },
];

interface ColDef {
  key: SortColumn;
  labelKey: string;
  defaultWidth: number;
  minWidth: number;
  align: "left" | "right";
}

const COLUMNS: ColDef[] = [
  { key: "name", labelKey: "col.name", defaultWidth: 210, minWidth: 110, align: "left" },
  { key: "path", labelKey: "col.path", defaultWidth: 280, minWidth: 140, align: "left" },
  { key: "extension", labelKey: "col.extension", defaultWidth: 64, minWidth: 48, align: "left" },
  { key: "size", labelKey: "col.size", defaultWidth: 90, minWidth: 68, align: "right" },
  { key: "allocated", labelKey: "col.allocated", defaultWidth: 90, minWidth: 68, align: "right" },
  { key: "percent", labelKey: "col.percent", defaultWidth: 70, minWidth: 52, align: "right" },
  { key: "modified", labelKey: "col.modified", defaultWidth: 124, minWidth: 94, align: "left" },
  { key: "attributes", labelKey: "col.attributes", defaultWidth: 70, minWidth: 52, align: "left" },
  { key: "compression", labelKey: "col.compression", defaultWidth: 80, minWidth: 58, align: "right" },
];

const PAGE_SIZE = 500;
const DEBOUNCE_MS = 220;

export function FileViewTab({ tabId, scanId, scopeNodeId, rootId = 0 }: FileViewTabProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const density = useAppStore((s) => s.density);
  const rowHeight = density === "comfortable" ? 34 : ROW_HEIGHT;
  const tabMeta = useAppStore((s) => s.tabs.find((tab) => tab.id === tabId) ?? null);
  const dataVersion = tabMeta?.dataVersion ?? 0;
  const isSshTab = Boolean(tabMeta && (tabMeta.mode === "ssh" || tabMeta.isSsh));
  const isSnapshotTab = Boolean(tabMeta?.isSnapshot);

  const [typedQuery, setTypedQuery] = useState("");
  const [appliedQuery, setAppliedQuery] = useState("");
  const [sizeChip, setSizeChip] = useState<SizeChipKey | null>(null);
  const [extChips, setExtChips] = useState<Set<ExtChipKey>>(() => new Set());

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
  const debounceTimerRef = useRef<number | null>(null);

  const ops = useNodeOperations({
    tabId,
    scanId,
    rootId,
    onAfterDelete: () => {
      setSelectedIds([]);
      anchorRef.current = null;
    },
  });

  const effectiveQuery = useMemo(() => {
    const chipGlobs: string[] = [];
    for (const chip of EXT_CHIPS) {
      if (extChips.has(chip.key)) {
        chipGlobs.push(chip.globs);
      }
    }
    const trimmed = appliedQuery.trim();
    const parts = [...chipGlobs];
    if (trimmed) parts.push(trimmed);
    return parts.join(" ");
  }, [appliedQuery, extChips]);

  const flushQuery = useCallback((nextText: string) => {
    if (debounceTimerRef.current !== null) {
      window.clearTimeout(debounceTimerRef.current);
      debounceTimerRef.current = null;
    }
    setAppliedQuery(nextText);
  }, []);

  useEffect(() => {
    return () => {
      if (debounceTimerRef.current !== null) {
        window.clearTimeout(debounceTimerRef.current);
      }
    };
  }, []);

  const loadPage = useCallback(
    async (offset: number, append: boolean, gen: number) => {
      setLoading(true);
      try {
        const page = await getFileView({
          scanId,
          scopeNodeId,
          query: effectiveQuery || undefined,
          sortBy,
          sortDir,
          sizeMode,
          offset,
          limit: PAGE_SIZE,
        });
        if (gen !== fetchGenRef.current) return;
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
    [scanId, scopeNodeId, effectiveQuery, sortBy, sortDir, sizeMode],
  );

  useEffect(() => {
    setSelectedIds([]);
    anchorRef.current = null;
  }, [scanId, scopeNodeId, effectiveQuery]);

  useEffect(() => {
    const gen = ++fetchGenRef.current;
    void loadPage(0, false, gen);
  }, [loadPage, dataVersion]);

  const minSizeBytes = useMemo(() => {
    if (!sizeChip) return null;
    return SIZE_CHIPS.find((c) => c.key === sizeChip)?.minBytes ?? null;
  }, [sizeChip]);

  const visibleRows = useMemo(() => {
    if (minSizeBytes === null) return rows;
    return rows.filter((row) => activeRowBytes(row, sizeMode) >= minSizeBytes);
  }, [rows, minSizeBytes, sizeMode]);

  useEffect(() => {
    if (selectedIds.length === 0) return;
    useAppStore
      .getState()
      .setSelection(tabId, selectedIds, sumSelectedBytes(visibleRows, selectedIds, sizeMode));
  }, [sizeMode, visibleRows, selectedIds, tabId]);

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const selectedRows = useMemo(
    () => visibleRows.filter((row) => selectedSet.has(row.nodeId)),
    [visibleRows, selectedSet],
  );

  const applySelection = useCallback(
    (nextIds: number[]) => {
      setSelectedIds(nextIds);
      useAppStore
        .getState()
        .setSelection(tabId, nextIds, sumSelectedBytes(visibleRows, nextIds, sizeMode));
    },
    [visibleRows, sizeMode, tabId],
  );

  const handleInputChange = (value: string) => {
    setTypedQuery(value);
    if (debounceTimerRef.current !== null) {
      window.clearTimeout(debounceTimerRef.current);
    }
    debounceTimerRef.current = window.setTimeout(() => {
      setAppliedQuery(value);
      debounceTimerRef.current = null;
    }, DEBOUNCE_MS);
  };

  const toggleExtChip = (key: ExtChipKey) => {
    flushQuery(typedQuery);
    setExtChips((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const toggleSizeChip = (key: SizeChipKey) => {
    setSizeChip((prev) => (prev === key ? null : key));
  };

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
      visibleRows,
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
      applySelection(visibleRows.map((r) => r.nodeId));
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
      if (visibleRows.length === 0) return;
      event.preventDefault();
      const currentIdx = anchorRef.current ?? -1;
      const nextIdx =
        event.key === "ArrowDown"
          ? Math.min(visibleRows.length - 1, currentIdx + 1)
          : Math.max(0, currentIdx <= 0 ? 0 : currentIdx - 1);
      anchorRef.current = nextIdx;
      applySelection([visibleRows[nextIdx].nodeId]);
      virtualizer.scrollToIndex(nextIdx);
    }
  };

  const virtualizer = useVirtualizer({
    count: visibleRows.length,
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

  const lastRowTooSmall =
    minSizeBytes !== null &&
    sortBy === "size" &&
    sortDir === "desc" &&
    rows.length > 0 &&
    activeRowBytes(rows[rows.length - 1], sizeMode) < minSizeBytes;
  const remaining = lastRowTooSmall ? 0 : Math.max(0, total - rows.length);

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      <div
        className="fluent-pane-bar"
        style={{ height: "auto", minHeight: 34, padding: "5px 8px", flexWrap: "wrap" }}
      >
        <div className="relative flex-1" style={{ minWidth: 220, maxWidth: 380 }}>
          <Search
            size={12}
            style={{
              position: "absolute",
              left: 8,
              top: "50%",
              transform: "translateY(-50%)",
              color: "var(--text-muted)",
              pointerEvents: "none",
            }}
          />
          <input
            type="text"
            className="fluent-input"
            style={{ height: 24, paddingRight: typedQuery ? 24 : 8 }}
            placeholder={t(locale, "fileView.placeholder")}
            value={typedQuery}
            onChange={(e) => handleInputChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                flushQuery(typedQuery);
              }
            }}
          />
          {typedQuery && (
            <button
              type="button"
              aria-label={t(locale, "fileView.clear")}
              className="border-0 bg-transparent p-0 cursor-pointer flex items-center justify-center"
              style={{
                position: "absolute",
                right: 6,
                top: "50%",
                transform: "translateY(-50%)",
                color: "var(--text-muted)",
              }}
              onClick={() => {
                setTypedQuery("");
                flushQuery("");
              }}
            >
              <X size={12} />
            </button>
          )}
        </div>

        <div className="flex items-center gap-1 flex-wrap">
          {SIZE_CHIPS.map((chip) => (
            <button
              key={chip.key}
              type="button"
              className="fluent-chip"
              data-active={sizeChip === chip.key}
              onClick={() => toggleSizeChip(chip.key)}
            >
              {t(locale, chip.labelKey)}
            </button>
          ))}
          <span className="fluent-status-sep" />
          {EXT_CHIPS.map((chip) => (
            <button
              key={chip.key}
              type="button"
              className="fluent-chip"
              data-active={extChips.has(chip.key)}
              onClick={() => toggleExtChip(chip.key)}
            >
              {t(locale, chip.labelKey)}
            </button>
          ))}
        </div>

        <span
          className="ml-auto flex items-center gap-1.5 text-[11px]"
          style={{ color: "var(--text-muted)" }}
        >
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
            {t(locale, "fileView.shownOf", {
              shown: formatCount(visibleRows.length),
              total: formatCount(total),
            })}
          </span>
        </span>
      </div>

      <div
        className="fluent-grid-wrap"
        role="table"
        aria-label={t(locale, "tab.fileView")}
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

            {visibleRows.length === 0 && !loading ? (
              <div
                className="px-4 py-8 text-center text-xs"
                style={{ color: "var(--text-muted)" }}
              >
                {t(locale, "fileView.empty")}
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
                  const row = visibleRows[vRow.index];
                  if (!row) return null;
                  const isSelected = selectedSet.has(row.nodeId);
                  const pctWidth = Math.min(100, Math.max(0, row.percentOfParent));
                  const safety = assessPathSafety({
                    name: row.name,
                    path: row.path,
                    isDir: row.isDir,
                    flags: row.flags,
                    extension: row.extension,
                  });

                  return (
                    <div
                      key={row.nodeId}
                      role="row"
                      data-node-id={row.nodeId}
                      data-selected={isSelected}
                      className="fluent-grid-row"
                      draggable={row.nodeId !== rootId}
                      onDragStart={(e) => {
                        const dragged = isSelected ? selectedRows : [row];
                        const payload = dragged
                          .filter((item) => item.nodeId !== rootId)
                          .map((item) => ({
                            scanId,
                            nodeId: item.nodeId,
                            name: item.name,
                            path: item.path,
                            bytes: activeRowBytes(item, sizeMode),
                            isDir: item.isDir,
                            flags: item.flags,
                            extension: item.extension,
                          }));
                        if (payload.length === 0) return;
                        e.dataTransfer.setData(COLLECTOR_DRAG_MIME, encodeStagedDragPayload(payload));
                        e.dataTransfer.effectAllowed = "copy";
                      }}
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
                        role="cell"
                        className="fluent-grid-cell"
                        style={{ width: colWidths.name }}
                        title={row.name}
                      >
                        <File
                          size={13}
                          style={{ color: "var(--text-muted)", marginRight: 6, flexShrink: 0 }}
                        />
                        {safety && (
                          <span
                            className="safety-dot"
                            data-tier={safety.tier}
                            style={{ marginRight: 5 }}
                            title={t(locale, safety.reasonKey)}
                            aria-label={t(locale, `safety.${safety.tier}`)}
                          />
                        )}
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
                        style={{
                          width: colWidths.extension,
                          color: "var(--text-muted)",
                          fontFamily: "var(--font-mono)",
                        }}
                      >
                        {row.extension ? `.${row.extension}` : "—"}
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
