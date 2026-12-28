import { beforeEach, describe, expect, it } from "vitest";
import { formatBytes, formatDuration, buildTabLabel } from "./format";
import { t } from "./i18n";
import { getActiveTab, resetAppStore, useAppStore } from "../store/appStore";

describe("formatBytes and i18n", () => {
  it("formatBytes supports Auto/GB/MB/KB and Vietnamese default i18n keeps TreeSize terms", () => {
    expect(formatBytes(0, "auto")).toBe("0 B");
    expect(formatBytes(512, "auto")).toBe("512 B");
    expect(formatBytes(1_073_741_824, "auto")).toBe("1.00 GB");
    expect(formatBytes(1_073_741_824, "mb")).toBe("1,024.0 MB");
    expect(formatBytes(1_073_741_824, "gb")).toBe("1.00 GB");
    expect(formatBytes(1_073_741_824, "kb")).toBe("1,048,576 KB");

    expect(t("vi", "tab.fileView")).toBe("File View");
    expect(t("vi", "tab.devSweeper")).toBe("Dev Sweeper");
    expect(t("vi", "size.allocated")).toBe("Allocated");
    expect(t("en", "action.scan")).toBe("Scan");
  });

  it("falls back to English dictionary and then raw key when missing", () => {
    expect(t("vi", "missing.test.key")).toBe("missing.test.key");
    expect(t("en", "missing.test.key")).toBe("missing.test.key");
  });

  it("formats durations and scan tab labels cleanly", () => {
    expect(formatDuration(450)).toBe("450 ms");
    expect(formatDuration(1420)).toBe("1.42 s");
    expect(buildTabLabel(["C:\\"])).toBe("C:\\");
    expect(buildTabLabel(["C:\\", "D:\\"])).toBe("[Combined]");
    expect(buildTabLabel(["D:\\Projects\\cuadisk"])).toBe("cuadisk");
  });
});

describe("appStore multi-tab state", () => {
  beforeEach(() => {
    resetAppStore();
  });

  it("defaults to Vietnamese, dark theme, logical size mode, and auto unit", () => {
    const state = useAppStore.getState();
    expect(state.locale).toBe("vi");
    expect(state.theme).toBe("dark");
    expect(state.sizeMode).toBe("logical");
    expect(state.unit).toBe("auto");
    expect(state.tabs).toHaveLength(0);
    expect(getActiveTab(state)).toBeNull();
  });

  it("manages multiple scan tabs, progress, completion, scope, and closing", () => {
    const store = useAppStore.getState();
    const tab1 = store.openScanTab({ scanId: "scan-1", targets: ["C:\\"] });
    const tab2 = store.openScanTab({ scanId: "scan-2", targets: ["C:\\", "D:\\"] });

    let state = useAppStore.getState();
    expect(state.tabs).toHaveLength(2);
    expect(state.activeTabId).toBe(tab2);
    expect(state.tabs[0].label).toBe("C:\\");
    expect(state.tabs[1].label).toBe("[Combined]");

    store.updateScanProgress({
      scanId: "scan-1",
      mode: "ntfsMft",
      filesScanned: 1200,
      foldersScanned: 90,
      bytesScanned: 2_048,
      elapsedMs: 120,
      topChildren: [],
    });

    state = useAppStore.getState();
    expect(state.tabs[0].mode).toBe("ntfsMft");
    expect(state.tabs[0].progress?.filesScanned).toBe(1200);

    store.completeScan({
      scanId: "scan-1",
      rootPath: "C:\\",
      targets: ["C:\\"],
      mode: "ntfsMft",
      rootId: 0,
      totalFiles: 5000,
      totalFolders: 400,
      totalLogicalBytes: 1_073_741_824,
      totalAllocatedBytes: 1_100_000_000,
      elapsedMs: 350,
      hasFilter: false,
    });

    state = useAppStore.getState();
    expect(state.tabs[0].status).toBe("ready");
    expect(state.tabs[0].summary?.totalFiles).toBe(5000);

    store.setActiveTab(tab1);
    store.setScope(tab1, 42);
    store.setSelection(tab1, [10, 11], 4096);
    state = useAppStore.getState();
    expect(getActiveTab(state)?.activeScopeId).toBe(42);
    expect(getActiveTab(state)?.selectedNodeIds).toEqual([10, 11]);
    expect(getActiveTab(state)?.selectedBytes).toBe(4096);

    store.closeTab(tab1);
    state = useAppStore.getState();
    expect(state.tabs).toHaveLength(1);
    expect(state.activeTabId).toBe(tab2);

    store.closeTab(tab2);
    state = useAppStore.getState();
    expect(state.tabs).toHaveLength(0);
    expect(state.activeTabId).toBeNull();
  });

  it("toggles target selection, theme, locale, size mode, and unit", () => {
    const store = useAppStore.getState();
    store.toggleTarget("C:\\");
    store.toggleTarget("D:\\");
    expect(useAppStore.getState().selectedTargets).toEqual(["C:\\", "D:\\"]);

    store.toggleTarget("C:\\");
    expect(useAppStore.getState().selectedTargets).toEqual(["D:\\"]);

    store.toggleTheme();
    store.toggleLocale();
    store.setSizeMode("allocated");
    store.setUnit("mb");

    const state = useAppStore.getState();
    expect(state.theme).toBe("light");
    expect(state.locale).toBe("en");
    expect(state.sizeMode).toBe("allocated");
    expect(state.unit).toBe("mb");
  });

  it("buffers early scan events received before openScanTab and restores ready tab on cancelled rescan", () => {
    const store = useAppStore.getState();

    store.updateScanProgress({
      scanId: "fast-1",
      mode: "ntfsMft",
      filesScanned: 250,
      foldersScanned: 12,
      bytesScanned: 4096,
      elapsedMs: 15,
      topChildren: [],
    });
    store.completeScan({
      scanId: "fast-1",
      rootPath: "D:\\",
      targets: ["D:\\"],
      mode: "ntfsMft",
      rootId: 0,
      totalFiles: 300,
      totalFolders: 15,
      totalLogicalBytes: 8192,
      totalAllocatedBytes: 12288,
      elapsedMs: 22,
      hasFilter: false,
    });

    const fastTabId = store.openScanTab({ scanId: "fast-1", targets: ["D:\\"] });
    const fastTab = useAppStore.getState().tabs.find((tab) => tab.id === fastTabId);
    expect(fastTab?.status).toBe("ready");
    expect(fastTab?.mode).toBe("ntfsMft");
    expect(fastTab?.summary?.totalFiles).toBe(300);

    // Cancelled rescan on a tab with an existing summary must restore status to "ready".
    store.markTabScanning("fast-1");
    store.failScan({ scanId: "fast-1", cancelled: true, message: "operation cancelled" });
    const afterCancel = useAppStore.getState().tabs.find((tab) => tab.id === fastTabId);
    expect(afterCancel?.status).toBe("ready");
    expect(afterCancel?.errorMessage).toBeNull();
    expect(afterCancel?.summary?.totalFiles).toBe(300);

    // Early error before openScanTab is also replayed.
    store.failScan({ scanId: "fast-err", cancelled: false, message: "boom" });
    const errTabId = store.openScanTab({ scanId: "fast-err", targets: ["Z:\\"] });
    const errTab = useAppStore.getState().tabs.find((tab) => tab.id === errTabId);
    expect(errTab?.status).toBe("error");
    expect(errTab?.errorMessage).toBe("boom");
  });
});
