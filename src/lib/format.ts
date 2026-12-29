import type { DriveInfo, ScanMode, UnitMode } from "../types/api";
import { basename, parentPath } from "./path";

const KB = 1024;
const MB = KB * 1024;
const GB = MB * 1024;
const TB = GB * 1024;

const FMT_0 = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 0,
  maximumFractionDigits: 0,
});
const FMT_1 = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});
const FMT_2 = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});

export function formatBytes(bytes: number, unit: UnitMode = "auto"): string {
  const safe = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;

  if (unit === "gb") {
    return `${FMT_2.format(safe / GB)} GB`;
  }
  if (unit === "mb") {
    return `${FMT_1.format(safe / MB)} MB`;
  }
  if (unit === "kb") {
    return `${FMT_0.format(safe / KB)} KB`;
  }

  if (safe >= TB) {
    return `${FMT_2.format(safe / TB)} TB`;
  }
  if (safe >= GB) {
    return `${FMT_2.format(safe / GB)} GB`;
  }
  if (safe >= MB) {
    return `${FMT_1.format(safe / MB)} MB`;
  }
  if (safe >= KB) {
    return `${FMT_1.format(safe / KB)} KB`;
  }
  return `${FMT_0.format(Math.round(safe))} B`;
}

export function formatCount(value: number): string {
  if (!Number.isFinite(value) || value <= 0) {
    return "0";
  }
  return FMT_0.format(Math.round(value));
}

export function formatPercent(value: number): string {
  const safe = Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : 0;
  return `${FMT_1.format(safe)}%`;
}

export function formatDuration(ms: number): string {
  const safe = Number.isFinite(ms) && ms > 0 ? ms : 0;
  if (safe < 1000) {
    return `${Math.round(safe)} ms`;
  }
  if (safe < 60_000) {
    return `${(safe / 1000).toFixed(2)} s`;
  }
  const totalSecs = Math.round(safe / 1000);
  const mins = Math.floor(totalSecs / 60);
  const secs = totalSecs % 60;
  return `${mins}m ${secs.toString().padStart(2, "0")}s`;
}

export function formatDate(epochSecs: number): string {
  if (!Number.isFinite(epochSecs) || epochSecs <= 0) {
    return "—";
  }
  const d = new Date(epochSecs * 1000);
  const y = d.getFullYear();
  const m = (d.getMonth() + 1).toString().padStart(2, "0");
  const day = d.getDate().toString().padStart(2, "0");
  const hh = d.getHours().toString().padStart(2, "0");
  const mm = d.getMinutes().toString().padStart(2, "0");
  return `${y}-${m}-${day} ${hh}:${mm}`;
}

export function formatScanMode(mode: ScanMode | null | undefined): string {
  switch (mode) {
    case "ntfsMft":
      return "NTFS MFT";
    case "win32":
      return "Win32";
    case "apfs":
      return "APFS";
    case "posix":
      return "POSIX";
    case "combined":
      return "Combined";
    case "importedCsv":
      return "CSV";
    case "ssh":
      return "SSH Remote";
    default:
      return "—";
  }
}

export function formatParentPath(path: string): string {
  return parentPath(path);
}

export function buildTabLabel(targets: string[], rootPath?: string): string {
  if (targets.length > 1) {
    return "[Combined]";
  }
  const orig = (targets[0] ?? rootPath ?? "").trim();
  if (orig.startsWith("ssh://")) {
    return orig.slice(6);
  }
  if (!orig) {
    return "Scan";
  }
  return basename(orig) || "Scan";
}

export interface StorageTotals {
  total: number;
  free: number;
  used: number;
  usedPct: number;
}

/**
 * Deduplicates volumes that share the same physical storage pool (e.g. APFS
 * containers sharing `storagePoolId: "disk3"`) so total/free space is counted once.
 */
export function deduplicateStoragePools(drives: ReadonlyArray<DriveInfo>): DriveInfo[] {
  const seenPools = new Set<string>();
  const unique: DriveInfo[] = [];
  for (const drive of drives) {
    const poolId = drive.storagePoolId?.trim();
    if (poolId) {
      if (seenPools.has(poolId)) {
        continue;
      }
      seenPools.add(poolId);
    }
    unique.push(drive);
  }
  return unique;
}

export function computeStorageTotals(drives: ReadonlyArray<DriveInfo>): StorageTotals {
  let total = 0;
  let free = 0;
  for (const d of deduplicateStoragePools(drives)) {
    total += Math.max(0, d.totalBytes);
    free += Math.max(0, d.freeBytes);
  }
  const used = Math.max(0, total - free);
  const usedPct = total > 0 ? Math.min(100, (used / total) * 100) : 0;
  return { total, free, used, usedPct };
}
