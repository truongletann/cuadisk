import { useCallback, useEffect, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import { LayoutGrid, X } from "lucide-react";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { computeTreemap, isTauriRuntime } from "../lib/ipc";
import { useAppStore } from "../store/appStore";
import type { ThemeMode, TreemapRectDto, UnitMode } from "../types/api";
import { getExtensionGroupColor, hitTestTreemap } from "./tabs/ChartsTab";

const VIVID_EXT_PALETTE = [
  "#dc3d34", // coral crimson
  "#e67e22", // vivid amber
  "#d49b16", // warm gold
  "#1ca563", // emerald
  "#0d9488", // deep teal
  "#2575e6", // sapphire blue
  "#7c4dff", // royal violet
  "#c43e8c", // orchid magenta
  "#3b82f6", // bright cobalt
  "#e15a47", // vermilion
];

function hashString(str: string): number {
  let h = 2166136261;
  for (let i = 0; i < str.length; i += 1) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function getTreemapTileColor(rect: Pick<TreemapRectDto, "name" | "extensionGroup">): string {
  if (rect.extensionGroup && rect.extensionGroup !== "other") {
    return getExtensionGroupColor(rect.extensionGroup);
  }
  const dotIdx = rect.name.lastIndexOf(".");
  const extKey =
    dotIdx > 0 && dotIdx < rect.name.length - 1
      ? rect.name.slice(dotIdx + 1).toLowerCase()
      : rect.name.toLowerCase();
  return VIVID_EXT_PALETTE[hashString(extKey) % VIVID_EXT_PALETTE.length];
}

function drawRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const radius = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + radius);
  ctx.lineTo(x + w, y + h - radius);
  ctx.quadraticCurveTo(x + w, y + h, x + w - radius, y + h);
  ctx.lineTo(x + radius, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - radius);
  ctx.lineTo(x, y + radius);
  ctx.quadraticCurveTo(x, y, x + radius, y);
  ctx.closePath();
}

export function paintBeveledTreemap(
  canvas: HTMLCanvasElement,
  rects: TreemapRectDto[],
  width: number,
  height: number,
  opts: {
    theme: ThemeMode;
    unit: UnitMode;
    hoveredNodeId: number | null;
    selectedNodeId: number | null;
  },
): void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  const dpr =
    typeof window !== "undefined" && window.devicePixelRatio ? window.devicePixelRatio : 1;
  const targetW = Math.max(1, Math.floor(width * dpr));
  const targetH = Math.max(1, Math.floor(height * dpr));

  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);

  const bgFill = opts.theme === "dark" ? "#090d14" : "#e6ebf3";
  ctx.fillStyle = bgFill;
  ctx.fillRect(0, 0, width, height);

  const borderColor =
    opts.theme === "dark" ? "rgba(9, 13, 20, 0.9)" : "rgba(255, 255, 255, 0.92)";

  for (let i = 0; i < rects.length; i += 1) {
    const r = rects[i];
    if (r.w <= 0.75 || r.h <= 0.75) continue;

    const isHovered = opts.hoveredNodeId === r.nodeId;
    const isSelected = opts.selectedNodeId === r.nodeId;
    const baseColor = getTreemapTileColor(r);

    const pad = r.w >= 12 && r.h >= 12 ? 1.25 : 0.5;
    const x = r.x + pad;
    const y = r.y + pad;
    const rw = Math.max(0.5, r.w - pad * 2);
    const rh = Math.max(0.5, r.h - pad * 2);
    const rounded = rw >= 16 && rh >= 16;

    ctx.save();
    if (rounded) {
      drawRoundedRectPath(ctx, x, y, rw, rh, 3.5);
      ctx.clip();
    }

    ctx.fillStyle = baseColor;
    ctx.globalAlpha = isHovered || isSelected ? 1 : 0.92;
    ctx.fillRect(x, y, rw, rh);

    // Rich diagonal sheen + bottom depth for clean Windows 11 cushion blocks
    if (rw >= 8 && rh >= 8 && typeof ctx.createLinearGradient === "function") {
      const grad = ctx.createLinearGradient(x, y, x + rw * 0.25, y + rh);
      grad.addColorStop(0, "rgba(255, 255, 255, 0.22)");
      grad.addColorStop(0.35, "rgba(255, 255, 255, 0.04)");
      grad.addColorStop(1, "rgba(0, 0, 0, 0.28)");
      ctx.globalAlpha = 1;
      ctx.fillStyle = grad;
      ctx.fillRect(x, y, rw, rh);
    }

    if (isHovered || isSelected) {
      ctx.fillStyle = "rgba(255, 255, 255, 0.16)";
      ctx.fillRect(x, y, rw, rh);
    }

    if (rw >= 52 && rh >= 22) {
      const bigTile = rw >= 140 && rh >= 56;
      ctx.shadowColor = "rgba(0, 0, 0, 0.42)";
      ctx.shadowBlur = 3;
      ctx.shadowOffsetY = 1;
      ctx.font = bigTile
        ? '700 13px "Segoe UI Variable Text", "Segoe UI", sans-serif'
        : '600 11px "Segoe UI Variable Text", "Segoe UI", sans-serif';
      ctx.fillStyle = "#ffffff";
      ctx.textBaseline = "top";
      ctx.fillText(r.name, x + 7, y + 6);

      if (rw >= 70 && rh >= 38) {
        ctx.font = bigTile
          ? '600 11.5px "Cascadia Mono", "Consolas", monospace'
          : '500 10px "Cascadia Mono", "Consolas", monospace';
        ctx.fillStyle = "rgba(255, 255, 255, 0.9)";
        ctx.fillText(formatBytes(r.bytes, opts.unit), x + 7, y + (bigTile ? 24 : 20));
      }
      ctx.shadowColor = "transparent";
      ctx.shadowBlur = 0;
    }

    ctx.restore();

    ctx.globalAlpha = 1;
    ctx.lineWidth = isSelected ? 2 : isHovered ? 1.6 : 1;
    ctx.strokeStyle = isSelected || isHovered ? "#ffffff" : borderColor;
    if (rounded) {
      drawRoundedRectPath(ctx, x, y, rw, rh, 3.5);
      ctx.stroke();
    } else {
      ctx.strokeRect(x, y, rw, rh);
    }
  }
}

export interface BottomTreemapDockProps {
  tabId: string;
  scanId: string;
  scopeNodeId: number;
  rootId: number;
  scopePath: string;
}

const MIN_DOCK_HEIGHT = 120;
const MAX_DOCK_HEIGHT = 380;
const DEFAULT_DOCK_HEIGHT = 190;

export function BottomTreemapDock({
  tabId,
  scanId,
  scopeNodeId,
  rootId,
  scopePath,
}: BottomTreemapDockProps) {
  const locale = useAppStore((s) => s.locale);
  const sizeMode = useAppStore((s) => s.sizeMode);
  const unit = useAppStore((s) => s.unit);
  const theme = useAppStore((s) => s.theme);
  const hoveredNodeId = useAppStore((s) => s.hoveredNodeId);
  const setHoveredNodeId = useAppStore((s) => s.setHoveredNodeId);
  const setTreemapDockOpen = useAppStore((s) => s.setTreemapDockOpen);
  const tab = useAppStore((s) => s.tabs.find((tb) => tb.id === tabId) ?? null);
  const selectedNodeId = tab?.selectedNodeIds[0] ?? null;
  const dataVersion = tab?.dataVersion ?? 0;

  const [dockHeight, setDockHeight] = useState(DEFAULT_DOCK_HEIGHT);
  const [dragging, setDragging] = useState(false);
  const [canvasSize, setCanvasSize] = useState({ width: 960, height: DEFAULT_DOCK_HEIGHT - 24 });
  const [rects, setRects] = useState<TreemapRectDto[]>([]);
  const [hoveredRect, setHoveredRect] = useState<TreemapRectDto | null>(null);
  const [hoverPos, setHoverPos] = useState({ x: 0, y: 0 });

  const bodyRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const fetchGenRef = useRef(0);
  const resizeTimerRef = useRef<number | null>(null);

  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;

    const readSize = () => {
      const box = el.getBoundingClientRect();
      const width = Math.floor(box.width > 0 ? box.width : el.clientWidth || 960);
      const height = Math.floor(box.height > 0 ? box.height : el.clientHeight || 160);
      setCanvasSize((prev) =>
        prev.width === width && prev.height === height ? prev : { width, height },
      );
    };

    readSize();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (resizeTimerRef.current !== null) window.clearTimeout(resizeTimerRef.current);
      resizeTimerRef.current = window.setTimeout(readSize, 90);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      if (resizeTimerRef.current !== null) window.clearTimeout(resizeTimerRef.current);
    };
  }, [dockHeight]);

  useEffect(() => {
    if (!isTauriRuntime() || typeof computeTreemap !== "function") return;
    const gen = ++fetchGenRef.current;
    const req = computeTreemap({
      scanId,
      scopeNodeId,
      width: Math.max(120, canvasSize.width),
      height: Math.max(80, canvasSize.height),
      sizeMode,
      maxRects: 400,
    });
    if (!req || typeof req.then !== "function") return;
    req
      .then((res) => {
        if (gen !== fetchGenRef.current) return;
        setRects(res);
      })
      .catch(() => {
        if (gen === fetchGenRef.current) setRects([]);
      });
  }, [scanId, scopeNodeId, canvasSize.width, canvasSize.height, sizeMode, dataVersion]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    paintBeveledTreemap(canvas, rects, canvasSize.width, canvasSize.height, {
      theme,
      unit,
      hoveredNodeId: hoveredRect?.nodeId ?? hoveredNodeId,
      selectedNodeId,
    });
  }, [rects, canvasSize.width, canvasSize.height, theme, unit, hoveredRect, hoveredNodeId, selectedNodeId]);

  const toCoords = useCallback(
    (e: ReactMouseEvent<HTMLCanvasElement>) => {
      const box = e.currentTarget.getBoundingClientRect();
      const scaleX = box.width > 0 ? canvasSize.width / box.width : 1;
      const scaleY = box.height > 0 ? canvasSize.height / box.height : 1;
      return {
        x: (e.clientX - box.left) * scaleX,
        y: (e.clientY - box.top) * scaleY,
        relX: e.clientX - box.left,
        relY: e.clientY - box.top,
      };
    },
    [canvasSize.height, canvasSize.width],
  );

  const handleResizeStart = (e: ReactMouseEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragging(true);
    const startY = e.clientY;
    const startH = dockHeight;

    const onMove = (ev: MouseEvent) => {
      const next = Math.max(
        MIN_DOCK_HEIGHT,
        Math.min(MAX_DOCK_HEIGHT, startH - (ev.clientY - startY)),
      );
      setDockHeight(next);
    };
    const onUp = () => {
      setDragging(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  return (
    <section
      className="treemap-dock"
      style={{ height: dockHeight }}
      aria-label={t(locale, "scope.treemapDock")}
    >
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize treemap dock"
        className="treemap-dock-resizer"
        data-dragging={dragging}
        onMouseDown={handleResizeStart}
      />
      <div className="treemap-dock-header">
        <span className="inline-flex items-center gap-1.5 font-semibold text-[11px]">
          <LayoutGrid size={11} style={{ color: "var(--accent-text)" }} />
          {t(locale, "scope.treemapDock")}
        </span>
        <span
          className="truncate text-[10.5px]"
          style={{ color: "var(--text-muted)", fontFamily: "var(--font-mono)" }}
          title={scopePath}
        >
          {scopePath}
        </span>
        <button
          type="button"
          className="fluent-tab-close ml-auto"
          aria-label={t(locale, "scope.treemapDockHide")}
          title={t(locale, "scope.treemapDockHide")}
          onClick={() => setTreemapDockOpen(false)}
        >
          <X size={11} />
        </button>
      </div>

      <div ref={bodyRef} className="relative flex-1 min-h-0 overflow-hidden">
        <canvas
          ref={canvasRef}
          data-testid="bottom-treemap-canvas"
          style={{
            width: "100%",
            height: "100%",
            display: "block",
            cursor: hoveredRect ? "pointer" : "default",
          }}
          onMouseMove={(e) => {
            const { x, y, relX, relY } = toCoords(e);
            const hit = hitTestTreemap(rects, x, y);
            setHoveredRect((prev) => (prev?.nodeId === hit?.nodeId ? prev : hit));
            setHoveredNodeId(hit?.nodeId ?? null);
            setHoverPos({ x: relX, y: relY });
          }}
          onMouseLeave={() => {
            setHoveredRect(null);
            setHoveredNodeId(null);
          }}
          onClick={(e) => {
            const { x, y } = toCoords(e);
            const hit = hitTestTreemap(rects, x, y);
            if (!hit) return;
            useAppStore.getState().setSelection(tabId, [hit.nodeId], hit.bytes);
          }}
          onDoubleClick={(e) => {
            const { x, y } = toCoords(e);
            const hit = hitTestTreemap(rects, x, y);
            if (hit && hit.isDir && hit.nodeId !== rootId) {
              useAppStore
                .getState()
                .setScope(
                  tabId,
                  hit.nodeId,
                  hit.depth === 1 ? { parentId: scopeNodeId, path: hit.path } : undefined,
                );
            }
          }}
        />

        {hoveredRect && (
          <div
            className="pointer-events-none absolute z-10 rounded px-2 py-1 text-[11px]"
            style={{
              left: Math.min(Math.max(8, hoverPos.x + 12), Math.max(8, canvasSize.width - 240)),
              top: Math.max(6, hoverPos.y - 36),
              background: "var(--bg-popover)",
              border: "1px solid var(--border-strong)",
              boxShadow: "var(--shadow-popover)",
              maxWidth: 260,
            }}
          >
            <div className="font-semibold truncate">{hoveredRect.name}</div>
            <div className="num text-[10.5px]" style={{ color: "var(--accent-text)" }}>
              {formatBytes(hoveredRect.bytes, unit)}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
