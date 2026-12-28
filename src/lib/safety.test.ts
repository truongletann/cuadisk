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
});
