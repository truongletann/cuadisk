import { beforeEach, describe, expect, it } from "vitest";
import { buildTabLabel, computeStorageTotals, formatParentPath, formatScanMode } from "./format";
import {
  basename,
  detectPathStyle,
  isDescendantPath,
  isRootPath,
  joinPath,
  normalizePathKey,
  parentPath,
} from "./path";
import {
  DEFAULT_WINDOWS_PLATFORM,
  MACOS_PLATFORM_PRESET,
  resetAppStore,
  useAppStore,
} from "../store/appStore";
import type { DriveInfo } from "../types/api";

describe("OS-aware path utilities (src/lib/path.ts)", () => {
  it("detects Windows and POSIX path styles accurately", () => {
    expect(detectPathStyle("/")).toBe("posix");
    expect(detectPathStyle("/Users/alice/Projects")).toBe("posix");
    expect(detectPathStyle("C:\\")).toBe("windows");
    expect(detectPathStyle("D:\\Workspace\\cuadisk")).toBe("windows");
    expect(detectPathStyle("d:/app/node_modules/")).toBe("windows");
    expect(detectPathStyle("\\\\server\\share\\folder")).toBe("windows");
  });

  it("joins paths without producing double slashes on POSIX root (Review Focus #1)", () => {
    expect(joinPath("/", "Users")).toBe("/Users");
    expect(joinPath("///", "Users")).toBe("/Users");
    expect(joinPath("/Users/alice", "Projects")).toBe("/Users/alice/Projects");
    expect(joinPath("/Users/alice/", "Projects")).toBe("/Users/alice/Projects");
    expect(joinPath("C:\\", "Users")).toBe("C:\\Users");
    expect(joinPath("C:\\Users", "alice")).toBe("C:\\Users\\alice");
    expect(joinPath("C:\\Users\\", "alice")).toBe("C:\\Users\\alice");
  });

  it("normalizes comparison keys while preserving POSIX slashes and root", () => {
    expect(normalizePathKey("/Users/Alice/")).toBe("/users/alice");
    expect(normalizePathKey("/Users//Alice///")).toBe("/users/alice");
    expect(normalizePathKey("/")).toBe("/");
    expect(normalizePathKey("///")).toBe("/");
    expect(normalizePathKey("D:\\Workspace\\App\\")).toBe("d:\\workspace\\app");
    expect(normalizePathKey("d:/Workspace/App/")).toBe("d:\\workspace\\app");
  });

  it("identifies root paths accurately on both POSIX and Windows", () => {
    expect(isRootPath("/")).toBe(true);
    expect(isRootPath("///")).toBe(true);
    expect(isRootPath("C:\\")).toBe(true);
    expect(isRootPath("C:")).toBe(true);
    expect(isRootPath("/Users")).toBe(false);
    expect(isRootPath("C:\\Users")).toBe(false);
    expect(isRootPath("")).toBe(false);
  });

  it("resolves parent paths and basenames across POSIX and Windows", () => {
    expect(parentPath("/Users/alice")).toBe("/Users");
    expect(parentPath("/Users/alice/")).toBe("/Users");
    expect(parentPath("/Users")).toBe("/");
    expect(parentPath("/")).toBe("/");
    expect(parentPath("C:\\Users\\alice")).toBe("C:\\Users");
    expect(parentPath("C:\\Users")).toBe("C:\\");
    expect(parentPath("C:\\")).toBe("C:\\");

    expect(basename("/")).toBe("/");
    expect(basename("/Users/alice")).toBe("alice");
    expect(basename("/Users/alice/")).toBe("alice");
    expect(basename("C:\\")).toBe("C:\\");
    expect(basename("D:\\Projects\\cuadisk")).toBe("cuadisk");
  });

  it("checks descendant path relationships cleanly for both path styles", () => {
    expect(isDescendantPath("/", "/Users")).toBe(true);
    expect(isDescendantPath("/", "/")).toBe(false);
    expect(isDescendantPath("/users/alice", "/users/alice/docs")).toBe(true);
    expect(isDescendantPath("/users/alice", "/users/alice2")).toBe(false);
    expect(isDescendantPath("d:\\workspace\\core47-v2", "d:\\workspace\\core47-v2\\target")).toBe(
      true,
    );
    expect(isDescendantPath("d:\\workspace\\core47-v2", "d:\\workspace\\core47-v2-old")).toBe(
      false,
    );
    expect(isDescendantPath("c:\\", "c:\\users")).toBe(true);
  });
});

describe("APFS storagePoolId deduplication and format helpers (Review Focus #5)", () => {
  it("deduplicates APFS volumes sharing storagePoolId while summing independent drives", () => {
    const apfsVolumes: DriveInfo[] = [
      {
        root: "/",
        label: "Macintosh HD",
        fsType: "APFS",
        totalBytes: 500_000_000_000,
        freeBytes: 200_000_000_000,
        clusterSize: 4096,
        mftEligible: false,
        storagePoolId: "disk3",
      },
      {
        root: "/Volumes/Projects",
        label: "Projects",
        fsType: "APFS",
        totalBytes: 500_000_000_000,
        freeBytes: 200_000_000_000,
        clusterSize: 4096,
        mftEligible: false,
        storagePoolId: "disk3",
      },
    ];

    const sharedTotals = computeStorageTotals(apfsVolumes);
    expect(sharedTotals.total).toBe(500_000_000_000);
    expect(sharedTotals.free).toBe(200_000_000_000);
    expect(sharedTotals.used).toBe(300_000_000_000);
    expect(sharedTotals.usedPct).toBeCloseTo(60, 5);

    const withExternal: DriveInfo[] = [
      ...apfsVolumes,
      {
        root: "/Volumes/ExternalSSD",
        label: "ExternalSSD",
        fsType: "exFAT",
        totalBytes: 1_000_000_000_000,
        freeBytes: 600_000_000_000,
        clusterSize: 4096,
        mftEligible: false,
      },
    ];

    const combinedTotals = computeStorageTotals(withExternal);
    expect(combinedTotals.total).toBe(1_500_000_000_000);
    expect(combinedTotals.free).toBe(800_000_000_000);
    expect(combinedTotals.used).toBe(700_000_000_000);
  });

  it("formats APFS/POSIX scan modes, tab labels, and parent paths", () => {
    expect(formatScanMode("apfs")).toBe("APFS");
    expect(formatScanMode("posix")).toBe("POSIX");
    expect(buildTabLabel(["/"])).toBe("/");
    expect(buildTabLabel(["/Users/alice/Projects"])).toBe("Projects");
    expect(formatParentPath("/Users/alice")).toBe("/Users");
    expect(formatParentPath("/")).toBe("/");
  });
});

describe("appStore platform capabilities & diskAccess state", () => {
  beforeEach(() => {
    resetAppStore();
  });

  it("defaults to Windows capabilities and supports switching to macOS preset and diskAccess", () => {
    const initial = useAppStore.getState();
    expect(initial.platform).toEqual(DEFAULT_WINDOWS_PLATFORM);
    expect(initial.diskAccess).toBeNull();

    initial.setPlatform(MACOS_PLATFORM_PRESET);
    initial.setDiskAccess({
      granted: false,
      model: "fullDiskAccess",
      canOpenSettings: true,
      detail: "Full Disk Access required",
    });

    const updated = useAppStore.getState();
    expect(updated.platform.os).toBe("macos");
    expect(updated.platform.titlebarStyle).toBe("macosOverlay");
    expect(updated.platform.dedupStrategy).toBe("apfsClone");
    expect(updated.platform.shortcutModifier).toBe("⌘");
    expect(updated.diskAccess?.granted).toBe(false);
    expect(updated.diskAccess?.canOpenSettings).toBe(true);
  });
});
