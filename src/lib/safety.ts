import { NODE_FLAGS } from "../types/api";

export type SafetyTier = "safe" | "caution" | "system" | "cloud";

export interface SafetyAssessment {
  tier: SafetyTier;
  reasonKey: string;
  consequenceKey: string;
}

export interface StagedLikeItem {
  scanId: string;
  nodeId: number | null;
  name: string;
  path: string;
  bytes: number;
  isDir: boolean;
  flags?: number;
  extension?: string;
}

export interface StagedAnalysis<T extends StagedLikeItem = StagedLikeItem> {
  effectiveItems: T[];
  deletableItems: T[];
  coveredByMap: Map<string, string>;
  effectiveBytes: number;
  deletableBytes: number;
  hasCloudItems: boolean;
  hasHardlinkItems: boolean;
  cloudCount: number;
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

const LINUX_SYSTEM_ROOTS = new Set([
  "etc",
  "usr",
  "bin",
  "sbin",
  "lib",
  "lib32",
  "lib64",
  "boot",
  "proc",
  "sys",
  "dev",
  "run",
]);

const LINUX_CAUTION_ROOTS = new Set(["home", "opt", "srv", "mnt"]);

export function normalizeWinPathKey(path: string): string {
  return path.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

function normalizeWinPath(path: string): string {
  return normalizeWinPathKey(path);
}

/**
 * Computes ancestor-deduplicated cleanup totals so staging both a parent folder
 * (`core47-v2`, 64 GB) and its child (`core47-v2\target`, 34 GB) counts 64 GB
 * once rather than double-counting 98 GB. Cloud-only (OneDrive Files On-Demand)
 * items are excluded from quick deletion to prevent accidental cloud wipes.
 */
export function analyzeStagedItems<T extends StagedLikeItem>(items: T[]): StagedAnalysis<T> {
  const normalized = items.map((item) => ({
    item,
    key: normalizeWinPathKey(item.path),
  }));

  // Sort shortest path first so parents are always visited before descendants.
  const sorted = [...normalized].sort((a, b) => a.key.length - b.key.length);
  const coveredByMap = new Map<string, string>();
  const kept: Array<{ item: T; key: string }> = [];

  for (const entry of sorted) {
    const coveringParent = kept.find(
      (anc) => anc.item.isDir && entry.key.startsWith(`${anc.key}\\`),
    );
    if (coveringParent) {
      coveredByMap.set(entry.key, coveringParent.item.name);
      continue;
    }
    kept.push(entry);
  }

  const effectiveItems = kept.map((k) => k.item);
  const effectiveBytes = effectiveItems.reduce((sum, it) => sum + Math.max(0, it.bytes), 0);

  let hasCloudItems = false;
  let hasHardlinkItems = false;
  let cloudCount = 0;

  for (const it of items) {
    const flags = it.flags ?? 0;
    if ((flags & NODE_FLAGS.CLOUD_OFFLINE) !== 0) {
      hasCloudItems = true;
      cloudCount += 1;
    }
    if ((flags & NODE_FLAGS.HARDLINK_DEDUPED) !== 0) {
      hasHardlinkItems = true;
    }
  }

  const deletableItems = effectiveItems.filter(
    (it) => ((it.flags ?? 0) & NODE_FLAGS.CLOUD_OFFLINE) === 0,
  );
  const deletableBytes = deletableItems.reduce((sum, it) => sum + Math.max(0, it.bytes), 0);

  return {
    effectiveItems,
    deletableItems,
    coveredByMap,
    effectiveBytes,
    deletableBytes,
    hasCloudItems,
    hasHardlinkItems,
    cloudCount,
  };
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
  const trimmedPath = (input.path || input.name).trim();
  const isPosixPath = trimmedPath.startsWith("/");
  const flags = input.flags ?? 0;

  // 0. Cloud-only / OneDrive Files On-Demand must be surfaced explicitly before generic rules
  if ((flags & NODE_FLAGS.CLOUD_OFFLINE) !== 0) {
    return {
      tier: "cloud",
      reasonKey: "safety.reason.cloud",
      consequenceKey: "safety.consequence.cloud",
    };
  }

  // 0b. Linux / POSIX remote paths (SSH sessions)
  if (isPosixPath) {
    const posixNorm = trimmedPath.replace(/\/+$/, "").toLowerCase() || "/";
    const posixSegs = posixNorm.split("/").filter(Boolean);
    const topSeg = posixSegs[0] ?? "";

    // Safe Linux caches & temp first
    if (
      posixNorm === "/tmp" ||
      posixNorm.startsWith("/tmp/") ||
      posixNorm.startsWith("/var/cache/apt") ||
      posixNorm.startsWith("/var/cache/dnf") ||
      posixNorm.startsWith("/var/log/journal") ||
      (input.isDir && (SAFE_DIR_NAMES.has(nameLower) || nameLower === ".cache"))
    ) {
      const isDevDeps =
        nameLower === "node_modules" ||
        nameLower === ".venv" ||
        nameLower === "venv" ||
        nameLower === ".next" ||
        nameLower === ".nuxt" ||
        nameLower === ".turbo";
      return {
        tier: "safe",
        reasonKey: isDevDeps ? "safety.reason.devOrCache" : "safety.reason.cacheTemp",
        consequenceKey: isDevDeps ? "safety.consequence.devDeps" : "safety.consequence.cacheTemp",
      };
    }

    // Protected Linux OS & database dirs
    if (
      LINUX_SYSTEM_ROOTS.has(topSeg) ||
      posixNorm === "/var/lib/mysql" ||
      posixNorm.startsWith("/var/lib/mysql/") ||
      posixNorm === "/var/lib/postgresql" ||
      posixNorm.startsWith("/var/lib/postgresql/")
    ) {
      return {
        tier: "system",
        reasonKey: "safety.reason.system",
        consequenceKey: "safety.consequence.linuxSystem",
      };
    }

    // Safe compressed/rotated logs & temp files
    if (!input.isDir && (nameLower.endsWith(".log.gz") || nameLower.endsWith(".old") || nameLower.endsWith(".tmp"))) {
      return {
        tier: "safe",
        reasonKey: "safety.reason.tempFile",
        consequenceKey: "safety.consequence.cacheTemp",
      };
    }

    // Caution Linux directories & backups/archives
    if (
      posixNorm === "/var/lib/docker" ||
      posixNorm.startsWith("/var/lib/docker/") ||
      posixNorm === "/var/www" ||
      (input.isDir && (LINUX_CAUTION_ROOTS.has(topSeg) && posixSegs.length === 1 || CAUTION_DIR_NAMES.has(nameLower)))
    ) {
      return {
        tier: "caution",
        reasonKey: "safety.reason.review",
        consequenceKey:
          nameLower === "target"
            ? "safety.consequence.rustTarget"
            : "safety.consequence.general",
      };
    }

    const posixExt = (
      input.extension ??
      (!input.isDir && nameLower.includes(".") ? nameLower.split(".").pop() ?? "" : "")
    )
      .replace(/^\./, "")
      .toLowerCase();
    if (!input.isDir && (CAUTION_EXTENSIONS.has(posixExt) || posixExt === "sql" || posixExt === "dump")) {
      return {
        tier: "caution",
        reasonKey: "safety.reason.archiveOrInstaller",
        consequenceKey: "safety.consequence.archive",
      };
    }

    return null;
  }

  const normPath = normalizeWinPath(trimmedPath);
  const segments = getSegments(normPath);

  // 1. Safe explicit OS caches before general system check (e.g., Windows\Temp, SoftwareDistribution\Download, $Recycle.Bin)
  if (
    normPath.endsWith("\\windows\\temp") ||
    normPath.includes("\\windows\\temp\\") ||
    normPath.endsWith("\\softwaredistribution\\download") ||
    normPath.includes("\\softwaredistribution\\download\\") ||
    segments.includes("$recycle.bin")
  ) {
    return {
      tier: "safe",
      reasonKey: "safety.reason.cacheTemp",
      consequenceKey: "safety.consequence.cacheTemp",
    };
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
    return {
      tier: "system",
      reasonKey: "safety.reason.system",
      consequenceKey: "safety.consequence.system",
    };
  }

  // 3. Safe dev caches & temp files
  if (input.isDir && SAFE_DIR_NAMES.has(nameLower)) {
    const isDevDeps =
      nameLower === "node_modules" ||
      nameLower === ".venv" ||
      nameLower === "venv" ||
      nameLower === ".next" ||
      nameLower === ".nuxt" ||
      nameLower === ".svelte-kit" ||
      nameLower === ".turbo" ||
      nameLower === ".wrangler" ||
      nameLower === ".gradle";
    return {
      tier: "safe",
      reasonKey: "safety.reason.devOrCache",
      consequenceKey: isDevDeps ? "safety.consequence.devDeps" : "safety.consequence.cacheTemp",
    };
  }
  if (
    normPath.includes("\\npm-cache") ||
    normPath.includes("\\pnpm\\store") ||
    normPath.includes("\\.cargo\\registry\\cache") ||
    normPath.includes("\\pip\\cache") ||
    normPath.includes("\\uv\\cache") ||
    normPath.includes("\\appdata\\local\\temp")
  ) {
    return {
      tier: "safe",
      reasonKey: "safety.reason.cacheTemp",
      consequenceKey: "safety.consequence.cacheTemp",
    };
  }

  const ext = (
    input.extension ??
    (!input.isDir && nameLower.includes(".") ? nameLower.split(".").pop() ?? "" : "")
  )
    .replace(/^\./, "")
    .toLowerCase();

  if (!input.isDir && SAFE_EXTENSIONS.has(ext)) {
    return {
      tier: "safe",
      reasonKey: "safety.reason.tempFile",
      consequenceKey: "safety.consequence.cacheTemp",
    };
  }

  // 4. Caution: installers, archives, virtual disks, Downloads, AppData, generic build/target dirs
  if (input.isDir && CAUTION_DIR_NAMES.has(nameLower)) {
    return {
      tier: "caution",
      reasonKey: "safety.reason.review",
      consequenceKey:
        nameLower === "target"
          ? "safety.consequence.rustTarget"
          : "safety.consequence.general",
    };
  }
  if (!input.isDir && CAUTION_EXTENSIONS.has(ext)) {
    return {
      tier: "caution",
      reasonKey: "safety.reason.archiveOrInstaller",
      consequenceKey: "safety.consequence.archive",
    };
  }

  return null;
}
