import { describe, expect, it } from "vitest";
import { NODE_FLAGS } from "../types/api";
import { assessPathSafety } from "./safety";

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
});
