import { NODE_FLAGS } from "../types/api";
import { isDescendantPath, normalizePathKey } from "./path";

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

const POSIX_SAFE_BUILD_DIR_NAMES = new Set(["target", "dist", "build"]);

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

function matchesPrefixPath(normPath: string, prefix: string): boolean {
  return normPath === prefix || normPath.startsWith(`${prefix}/`);
}

export function normalizeWinPathKey(path: string): string {
  return normalizePathKey(path);
}

function normalizeWinPath(path: string): string {
  return normalizePathKey(path);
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
    key: normalizePathKey(item.path),
  }));

  // Sort shortest path first so parents are always visited before descendants.
  const sorted = [...normalized].sort((a, b) => a.key.length - b.key.length);
  const coveredByMap = new Map<string, string>();
  const kept: Array<{ item: T; key: string }> = [];

  for (const entry of sorted) {
    const coveringParent = kept.find(
      (anc) => anc.item.isDir && isDescendantPath(anc.key, entry.key),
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
 * Classifies a Windows, macOS, or Linux file/folder into SpaceFree-style 3-tier safety guidance:
 * - `system`: OS / protected / critical boot & metadata paths (do not touch)
 * - `safe`: known caches, temp directories, build/dependency artifacts safe to clean
 * - `caution`: user downloads, installers, archives, virtual disks, or app/user folders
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

  // 0. Cloud-only / OneDrive / iCloud dataless files must be surfaced explicitly before generic rules
  if ((flags & NODE_FLAGS.CLOUD_OFFLINE) !== 0) {
    return {
      tier: "cloud",
      reasonKey: "safety.reason.cloud",
      consequenceKey: "safety.consequence.cloud",
    };
  }

  // 0b. macOS & Linux POSIX paths (local macOS APFS/POSIX and SSH sessions)
  if (isPosixPath) {
    const posixNorm = normalizePathKey(trimmedPath) || "/";
    const posixSegs = posixNorm.split("/").filter(Boolean);
    const topSeg = posixSegs[0] ?? "";
    const macUserRel =
      topSeg === "users" && posixSegs.length >= 3
        ? `/${posixSegs.slice(2).join("/")}`
        : null;

    // 1. Protected macOS & Linux OS / system / database dirs (Danger / "system" tier)
    const isMacSystem =
      posixNorm === "/" ||
      matchesPrefixPath(posixNorm, "/system") ||
      matchesPrefixPath(posixNorm, "/private/etc") ||
      matchesPrefixPath(posixNorm, "/private/var/db") ||
      matchesPrefixPath(posixNorm, "/private/var/vm") ||
      matchesPrefixPath(posixNorm, "/library/systemextensions") ||
      matchesPrefixPath(posixNorm, "/library/extensions");

    const isLinuxSystem =
      LINUX_SYSTEM_ROOTS.has(topSeg) ||
      matchesPrefixPath(posixNorm, "/var/lib/mysql") ||
      matchesPrefixPath(posixNorm, "/var/lib/postgresql");

    if (isMacSystem || isLinuxSystem) {
      return {
        tier: "system",
        reasonKey: "safety.reason.system",
        consequenceKey: isMacSystem ? "safety.consequence.system" : "safety.consequence.linuxSystem",
      };
    }

    // 2. macOS root /Applications and /Library paths always require caution
    // (evaluated before generic safe dir names so bundle internals like
    // /Applications/Foo.app/Contents/Resources/node_modules or /Library/Caches
    // are never marked safe to delete)
    if (
      matchesPrefixPath(posixNorm, "/applications") ||
      matchesPrefixPath(posixNorm, "/library")
    ) {
      return {
        tier: "caution",
        reasonKey: "safety.reason.review",
        consequenceKey: "safety.consequence.general",
      };
    }

    // 3. Safe macOS & Linux caches, temp, Trash, and developer build artifacts
    const isMacSafePath =
      matchesPrefixPath(posixNorm, "/private/tmp") ||
      (macUserRel !== null &&
        (matchesPrefixPath(macUserRel, "/library/caches") ||
          matchesPrefixPath(macUserRel, "/library/logs") ||
          matchesPrefixPath(macUserRel, "/library/developer/xcode/deriveddata") ||
          matchesPrefixPath(macUserRel, "/.trash")));

    const isLinuxSafePath =
      matchesPrefixPath(posixNorm, "/tmp") ||
      posixNorm.startsWith("/var/cache/apt") ||
      posixNorm.startsWith("/var/cache/dnf") ||
      posixNorm.startsWith("/var/log/journal");

    const isPosixSafeDir =
      input.isDir &&
      (SAFE_DIR_NAMES.has(nameLower) ||
        POSIX_SAFE_BUILD_DIR_NAMES.has(nameLower) ||
        nameLower === ".cache");

    if (isMacSafePath || isLinuxSafePath || isPosixSafeDir) {
      const isDevDeps =
        nameLower === "node_modules" ||
        nameLower === ".venv" ||
        nameLower === "venv" ||
        nameLower === ".next" ||
        nameLower === ".nuxt" ||
        nameLower === ".turbo" ||
        POSIX_SAFE_BUILD_DIR_NAMES.has(nameLower);
      return {
        tier: "safe",
        reasonKey: isDevDeps ? "safety.reason.devOrCache" : "safety.reason.cacheTemp",
        consequenceKey:
          nameLower === "target"
            ? "safety.consequence.rustTarget"
            : isDevDeps
              ? "safety.consequence.devDeps"
              : "safety.consequence.cacheTemp",
      };
    }

    // 4. Safe compressed/rotated logs & temp files
    if (
      !input.isDir &&
      (nameLower.endsWith(".log.gz") || nameLower.endsWith(".old") || nameLower.endsWith(".tmp"))
    ) {
      return {
        tier: "safe",
        reasonKey: "safety.reason.tempFile",
        consequenceKey: "safety.consequence.cacheTemp",
      };
    }

    // 5. Caution user-scoped macOS data & Linux service directories
    const isMacUserCautionPath =
      macUserRel !== null &&
      (matchesPrefixPath(macUserRel, "/library/application support") ||
        matchesPrefixPath(macUserRel, "/library/containers") ||
        matchesPrefixPath(macUserRel, "/documents") ||
        matchesPrefixPath(macUserRel, "/desktop") ||
        matchesPrefixPath(macUserRel, "/pictures"));

    if (
      isMacUserCautionPath ||
      matchesPrefixPath(posixNorm, "/var/lib/docker") ||
      posixNorm === "/var/www" ||
      (input.isDir &&
        ((LINUX_CAUTION_ROOTS.has(topSeg) && posixSegs.length === 1) ||
          CAUTION_DIR_NAMES.has(nameLower)))
    ) {
      return {
        tier: "caution",
        reasonKey: "safety.reason.review",
        consequenceKey: "safety.consequence.general",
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
