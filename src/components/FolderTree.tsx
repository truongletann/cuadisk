import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Cloud,
  Columns3,
  Folder,
  FolderOpen,
  Loader2,
  PanelRightClose,
  PanelRightOpen,
} from "lucide-react";
import { formatBytes, formatCount, formatDate, formatPercent } from "../lib/format";
import { t } from "../lib/i18n";
import { getTreeChildren } from "../lib/ipc";
import { assessPathSafety } from "../lib/safety";
import { useAppStore } from "../store/appStore";
import { COLLECTOR_DRAG_MIME, encodeStagedDragPayload } from "./StagingCollector";
import { NODE_FLAGS, type NodeRowDto, type SortColumn, type SortDir } from "../types/api";
import { BulkOpsModal } from "./BulkOpsModal";
import { ConfirmDeleteModal, ContextMenu, useNodeOperations } from "./ContextMenu";
import {
  ROW_HEIGHT,
  activeRowBytes,
  formatDeltaBytes,
  formatDeltaCount,
  isEditableTarget,
  observeViewportRect,
  startColumnResize,
} from "./gridHelpers";

export interface CompareOverlayEntry {
  deltaLogical: number;
  deltaAllocated: number;
  deltaFiles: number;
  status: string;
}

export interface FolderTreeProps {
  tabId: string;
  scanId: string;
  rootId: number;
  rootLabel: string;
  compareOverlay?: Record<string, CompareOverlayEntry>;
}

type TreeColKey =
  | "name"
  | "size"
  | "allocated"
  | "percent"
  | "files"
  | "folders"
  | "modified"
  | "created"
  | "accessed"
  | "attributes"
  | "compression";

interface ColumnDef {
  key: TreeColKey;
  labelKey: string;
  sortKey: SortColumn;
  defaultWidth: number;
  minWidth: number;
  align: "left" | "right";
  locked?: boolean;
}

const TREE_COLUMNS: ColumnDef[] = [
  { key: "name", labelKey: "col.name", sortKey: "name", defaultWidth: 210, minWidth: 110, align: "left", locked: true },
  { key: "size", labelKey: "col.size", sortKey: "size", defaultWidth: 82, minWidth: 64, align: "right" },
  { key: "allocated", labelKey: "col.allocated", sortKey: "allocated", defaultWidth: 82, minWidth: 64, align: "right" },
  { key: "percent", labelKey: "col.percent", sortKey: "percent", defaultWidth: 64, minWidth: 48, align: "right" },
  { key: "files", labelKey: "col.files", sortKey: "files", defaultWidth: 62, minWidth: 48, align: "right" },
  { key: "folders", labelKey: "col.folders", sortKey: "folders", defaultWidth: 62, minWidth: 48, align: "right" },
  { key: "modified", labelKey: "col.modified", sortKey: "modified", defaultWidth: 118, minWidth: 92, align: "left" },
  { key: "created", labelKey: "col.created", sortKey: "created", defaultWidth: 118, minWidth: 92, align: "left" },
  { key: "accessed", labelKey: "col.accessed", sortKey: "accessed", defaultWidth: 118, minWidth: 92, align: "left" },
  { key: "attributes", labelKey: "col.attributes", sortKey: "attributes", defaultWidth: 68, minWidth: 54, align: "left" },
  { key: "compression", labelKey: "col.compression", sortKey: "compression", defaultWidth: 74, minWidth: 58, align: "right" },
];

const DEFAULT_VISIBLE_COLS = new Set<TreeColKey>(["name", "size", "percent", "files"]);
const PAGE_SIZE = 500;

interface CachedBranch {
  items: NodeRowDto[];
  total: number;
  offsetLoaded: number;
}

type FlatTreeItem =
  | {
      kind: "node";
      row: NodeRowDto;
      depth: number;
      isRoot: boolean;
      isExpanded: boolean;
      isLoading: boolean;
      canExpand: boolean;
    }
  | {
      kind: "loadMore";
      parentId: number;
      depth: number;
      remaining: number;
    };

function lookupOverlay(
  overlay: Record<string, CompareOverlayEntry> | undefined,
  path: string,
): CompareOverlayEntry | undefined {
  if (!overlay) return undefined;
  return overlay[path] ?? overlay[path.toLowerCase()];
}

export function FolderTree({
  tabId,
  scanId,
  rootId,
  rootLabel,
  compareOverlay,
}: FolderTreeProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const density = useAppStore((s) => s.density);
  const rightPaneOpen = useAppStore((s) => s.rightPaneOpen);
  const toggleRightPane = useAppStore((s) => s.toggleRightPane);
  const hoveredNodeId = useAppStore((s) => s.hoveredNodeId);
  const setHoveredNodeId = useAppStore((s) => s.setHoveredNodeId);
  const tab = useAppStore((s) => s.tabs.find((item) => item.id === tabId) ?? null);
  const activeScopeId = tab?.activeScopeId ?? rootId;
  const dataVersion = tab?.dataVersion ?? 0;
  const summary = tab?.summary ?? null;

  const [sortBy, setSortBy] = useState<SortColumn>("size");
  const [sortDir, setSortDir] = useState<SortDir>("desc");
  const [expandedIds, setExpandedIds] = useState<Set<number>>(() => new Set([rootId]));
  const [childrenCache, setChildrenCache] = useState<Record<number, CachedBranch>>({});
  const [loadingIds, setLoadingIds] = useState<Set<number>>(() => new Set());
  const [visibleCols, setVisibleCols] = useState<Set<TreeColKey>>(() => new Set(DEFAULT_VISIBLE_COLS));
  const [colWidths, setColWidths] = useState<Record<string, number>>(() => {
    const initial: Record<string, number> = { deltaSize: 88, deltaFiles: 62 };
    for (const col of TREE_COLUMNS) initial[col.key] = col.defaultWidth;
    return initial;
  });
  const [colPickerOpen, setColPickerOpen] = useState(false);

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const pickerRef = useRef<HTMLDivElement | null>(null);
  const fetchGenRef = useRef(0);
  const expandedRef = useRef(expandedIds);
  expandedRef.current = expandedIds;

  const ops = useNodeOperations({ tabId, scanId, rootId });

  useEffect(() => {
    const initial = new Set([rootId]);
    expandedRef.current = initial;
    setExpandedIds(initial);
    setChildrenCache({});
  }, [scanId, rootId]);

  useEffect(() => {
    if (!colPickerOpen) return;
    const onDown = (e: MouseEvent) => {
      if (pickerRef.current && !pickerRef.current.contains(e.target as Node)) {
        setColPickerOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [colPickerOpen]);

  const fetchBranch = useCallback(
    async (parentId: number, offset = 0, append = false, gen?: number) => {
      setLoadingIds((prev) => {
        const next = new Set(prev);
        next.add(parentId);
        return next;
      });
      try {
        const page = await getTreeChildren({
          scanId,
          parentId,
          sortBy,
          sortDir,
          sizeMode,
          offset,
          limit: PAGE_SIZE,
        });
        if (gen !== undefined && gen !== fetchGenRef.current) {
          return;
        }
        const dirItems = page.items.filter((item) => item.isDir);
        if (dirItems.length > 0) {
          useAppStore.getState().registerNodeMeta(
            tabId,
            dirItems.map((item) => ({
              nodeId: item.nodeId,
              parentId: item.parentId,
              path: item.path,
            })),
          );
        }
        setChildrenCache((prev) => {
          const existing = append ? prev[parentId]?.items ?? [] : [];
          const seen = new Set(existing.map((i) => i.nodeId));
          const merged = append ? [...existing] : [];
          for (const row of dirItems) {
            if (!seen.has(row.nodeId)) {
              seen.add(row.nodeId);
              merged.push(row);
            }
          }
          return {
            ...prev,
            [parentId]: {
              items: merged,
              total: page.total,
              offsetLoaded: offset + page.items.length,
            },
          };
        });
      } catch (err) {
        if (gen === undefined || gen === fetchGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      } finally {
        if (gen === undefined || gen === fetchGenRef.current) {
          setLoadingIds((prev) => {
            if (!prev.has(parentId)) return prev;
            const next = new Set(prev);
            next.delete(parentId);
            return next;
          });
        }
      }
    },
    [scanId, sortBy, sortDir, sizeMode, tabId],
  );

  // Refresh root + all expanded branches when scan, sort, sizeMode, or dataVersion changes.
  useEffect(() => {
    const gen = ++fetchGenRef.current;
    const idsToLoad = new Set<number>([rootId, ...expandedRef.current]);
    for (const id of idsToLoad) {
      void fetchBranch(id, 0, false, gen);
    }
  }, [fetchBranch, rootId, dataVersion]);

  const rootRow = useMemo<NodeRowDto>(
    () => ({
      nodeId: rootId,
      parentId: rootId,
      name: rootLabel,
      path: summary?.rootPath ?? rootLabel,
      extension: "",
      isDir: true,
      hasChildren: true,
      logicalSize: summary?.totalLogicalBytes ?? 0,
      allocatedSize: summary?.totalAllocatedBytes ?? 0,
      percentOfParent: 100,
      fileCount: summary?.totalFiles ?? 0,
      folderCount: summary?.totalFolders ?? 0,
      mtimeSecs: 0,
      ctimeSecs: 0,
      atimeSecs: 0,
      attributes: "D",
      flags: 1,
      compressionPercent: 0,
    }),
    [rootId, rootLabel, summary],
  );

  const flatItems = useMemo<FlatTreeItem[]>(() => {
    const out: FlatTreeItem[] = [];
    const visit = (row: NodeRowDto, depth: number, isRoot: boolean) => {
      const isExpanded = expandedIds.has(row.nodeId);
      const cached = childrenCache[row.nodeId];
      const isLoading = loadingIds.has(row.nodeId);
      const knownNoSubdirs = cached !== undefined && cached.items.length === 0 && cached.offsetLoaded >= cached.total;
      const canExpand = isRoot
        ? !knownNoSubdirs
        : row.hasChildren && !knownNoSubdirs && (cached !== undefined || row.folderCount > 0 || row.hasChildren);

      out.push({
        kind: "node",
        row,
        depth,
        isRoot,
        isExpanded,
        isLoading,
        canExpand,
      });

      if (isExpanded && cached) {
        for (const child of cached.items) {
          visit(child, depth + 1, false);
        }
        const remaining = cached.total - cached.offsetLoaded;
        if (remaining > 0) {
          out.push({
            kind: "loadMore",
            parentId: row.nodeId,
            depth: depth + 1,
            remaining,
          });
        }
      }
    };

    visit(rootRow, 0, true);
    return out;
  }, [rootRow, expandedIds, childrenCache, loadingIds]);

  const effectiveRowHeight = density === "comfortable" ? 34 : ROW_HEIGHT;

  const virtualizer = useVirtualizer({
    count: flatItems.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => effectiveRowHeight,
    overscan: 10,
    initialRect: { width: 420, height: 600 },
    observeElementRect: observeViewportRect,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [effectiveRowHeight, virtualizer]);

  const activeColumns = useMemo(
    () => TREE_COLUMNS.filter((col) => visibleCols.has(col.key)),
    [visibleCols],
  );

  const hasCompare = Boolean(compareOverlay);
  const totalWidth = useMemo(() => {
    let width = 0;
    for (const col of activeColumns) width += colWidths[col.key] ?? col.defaultWidth;
    if (hasCompare) {
      width += (colWidths.deltaSize ?? 88) + (colWidths.deltaFiles ?? 62);
    }
    return width;
  }, [activeColumns, colWidths, hasCompare]);

  const toggleExpand = useCallback(
    (nodeId: number) => {
      setExpandedIds((prev) => {
        const next = new Set(prev);
        if (next.has(nodeId)) {
          next.delete(nodeId);
        } else {
          next.add(nodeId);
          if (!childrenCache[nodeId]) {
            void fetchBranch(nodeId, 0, false, fetchGenRef.current);
          }
        }
        return next;
      });
    },
    [childrenCache, fetchBranch],
  );

  const selectNode = useCallback(
    (row: NodeRowDto) => {
      const store = useAppStore.getState();
      store.setScope(tabId, row.nodeId, { parentId: row.parentId, path: row.path });
      store.setSelection(tabId, [row.nodeId], activeRowBytes(row, sizeMode));
    },
    [sizeMode, tabId],
  );

  const handleSort = useCallback(
    (col: ColumnDef) => {
      if (sortBy === col.sortKey) {
        setSortDir((d) => (d === "asc" ? "desc" : "asc"));
      } else {
        setSortBy(col.sortKey);
        setSortDir(col.align === "right" ? "desc" : "asc");
      }
    },
    [sortBy],
  );

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (isEditableTarget(event.target)) return;
      const nodeEntries: Array<{
        item: Extract<FlatTreeItem, { kind: "node" }>;
        flatIndex: number;
      }> = [];
      for (let i = 0; i < flatItems.length; i += 1) {
        const entry = flatItems[i];
        if (entry.kind === "node") {
          nodeEntries.push({ item: entry, flatIndex: i });
        }
      }
      const pos = nodeEntries.findIndex((entry) => entry.item.row.nodeId === activeScopeId);
      const current = pos >= 0 ? nodeEntries[pos].item : nodeEntries[0]?.item;
      if (!current) return;

      if (event.key === "ArrowDown" && pos >= 0 && pos + 1 < nodeEntries.length) {
        event.preventDefault();
        const nextEntry = nodeEntries[pos + 1];
        selectNode(nextEntry.item.row);
        virtualizer.scrollToIndex(nextEntry.flatIndex);
      } else if (event.key === "ArrowUp" && pos > 0) {
        event.preventDefault();
        const prevEntry = nodeEntries[pos - 1];
        selectNode(prevEntry.item.row);
        virtualizer.scrollToIndex(prevEntry.flatIndex);
      } else if (event.key === "ArrowRight" && current.canExpand && !current.isExpanded) {
        event.preventDefault();
        toggleExpand(current.row.nodeId);
      } else if (event.key === "ArrowLeft" && current.isExpanded && !current.isRoot) {
        event.preventDefault();
        toggleExpand(current.row.nodeId);
      } else if (event.key === "Delete" && !current.isRoot) {
        event.preventDefault();
        if (event.shiftKey) {
          ops.requestPermanentDelete([current.row]);
        } else {
          ops.requestRecycleBin([current.row]);
        }
      }
    },
    [activeScopeId, flatItems, ops, selectNode, toggleExpand, virtualizer],
  );

  const toggleColumn = (key: TreeColKey) => {
    if (key === "name") return;
    setVisibleCols((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const renderCell = (col: ColumnDef, item: Extract<FlatTreeItem, { kind: "node" }>) => {
    const { row, depth, isExpanded, isLoading, canExpand } = item;
    const width = colWidths[col.key] ?? col.defaultWidth;

    if (col.key === "name") {
      return (
        <div
          key={col.key}
          role="cell"
          className="fluent-grid-cell"
          style={{ width, paddingLeft: 6 + depth * 14 }}
          title={row.path}
        >
          {canExpand ? (
            <button
              type="button"
              className="tree-chevron"
              aria-label={t(locale, isExpanded ? "tree.collapse" : "tree.expand", { name: row.name })}
              onClick={(e) => {
                e.stopPropagation();
                toggleExpand(row.nodeId);
              }}
            >
              {isLoading ? (
                <Loader2 size={11} className="animate-spin" />
              ) : isExpanded ? (
                <ChevronDown size={12} />
              ) : (
                <ChevronRight size={12} />
              )}
            </button>
          ) : (
            <span className="tree-chevron-spacer" />
          )}
          {isExpanded ? (
            <FolderOpen size={13} style={{ color: "var(--accent-text)", marginRight: 5, flexShrink: 0 }} />
          ) : (
            <Folder size={13} style={{ color: "var(--status-warn)", marginRight: 5, flexShrink: 0 }} />
          )}
          {(() => {
            const safety =
              row.nodeId === rootId
                ? null
                : assessPathSafety({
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
          {(row.flags & NODE_FLAGS.CLOUD_OFFLINE) !== 0 && (
            <span
              className="ml-1.5 inline-flex items-center gap-0.5 text-[10px]"
              style={{ color: "var(--accent-text)", flexShrink: 0 }}
              title={t(locale, "safety.reason.cloud")}
            >
              <Cloud size={10} />
            </span>
          )}
        </div>
      );
    }

    if (col.key === "percent") {
      const pctWidth = Math.min(100, Math.max(0, row.percentOfParent));
      const level = pctWidth >= 75 ? "danger" : pctWidth >= 45 ? "warn" : "accent";
      return (
        <div
          key={col.key}
          role="cell"
          className="fluent-grid-cell"
          data-align="right"
          style={{ width }}
        >
          <span className="pct-cell-wrap w-full">
            <span
              className="pct-cell-bar tree-pct-bar"
              data-level={level}
              aria-hidden="true"
              style={{ width: `${pctWidth}%` }}
            />
            <span className="pct-cell-label">{formatPercent(row.percentOfParent)}</span>
          </span>
        </div>
      );
    }

    let content = "";
    switch (col.key) {
      case "size":
        content = formatBytes(activeRowBytes(row, sizeMode), unit);
        break;
      case "allocated":
        content = formatBytes(row.allocatedSize, unit);
        break;
      case "files":
        content = formatCount(row.fileCount);
        break;
      case "folders":
        content = formatCount(row.folderCount);
        break;
      case "modified":
        content = formatDate(row.mtimeSecs);
        break;
      case "created":
        content = formatDate(row.ctimeSecs);
        break;
      case "accessed":
        content = formatDate(row.atimeSecs);
        break;
      case "attributes":
        content = row.attributes || "—";
        break;
      case "compression":
        content = formatPercent(row.compressionPercent);
        break;
    }

    return (
      <div
        key={col.key}
        role="cell"
        className="fluent-grid-cell"
        data-align={col.align}
        style={{ width, color: col.key === "size" ? "var(--text-primary)" : "var(--text-secondary)" }}
      >
        <span className="fluent-grid-cell-text">{content}</span>
      </div>
    );
  };

  return (
    <section className="fluent-split-left" style={{ width: "100%", height: "100%" }}>
      <div className="fluent-pane-bar">
        <Folder size={13} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
        <span className="font-semibold truncate">{t(locale, "tree.title")}</span>
        <div className="ml-auto flex items-center gap-1.5">
          <button
            type="button"
            className="fluent-btn fluent-btn-icon"
            style={{ width: 24, height: 22 }}
            title={t(locale, rightPaneOpen ? "workspace.hidePanel" : "workspace.showPanel")}
            aria-label={t(locale, rightPaneOpen ? "workspace.hidePanel" : "workspace.showPanel")}
            aria-pressed={!rightPaneOpen}
            onClick={toggleRightPane}
          >
            {rightPaneOpen ? <PanelRightClose size={12} /> : <PanelRightOpen size={12} />}
          </button>
          <div ref={pickerRef} className="relative">
            <button
              type="button"
              className="fluent-btn"
              style={{ height: 22, padding: "0 7px", fontSize: 11 }}
              aria-label={t(locale, "tree.toggleColumns")}
              aria-expanded={colPickerOpen}
              onClick={() => setColPickerOpen((o) => !o)}
            >
              <Columns3 size={12} />
              {t(locale, "col.columns")}
            </button>

            {colPickerOpen && (
              <div className="fluent-col-picker-popover">
                {TREE_COLUMNS.map((col) => {
                  const label =
                    col.key === "size" && sizeMode === "allocated"
                      ? t(locale, "col.allocated")
                      : t(locale, col.labelKey);
                  return (
                    <label key={col.key} className="fluent-col-picker-item">
                      <input
                        type="checkbox"
                        checked={visibleCols.has(col.key)}
                        disabled={col.locked}
                        onChange={() => toggleColumn(col.key)}
                      />
                      <span>{label}</span>
                    </label>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      </div>

      <div
        className="fluent-grid-wrap"
        role="table"
        aria-label={t(locale, "tree.title")}
        tabIndex={0}
        onKeyDown={handleKeyDown}
      >
        <div ref={scrollRef} className="fluent-grid-scroll">
          <div style={{ minWidth: totalWidth }}>
            <div className="fluent-grid-header" role="row">
              {activeColumns.map((col) => {
                const label =
                  col.key === "size" && sizeMode === "allocated"
                    ? t(locale, "col.allocated")
                    : t(locale, col.labelKey);
                const width = colWidths[col.key] ?? col.defaultWidth;
                const activeSort = sortBy === col.sortKey;
                return (
                  <div
                    key={col.key}
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align={col.align}
                    style={{ width }}
                    onClick={() => handleSort(col)}
                  >
                    <span className="truncate">{label}</span>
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

              {hasCompare && (
                <>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: colWidths.deltaSize ?? 88 }}
                  >
                    <span>{t(locale, "col.deltaSize")}</span>
                  </div>
                  <div
                    role="columnheader"
                    className="fluent-grid-hcell"
                    data-align="right"
                    style={{ width: colWidths.deltaFiles ?? 62 }}
                  >
                    <span>{t(locale, "col.deltaFiles")}</span>
                  </div>
                </>
              )}
            </div>

            <div
              style={{
                height: `${virtualizer.getTotalSize()}px`,
                width: "100%",
                position: "relative",
              }}
            >
              {virtualizer.getVirtualItems().map((vRow) => {
                const item = flatItems[vRow.index];
                if (!item) return null;

                if (item.kind === "loadMore") {
                  return (
                    <div
                      key={`more-${item.parentId}`}
                      role="row"
                      className="fluent-grid-row"
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        height: `${vRow.size}px`,
                        transform: `translateY(${vRow.start}px)`,
                        paddingLeft: 24 + item.depth * 14,
                      }}
                    >
                      <button
                        type="button"
                        className="border-0 bg-transparent p-0 text-[11px] cursor-pointer"
                        style={{ color: "var(--accent-text)" }}
                        onClick={() =>
                          void fetchBranch(
                            item.parentId,
                            childrenCache[item.parentId]?.offsetLoaded ?? 0,
                            true,
                            fetchGenRef.current,
                          )
                        }
                      >
                        {t(locale, "tree.loadMore", { remaining: formatCount(item.remaining) })}
                      </button>
                    </div>
                  );
                }

                const { row, isRoot } = item;
                const isScope = row.nodeId === activeScopeId;
                const overlay = lookupOverlay(compareOverlay, row.path);
                const deltaBytes = overlay
                  ? sizeMode === "allocated"
                    ? overlay.deltaAllocated
                    : overlay.deltaLogical
                  : 0;

                return (
                  <div
                    key={row.nodeId}
                    role="row"
                    data-node-id={row.nodeId}
                    data-selected={isScope}
                    data-scope={isScope}
                    data-hovered={hoveredNodeId === row.nodeId}
                    className="fluent-grid-row"
                    onMouseEnter={() => setHoveredNodeId(row.nodeId)}
                    onMouseLeave={() => {
                      if (hoveredNodeId === row.nodeId) setHoveredNodeId(null);
                    }}
                    draggable={!isRoot}
                    onDragStart={(e) => {
                      if (isRoot) return;
                      e.dataTransfer.effectAllowed = "copy";
                      e.dataTransfer.setData(
                        COLLECTOR_DRAG_MIME,
                        encodeStagedDragPayload([
                          {
                            scanId,
                            nodeId: row.nodeId,
                            name: row.name,
                            path: row.path,
                            bytes: activeRowBytes(row, sizeMode),
                            isDir: row.isDir,
                            flags: row.flags,
                            extension: row.extension,
                          },
                        ]),
                      );
                    }}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      height: `${vRow.size}px`,
                      transform: `translateY(${vRow.start}px)`,
                    }}
                    onClick={() => selectNode(row)}
                    onDoubleClick={() => {
                      if (!isRoot) toggleExpand(row.nodeId);
                    }}
                    onContextMenu={(e: ReactMouseEvent) => {
                      selectNode(row);
                      ops.openContextMenu(e, row, [row]);
                    }}
                  >
                    {activeColumns.map((col) => renderCell(col, item))}
                    {hasCompare && (
                      <>
                        <div
                          role="cell"
                          className={`fluent-grid-cell ${
                            deltaBytes > 0
                              ? "delta-pos"
                              : deltaBytes < 0
                                ? "delta-neg"
                                : "delta-zero"
                          }`}
                          data-align="right"
                          style={{ width: colWidths.deltaSize ?? 88 }}
                          title={overlay?.status}
                        >
                          {overlay ? formatDeltaBytes(deltaBytes, unit) : "—"}
                        </div>
                        <div
                          role="cell"
                          className={`fluent-grid-cell ${
                            overlay && overlay.deltaFiles > 0
                              ? "delta-pos"
                              : overlay && overlay.deltaFiles < 0
                                ? "delta-neg"
                                : "delta-zero"
                          }`}
                          data-align="right"
                          style={{ width: colWidths.deltaFiles ?? 62 }}
                        >
                          {overlay ? formatDeltaCount(overlay.deltaFiles) : "—"}
                        </div>
                      </>
                    )}
                  </div>
                );
              })}
            </div>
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
    </section>
  );
}
