import type { MouseEvent as ReactMouseEvent } from "react";
import type { Virtualizer } from "@tanstack/react-virtual";
import { formatBytes, formatCount } from "../lib/format";
import type { NodeRowDto, SizeMode, UnitMode } from "../types/api";

export const ROW_HEIGHT = 26;

export function activeRowBytes(
  row: Pick<NodeRowDto, "logicalSize" | "allocatedSize">,
  sizeMode: SizeMode,
): number {
  return sizeMode === "allocated" ? row.allocatedSize : row.logicalSize;
}

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    target.isContentEditable
  );
}

export function getParentDir(rawPath: string): string {
  const normalized = rawPath.replace(/\//g, "\\");
  if (/^[a-zA-Z]:\\?$/.test(normalized)) {
    return `${normalized[0].toUpperCase()}:\\`;
  }
  const trimmed = normalized.replace(/\\+$/, "");
  const sep = trimmed.lastIndexOf("\\");
  if (sep < 0) {
    return trimmed;
  }
  if (sep === 2 && /^[a-zA-Z]:/.test(trimmed)) {
    return `${trimmed.slice(0, 2)}\\`;
  }
  return trimmed.slice(0, sep);
}

export function observeViewportRect(
  instance: Virtualizer<HTMLDivElement, Element>,
  cb: (rect: { width: number; height: number }) => void,
): (() => void) | undefined {
  const el = instance.scrollElement;
  if (!el) {
    return undefined;
  }
  const measure = () => {
    const rect = el.getBoundingClientRect();
    cb({
      width: rect.width > 0 ? rect.width : 800,
      height: rect.height > 0 ? rect.height : 600,
    });
  };
  measure();
  if (typeof ResizeObserver === "undefined") {
    return undefined;
  }
  const ro = new ResizeObserver(measure);
  ro.observe(el);
  return () => ro.disconnect();
}

export function formatDeltaBytes(delta: number, unit: UnitMode): string {
  if (!Number.isFinite(delta) || delta === 0) {
    return "0 B";
  }
  const sign = delta > 0 ? "+" : "-";
  return `${sign}${formatBytes(Math.abs(delta), unit)}`;
}

export function formatDeltaCount(delta: number): string {
  if (!Number.isFinite(delta) || delta === 0) {
    return "0";
  }
  const sign = delta > 0 ? "+" : "-";
  return `${sign}${formatCount(Math.abs(delta))}`;
}

export function startColumnResize(
  event: ReactMouseEvent,
  startWidth: number,
  minWidth: number,
  onResize: (nextWidth: number) => void,
): void {
  event.preventDefault();
  event.stopPropagation();
  const startX = event.clientX;

  const onMove = (moveEv: MouseEvent) => {
    const delta = moveEv.clientX - startX;
    onResize(Math.max(minWidth, Math.round(startWidth + delta)));
  };

  const onUp = () => {
    window.removeEventListener("mousemove", onMove);
    window.removeEventListener("mouseup", onUp);
  };

  window.addEventListener("mousemove", onMove);
  window.addEventListener("mouseup", onUp);
}

export function computeMultiSelect(
  event: Pick<ReactMouseEvent, "ctrlKey" | "metaKey" | "shiftKey">,
  clickedIndex: number,
  rows: ReadonlyArray<{ nodeId: number }>,
  selectedIds: ReadonlyArray<number>,
  anchorIndex: number | null,
): { nextIds: number[]; nextAnchor: number } {
  const row = rows[clickedIndex];
  if (!row) {
    return { nextIds: [...selectedIds], nextAnchor: anchorIndex ?? 0 };
  }

  if (event.shiftKey && anchorIndex !== null && anchorIndex >= 0 && anchorIndex < rows.length) {
    const from = Math.min(anchorIndex, clickedIndex);
    const to = Math.max(anchorIndex, clickedIndex);
    const rangeIds = rows.slice(from, to + 1).map((r) => r.nodeId);
    if (event.ctrlKey || event.metaKey) {
      const merged = new Set(selectedIds);
      for (const id of rangeIds) merged.add(id);
      return { nextIds: Array.from(merged), nextAnchor: anchorIndex };
    }
    return { nextIds: rangeIds, nextAnchor: anchorIndex };
  }

  if (event.ctrlKey || event.metaKey) {
    const exists = selectedIds.includes(row.nodeId);
    const nextIds = exists
      ? selectedIds.filter((id) => id !== row.nodeId)
      : [...selectedIds, row.nodeId];
    return { nextIds, nextAnchor: clickedIndex };
  }

  return { nextIds: [row.nodeId], nextAnchor: clickedIndex };
}

export function sumSelectedBytes(
  rows: ReadonlyArray<NodeRowDto>,
  selectedIds: ReadonlyArray<number>,
  sizeMode: SizeMode,
): number {
  if (selectedIds.length === 0) {
    return 0;
  }
  const idSet = new Set(selectedIds);
  let total = 0;
  for (const row of rows) {
    if (idSet.has(row.nodeId)) {
      total += activeRowBytes(row, sizeMode);
    }
  }
  return total;
}
