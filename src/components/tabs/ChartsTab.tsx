import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import {
  ArrowUp,
  ChevronRight,
  Disc,
  File,
  Folder,
  HardDrive,
  Layers,
  LayoutGrid,
  Loader2,
  ShieldAlert,
  Trash2,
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

export type ChartSubMode = "sunburst" | "treemap";

export const EXTENSION_GROUP_COLORS: Record<string, string> = {
  video: "#3b6cf2",
  archive: "#e07b1a",
  code: "#0ea5c6",
  image: "#1ca563",
  audio: "#7c4dff",
  disk_image: "#dc3d34",
  document: "#0d9488",
  other: "#6366f1",
};

const EXTENSION_GROUP_ORDER = [
  "disk_image",
  "video",
  "archive",
  "audio",
  "image",
  "code",
  "document",
  "other",
] as const;

// DaisyDisk-inspired spectral radial palette (base, ring-2 tint, ring-3 tint)
const DAISY_SPECTRUM: Array<[string, string, string]> = [
  ["#8b6cf6", "#a289f8", "#bca9fb"], // violet
  ["#4f8df9", "#72a6fb", "#97bffc"], // cobalt blue
  ["#38c996", "#5ed8ad", "#8ce5c6"], // emerald mint
  ["#f5c842", "#f7d56b", "#fae398"], // sunlit yellow
  ["#f58a42", "#f8a46c", "#fabf97"], // warm tangerine
  ["#f05a7e", "#f47f9b", "#f8a5b9"], // coral rose
  ["#e863b8", "#ee86c8", "#f4aad8"], // orchid pink
  ["#38bdf8", "#65cdfa", "#95ddfc"], // sky cyan
  ["#2dd4bf", "#5ee1d0", "#91ede1"], // aqua
  ["#fb7185", "#fc93a3", "#fdb7c2"], // salmon
  ["#a3e635", "#b9ec62", "#d0f393"], // lime
  ["#c084fc", "#cfa0fd", "#dfbffe"], // lavender
];

const OTHER_SLICE_COLOR = "#5b6577";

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

function getSliceTriplet(slice: ChartSliceDto, idx: number): [string, string, string] {
  if (slice.nodeId === null) return [OTHER_SLICE_COLOR, "#6b768a", "#7f8b9e"];
  return DAISY_SPECTRUM[idx % DAISY_SPECTRUM.length];
}

function polarToCartesian(cx: number, cy: number, radius: number, angleRad: number) {
  return {
    x: cx + radius * Math.cos(angleRad),
    y: cy + radius * Math.sin(angleRad),
  };
}

function describeArcSlice(
  cx: number,
  cy: number,
  rOuter: number,
  rInner: number,
  startAngle: number,
  endAngle: number,
): string {
  const sweep = endAngle - startAngle;
  const largeArc = sweep > Math.PI ? 1 : 0;
  const p1 = polarToCartesian(cx, cy, rOuter, startAngle);
  const p2 = polarToCartesian(cx, cy, rOuter, endAngle);
  const p3 = polarToCartesian(cx, cy, rInner, endAngle);
  const p4 = polarToCartesian(cx, cy, rInner, startAngle);
  return [
    `M ${p1.x.toFixed(2)} ${p1.y.toFixed(2)}`,
    `A ${rOuter} ${rOuter} 0 ${largeArc} 1 ${p2.x.toFixed(2)} ${p2.y.toFixed(2)}`,
    `L ${p3.x.toFixed(2)} ${p3.y.toFixed(2)}`,
    `A ${rInner} ${rInner} 0 ${largeArc} 0 ${p4.x.toFixed(2)} ${p4.y.toFixed(2)}`,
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

  // Sunburst (DaisyDisk-style) is primary; Treemap is the vivid block map view
  const [subMode, setSubMode] = useState<ChartSubMode>("sunburst");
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
  const [focusedSliceIdx, setFocusedSliceIdx] = useState<number | null>(null);
  const [ring2Children, setRing2Children] = useState<Record<number, NodeRowDto[]>>({});
  const [ring3Children, setRing3Children] = useState<Record<number, NodeRowDto[]>>({});
  const [hoveredOuter, setHoveredOuter] = useState<{
    parentIdx: number;
    child: NodeRowDto;
    depth: 2 | 3;
  } | null>(null);

  const syncedSliceIdx = useMemo(() => {
    if (globalHoveredNodeId === null) return null;
    const found = slices.findIndex((s) => s.nodeId === globalHoveredNodeId);
    return found >= 0 ? found : null;
  }, [globalHoveredNodeId, slices]);

  const hoveredSliceIdx = localHoveredSliceIdx ?? syncedSliceIdx;
  const activeInspectIdx = hoveredSliceIdx ?? focusedSliceIdx;

  const setHoveredSliceIdx = useCallback(
    (idx: number | null) => {
      setLocalHoveredSliceIdx(idx);
      const targetId = idx !== null ? (slices[idx]?.nodeId ?? null) : null;
      setGlobalHoveredNodeId(targetId);
    },
    [setGlobalHoveredNodeId, slices],
  );

  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const resizeTimerRef = useRef<number | null>(null);
  const treemapGenRef = useRef(0);
  const chartsGenRef = useRef(0);
  const rafRef = useRef<number | null>(null);

  // Measure treemap container with ResizeObserver + debounce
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
      setCanvasSize((prev) =>
        prev.width === width && prev.height === height ? prev : { width, height },
      );
    };

    readSize();

    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (resizeTimerRef.current !== null) {
        window.clearTimeout(resizeTimerRef.current);
      }
      resizeTimerRef.current = window.setTimeout(() => {
        resizeTimerRef.current = null;
        readSize();
      }, 120);
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
      if (resizeTimerRef.current !== null) {
        window.clearTimeout(resizeTimerRef.current);
        resizeTimerRef.current = null;
      }
    };
  }, [subMode]);

  // Fetch treemap rectangles
  useEffect(() => {
    if (subMode !== "treemap") return;
    const gen = ++treemapGenRef.current;
    setTreemapLoading(true);
    setHoveredRect(null);
    computeTreemap({
      scanId,
      scopeNodeId,
      width: Math.max(64, canvasSize.width),
      height: Math.max(64, canvasSize.height),
      sizeMode,
      maxRects: 500,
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

  // Fetch DaisyDisk Sunburst slices + depth-2 & depth-3 radial petals
  useEffect(() => {
    if (subMode !== "sunburst") return;
    const gen = ++chartsGenRef.current;
    setChartsLoading(true);
    setHoveredOuter(null);
    setFocusedSliceIdx(null);

    computeCharts({
      scanId,
      scopeNodeId,
      sizeMode,
      topN: 12,
    })
      .then(async (res) => {
        if (gen !== chartsGenRef.current) return;
        setSlices(res);
        const firstDirIdx = res.findIndex((s) => s.nodeId !== null);
        setFocusedSliceIdx(firstDirIdx >= 0 ? firstDirIdx : null);

        if (typeof getTreeChildren !== "function") return;
        const dirSlices = res.filter((s) => s.isDir && s.nodeId !== null).slice(0, 8);
        if (dirSlices.length === 0) {
          setRing2Children({});
          setRing3Children({});
          return;
        }

        const r2Pairs = await Promise.all(
          dirSlices.map((s) =>
            getTreeChildren({
              scanId,
              parentId: s.nodeId!,
              sortBy: sizeMode === "allocated" ? "allocated" : "size",
              sortDir: "desc",
              sizeMode,
              offset: 0,
              limit: 8,
            })
              .then((page) => [s.nodeId!, page.items] as const)
              .catch(() => [s.nodeId!, [] as NodeRowDto[]] as const),
          ),
        );
        if (gen !== chartsGenRef.current) return;

        const r2Map: Record<number, NodeRowDto[]> = {};
        const topDepth2Dirs: NodeRowDto[] = [];
        for (const [pid, items] of r2Pairs) {
          r2Map[pid] = items;
          for (const child of items) {
            if (child.isDir && child.hasChildren) {
              topDepth2Dirs.push(child);
            }
          }
        }
        setRing2Children(r2Map);

        // Fetch depth-3 grandchildren for the biggest depth-2 branches (DaisyDisk outer petals)
        topDepth2Dirs.sort((a, b) => {
          const ab = sizeMode === "allocated" ? a.allocatedSize : a.logicalSize;
          const bb = sizeMode === "allocated" ? b.allocatedSize : b.logicalSize;
          return bb - ab;
        });
        const r3Targets = topDepth2Dirs.slice(0, 8);
        if (r3Targets.length === 0) {
          setRing3Children({});
          return;
        }

        const r3Pairs = await Promise.all(
          r3Targets.map((child) =>
            getTreeChildren({
              scanId,
              parentId: child.nodeId,
              sortBy: sizeMode === "allocated" ? "allocated" : "size",
              sortDir: "desc",
              sizeMode,
              offset: 0,
              limit: 6,
            })
              .then((page) => [child.nodeId, page.items] as const)
              .catch(() => [child.nodeId, [] as NodeRowDto[]] as const),
          ),
        );
        if (gen !== chartsGenRef.current) return;
        const r3Map: Record<number, NodeRowDto[]> = {};
        for (const [pid, items] of r3Pairs) {
          r3Map[pid] = items;
        }
        setRing3Children(r3Map);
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

  // Fetch By Extension summary for Treemap right sidebar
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

  // Paint DPI-scaled vivid cushion treemap canvas at 60fps via rAF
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

  const joinScopeChildPath = useCallback((base: string, child: string) => {
    if (!base) return child;
    if (base.startsWith("/")) {
      const clean = base.replace(/\/+$/, "");
      return clean ? `${clean}/${child}` : `/${child}`;
    }
    return `${base.replace(/[\\/]+$/, "")}\\${child}`;
  }, []);

  const handleSliceDrill = useCallback(
    (slice: ChartSliceDto) => {
      if (slice.nodeId === null) return;
      const store = useAppStore.getState();
      if (slice.isDir) {
        const nextPath = joinScopeChildPath(scopePath, slice.label);
        store.setScope(tabId, slice.nodeId, { parentId: scopeNodeId, path: nextPath });
      } else {
        store.setSelection(tabId, [slice.nodeId], slice.bytes);
      }
    },
    [joinScopeChildPath, scopeNodeId, scopePath, tabId],
  );

  const chartsTotalBytes = useMemo(
    () => slices.reduce((acc, s) => acc + s.bytes, 0),
    [slices],
  );

  const isLoading = subMode === "treemap" ? treemapLoading : chartsLoading;

  const ring1Arcs = useMemo(() => {
    if (slices.length === 0 || chartsTotalBytes <= 0) return [];
    let angle = -Math.PI / 2;
    return slices.map((slice, idx) => {
      const fraction = slice.bytes / chartsTotalBytes;
      const sweep = fraction * Math.PI * 2;
      const startAngle = angle;
      const endAngle = angle + sweep;
      angle = endAngle;
      const [c1, c2, c3] = getSliceTriplet(slice, idx);
      return {
        slice,
        index: idx,
        color: c1,
        color2: c2,
        color3: c3,
        startAngle,
        endAngle,
        isFullCircle: slices.filter((s) => s.bytes > 0).length === 1 || fraction >= 0.9999,
      };
    });
  }, [slices, chartsTotalBytes]);

  const { ring2Arcs, ring3Arcs } = useMemo(() => {
    if (subMode !== "sunburst") return { ring2Arcs: [], ring3Arcs: [] };
    const r2: Array<{
      key: string;
      parentIdx: number;
      child: NodeRowDto;
      color: string;
      color3: string;
      startAngle: number;
      endAngle: number;
    }> = [];
    const r3: Array<{
      key: string;
      parentIdx: number;
      child: NodeRowDto;
      color: string;
      startAngle: number;
      endAngle: number;
    }> = [];

    for (const parent of ring1Arcs) {
      if (!parent.slice.isDir || parent.slice.nodeId === null) continue;
      const children = ring2Children[parent.slice.nodeId];
      if (!children || children.length === 0) continue;
      const parentBytes = parent.slice.bytes || 1;
      const span = parent.endAngle - parent.startAngle;
      let cursor = parent.startAngle;

      for (const child of children) {
        const bytes = sizeMode === "allocated" ? child.allocatedSize : child.logicalSize;
        if (bytes <= 0) continue;
        const frac = Math.min(1, bytes / parentBytes);
        const sweep = span * frac;
        if (sweep < 0.018) continue;
        const nextCursor = Math.min(parent.endAngle, cursor + sweep);
        if (nextCursor - cursor > 0.012) {
          r2.push({
            key: `r2-${parent.slice.nodeId}-${child.nodeId}`,
            parentIdx: parent.index,
            child,
            color: parent.color2,
            color3: parent.color3,
            startAngle: cursor,
            endAngle: nextCursor,
          });

          // Depth-3 outer petals
          const grandkids = ring3Children[child.nodeId];
          if (grandkids && grandkids.length > 0) {
            let gCursor = cursor;
            const gSpan = nextCursor - cursor;
            for (const gk of grandkids) {
              const gBytes = sizeMode === "allocated" ? gk.allocatedSize : gk.logicalSize;
              if (gBytes <= 0) continue;
              const gSweep = gSpan * Math.min(1, gBytes / bytes);
              if (gSweep < 0.012) continue;
              const gNext = Math.min(nextCursor, gCursor + gSweep);
              if (gNext - gCursor > 0.008) {
                r3.push({
                  key: `r3-${child.nodeId}-${gk.nodeId}`,
                  parentIdx: parent.index,
                  child: gk,
                  color: parent.color3,
                  startAngle: gCursor,
                  endAngle: gNext,
                });
              }
              gCursor = gNext;
            }
          }
        }
        cursor = nextCursor;
      }
    }
    return { ring2Arcs: r2, ring3Arcs: r3 };
  }, [ring1Arcs, ring2Children, ring3Children, sizeMode, subMode]);

  const stageSliceToCollector = useCallback(
    (slice: ChartSliceDto) => {
      if (slice.nodeId === null || slice.nodeId === rootId) return;
      const childPath = joinScopeChildPath(scopePath, slice.label);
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
    [joinScopeChildPath, rootId, scanId, scopePath],
  );

  const stageNodeToCollector = useCallback(
    (node: NodeRowDto) => {
      if (node.nodeId === rootId) return;
      useAppStore.getState().stageItems([
        {
          scanId,
          nodeId: node.nodeId,
          name: node.name,
          path: node.path,
          bytes: sizeMode === "allocated" ? node.allocatedSize : node.logicalSize,
          isDir: node.isDir,
          flags: node.flags,
          extension: node.extension,
        },
      ]);
    },
    [rootId, scanId, sizeMode],
  );

  const activeInspectSlice =
    activeInspectIdx !== null ? (slices[activeInspectIdx] ?? null) : null;
  const activeInspectColor =
    activeInspectIdx !== null && activeInspectSlice
      ? getSliceTriplet(activeInspectSlice, activeInspectIdx)[0]
      : "var(--accent)";
  const activeInspectChildren =
    activeInspectSlice && activeInspectSlice.nodeId !== null
      ? (ring2Children[activeInspectSlice.nodeId] ?? [])
      : [];

  const scopeTitle =
    scopePath.split(/[\\/]/).filter(Boolean).pop() || scopePath || t(locale, "charts.root");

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
              : t(locale, "charts.doubleClickHint")}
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
        <div className="daisy-sunburst-layout">
          <div className="daisy-canvas-stage">
            <svg
              data-testid="charts-sunburst-svg"
              viewBox="0 0 420 420"
              className="w-full max-w-[440px] max-h-[440px]"
              role="img"
              aria-label={t(locale, "charts.modeSunburst")}
            >
              {/* Ring 3: outer delicate petals (depth 3) */}
              {ring3Arcs.map((arc) => {
                const isFocused = hoveredOuter?.child.nodeId === arc.child.nodeId;
                const dimmed =
                  (activeInspectIdx !== null && activeInspectIdx !== arc.parentIdx) ||
                  (hoveredOuter !== null && !isFocused);
                return (
                  <path
                    key={arc.key}
                    d={describeArcSlice(210, 210, isFocused ? 196 : 191, 164, arc.startAngle, arc.endAngle)}
                    fill={arc.color}
                    fillOpacity={dimmed ? 0.25 : isFocused ? 1 : 0.78}
                    stroke={isFocused ? "#ffffff" : "var(--bg-surface)"}
                    strokeWidth={isFocused ? 1.5 : 0.9}
                    className="sunburst-arc"
                    style={{ cursor: "pointer" }}
                    onMouseEnter={() => {
                      setHoveredSliceIdx(arc.parentIdx);
                      setHoveredOuter({ parentIdx: arc.parentIdx, child: arc.child, depth: 3 });
                    }}
                    onMouseLeave={() => {
                      setHoveredOuter(null);
                      setHoveredSliceIdx(null);
                    }}
                    onClick={() => {
                      const bytes =
                        sizeMode === "allocated" ? arc.child.allocatedSize : arc.child.logicalSize;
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
                      sizeMode === "allocated" ? arc.child.allocatedSize : arc.child.logicalSize,
                      unit,
                    )}`}</title>
                  </path>
                );
              })}

              {/* Ring 2: child folders/files (depth 2) */}
              {ring2Arcs.map((arc) => {
                const isFocused = hoveredOuter?.child.nodeId === arc.child.nodeId;
                const dimmed =
                  (activeInspectIdx !== null && activeInspectIdx !== arc.parentIdx) ||
                  (hoveredOuter !== null && hoveredOuter.depth === 2 && !isFocused);
                return (
                  <path
                    key={arc.key}
                    d={describeArcSlice(210, 210, isFocused ? 164 : 161, 121, arc.startAngle, arc.endAngle)}
                    fill={arc.color}
                    fillOpacity={dimmed ? 0.3 : isFocused ? 1 : 0.86}
                    stroke={isFocused ? "#ffffff" : "var(--bg-surface)"}
                    strokeWidth={isFocused ? 1.8 : 1.1}
                    className="sunburst-arc"
                    style={{ cursor: "pointer" }}
                    onMouseEnter={() => {
                      setHoveredSliceIdx(arc.parentIdx);
                      setHoveredOuter({ parentIdx: arc.parentIdx, child: arc.child, depth: 2 });
                    }}
                    onMouseLeave={() => {
                      setHoveredOuter(null);
                      setHoveredSliceIdx(null);
                    }}
                    onClick={() => {
                      setFocusedSliceIdx(arc.parentIdx);
                      const bytes =
                        sizeMode === "allocated" ? arc.child.allocatedSize : arc.child.logicalSize;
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
                      sizeMode === "allocated" ? arc.child.allocatedSize : arc.child.logicalSize,
                      unit,
                    )}`}</title>
                  </path>
                );
              })}

              {/* Ring 1: primary sectors (depth 1) with crisp white highlight on active branch */}
              {ring1Arcs.map((arc) => {
                const isHighlighted = activeInspectIdx === arc.index;
                const dimmed = activeInspectIdx !== null && activeInspectIdx !== arc.index;
                const clickable = arc.slice.nodeId !== null;
                const rOuter = isHighlighted ? 121 : 118;
                const rInner = 66;

                return arc.isFullCircle ? (
                  <circle
                    key={arc.index}
                    cx={210}
                    cy={210}
                    r={92}
                    fill="none"
                    stroke={arc.color}
                    strokeWidth={52}
                    opacity={dimmed ? 0.35 : 0.96}
                    className="sunburst-arc"
                    onMouseEnter={() => setHoveredSliceIdx(arc.index)}
                    onMouseLeave={() => setHoveredSliceIdx(null)}
                    onClick={() => {
                      setFocusedSliceIdx(arc.index);
                      if (!arc.slice.isDir) handleSliceDrill(arc.slice);
                    }}
                    onDoubleClick={() => handleSliceDrill(arc.slice)}
                  />
                ) : (
                  <path
                    key={arc.index}
                    d={describeArcSlice(210, 210, rOuter, rInner, arc.startAngle, arc.endAngle)}
                    fill={arc.color}
                    fillOpacity={dimmed ? 0.34 : isHighlighted ? 1 : 0.9}
                    stroke={isHighlighted ? "#ffffff" : "var(--bg-surface)"}
                    strokeWidth={isHighlighted ? 2.2 : 1.5}
                    className="sunburst-arc"
                    style={{ cursor: clickable ? "pointer" : "default" }}
                    onMouseEnter={() => {
                      setHoveredOuter(null);
                      setHoveredSliceIdx(arc.index);
                    }}
                    onMouseLeave={() => setHoveredSliceIdx(null)}
                    onClick={() => {
                      if (!clickable) return;
                      setFocusedSliceIdx(arc.index);
                      useAppStore.getState().setSelection(tabId, [arc.slice.nodeId!], arc.slice.bytes);
                    }}
                    onDoubleClick={() => handleSliceDrill(arc.slice)}
                  >
                    <title>{`${arc.slice.label} — ${formatBytes(arc.slice.bytes, unit)} (${formatPercent(arc.slice.percent)})`}</title>
                  </path>
                );
              })}

              {/* Center hub disk (DaisyDisk style) */}
              <g
                style={{ cursor: scopeNodeId !== rootId ? "pointer" : "default" }}
                onClick={() => {
                  if (scopeNodeId !== rootId) handleGoUp();
                }}
              >
                <circle
                  cx={210}
                  cy={210}
                  r={62}
                  fill="var(--bg-mica)"
                  stroke="var(--border-strong)"
                  strokeWidth={2}
                />
                <circle
                  cx={210}
                  cy={210}
                  r={57}
                  fill="none"
                  stroke="var(--border-subtle)"
                  strokeWidth={1}
                />
                <text
                  x={210}
                  y={197}
                  textAnchor="middle"
                  fill="var(--text-secondary)"
                  fontSize={11.5}
                  fontWeight={600}
                >
                  {(() => {
                    const label = hoveredOuter
                      ? hoveredOuter.child.name
                      : hoveredSliceIdx !== null && slices[hoveredSliceIdx]
                        ? slices[hoveredSliceIdx].label
                        : scopeTitle;
                    return label.length > 15 ? `${label.slice(0, 14)}…` : label;
                  })()}
                </text>
                <text
                  x={210}
                  y={219}
                  textAnchor="middle"
                  fill="var(--text-primary)"
                  fontSize={16}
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
                  x={210}
                  y={237}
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

            {/* Floating DaisyDisk-style active sector callout */}
            {(hoveredOuter || (hoveredSliceIdx !== null && slices[hoveredSliceIdx])) && (
              <div className="daisy-callout">
                <div className="text-[11.5px] font-semibold truncate" style={{ color: "var(--text-primary)" }}>
                  {hoveredOuter ? hoveredOuter.child.name : slices[hoveredSliceIdx!].label}
                </div>
                <div
                  className="num text-[14px] font-bold mt-0.5"
                  style={{ textAlign: "left", color: activeInspectColor }}
                >
                  {formatBytes(
                    hoveredOuter
                      ? sizeMode === "allocated"
                        ? hoveredOuter.child.allocatedSize
                        : hoveredOuter.child.logicalSize
                      : slices[hoveredSliceIdx!].bytes,
                    unit,
                  )}
                </div>
              </div>
            )}
          </div>

          {/* DaisyDisk-inspired Right Inspector Sidebar */}
          <aside className="daisy-sidebar" aria-label={t(locale, "charts.modeSunburst")}>
            <div className="daisy-sidebar-header">
              <div className="flex items-center gap-2 min-w-0">
                <HardDrive size={15} style={{ color: "var(--accent-text)", flexShrink: 0 }} />
                <div className="min-w-0">
                  <div className="font-semibold text-[12.5px] truncate">{scopeTitle}</div>
                  <div className="text-[10.5px] truncate" style={{ color: "var(--text-muted)" }}>
                    {t(locale, "charts.items", { count: formatCount(slices.length) })}
                  </div>
                </div>
              </div>
              <span className="num font-bold text-[12.5px] shrink-0">
                {formatBytes(chartsTotalBytes, unit)}
              </span>
            </div>

            <div className="daisy-list-scroll">
              {slices.map((slice, idx) => {
                const color = getSliceTriplet(slice, idx)[0];
                const isActive = activeInspectIdx === idx;
                const clickable = slice.nodeId !== null;
                const canStage = clickable && slice.nodeId !== rootId;
                const childPath = joinScopeChildPath(scopePath, slice.label);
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
                      data-hovered={isActive}
                      disabled={!clickable}
                      onMouseEnter={() => setHoveredSliceIdx(idx)}
                      onMouseLeave={() => setHoveredSliceIdx(null)}
                      onClick={() => {
                        setFocusedSliceIdx(idx);
                        handleSliceDrill(slice);
                      }}
                    >
                      <span
                        style={{
                          width: 8,
                          height: 8,
                          borderRadius: 999,
                          background: color,
                          flexShrink: 0,
                        }}
                      />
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
                      <span className="num text-[11px]" style={{ color: "var(--text-primary)" }}>
                        {formatBytes(slice.bytes, unit)}
                      </span>
                      {slice.isDir && (
                        <ChevronRight size={11} style={{ color: "var(--text-muted)", flexShrink: 0 }} />
                      )}
                    </button>
                    {canStage && slice.nodeId !== null && (
                      <button
                        type="button"
                        data-testid={`chart-stage-${slice.nodeId}`}
                        className="fluent-btn fluent-btn-icon"
                        style={{ width: 22, height: 22, flexShrink: 0 }}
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

            {activeInspectSlice && activeInspectChildren.length > 0 && (
              <div className="daisy-selected-section">
                <div className="flex items-center justify-between gap-2 text-[11.5px]">
                  <span className="font-semibold truncate" style={{ color: activeInspectColor }}>
                    {activeInspectSlice.label}
                  </span>
                  <span className="num font-semibold shrink-0">
                    {formatBytes(activeInspectSlice.bytes, unit)}
                  </span>
                </div>
                <div className="flex flex-col gap-1">
                  {activeInspectChildren.slice(0, 6).map((child) => {
                    const bytes =
                      sizeMode === "allocated" ? child.allocatedSize : child.logicalSize;
                    return (
                      <div key={child.nodeId} className="flex items-center gap-1.5 text-[11px]">
                        <span
                          style={{
                            width: 6,
                            height: 6,
                            borderRadius: 999,
                            background: activeInspectColor,
                            opacity: 0.78,
                            flexShrink: 0,
                          }}
                        />
                        {child.isDir ? (
                          <Folder size={11} style={{ color: "var(--text-muted)", flexShrink: 0 }} />
                        ) : (
                          <File size={11} style={{ color: "var(--text-muted)", flexShrink: 0 }} />
                        )}
                        <button
                          type="button"
                          className="truncate flex-1 text-left border-0 bg-transparent p-0 text-inherit cursor-pointer hover:underline"
                          onClick={() => {
                            if (child.isDir) {
                              useAppStore.getState().setScope(tabId, child.nodeId, {
                                parentId: child.parentId,
                                path: child.path,
                              });
                            } else {
                              useAppStore.getState().setSelection(tabId, [child.nodeId], bytes);
                            }
                          }}
                        >
                          {child.name}
                        </button>
                        <span className="num text-[10.5px]" style={{ color: "var(--text-secondary)" }}>
                          {formatBytes(bytes, unit)}
                        </span>
                        <button
                          type="button"
                          className="fluent-btn fluent-btn-icon"
                          style={{ width: 20, height: 20, flexShrink: 0 }}
                          title={t(locale, "charts.addToCollector")}
                          aria-label={t(locale, "charts.addToCollector")}
                          onClick={() => stageNodeToCollector(child)}
                        >
                          <Layers size={10} />
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}

            {activeInspectSlice && activeInspectSlice.nodeId !== null && activeInspectSlice.nodeId !== rootId && (
              <div className="daisy-action-footer">
                <button
                  type="button"
                  className="daisy-collect-card"
                  onClick={() => stageSliceToCollector(activeInspectSlice)}
                >
                  <span className="inline-flex items-center gap-2.5 min-w-0">
                    <span
                      className="inline-flex items-center justify-center rounded-full shrink-0"
                      style={{
                        width: 30,
                        height: 30,
                        background: "var(--accent-subtle)",
                        color: "var(--accent-text)",
                      }}
                    >
                      <Trash2 size={14} />
                    </span>
                    <span className="text-left min-w-0">
                      <span className="block num font-bold text-[13px]" style={{ textAlign: "left" }}>
                        {formatBytes(activeInspectSlice.bytes, unit)}
                      </span>
                      <span className="block text-[10.5px] truncate" style={{ color: "var(--text-secondary)" }}>
                        {t(locale, "collector.add")}
                      </span>
                    </span>
                  </span>
                  <ChevronRight size={14} style={{ color: "var(--text-muted)", flexShrink: 0 }} />
                </button>
              </div>
            )}
          </aside>
        </div>
      )}
    </div>
  );
}
