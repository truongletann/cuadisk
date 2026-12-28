import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { NodeRowDto, OwnerBucketDto, PageResult, ScanSummaryDto } from "../types/api";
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
  getDrives: vi.fn().mockResolvedValue([]),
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
  startDuplicateScan: vi.fn(),
  cancelDuplicateScan: vi.fn(),
  smartSelectDuplicates: vi.fn(),
  dedupHardlink: vi.fn(),
  startOwnerScan: vi.fn(),
  cancelOwnerScan: vi.fn(),
  getNodesByIds: vi.fn(),
  deleteNodes: vi.fn(),
  openExplorer: vi.fn(),
  openTerminal: vi.fn(),
  showProperties: vi.fn(),
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
  onDupProgress: vi.fn().mockResolvedValue(() => {}),
  onOwnerProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import { RightWorkspace } from "./RightWorkspace";
import { UsersTab } from "./tabs/UsersTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-14",
  rootPath: "C:\\Data",
  targets: ["C:\\Data"],
  mode: "win32",
  rootId: 0,
  totalFiles: 15,
  totalFolders: 3,
  totalLogicalBytes: 1_000_000_000,
  totalAllocatedBytes: 1_050_000_000,
  elapsedMs: 90,
  hasFilter: false,
};

const OWNER_BUCKETS: OwnerBucketDto[] = [
  {
    owner: "DESKTOP-PC\\Travis",
    logicalSize: 750_000_000,
    allocatedSize: 780_000_000,
    fileCount: 10,
    percent: 75,
    sampleNodeIds: [21, 22],
  },
  {
    owner: "NT AUTHORITY\\SYSTEM",
    logicalSize: 250_000_000,
    allocatedSize: 270_000_000,
    fileCount: 5,
    percent: 25,
    sampleNodeIds: [31],
  },
];

const DRILL_ROW: NodeRowDto = {
  nodeId: 21,
  parentId: 0,
  name: "backup.iso",
  path: "C:\\Data\\backup.iso",
  extension: "iso",
  isDir: false,
  hasChildren: false,
  logicalSize: 500_000_000,
  allocatedSize: 520_000_000,
  percentOfParent: 50,
  fileCount: 1,
  folderCount: 0,
  mtimeSecs: 1_735_000_000,
  ctimeSecs: 1_730_000_000,
  atimeSecs: 1_735_100_000,
  attributes: "A",
  flags: 64,
  compressionPercent: 0,
};

function pageOf(items: NodeRowDto[], total = items.length): PageResult<NodeRowDto> {
  return { items, total, offset: 0, limit: 500 };
}

function seedReadyTab() {
  resetAppStore();
  const store = useAppStore.getState();
  store.setLocale("en");
  store.openScanTab({ scanId: SUMMARY.scanId, targets: SUMMARY.targets });
  store.completeScan(SUMMARY);
}

describe("Task 14: UsersTab (Windows File Owner breakdown)", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    seedReadyTab();
    vi.mocked(ipc.startOwnerScan).mockResolvedValue(OWNER_BUCKETS);
    vi.mocked(ipc.cancelOwnerScan).mockResolvedValue(true);
    vi.mocked(ipc.getNodesByIds).mockResolvedValue(pageOf([DRILL_ROW]));
    vi.mocked(ipc.getTreeChildren).mockResolvedValue(pageOf([]));
  });

  it("triggers on-demand owner scan, renders owner breakdown, and drills down on owner click", async () => {
    render(
      <UsersTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    const scanBtn = screen.getByRole("button", { name: /scan file owners/i });
    fireEvent.click(scanBtn);

    await waitFor(() => {
      expect(ipc.startOwnerScan).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        sizeMode: "logical",
      });
    });

    const userRows = await screen.findAllByText("DESKTOP-PC\\Travis");
    expect(userRows.length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("NT AUTHORITY\\SYSTEM").length).toBeGreaterThanOrEqual(1);

    fireEvent.click(screen.getByTestId("owner-row-DESKTOP-PC\\Travis"));

    await waitFor(() => {
      expect(ipc.getNodesByIds).toHaveBeenCalledWith(
        expect.objectContaining({
          scanId: SUMMARY.scanId,
          scopeNodeId: 0,
          nodeIds: [21, 22],
        }),
      );
    });

    expect(await screen.findByText("backup.iso")).toBeInTheDocument();
  });

  it("cancels an active owner scan on unmount and scope change, and shows progress", async () => {
    const holder: {
      handler: ((evt: { scanId: string; processed: number; total: number }) => void) | null;
    } = { handler: null };
    vi.mocked(ipc.onOwnerProgress).mockImplementation(async (handler) => {
      holder.handler = handler;
      return () => {
        holder.handler = null;
      };
    });

    vi.mocked(ipc.startOwnerScan).mockImplementation(() => new Promise(() => {}));

    const { rerender, unmount } = render(
      <UsersTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /scan file owners/i }));
    await screen.findByRole("button", { name: /^stop$/i });

    holder.handler?.({ scanId: SUMMARY.scanId, processed: 4, total: 10 });
    expect(await screen.findByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");

    rerender(
      <UsersTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={5}
        rootId={0}
      />,
    );
    expect(ipc.cancelOwnerScan).toHaveBeenCalledTimes(1);
    expect(ipc.cancelOwnerScan).toHaveBeenLastCalledWith(SUMMARY.scanId);

    fireEvent.click(screen.getByRole("button", { name: /scan file owners/i }));
    await screen.findByRole("button", { name: /^stop$/i });
    unmount();
    expect(ipc.cancelOwnerScan).toHaveBeenCalledTimes(2);
    expect(ipc.cancelOwnerScan).toHaveBeenLastCalledWith(SUMMARY.scanId);
  });

  it("RightWorkspace mounts UsersTab when Users tab is selected", async () => {
    render(
      <RightWorkspace
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("tab", { name: "Users" }));
    expect(await screen.findByRole("button", { name: /scan file owners/i })).toBeInTheDocument();
  });
});
