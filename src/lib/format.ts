import type { ScanMode, UnitMode } from "../types/api";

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

export function buildTabLabel(targets: string[], rootPath?: string): string {
  if (targets.length > 1) {
    return "[Combined]";
  }
  const orig = (targets[0] ?? rootPath ?? "").trim();
  if (orig.startsWith("ssh://")) {
    return orig.slice(6);
  }
  const raw = orig.replace(/\//g, "\\");
  if (!raw) {
    return "Scan";
  }
  if (/^[a-zA-Z]:\\?$/.test(raw)) {
    return `${raw[0].toUpperCase()}:\\`;
  }
  const trimmed = raw.replace(/\\+$/, "");
  const sep = trimmed.lastIndexOf("\\");
  return sep >= 0 && sep + 1 < trimmed.length ? trimmed.slice(sep + 1) : trimmed;
}
