import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import {
  ArrowUp,
  BarChart2,
  Disc,
  File,
  Folder,
  Layers,
  LayoutGrid,
  Loader2,
  PieChart,
  ShieldAlert,
} from "lucide-react";
import { formatBytes, formatCount, formatPercent } from "../../lib/format";
import { t } from "../../lib/i18n";
import {
  computeCharts,
  computeTreemap,
  getExtensionsSummary,
  getTreeChildren,
} from "../../lib/ipc";
import { assessPathSafety } from "../../lib/safety";
import { useAppStore } from "../../store/appStore";
import type {
  ChartSliceDto,
  ExtensionBucketDto,
  NodeRowDto,
  TreemapRectDto,
} from "../../types/api";
import { paintBeveledTreemap } from "../BottomTreemapDock";
import { COLLECTOR_DRAG_MIME } from "../StagingCollector";

export interface ChartsTabProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId?: number;
}

export type ChartSubMode = "sunburst" | "treemap" | "pie" | "bar";

export const EXTENSION_GROUP_COLORS: Record<string, string> = {
  video: "#7c3aed",
  archive: "#d97706",
  code: "#2563eb",
  image: "#059669",
  audio: "#db2777",
  disk_image: "#dc2626",
  document: "#0891b2",
  other: "#475569",
};

const EXTENSION_GROUP_ORDER = [
  "video",
  "archive",
  "code",
  "image",
  "audio",
  "disk_image",
  "document",
  "other",
] as const;

const SLICE_PALETTE = [
  "#3b82f6",
  "#8b5cf6",
  "#10b981",
  "#f59e0b",
  "#ec4899",
  "#06b6d4",
  "#ef4444",
  "#6366f1",
  "#14b8a6",
  "#f97316",
  "#84cc16",
  "#a855f7",
];

const OTHER_SLICE_COLOR = "#64748b";

export function getExtensionGroupColor(group: string): string {
  return EXTENSION_GROUP_COLORS[group] ?? EXTENSION_GROUP_COLORS.other;
}

export function hitTestTreemap<
  T extends { x: number; y: number; w: number; h: number; depth?: number },
>(rects: readonly T[], x: number, y: number): T | null {
  let best: T | null = null;
  let bestDepth = -Infinity;
  for (let i = 0; i < rects.length; i += 1) {
    const r = rects[i];
    if (r.w <= 0 || r.h <= 0) continue;
    if (x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) {
      const depth = r.depth ?? 0;
      if (best === null || depth >= bestDepth) {
        best = r;
        bestDepth = depth;
      }
    }
  }
  return best;
}

function getSliceColor(slice: ChartSliceDto, index: number): string {
  if (slice.nodeId === null) return OTHER_SLICE_COLOR;
  return SLICE_PALETTE[index % SLICE_PALETTE.length];
}

function describeArcSlice(
  cx: number,
  cy: number,
  rOuter: number,
  rInner: number,
  startAngle: number,
  endAngle: number,
): string {
  const x1 = cx + rOuter * Math.cos(startAngle);
  const y1 = cy + rOuter * Math.sin(startAngle);
  const x2 = cx + rOuter * Math.cos(endAngle);
  const y2 = cy + rOuter * Math.sin(endAngle);
  const x3 = cx + rInner * Math.cos(endAngle);
  const y3 = cy + rInner * Math.sin(endAngle);
  const x4 = cx + rInner * Math.cos(startAngle);
  const y4 = cy + rInner * Math.sin(startAngle);
  const largeArc = endAngle - startAngle > Math.PI ? 1 : 0;

  return [
    `M ${x1.toFixed(2)} ${y1.toFixed(2)}`,
    `A ${rOuter} ${rOuter} 0 ${largeArc} 1 ${x2.toFixed(2)} ${y2.toFixed(2)}`,
    `L ${x3.toFixed(2)} ${y3.toFixed(2)}`,
    `A ${rInner} ${rInner} 0 ${largeArc} 0 ${x4.toFixed(2)} ${y4.toFixed(2)}`,
    "Z",
  ].join(" ");
}

export function ChartsTab({ tabId, scanId, scopeNodeId, rootId = 0 }: ChartsTabProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const theme = useAppStore((s) => s.theme);
  const tab = useAppStore((s) => s.tabs.find((item) => item.id === tabId) ?? null);
  const globalHoveredNodeId = useAppStore((s) => s.hoveredNodeId);
  const setGlobalHoveredNodeId = useAppStore((s) => s.setHoveredNodeId);
  const dataVersion = tab?.dataVersion ?? 0;
  const scopePath =
    tab?.scopePaths[scopeNodeId] ?? (scopeNodeId === rootId ? tab?.rootPath ?? "" : "");

  const [subMode, setSubMode] = useState<ChartSubMode>("treemap");
  const [canvasSize, setCanvasSize] = useState<{ width: number; height: number }>({
    width: 800,
    height: 480,
  });
  const [rects, setRects] = useState<TreemapRectDto[]>([]);
  const [treemapLoading, setTreemapLoading] = useState(false);
  const [hoveredRect, setHoveredRect] = useState<TreemapRectDto | null>(null);
  const [hoverPos, setHoverPos] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [selectedNodeId, setSelectedNodeId] = useState<number | null>(null);
  const [extBuckets, setExtBuckets] = useState<ExtensionBucketDto[]>([]);

  const [slices, setSlices] = useState<ChartSliceDto[]>([]);
  const [chartsLoading, setChartsLoading] = useState(false);
  const [localHoveredSliceIdx, setLocalHoveredSliceIdx] = useState<number | null>(null);

  const syncedSliceIdx = useMemo(() => {
    if (globalHoveredNodeId === null) return null;
    const found = slices.findIndex((s) => s.nodeId === globalHoveredNodeId);
    return found >= 0 ? found : null;
  }, [globalHoveredNodeId, slices]);

  const hoveredSliceIdx = localHoveredSliceIdx ?? syncedSliceIdx;

  const setHoveredSliceIdx = useCallback(
    (idx: number | null) => {
      setLocalHoveredSliceIdx(idx);
      const targetId = idx !== null ? (slices[idx]?.nodeId ?? null) : null;
      setGlobalHoveredNodeId(targetId);
    },
    [setGlobalHoveredNodeId, slices],
  );
  const [sunburstOuter, setSunburstOuter] = useState<Record<number, NodeRowDto[]>>({});
  const [hoveredOuter, setHoveredOuter] = useState<{
    parentIdx: number;
    child: NodeRowDto;
  } | null>(null);

  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const resizeTimerRef = useRef<number | null>(null);
  const treemapGenRef = useRef(0);
  const chartsGenRef = useRef(0);
  const rafRef = useRef<number | null>(null);

  // Measure treemap container with ResizeObserver + 120ms debounce on resize
  useEffect(() => {
    if (subMode !== "treemap") return;
    const el = containerRef.current;
    if (!el) return;

    const readSize = () => {
      const rect = el.getBoundingClientRect();
      const width = Math.floor(
        rect.width > 0 ? rect.width : el.clientWidth > 0 ? el.clientWidth : 800,
      );
      const height = Math.floor(
        rect.height > 0 ? rect.height : el.clientHeight > 0 ? el.clientHeight : 480,
      );
      return { width, height };
    };

    const initial = readSize();
    if (initial.width > 0 && initial.height > 0) {
      setCanvasSize((prev) =>
        prev.width === initial.width && prev.height === initial.height ? prev : initial,
      );
    }

    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      if (resizeTimerRef.current !== null) {
        window.clearTimeout(resizeTimerRef.current);
      }
      resizeTimerRef.current = window.setTimeout(() => {
        resizeTimerRef.current = null;
        const next = readSize();
        if (next.width > 0 && next.height > 0) {
          setCanvasSize((prev) =>
            prev.width === next.width && prev.height === next.height ? prev : next,
          );
        }
      }, 120);
    });
    ro.observe(el);

    return () => {
      ro.disconnect();
      if (resizeTimerRef.current !== null) {
        window.clearTimeout(resizeTimerRef.current);
        resizeTimerRef.current = null;
      }
    };
  }, [subMode]);

  useEffect(() => {
    setHoveredRect(null);
    setSelectedNodeId(null);
    setHoveredSliceIdx(null);
  }, [scanId, scopeNodeId]);

  // Fetch treemap rectangles
  useEffect(() => {
    if (subMode !== "treemap") return;
    if (canvasSize.width <= 0 || canvasSize.height <= 0) return;

    const gen = ++treemapGenRef.current;
    setTreemapLoading(true);
    computeTreemap({
      scanId,
      scopeNodeId,
      width: canvasSize.width,
      height: canvasSize.height,
      sizeMode,
      maxRects: 1200,
    })
      .then((res) => {
        if (gen !== treemapGenRef.current) return;
        setRects(res);
      })
      .catch((err) => {
        if (gen === treemapGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      })
      .finally(() => {
        if (gen === treemapGenRef.current) {
          setTreemapLoading(false);
        }
      });
  }, [subMode, scanId, scopeNodeId, canvasSize.width, canvasSize.height, sizeMode, dataVersion]);

  // Fetch sunburst/pie/bar chart slices (+ outer ring children for concentric Sunburst)
  useEffect(() => {
    if (subMode === "treemap") return;
    const gen = ++chartsGenRef.current;
    setChartsLoading(true);
    setHoveredOuter(null);
    computeCharts({
      scanId,
      scopeNodeId,
      sizeMode,
      topN: 12,
    })
      .then((res) => {
        if (gen !== chartsGenRef.current) return;
        setSlices(res);
        if (subMode === "sunburst" && typeof getTreeChildren === "function") {
          const dirSlices = res.filter((s) => s.isDir && s.nodeId !== null).slice(0, 6);
          if (dirSlices.length === 0) {
            setSunburstOuter({});
            return;
          }
          Promise.all(
            dirSlices.map((s) =>
              getTreeChildren({
                scanId,
                parentId: s.nodeId!,
                sortBy: sizeMode === "allocated" ? "allocated" : "size",
                sortDir: "desc",
                sizeMode,
                offset: 0,
                limit: 6,
              })
                .then((page) => [s.nodeId!, page.items] as const)
                .catch(() => [s.nodeId!, [] as NodeRowDto[]] as const),
            ),
          ).then((pairs) => {
            if (gen !== chartsGenRef.current) return;
            const map: Record<number, NodeRowDto[]> = {};
            for (const [pid, items] of pairs) {
              map[pid] = items;
            }
            setSunburstOuter(map);
          });
        }
      })
      .catch((err) => {
        if (gen === chartsGenRef.current) {
          useAppStore.getState().setToastError(String(err));
        }
      })
      .finally(() => {
        if (gen === chartsGenRef.current) {
          setChartsLoading(false);
        }
      });
  }, [subMode, scanId, scopeNodeId, sizeMode, dataVersion]);

  const treemapTotalBytes = useMemo(
    () => rects.reduce((acc, r) => acc + r.bytes, 0),
    [rects],
  );

  // Fetch By Extension summary for the modern 3-pane right sidebar in Treemap mode
  useEffect(() => {
    if (subMode !== "treemap" || typeof getExtensionsSummary !== "function") return;
    let cancelled = false;
    getExtensionsSummary({ scanId, scopeNodeId, sizeMode })
      .then((res) => {
        if (!cancelled) setExtBuckets(res.slice(0, 10));
      })
      .catch(() => {
        if (!cancelled) setExtBuckets([]);
      });
    return () => {
      cancelled = true;
    };
  }, [subMode, scanId, scopeNodeId, sizeMode, dataVersion]);

  const extDonutArcs = useMemo(() => {
    const total = extBuckets.reduce((sum, b) => sum + b.bytes, 0);
    if (total <= 0) return [];
    let angle = -Math.PI / 2;
    return extBuckets.slice(0, 8).map((b, i) => {
      const sweep = (b.bytes / total) * Math.PI * 2;
      const start = angle;
      const end = angle + sweep;
      angle = end;
      return {
        key: `${b.extension}-${i}`,
        color: getExtensionGroupColor(b.extensionGroup),
        start,
        end,
        isFull: sweep >= Math.PI * 1.999,
      };
    });
  }, [extBuckets]);

  // Paint DPI-scaled cushion-bevel treemap canvas at 60fps via rAF
  useEffect(() => {
    if (subMode !== "treemap") return;
    const canvas = canvasRef.current;
    if (!canvas) return;

    const draw = () => {
      paintBeveledTreemap(canvas, rects, canvasSize.width, canvasSize.height, {
        theme,
        unit,
        hoveredNodeId: hoveredRect?.nodeId ?? globalHoveredNodeId,
        selectedNodeId,
      });
    };

    if (typeof requestAnimationFrame === "function") {
      rafRef.current = requestAnimationFrame(draw);
      return () => {
        if (rafRef.current !== null) {
          cancelAnimationFrame(rafRef.current);
          rafRef.current = null;
        }
      };
    }
    draw();
  }, [subMode, rects, canvasSize, hoveredRect, globalHoveredNodeId, selectedNodeId, theme, unit]);

  const toCanvasCoords = useCallback(
    (event: ReactMouseEvent<HTMLCanvasElement>) => {
      const el = event.currentTarget;
      const box = el.getBoundingClientRect();
      const scaleX = box.width > 0 ? canvasSize.width / box.width : 1;
      const scaleY = box.height > 0 ? canvasSize.height / box.height : 1;
      return {
        x: (event.clientX - box.left) * scaleX,
        y: (event.clientY - box.top) * scaleY,
        relX: event.clientX - box.left,
        relY: event.clientY - box.top,
      };
    },
    [canvasSize.width, canvasSize.height],
  );

  const handleCanvasMouseMove = useCallback(
    (event: ReactMouseEvent<HTMLCanvasElement>) => {
      const { x, y, relX, relY } = toCanvasCoords(event);
      const hit = hitTestTreemap(rects, x, y);
      setHoveredRect((prev) => (prev?.nodeId === hit?.nodeId ? prev : hit));
      setHoverPos({ x: relX, y: relY });
    },
    [rects, toCanvasCoords],
  );

  const handleCanvasClick = useCallback(
    (event: ReactMouseEvent<HTMLCanvasElement>) => {
      const { x, y } = toCanvasCoords(event);
      const hit = hitTestTreemap(rects, x, y);
      if (!hit) {
        setSelectedNodeId(null);
        useAppStore.getState().setSelection(tabId, [], 0);
        return;
      }
      setSelectedNodeId(hit.nodeId);
      useAppStore.getState().setSelection(tabId, [hit.nodeId], hit.bytes);
    },
    [rects, tabId, toCanvasCoords],
  );

  const handleCanvasDoubleClick = useCallback(
    (event: ReactMouseEvent<HTMLCanvasElement>) => {
      const { x, y } = toCanvasCoords(event);
      const hit = hitTestTreemap(rects, x, y);
      if (hit && hit.isDir) {
        useAppStore
          .getState()
          .setScope(
            tabId,
            hit.nodeId,
            hit.depth === 1 ? { parentId: scopeNodeId, path: hit.path } : undefined,
          );
      }
    },
    [rects, scopeNodeId, tabId, toCanvasCoords],
  );

  const handleGoUp = useCallback(() => {
    if (!tab || scopeNodeId === rootId) return;
    const parentId = tab.scopeParents[scopeNodeId] ?? rootId;
    useAppStore.getState().setScope(tabId, parentId);
  }, [rootId, scopeNodeId, tab, tabId]);

  const handleSliceClick = useCallback(
    (slice: ChartSliceDto) => {
      if (slice.nodeId === null) return;
      const store = useAppStore.getState();
      if (slice.isDir) {
        const nextPath = scopePath
          ? `${scopePath.replace(/\\+$/, "")}\\${slice.label}`
          : slice.label;
        store.setScope(tabId, slice.nodeId, { parentId: scopeNodeId, path: nextPath });
      } else {
        store.setSelection(tabId, [slice.nodeId], slice.bytes);
      }
    },
    [scopeNodeId, scopePath, tabId],
  );

  const chartsTotalBytes = useMemo(
    () => slices.reduce((acc, s) => acc + s.bytes, 0),
    [slices],
  );

  const maxSliceBytes = useMemo(
    () => slices.reduce((max, s) => (s.bytes > max ? s.bytes : max), 0),
    [slices],
  );

  const isLoading = subMode === "treemap" ? treemapLoading : chartsLoading;

  const pieArcs = useMemo(() => {
    if (slices.length === 0 || chartsTotalBytes <= 0) return [];
    let angle = -Math.PI / 2;
    return slices.map((slice, idx) => {
      const fraction = slice.bytes / chartsTotalBytes;
      const sweep = fraction * Math.PI * 2;
      const startAngle = angle;
      const endAngle = angle + sweep;
      angle = endAngle;
      return {
        slice,
        index: idx,
        color: getSliceColor(slice, idx),
        startAngle,
        endAngle,
        isFullCircle: slices.filter((s) => s.bytes > 0).length === 1 || fraction >= 0.9999,
      };
    });
  }, [slices, chartsTotalBytes]);

  const sunburstOuterArcs = useMemo(() => {
    if (subMode !== "sunburst") return [];
    const arcs: Array<{
      key: string;
      parentIdx: number;
      child: NodeRowDto;
      color: string;
      startAngle: number;
      endAngle: number;
    }> = [];
    for (const parent of pieArcs) {
      if (!parent.slice.isDir || parent.slice.nodeId === null) continue;
      const children = sunburstOuter[parent.slice.nodeId];
      if (!children || children.length === 0) continue;
      const parentBytes = parent.slice.bytes || 1;
      const span = parent.endAngle - parent.startAngle;
      let cursor = parent.startAngle;
      for (const child of children) {
        const bytes = sizeMode === "allocated" ? child.allocatedSize : child.logicalSize;
        if (bytes <= 0) continue;
        const frac = Math.min(1, bytes / parentBytes);
        const sweep = span * frac;
        if (sweep < 0.025) continue;
        const nextCursor = Math.min(parent.endAngle, cursor + sweep);
        if (nextCursor - cursor > 0.015) {
          arcs.push({
            key: `${parent.slice.nodeId}-${child.nodeId}`,
            parentIdx: parent.index,
            child,
            color: parent.color,
            startAngle: cursor,
            endAngle: nextCursor,
          });
        }
        cursor = nextCursor;
      }
    }
    return arcs;
  }, [pieArcs, sizeMode, subMode, sunburstOuter]);

  const stageSliceToCollector = useCallback(
    (slice: ChartSliceDto) => {
      if (slice.nodeId === null || slice.nodeId === rootId) return;
      const childPath = scopePath
        ? `${scopePath.replace(/[\\/]+$/, "")}\\${slice.label}`
        : slice.label;
      useAppStore.getState().stageItems([
        {
          scanId,
          nodeId: slice.nodeId,
          name: slice.label,
          path: childPath,
          bytes: slice.bytes,
          isDir: slice.isDir,
        },
      ]);
    },
    [rootId, scanId, scopePath],
  );

  return (
    <div className="flex flex-1 flex-col min-h-0 min-w-0">
      <div className="fluent-pane-bar">
        <div className="fluent-segmented" role="group" aria-label={t(locale, "tab.charts")}>
          <button
            type="button"
            className="fluent-segmented-item flex items-center gap-1"
            data-active={subMode === "sunburst"}
            aria-pressed={subMode === "sunburst"}
            onClick={() => setSubMode("sunburst")}
          >
            <Disc size={12} />
            {t(locale, "charts.modeSunburst")}
          </button>
          <button
            type="button"
            className="fluent-segmented-item flex items-center gap-1"
            data-active={subMode === "treemap"}
            aria-pressed={subMode === "treemap"}
            onClick={() => setSubMode("treemap")}
          >
            <LayoutGrid size={12} />
            {t(locale, "charts.treemap")}
          </button>
          <button
            type="button"
            className="fluent-segmented-item flex items-center gap-1"
            data-active={subMode === "pie"}
            aria-pressed={subMode === "pie"}
            onClick={() => setSubMode("pie")}
          >
            <PieChart size={12} />
            {t(locale, "charts.pie")}
          </button>
          <button
            type="button"
            className="fluent-segmented-item flex items-center gap-1"
            data-active={subMode === "bar"}
            aria-pressed={subMode === "bar"}
            onClick={() => setSubMode("bar")}
          >
            <BarChart2 size={12} />
            {t(locale, "charts.bar")}
          </button>
        </div>

        <button
          type="button"
          className="fluent-btn"
          style={{ height: 22, padding: "0 7px", fontSize: 11 }}
          disabled={scopeNodeId === rootId}
          onClick={handleGoUp}
          title={t(locale, "charts.up")}
        >
          <ArrowUp size={12} />
          {t(locale, "charts.up")}
        </button>

        {scopePath && (
          <span
            className="truncate text-[11px]"
            style={{ color: "var(--text-secondary)", fontFamily: "var(--font-mono)" }}
            title={scopePath}
          >
            {scopePath}
          </span>
        )}

        <span
          className="ml-auto flex items-center gap-2 text-[11px]"
          style={{ color: "var(--text-muted)" }}
        >
          {isLoading && <Loader2 size={12} className="animate-spin" />}
          <span>
            {subMode === "sunburst"
              ? t(locale, "charts.sunburstHint")
              : subMode === "treemap"
                ? t(locale, "charts.doubleClickHint")
                : t(locale, "charts.clickSliceHint")}
          </span>
        </span>
      </div>

      {subMode === "treemap" ? (
        <div className="flex flex-1 min-h-0 min-w-0 overflow-hidden">
          <div className="flex flex-1 flex-col min-h-0 min-w-0">
            <div
              ref={containerRef}
              className="relative flex-1 min-h-0 min-w-0 overflow-hidden"
              style={{ background: "var(--bg-input)" }}
            >
              <canvas
                ref={canvasRef}
                data-testid="treemap-canvas"
                style={{
                  display: "block",
                  width: `${canvasSize.width}px`,
                  height: `${canvasSize.height}px`,
                  cursor: hoveredRect ? (hoveredRect.isDir ? "pointer" : "default") : "default",
                }}
                onMouseMove={(e) => {
                  handleCanvasMouseMove(e);
                  const { x, y } = toCanvasCoords(e);
                  const hit = hitTestTreemap(rects, x, y);
                  setGlobalHoveredNodeId(hit?.nodeId ?? null);
                }}
                onMouseLeave={() => {
                  setHoveredRect(null);
                  setGlobalHoveredNodeId(null);
                }}
                onClick={handleCanvasClick}
                onDoubleClick={handleCanvasDoubleClick}
              />

              {rects.length === 0 && !treemapLoading && (
                <div
                  className="absolute inset-0 flex items-center justify-center text-xs"
                  style={{ color: "var(--text-muted)", pointerEvents: "none" }}
                >
                  {t(locale, "charts.empty")}
                </div>
              )}

              {hoveredRect && (
                <div
                  className="fluent-treemap-tooltip"
                  style={{
                    left: Math.min(hoverPos.x + 14, Math.max(8, canvasSize.width - 230)),
                    top: Math.min(hoverPos.y + 14, Math.max(8, canvasSize.height - 92)),
                  }}
                >
                  <div className="font-semibold truncate" style={{ color: "var(--text-primary)" }}>
                    {hoveredRect.name}
                  </div>
                  <div className="flex items-center gap-2 text-[11px] mt-0.5">
                    <span className="num font-semibold" style={{ color: "var(--accent-text)" }}>
                      {formatBytes(hoveredRect.bytes, unit)}
                    </span>
                    <span className="num" style={{ color: "var(--text-secondary)" }}>
                      {treemapTotalBytes > 0
                        ? formatPercent((hoveredRect.bytes / treemapTotalBytes) * 100)
                        : "0.0%"}
                    </span>
                    <span style={{ color: "var(--text-muted)" }}>
                      {t(locale, `ext.group.${hoveredRect.extensionGroup}`)}
                    </span>
                  </div>
                  <div
                    className="truncate text-[10px] mt-0.5"
                    style={{ color: "var(--text-muted)", fontFamily: "var(--font-mono)" }}
                  >
                    {hoveredRect.path}
                  </div>
                </div>
              )}
            </div>

            <div
              className="flex items-center gap-3 px-3 py-1.5 flex-wrap text-[10.5px]"
              style={{
                background: "var(--bg-surface-alt)",
                borderTop: "1px solid var(--border-subtle)",
                color: "var(--text-secondary)",
              }}
            >
              {EXTENSION_GROUP_ORDER.map((group) => (
                <span key={group} className="inline-flex items-center gap-1.5">
                  <span
                    style={{
                      width: 9,
                      height: 9,
                      borderRadius: 2,
                      background: getExtensionGroupColor(group),
                      display: "inline-block",
                    }}
                  />
                  {t(locale, `ext.group.${group}`)}
                </span>
              ))}
            </div>
          </div>

          {extBuckets.length > 0 && (
            <aside className="charts-side-panel" aria-label={t(locale, "charts.byExtension")}>
              <div className="charts-side-section">
                <div className="charts-side-heading">{t(locale, "charts.byExtension")}</div>
                <div className="flex flex-col gap-1">
                  {extBuckets.map((b, idx) => (
                    <div key={`${b.extension}-${idx}`} className="charts-ext-row">
                      <span
                        className="charts-ext-swatch"
                        style={{ background: getExtensionGroupColor(b.extensionGroup) }}
                      />
                      <span
                        className="truncate flex-1"
                        style={{ fontFamily: "var(--font-mono)", fontSize: 11 }}
                      >
                        {b.extension ? `.${b.extension}` : "(none)"}
                      </span>
                      <span className="num text-[11px]" style={{ color: "var(--text-primary)" }}>
                        {formatBytes(b.bytes, unit)}
                      </span>
                      <span
                        className="num text-[10.5px]"
                        style={{ width: 40, color: "var(--text-muted)" }}
                      >
                        {formatPercent(b.percent)}
                      </span>
                    </div>
                  ))}
                </div>
              </div>

              <div className="charts-side-section">
                <div className="charts-side-heading">{t(locale, "charts.fileTypes")}</div>
                <div className="flex items-center gap-3">
                  <svg viewBox="0 0 84 84" width={76} height={76} className="shrink-0" aria-hidden="true">
                    {extDonutArcs.map((arc) =>
                      arc.isFull ? (
                        <circle
                          key={arc.key}
                          cx={42}
                          cy={42}
                          r={31}
                          fill="none"
                          stroke={arc.color}
                          strokeWidth={13}
                        />
                      ) : (
                        <path
                          key={arc.key}
                          d={describeArcSlice(42, 42, 38, 24, arc.start, arc.end)}
                          fill={arc.color}
                        />
                      ),
                    )}
                  </svg>
                  <div className="flex flex-col gap-1 text-[11px] min-w-0">
                    <div>
                      <div style={{ color: "var(--text-muted)", fontSize: 10 }}>
                        {t(locale, "col.files")}
                      </div>
                      <div className="num font-semibold" style={{ textAlign: "left" }}>
                        {formatCount(tab?.summary?.totalFiles ?? 0)}
                      </div>
                    </div>
                    <div>
                      <div style={{ color: "var(--text-muted)", fontSize: 10 }}>
                        {t(locale, "col.size")}
                      </div>
                      <div className="num font-semibold" style={{ textAlign: "left" }}>
                        {formatBytes(treemapTotalBytes || (tab?.summary?.totalLogicalBytes ?? 0), unit)}
                      </div>
                    </div>
                  </div>
                </div>
              </div>

              <div className="charts-side-section">
                <div className="charts-side-heading">{t(locale, "charts.hintsTitle")}</div>
                <div className="charts-hint-box">
                  <div className="flex items-start gap-2">
                    <ShieldAlert
                      size={14}
                      style={{ color: "var(--status-warn-text)", flexShrink: 0, marginTop: 2 }}
                    />
                    <div className="min-w-0">
                      <div className="font-semibold text-[11.5px]">
                        {t(locale, "charts.largeFilesDetected")}
                      </div>
                      <p className="m-0 mt-0.5 text-[10.5px]" style={{ color: "var(--text-secondary)" }}>
                        {t(locale, "charts.largeFilesHint")}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="fluent-btn w-full mt-2"
                    style={{ height: 24, fontSize: 11 }}
                    onClick={() => useAppStore.getState().setActiveView("fileView")}
                  >
                    {t(locale, "charts.showLargeFiles")}
                  </button>
                </div>
              </div>
            </aside>
          )}
        </div>
      ) : slices.length === 0 && !chartsLoading ? (
        <div
          className="flex flex-1 items-center justify-center text-xs"
          style={{ color: "var(--text-muted)" }}
        >
          {t(locale, "charts.empty")}
        </div>
      ) : (
        <div className="flex flex-1 min-h-0 min-w-0 overflow-auto p-4 gap-6 flex-wrap md:flex-nowrap">
          <div className="flex flex-1 items-center justify-center min-w-[260px]">
            {subMode === "sunburst" ? (
              <svg
                data-testid="charts-sunburst-svg"
                viewBox="0 0 340 340"
                className="w-full max-w-[380px] max-h-[380px]"
                role="img"
                aria-label={t(locale, "charts.modeSunburst")}
              >
                {/* Outer depth-2 concentric ring */}
                {sunburstOuterArcs.map((arc) => {
                  const isFocused = hoveredOuter?.child.nodeId === arc.child.nodeId;
                  const dimmed =
                    (hoveredSliceIdx !== null && hoveredSliceIdx !== arc.parentIdx) ||
                    (hoveredOuter !== null && !isFocused);
                  const d = describeArcSlice(
                    170,
                    170,
                    isFocused ? 160 : 154,
                    118,
                    arc.startAngle,
                    arc.endAngle,
                  );
                  return (
                    <path
                      key={arc.key}
                      d={d}
                      fill={arc.color}
                      fillOpacity={isFocused ? 0.92 : dimmed ? 0.22 : 0.56}
                      stroke="var(--bg-surface)"
                      strokeWidth={1.25}
                      className="sunburst-arc"
                      onMouseEnter={() => {
                        setHoveredOuter({ parentIdx: arc.parentIdx, child: arc.child });
                        setHoveredSliceIdx(arc.parentIdx);
                      }}
                      onMouseLeave={() => {
                        setHoveredOuter(null);
                        setHoveredSliceIdx(null);
                      }}
                      onClick={() => {
                        const bytes =
                          sizeMode === "allocated"
                            ? arc.child.allocatedSize
                            : arc.child.logicalSize;
                        useAppStore.getState().setSelection(tabId, [arc.child.nodeId], bytes);
                      }}
                      onDoubleClick={() => {
                        if (arc.child.isDir) {
                          useAppStore.getState().setScope(tabId, arc.child.nodeId, {
                            parentId: arc.child.parentId,
                            path: arc.child.path,
                          });
                        }
                      }}
                    >
                      <title>{`${arc.child.name} — ${formatBytes(
                        sizeMode === "allocated"
                          ? arc.child.allocatedSize
                          : arc.child.logicalSize,
                        unit,
                      )}`}</title>
                    </path>
                  );
                })}

                {/* Inner depth-1 primary ring */}
                {pieArcs.map((arc) => {
                  const isHovered = hoveredSliceIdx === arc.index && hoveredOuter === null;
                  const dimmed = hoveredSliceIdx !== null && hoveredSliceIdx !== arc.index;
                  const clickable = arc.slice.nodeId !== null;
                  const rOuter = isHovered ? 116 : 114;
                  const rInner = 64;

                  return arc.isFullCircle ? (
                    <circle
                      key={arc.index}
                      cx={170}
                      cy={170}
                      r={89}
                      fill="none"
                      stroke={arc.color}
                      strokeWidth={50}
                      opacity={dimmed ? 0.35 : 0.95}
                      className="sunburst-arc"
                      onMouseEnter={() => setHoveredSliceIdx(arc.index)}
                      onMouseLeave={() => setHoveredSliceIdx(null)}
                      onClick={() => handleSliceClick(arc.slice)}
                    />
                  ) : (
                    <path
                      key={arc.index}
                      d={describeArcSlice(170, 170, rOuter, rInner, arc.startAngle, arc.endAngle)}
                      fill={arc.color}
                      fillOpacity={dimmed ? 0.32 : isHovered ? 1 : 0.88}
                      stroke="var(--bg-surface)"
                      strokeWidth={1.6}
                      className="sunburst-arc"
                      style={{ cursor: clickable ? "pointer" : "default" }}
                      onMouseEnter={() => {
                        setHoveredOuter(null);
                        setHoveredSliceIdx(arc.index);
                      }}
                      onMouseLeave={() => setHoveredSliceIdx(null)}
                      onClick={() => handleSliceClick(arc.slice)}
                    >
                      <title>{`${arc.slice.label} — ${formatBytes(arc.slice.bytes, unit)} (${formatPercent(arc.slice.percent)})`}</title>
                    </path>
                  );
                })}

                {/* Interactive Sunburst center hub */}
                <g
                  style={{ cursor: scopeNodeId !== rootId ? "pointer" : "default" }}
                  onClick={() => {
                    if (scopeNodeId !== rootId) handleGoUp();
                  }}
                >
                  <circle
                    cx={170}
                    cy={170}
                    r={60}
                    fill="var(--bg-surface-alt)"
                    stroke="var(--border-subtle)"
                    strokeWidth={1}
                  />
                  <text
                    x={170}
                    y={158}
                    textAnchor="middle"
                    fill="var(--text-primary)"
                    fontSize={12}
                    fontWeight={700}
                  >
                    {(() => {
                      const label = hoveredOuter
                        ? hoveredOuter.child.name
                        : hoveredSliceIdx !== null && slices[hoveredSliceIdx]
                          ? slices[hoveredSliceIdx].label
                          : scopePath.split("\\").filter(Boolean).pop() ||
                            scopePath ||
                            t(locale, "charts.root");
                      return label.length > 15 ? `${label.slice(0, 14)}…` : label;
                    })()}
                  </text>
                  <text
                    x={170}
                    y={178}
                    textAnchor="middle"
                    fill="var(--accent-text)"
                    fontSize={13}
                    fontWeight={700}
                    style={{ fontFamily: "var(--font-mono)" }}
                  >
                    {formatBytes(
                      hoveredOuter
                        ? sizeMode === "allocated"
                          ? hoveredOuter.child.allocatedSize
                          : hoveredOuter.child.logicalSize
                        : hoveredSliceIdx !== null && slices[hoveredSliceIdx]
                          ? slices[hoveredSliceIdx].bytes
                          : chartsTotalBytes,
                      unit,
                    )}
                  </text>
                  <text
                    x={170}
                    y={196}
                    textAnchor="middle"
                    fill="var(--text-muted)"
                    fontSize={10}
                  >
                    {hoveredOuter
                      ? formatPercent(hoveredOuter.child.percentOfParent)
                      : hoveredSliceIdx !== null && slices[hoveredSliceIdx]
                        ? formatPercent(slices[hoveredSliceIdx].percent)
                        : scopeNodeId !== rootId
                          ? t(locale, "charts.up")
                          : t(locale, "charts.items", { count: formatCount(slices.length) })}
                  </text>
                </g>
              </svg>
            ) : subMode === "pie" ? (
              <svg
                data-testid="charts-pie-svg"
                viewBox="0 0 280 280"
                className="w-full max-w-[320px] max-h-[320px]"
                role="img"
                aria-label={t(locale, "charts.pie")}
              >
                {pieArcs.map((arc) => {
                  const isHovered = hoveredSliceIdx === arc.index;
                  const midAngle = (arc.startAngle + arc.endAngle) / 2;
                  const offset = isHovered ? 6 : 0;
                  const tx = Math.cos(midAngle) * offset;
                  const ty = Math.sin(midAngle) * offset;
                  const clickable = arc.slice.nodeId !== null;

                  return arc.isFullCircle ? (
                    <circle
                      key={arc.index}
                      cx={140}
                      cy={140}
                      r={95}
                      fill="none"
                      stroke={arc.color}
                      strokeWidth={50}
                      style={{ cursor: clickable ? "pointer" : "default" }}
                      onMouseEnter={() => setHoveredSliceIdx(arc.index)}
                      onMouseLeave={() => setHoveredSliceIdx(null)}
                      onClick={() => handleSliceClick(arc.slice)}
                    />
                  ) : (
                    <path
                      key={arc.index}
                      d={describeArcSlice(140, 140, 120, 68, arc.startAngle, arc.endAngle)}
                      fill={arc.color}
                      fillOpacity={hoveredSliceIdx === null || isHovered ? 0.95 : 0.65}
                      stroke="var(--bg-surface)"
                      strokeWidth={1.5}
                      transform={`translate(${tx.toFixed(2)}, ${ty.toFixed(2)})`}
                      style={{ cursor: clickable ? "pointer" : "default", transition: "transform 120ms ease" }}
                      onMouseEnter={() => setHoveredSliceIdx(arc.index)}
                      onMouseLeave={() => setHoveredSliceIdx(null)}
                      onClick={() => handleSliceClick(arc.slice)}
                    />
                  );
                })}

                <text
                  x={140}
                  y={134}
                  textAnchor="middle"
                  fill="var(--text-primary)"
                  fontSize={13}
                  fontWeight={600}
                >
                  {hoveredSliceIdx !== null && slices[hoveredSliceIdx]
                    ? formatBytes(slices[hoveredSliceIdx].bytes, unit)
                    : formatBytes(chartsTotalBytes, unit)}
                </text>
                <text
                  x={140}
                  y={152}
                  textAnchor="middle"
                  fill="var(--text-muted)"
                  fontSize={10.5}
                >
                  {hoveredSliceIdx !== null && slices[hoveredSliceIdx]
                    ? slices[hoveredSliceIdx].label.slice(0, 18)
                    : t(locale, "charts.items", { count: formatCount(slices.length) })}
                </text>
              </svg>
            ) : (
              <svg
                data-testid="charts-bar-svg"
                viewBox={`0 0 540 ${Math.max(120, slices.length * 30 + 16)}`}
                className="w-full max-w-[620px]"
                role="img"
                aria-label={t(locale, "charts.bar")}
              >
                {slices.map((slice, idx) => {
                  const y = 10 + idx * 30;
                  const barMaxW = 240;
                  const barW =
                    maxSliceBytes > 0 ? Math.max(2, (slice.bytes / maxSliceBytes) * barMaxW) : 0;
                  const isHovered = hoveredSliceIdx === idx;
                  const color = getSliceColor(slice, idx);
                  const clickable = slice.nodeId !== null;
                  const shortLabel =
                    slice.label.length > 20 ? `${slice.label.slice(0, 19)}…` : slice.label;

                  return (
                    <g
                      key={`${slice.nodeId ?? "other"}-${idx}`}
                      style={{ cursor: clickable ? "pointer" : "default" }}
                      onMouseEnter={() => setHoveredSliceIdx(idx)}
                      onMouseLeave={() => setHoveredSliceIdx(null)}
                      onClick={() => handleSliceClick(slice)}
                    >
                      <rect
                        x={0}
                        y={y - 2}
                        width={540}
                        height={26}
                        rx={3}
                        fill={isHovered ? "var(--bg-row-hover)" : "transparent"}
                      />
                      <text
                        x={145}
                        y={y + 15}
                        textAnchor="end"
                        fill="var(--text-primary)"
                        fontSize={11}
                        fontWeight={slice.isDir ? 600 : 400}
                      >
                        {shortLabel}
                      </text>
                      <rect
                        x={156}
                        y={y + 3}
                        width={barMaxW}
                        height={16}
                        rx={2}
                        fill="var(--bar-track)"
                      />
                      <rect
                        x={156}
                        y={y + 3}
                        width={barW}
                        height={16}
                        rx={2}
                        fill={color}
                        fillOpacity={hoveredSliceIdx === null || isHovered ? 0.95 : 0.7}
                      />
                      <text
                        x={406}
                        y={y + 15}
                        fill="var(--text-secondary)"
                        fontSize={10.5}
                      >
                        {`${formatBytes(slice.bytes, unit)} (${formatPercent(slice.percent)})`}
                      </text>
                    </g>
                  );
                })}
              </svg>
            )}
          </div>

          <div
            className="flex flex-col gap-1 min-w-[260px] w-full md:w-[340px] shrink-0 overflow-y-auto"
            style={{
              borderLeft: "1px solid var(--border-subtle)",
              paddingLeft: 14,
            }}
          >
            {slices.map((slice, idx) => {
              const color = getSliceColor(slice, idx);
              const isHovered = hoveredSliceIdx === idx;
              const clickable = slice.nodeId !== null;
              const canStage = clickable && slice.nodeId !== rootId;
              const childPath = scopePath
                ? `${scopePath.replace(/[\\/]+$/, "")}\\${slice.label}`
                : slice.label;
              const safety = clickable
                ? assessPathSafety({
                    name: slice.label,
                    path: childPath,
                    isDir: slice.isDir,
                  })
                : null;
              return (
                <div
                  key={`${slice.nodeId ?? "other"}-${idx}`}
                  className="flex items-center gap-1"
                  draggable={canStage}
                  onDragStart={(e) => {
                    if (!canStage || slice.nodeId === null) return;
                    e.dataTransfer.setData(
                      COLLECTOR_DRAG_MIME,
                      JSON.stringify([
                        {
                          scanId,
                          nodeId: slice.nodeId,
                          name: slice.label,
                          path: childPath,
                          bytes: slice.bytes,
                          isDir: slice.isDir,
                        },
                      ]),
                    );
                    e.dataTransfer.effectAllowed = "copy";
                  }}
                >
                  <button
                    type="button"
                    data-testid={
                      slice.nodeId !== null ? `chart-legend-${slice.nodeId}` : "chart-legend-other"
                    }
                    className="fluent-chart-legend-row flex-1 min-w-0"
                    data-hovered={isHovered}
                    disabled={!clickable}
                    onMouseEnter={() => setHoveredSliceIdx(idx)}
                    onMouseLeave={() => setHoveredSliceIdx(null)}
                    onClick={() => handleSliceClick(slice)}
                  >
                    <span
                      style={{
                        width: 10,
                        height: 10,
                        borderRadius: 2,
                        background: color,
                        flexShrink: 0,
                      }}
                    />
                    {slice.isDir ? (
                      <Folder size={12} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                    ) : (
                      <File size={12} style={{ color: "var(--text-muted)", flexShrink: 0 }} />
                    )}
                    {safety && (
                      <span
                        className="safety-dot"
                        data-tier={safety.tier}
                        title={t(locale, safety.reasonKey)}
                        aria-label={t(locale, `safety.${safety.tier}`)}
                      />
                    )}
                    <span className="truncate flex-1 text-left">
                      {slice.nodeId === null ? t(locale, "charts.other") : slice.label}
                    </span>
                    <span className="num text-[11px]" style={{ color: "var(--text-secondary)" }}>
                      {formatBytes(slice.bytes, unit)}
                    </span>
                    <span
                      className="num text-[10.5px] w-[46px]"
                      style={{ color: "var(--text-muted)" }}
                    >
                      {formatPercent(slice.percent)}
                    </span>
                  </button>
                  {canStage && slice.nodeId !== null && (
                    <button
                      type="button"
                      data-testid={`chart-stage-${slice.nodeId}`}
                      className="fluent-btn fluent-btn-icon"
                      style={{ width: 24, height: 24, flexShrink: 0 }}
                      title={t(locale, "charts.addToCollector")}
                      aria-label={t(locale, "charts.addToCollector")}
                      onClick={() => stageSliceToCollector(slice)}
                    >
                      <Layers size={11} />
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
