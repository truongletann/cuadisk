import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  NODE_FLAGS,
  type NodeRowDto,
  type PageResult,
  type ScanSummaryDto,
} from "../types/api";
import { resetAppStore, useAppStore } from "../store/appStore";

vi.mock("@tanstack/react-virtual", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@tanstack/react-virtual")>();
  return actual;
});

vi.mock("../lib/ipc", () => ({
  isTauriRuntime: () => true,
  isElevated: vi.fn().mockResolvedValue(false),
  relaunchAsAdmin: vi.fn(),
  pickFolder: vi.fn(),
  pickSaveFile: vi.fn(),
  pickOpenFile: vi.fn(),
  getDrives: vi.fn().mockResolvedValue([]),
  getInitialTargets: vi.fn().mockResolvedValue([]),
  loadSettings: vi.fn().mockResolvedValue({
    language: "en",
    theme: "dark",
    alwaysElevate: false,
    excludePatterns: [],
    extensionGroups: {},
    explorerMenuEnabled: false,
    snapshotIncludeAllFiles: false,
    settingsPath: "",
    portableMode: false,
  }),
  startScan: vi.fn(),
  cancelScan: vi.fn(),
  rescanBranch: vi.fn(),
  closeScan: vi.fn(),
  setTreeFilter: vi.fn(),
  clearTreeFilter: vi.fn(),
  getTreeChildren: vi.fn(),
  getFileView: vi.fn(),
  getExtensionsSummary: vi.fn(),
  getAgeDistribution: vi.fn(),
  computeCharts: vi.fn(),
  computeTreemap: vi.fn(),
  searchNodes: vi.fn(),
  getDevSweeperItems: vi.fn(),
  deleteNodes: vi.fn(),
  openExplorer: vi.fn(),
  openTerminal: vi.fn(),
  showProperties: vi.fn(),
  saveSnapshot: vi.fn(),
  openSnapshotTab: vi.fn(),
  compareSnapshot: vi.fn(),
  exportReport: vi.fn(),
  importCsvScan: vi.fn(),
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import App from "../App";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-17",
  rootPath: "D:\\work",
  targets: ["D:\\work"],
  mode: "win32",
  rootId: 0,
  totalFiles: 12,
  totalFolders: 3,
  totalLogicalBytes: 1_048_576,
  totalAllocatedBytes: 1_064_960,
  elapsedMs: 90,
  hasFilter: false,
};

const FOLDER_A: NodeRowDto = {
  nodeId: 10,
  parentId: 0,
  name: "Docs",
  path: "D:\\work\\Docs",
  extension: "",
  isDir: true,
  hasChildren: false,
  logicalSize: 524_288,
  allocatedSize: 524_288,
  percentOfParent: 50,
  fileCount: 4,
  folderCount: 0,
  mtimeSecs: 1_730_000_000,
  ctimeSecs: 1_729_000_000,
  atimeSecs: 1_731_000_000,
  attributes: "D",
  flags: NODE_FLAGS.DIR,
  compressionPercent: 0,
};

const IMPORTED_CSV_SUMMARY: ScanSummaryDto = {
  scanId: "scan-csv-1",
  rootPath: "D:\\imported",
  targets: ["D:\\imported"],
  mode: "importedCsv",
  rootId: 0,
  totalFiles: 8,
  totalFolders: 2,
  totalLogicalBytes: 2_097_152,
  totalAllocatedBytes: 2_129_920,
  elapsedMs: 0,
  hasFilter: false,
  isSnapshot: true,
};

function pageOf(items: NodeRowDto[]): PageResult<NodeRowDto> {
  return { items, total: items.length, offset: 0, limit: 500 };
}

describe("Task 17: Toolbar Export Dropdown & CSV Import", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    resetAppStore();
    const store = useAppStore.getState();
    store.setLocale("en");
    store.openScanTab({ scanId: SUMMARY.scanId, targets: SUMMARY.targets });
    store.completeScan(SUMMARY);

    vi.mocked(ipc.getTreeChildren).mockImplementation(async ({ parentId }) => {
      if (parentId === 0) return pageOf([FOLDER_A]);
      return pageOf([]);
    });
    vi.mocked(ipc.getFileView).mockResolvedValue(pageOf([]));
    vi.mocked(ipc.pickSaveFile).mockResolvedValue("D:\\exports\\out.csv");
    vi.mocked(ipc.pickOpenFile).mockResolvedValue("D:\\exports\\wiztree.csv");
    vi.mocked((ipc as Record<string, unknown>).exportReport as ReturnType<typeof vi.fn>)?.mockResolvedValue(
      "Path\tName\nD:\\work\twork\n",
    );
    vi.mocked((ipc as Record<string, unknown>).importCsvScan as ReturnType<typeof vi.fn>)?.mockResolvedValue(
      IMPORTED_CSV_SUMMARY,
    );

    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: vi.fn().mockResolvedValue(undefined) },
      configurable: true,
    });
  });

  it("exports CSV, WizTree CSV, JSON, HTML, Clipboard TSV and imports CSV into a read-only tab with CSV badge", async () => {
    render(<App />);
    const treeTable = screen.getByRole("table", { name: /folders/i });
    await within(treeTable).findByText("Docs");

    const exportBtn = screen.getByRole("button", { name: /^export$/i });
    fireEvent.click(exportBtn);

    // 1. Export CSV (Excel UTF-8)
    fireEvent.click(await screen.findByRole("button", { name: /export csv \(excel utf-8\)/i }));
    await waitFor(() => {
      expect(ipc.pickSaveFile).toHaveBeenCalledWith(
        expect.stringMatching(/\.csv$/i),
        expect.any(String),
        "csv",
      );
      expect((ipc as Record<string, unknown>).exportReport).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        format: "csvExcelBom",
        destPath: "D:\\exports\\out.csv",
      });
    });

    // 2. Export WizTree CSV
    fireEvent.click(exportBtn);
    fireEvent.click(await screen.findByRole("button", { name: /export wiztree csv/i }));
    await waitFor(() => {
      expect((ipc as Record<string, unknown>).exportReport).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        format: "wizTreeCsv",
        destPath: "D:\\exports\\out.csv",
      });
    });

    // 3. Export JSON
    vi.mocked(ipc.pickSaveFile).mockResolvedValueOnce("D:\\exports\\out.json");
    fireEvent.click(exportBtn);
    fireEvent.click(await screen.findByRole("button", { name: /export json/i }));
    await waitFor(() => {
      expect(ipc.pickSaveFile).toHaveBeenCalledWith(
        expect.stringMatching(/\.json$/i),
        expect.any(String),
        "json",
      );
      expect((ipc as Record<string, unknown>).exportReport).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        format: "json",
        destPath: "D:\\exports\\out.json",
      });
    });

    // 4. Export HTML Report
    vi.mocked(ipc.pickSaveFile).mockResolvedValueOnce("D:\\exports\\report.html");
    fireEvent.click(exportBtn);
    fireEvent.click(await screen.findByRole("button", { name: /export html report/i }));
    await waitFor(() => {
      expect(ipc.pickSaveFile).toHaveBeenCalledWith(
        expect.stringMatching(/\.html$/i),
        expect.any(String),
        "html",
      );
      expect((ipc as Record<string, unknown>).exportReport).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        format: "htmlReport",
        destPath: "D:\\exports\\report.html",
      });
    });

    // 5. Copy Table to Clipboard (TSV)
    fireEvent.click(exportBtn);
    fireEvent.click(await screen.findByRole("button", { name: /copy table to clipboard \(tsv\)/i }));
    await waitFor(() => {
      expect((ipc as Record<string, unknown>).exportReport).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        format: "clipboardTsv",
        destPath: null,
      });
      expect(navigator.clipboard.writeText).toHaveBeenCalledWith("Path\tName\nD:\\work\twork\n");
    });

    // 6. Import CSV Scan...
    fireEvent.click(exportBtn);
    fireEvent.click(await screen.findByRole("button", { name: /import csv scan/i }));
    await waitFor(() => {
      expect(ipc.pickOpenFile).toHaveBeenCalledWith("CSV", "csv");
      expect((ipc as Record<string, unknown>).importCsvScan).toHaveBeenCalledWith(
        "D:\\exports\\wiztree.csv",
      );
      expect(useAppStore.getState().tabs).toHaveLength(2);
      expect(useAppStore.getState().tabs[1].isSnapshot).toBe(true);
      expect(useAppStore.getState().tabs[1].mode).toBe("importedCsv");
    });

    const tablist = screen.getByRole("tablist", { name: /open scan tabs/i });
    expect(within(tablist).getByText("CSV")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /rescan/i })).toBeDisabled();
  });
});
