import { describe, expect, it } from "vitest";
import { NODE_FLAGS } from "../types/api";
import { analyzeStagedItems, assessPathSafety } from "./safety";

describe("Smart Safety Insights (assessPathSafety)", () => {
  it("classifies dev artifacts and temp caches as safe", () => {
    expect(
      assessPathSafety({
        name: "node_modules",
        path: "D:\\Workspace\\app\\node_modules",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "Temp",
        path: "C:\\Windows\\Temp",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "crash.dmp",
        path: "D:\\logs\\crash.dmp",
        isDir: false,
        extension: "dmp",
      })?.tier,
    ).toBe("safe");
  });

  it("classifies Windows system paths and SYSTEM-flagged files as system", () => {
    expect(
      assessPathSafety({
        name: "WinSxS",
        path: "C:\\Windows\\WinSxS",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "hiberfil.sys",
        path: "C:\\hiberfil.sys",
        isDir: false,
        flags: NODE_FLAGS.SYSTEM,
      })?.tier,
    ).toBe("system");
  });

  it("classifies Downloads, archives, installers, and virtual disks as caution", () => {
    expect(
      assessPathSafety({
        name: "Downloads",
        path: "C:\\Users\\Travis\\Downloads",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "ext4.vhdx",
        path: "C:\\Users\\Travis\\WSL\\ext4.vhdx",
        isDir: false,
        extension: "vhdx",
      })?.tier,
    ).toBe("caution");
  });

  it("returns null for ordinary neutral source files to avoid visual clutter", () => {
    expect(
      assessPathSafety({
        name: "App.tsx",
        path: "D:\\Workspace\\cuadisk\\src\\App.tsx",
        isDir: false,
        extension: "tsx",
      }),
    ).toBeNull();
  });

  it("classifies OneDrive CLOUD_OFFLINE files as cloud tier with cloud consequence", () => {
    const res = assessPathSafety({
      name: "demo.mp4",
      path: "C:\\Users\\Travis\\OneDrive\\demo.mp4",
      isDir: false,
      flags: NODE_FLAGS.CLOUD_OFFLINE,
    });
    expect(res?.tier).toBe("cloud");
    expect(res?.consequenceKey).toBe("safety.consequence.cloud");
  });

  it("gives Rust target folder a specific consequence key", () => {
    const res = assessPathSafety({
      name: "target",
      path: "D:\\Workspace\\core47-v2\\target",
      isDir: true,
    });
    expect(res?.tier).toBe("caution");
    expect(res?.consequenceKey).toBe("safety.consequence.rustTarget");
  });

  it("deduplicates parent+child staged items so 64 GB + 34 GB counts 64 GB once and protects cloud items", () => {
    const analysis = analyzeStagedItems([
      {
        scanId: "s1",
        nodeId: 10,
        name: "core47-v2",
        path: "D:\\Workspace\\core47-v2",
        bytes: 64_000_000_000,
        isDir: true,
      },
      {
        scanId: "s1",
        nodeId: 11,
        name: "target",
        path: "D:\\Workspace\\core47-v2\\target",
        bytes: 34_000_000_000,
        isDir: true,
      },
      {
        scanId: "s1",
        nodeId: 12,
        name: "cloud.vhdx",
        path: "C:\\Users\\Travis\\OneDrive\\cloud.vhdx",
        bytes: 10_000_000_000,
        isDir: false,
        flags: NODE_FLAGS.CLOUD_OFFLINE,
      },
    ]);

    expect(analysis.effectiveItems.map((i) => i.name)).toEqual(["core47-v2", "cloud.vhdx"]);
    expect(analysis.coveredByMap.get("d:\\workspace\\core47-v2\\target")).toBe("core47-v2");
    expect(analysis.effectiveBytes).toBe(74_000_000_000);
    expect(analysis.deletableItems.map((i) => i.name)).toEqual(["core47-v2"]);
    expect(analysis.deletableBytes).toBe(64_000_000_000);
    expect(analysis.hasCloudItems).toBe(true);
    expect(analysis.cloudCount).toBe(1);
  });

  it("classifies Linux POSIX remote SSH paths into system, safe, and caution tiers", () => {
    expect(
      assessPathSafety({
        name: "nginx",
        path: "/etc/nginx",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "postgresql",
        path: "/var/lib/postgresql",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "archives",
        path: "/var/cache/apt/archives",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "node_modules",
        path: "/var/www/app/node_modules",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "docker",
        path: "/var/lib/docker",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "dump.sql",
        path: "/home/deploy/dump.sql",
        isDir: false,
      })?.tier,
    ).toBe("caution");
  });

  it("classifies macOS system-protected, safe cache/artifact, and caution user/app paths", () => {
    // Danger / OS protected ("system" tier)
    expect(
      assessPathSafety({
        name: "CoreServices",
        path: "/System/Library/CoreServices",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "/",
        path: "/",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "swapfile0",
        path: "/private/var/vm/swapfile0",
        isDir: false,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "hosts",
        path: "/private/etc/hosts",
        isDir: false,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "db",
        path: "/private/var/db",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "SystemExtensions",
        path: "/Library/SystemExtensions",
        isDir: true,
      })?.tier,
    ).toBe("system");

    expect(
      assessPathSafety({
        name: "Extensions",
        path: "/Library/Extensions",
        isDir: true,
      })?.tier,
    ).toBe("system");

    // Safe caches and developer artifacts
    expect(
      assessPathSafety({
        name: "DerivedData",
        path: "/Users/alice/Library/Developer/Xcode/DerivedData",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "Homebrew",
        path: "/Users/alice/Library/Caches/Homebrew",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "DiagnosticReports",
        path: "/Users/alice/Library/Logs/DiagnosticReports",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: ".Trash",
        path: "/Users/alice/.Trash",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "tmp",
        path: "/private/tmp",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "target",
        path: "/Users/alice/Projects/app/target",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    // Caution app & user data paths
    expect(
      assessPathSafety({
        name: "Xcode.app",
        path: "/Applications/Xcode.app",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Application Support",
        path: "/Users/alice/Library/Application Support",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Containers",
        path: "/Users/alice/Library/Containers",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Documents",
        path: "/Users/alice/Documents",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Desktop",
        path: "/Users/alice/Desktop",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Pictures",
        path: "/Users/alice/Pictures",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Library",
        path: "/Library",
        isDir: true,
      })?.tier,
    ).toBe("caution");
  });

  it("deduplicates POSIX parent+child staged items preserving POSIX path keys", () => {
    const analysis = analyzeStagedItems([
      {
        scanId: "mac-1",
        nodeId: 20,
        name: "cuadisk",
        path: "/Users/alice/Projects/cuadisk",
        bytes: 5_000_000_000,
        isDir: true,
      },
      {
        scanId: "mac-1",
        nodeId: 21,
        name: "target",
        path: "/Users/alice/Projects/cuadisk/target",
        bytes: 2_000_000_000,
        isDir: true,
      },
    ]);

    expect(analysis.effectiveItems.map((i) => i.name)).toEqual(["cuadisk"]);
    expect(analysis.coveredByMap.get("/users/alice/projects/cuadisk/target")).toBe("cuadisk");
    expect(analysis.effectiveBytes).toBe(5_000_000_000);
  });

  it("keeps /Applications bundle internals and system /Library/Caches as caution while preserving user safe paths", () => {
    expect(
      assessPathSafety({
        name: "dist",
        path: "/Applications/Foo.app/Contents/Resources/app/dist",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "node_modules",
        path: "/Applications/Foo.app/Contents/Resources/node_modules",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Caches",
        path: "/Library/Caches",
        isDir: true,
      })?.tier,
    ).toBe("caution");

    expect(
      assessPathSafety({
        name: "Homebrew",
        path: "/Users/alice/Library/Caches/Homebrew",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    expect(
      assessPathSafety({
        name: "node_modules",
        path: "/Users/alice/Documents/repo/node_modules",
        isDir: true,
      })?.tier,
    ).toBe("safe");

    const regularTargetFile = assessPathSafety({
      name: "target",
      path: "/Users/alice/Documents/target",
      isDir: false,
    });
    expect(regularTargetFile?.tier).toBe("caution");
    expect(regularTargetFile?.consequenceKey).toBe("safety.consequence.general");
  });
});
