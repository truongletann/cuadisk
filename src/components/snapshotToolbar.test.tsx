import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  NODE_FLAGS,
  type NodeRowDto,
  type OpenSnapshotTabResult,
  type PageResult,
  type ScanSummaryDto,
  type SnapshotCompareResult,
  type SnapshotMeta,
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
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import App from "../App";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-15",
  rootPath: "D:\\work",
  targets: ["D:\\work"],
  mode: "win32",
  rootId: 0,
  totalFiles: 40,
  totalFolders: 5,
  totalLogicalBytes: 500_000_000,
  totalAllocatedBytes: 512_000_000,
  elapsedMs: 120,
  hasFilter: false,
};

const FOLDER_A: NodeRowDto = {
  nodeId: 10,
  parentId: 0,
  name: "A",
  path: "D:\\work\\A",
  extension: "",
  isDir: true,
  hasChildren: false,
  logicalSize: 300_000_000,
  allocatedSize: 304_000_000,
  percentOfParent: 60,
  fileCount: 25,
  folderCount: 2,
  mtimeSecs: 1_730_000_000,
  ctimeSecs: 1_729_000_000,
  atimeSecs: 1_731_000_000,
  attributes: "D",
  flags: NODE_FLAGS.DIR,
  compressionPercent: 0,
};

const SNAP_META: SnapshotMeta = {
  version: 1,
  rootPath: "D:\\work",
  createdAtSecs: 1_730_000_000,
  scanMode: "win32",
  totalLogical: 400_000_000,
  totalAllocated: 410_000_000,
  includeAllFiles: false,
};

const COMPARE_RESULT: SnapshotCompareResult = {
  baselineMeta: SNAP_META,
  baselinePath: "D:\\snaps\\base.cdsnap",
  rootDeltaLogical: 104_857_600,
  rootDeltaAllocated: 104_857_600,
  rootDeltaFiles: 3,
  entries: {
    "D:\\work": {
      path: "",
      fullPath: "D:\\work",
      nodeId: 0,
      deltaLogical: 104_857_600,
      deltaAllocated: 104_857_600,
      deltaFiles: 3,
      status: "grown",
    },
    "D:\\work\\A": {
      path: "A",
      fullPath: "D:\\work\\A",
      nodeId: 10,
      deltaLogical: 104_857_600,
      deltaAllocated: 104_857_600,
      deltaFiles: 3,
      status: "grown",
    },
  },
  topGrowth: [
    {
      path: "A",
      fullPath: "D:\\work\\A",
      nodeId: 10,
      deltaLogical: 104_857_600,
      deltaAllocated: 104_857_600,
      deltaFiles: 3,
      status: "grown",
    },
  ],
  topShrink: [],
  removedFolders: [
    {
      path: "OldCache",
      fullPath: "D:\\work\\OldCache",
      nodeId: null,
      deltaLogical: -52_428_800,
      deltaAllocated: -52_428_800,
      deltaFiles: -12,
      status: "removed",
    },
  ],
};

function pageOf(items: NodeRowDto[]): PageResult<NodeRowDto> {
  return { items, total: items.length, offset: 0, limit: 500 };
}

describe("Task 15: Snapshot Save, Open Tab, and Compare Overlay UI", () => {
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
    vi.mocked(ipc.pickSaveFile).mockResolvedValue("D:\\snaps\\work.cdsnap");
    vi.mocked(ipc.saveSnapshot).mockResolvedValue(SNAP_META);
    vi.mocked(ipc.pickOpenFile).mockResolvedValue("D:\\snaps\\base.cdsnap");
    vi.mocked(ipc.compareSnapshot).mockResolvedValue(COMPARE_RESULT);
    const openTabRes: OpenSnapshotTabResult = {
      meta: SNAP_META,
      summary: {
        ...SUMMARY,
        scanId: "scan-snap-1",
        isSnapshot: true,
      },
    };
    vi.mocked(ipc.openSnapshotTab).mockResolvedValue(openTabRes);
  });

  it("saves compact/full snapshot, opens snapshot tab, attaches compareOverlay + Top Growth/Removed popover, and clears compare", async () => {
    render(<App />);
    const treeTable = screen.getByRole("table", { name: /folders/i });
    await within(treeTable).findByText("A");

    // 1. Open Snapshot dropdown & save compact snapshot (includeAllFiles = false by default)
    const snapBtn = screen.getByRole("button", { name: /^snapshot$/i });
    fireEvent.click(snapBtn);

    const includeAllCheckbox = await screen.findByRole("checkbox", { name: /include all files/i });
    expect(includeAllCheckbox).not.toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: /save snapshot/i }));
    await waitFor(() => {
      expect(ipc.pickSaveFile).toHaveBeenCalled();
      expect(ipc.saveSnapshot).toHaveBeenCalledWith(SUMMARY.scanId, "D:\\snaps\\work.cdsnap", false);
    });

    // 1b. Toggling Include all files passes true
    fireEvent.click(snapBtn);
    const includeAllAgain = await screen.findByRole("checkbox", { name: /include all files/i });
    fireEvent.click(includeAllAgain);
    expect(includeAllAgain).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: /save snapshot/i }));
    await waitFor(() => {
      expect(ipc.saveSnapshot).toHaveBeenCalledWith(SUMMARY.scanId, "D:\\snaps\\work.cdsnap", true);
    });

    // 2. Compare with Snapshot attaches compareOverlay to FolderTree and shows Top Growth / Removed
    fireEvent.click(snapBtn);
    fireEvent.click(await screen.findByRole("button", { name: /compare with snapshot/i }));

    await waitFor(() => {
      expect(ipc.pickOpenFile).toHaveBeenCalled();
      expect(ipc.compareSnapshot).toHaveBeenCalledWith("D:\\snaps\\base.cdsnap", SUMMARY.scanId);
    });

    // FolderTree displays delta columns for folder A
    const rowA = (await within(treeTable).findByText("A")).closest("[data-node-id]");
    expect(rowA).not.toBeNull();
    expect(within(rowA as HTMLElement).getByText(/\+100\.0 MB/)).toBeInTheDocument();
    expect(within(rowA as HTMLElement).getByText(/\+3/)).toBeInTheDocument();

    // Top Growth / Removed popover is visible and jumping to a folder updates activeScopeId
    const topDialog = await screen.findByRole("dialog", { name: /top growth/i });
    expect(within(topDialog).getByText("OldCache")).toBeInTheDocument();
    fireEvent.click(within(topDialog).getByRole("button", { name: /A\b/ }));
    expect(useAppStore.getState().tabs[0].activeScopeId).toBe(10);

    // Clear Compare removes delta overlay
    fireEvent.click(within(topDialog).getByRole("button", { name: /clear compare/i }));
    await waitFor(() => {
      expect(within(rowA as HTMLElement).queryByText(/\+100\.0 MB/)).not.toBeInTheDocument();
    });

    // 3. Open Snapshot opens a new read-only snapshot tab
    fireEvent.click(snapBtn);
    fireEvent.click(await screen.findByRole("button", { name: /open snapshot/i }));
    await waitFor(() => {
      expect(ipc.openSnapshotTab).toHaveBeenCalledWith("D:\\snaps\\base.cdsnap");
      expect(useAppStore.getState().tabs).toHaveLength(2);
      expect(useAppStore.getState().tabs[1].isSnapshot).toBe(true);
    });
    expect(screen.getByRole("button", { name: /rescan/i })).toBeDisabled();
  });
});
