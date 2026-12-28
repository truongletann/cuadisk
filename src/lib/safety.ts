import { NODE_FLAGS } from "../types/api";

export type SafetyTier = "safe" | "caution" | "system";

export interface SafetyAssessment {
  tier: SafetyTier;
  reasonKey: string;
}

const SAFE_DIR_NAMES = new Set([
  "node_modules",
  ".next",
  ".nuxt",
  ".svelte-kit",
  ".turbo",
  ".parcel-cache",
  ".wrangler",
  ".venv",
  "venv",
  "__pycache__",
  ".pytest_cache",
  ".mypy_cache",
  ".ruff_cache",
  ".gradle",
  "npm-cache",
  ".npm",
  "pnpm-store",
  "temp",
  "tmp",
  "cache",
  "caches",
  "code cache",
  "gpucache",
  "shadercache",
  "crashdumps",
  "$recycle.bin",
  "prefetch",
]);

const SYSTEM_DIR_NAMES = new Set([
  "windows",
  "system32",
  "syswow64",
  "winsxs",
  "program files",
  "program files (x86)",
  "programdata",
  "recovery",
  "boot",
  "efi",
  "system volume information",
  "[ntfs metadata]",
  "perflogs",
]);

const SYSTEM_FILE_NAMES = new Set([
  "hiberfil.sys",
  "pagefile.sys",
  "swapfile.sys",
  "bootmgr",
  "ntldr",
  "$mft",
  "$logfile",
  "$bitmap",
  "$usnjrnl",
]);

const CAUTION_DIR_NAMES = new Set([
  "downloads",
  "appdata",
  "desktop",
  "documents",
  "videos",
  "pictures",
  "target",
  "dist",
  "build",
  "bin",
  "obj",
  "out",
  ".git",
]);

const CAUTION_EXTENSIONS = new Set([
  "iso",
  "img",
  "vhdx",
  "vhd",
  "vmdk",
  "msi",
  "exe",
  "zip",
  "rar",
  "7z",
  "tar",
  "gz",
  "bak",
  "old",
]);

const SAFE_EXTENSIONS = new Set(["tmp", "temp", "log", "dmp", "chk", "crdownload"]);

function normalizeWinPath(path: string): string {
  return path.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

function getSegments(normPath: string): string[] {
  return normPath.split("\\").filter(Boolean);
}

/**
 * Classifies a Windows file or folder into SpaceFree-style 3-tier safety guidance:
 * - `system`: OS / protected / critical boot & metadata paths (do not touch)
 * - `safe`: known caches, temp directories, build/dependency artifacts safe to clean
 * - `caution`: user downloads, installers, archives, virtual disks, or generic build folders
 * Returns `null` for ordinary neutral user files/folders to avoid visual noise.
 */
export function assessPathSafety(input: {
  name: string;
  path: string;
  isDir: boolean;
  flags?: number;
  extension?: string;
}): SafetyAssessment | null {
  const nameLower = input.name.trim().toLowerCase();
  const normPath = normalizeWinPath(input.path || input.name);
  const segments = getSegments(normPath);
  const flags = input.flags ?? 0;

  // 1. Safe explicit OS caches before general system check (e.g., Windows\Temp, SoftwareDistribution\Download, $Recycle.Bin)
  if (
    normPath.endsWith("\\windows\\temp") ||
    normPath.includes("\\windows\\temp\\") ||
    normPath.endsWith("\\softwaredistribution\\download") ||
    normPath.includes("\\softwaredistribution\\download\\") ||
    segments.includes("$recycle.bin")
  ) {
    return { tier: "safe", reasonKey: "safety.reason.cacheTemp" };
  }

  // 2. System / protected files & directories
  if (
    (flags & NODE_FLAGS.SYSTEM) !== 0 ||
    SYSTEM_FILE_NAMES.has(nameLower) ||
    (input.isDir && SYSTEM_DIR_NAMES.has(nameLower)) ||
    segments.some(
      (s, idx) =>
        idx <= 2 &&
        (s === "windows" ||
          s === "system32" ||
          s === "syswow64" ||
          s === "winsxs" ||
          s === "system volume information" ||
          s === "recovery" ||
          s === "[ntfs metadata]"),
    )
  ) {
    return { tier: "system", reasonKey: "safety.reason.system" };
  }

  // 3. Safe dev caches & temp files
  if (input.isDir && SAFE_DIR_NAMES.has(nameLower)) {
    return { tier: "safe", reasonKey: "safety.reason.devOrCache" };
  }
  if (
    normPath.includes("\\npm-cache") ||
    normPath.includes("\\pnpm\\store") ||
    normPath.includes("\\.cargo\\registry\\cache") ||
    normPath.includes("\\pip\\cache") ||
    normPath.includes("\\uv\\cache") ||
    normPath.includes("\\appdata\\local\\temp")
  ) {
    return { tier: "safe", reasonKey: "safety.reason.cacheTemp" };
  }

  const ext = (
    input.extension ??
    (!input.isDir && nameLower.includes(".") ? nameLower.split(".").pop() ?? "" : "")
  )
    .replace(/^\./, "")
    .toLowerCase();

  if (!input.isDir && SAFE_EXTENSIONS.has(ext)) {
    return { tier: "safe", reasonKey: "safety.reason.tempFile" };
  }

  // 4. Caution: installers, archives, virtual disks, Downloads, AppData, generic build/target dirs
  if (input.isDir && CAUTION_DIR_NAMES.has(nameLower)) {
    return { tier: "caution", reasonKey: "safety.reason.review" };
  }
  if (!input.isDir && CAUTION_EXTENSIONS.has(ext)) {
    return { tier: "caution", reasonKey: "safety.reason.archiveOrInstaller" };
  }

  return null;
}
