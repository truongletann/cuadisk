import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  DedupHardlinkResult,
  DeleteNodesResult,
  DuplicateGroupDto,
  ScanSummaryDto,
} from "../types/api";
import { resetAppStore, useAppStore } from "../store/appStore";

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
  deleteNodes: vi.fn(),
  openExplorer: vi.fn(),
  openTerminal: vi.fn(),
  showProperties: vi.fn(),
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
  onDupProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import { RightWorkspace } from "./RightWorkspace";
import { DuplicatesTab } from "./tabs/DuplicatesTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-12",
  rootPath: "D:\\Files",
  targets: ["D:\\Files"],
  mode: "win32",
  rootId: 0,
  totalFiles: 50,
  totalFolders: 5,
  totalLogicalBytes: 100_000_000,
  totalAllocatedBytes: 100_000_000,
  elapsedMs: 120,
  hasFilter: false,
};

const GROUP_1: DuplicateGroupDto = {
  hashHex: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
  fileSize: 10 * 1024 * 1024,
  wastedBytes: 10 * 1024 * 1024,
  nodeIds: [11, 12],
  paths: ["D:\\Files\\copy_a.bin", "D:\\Files\\nested\\copy_b.bin"],
  modifiedSecs: [1_730_000_000, 1_735_000_000],
};

function seedReadyTab() {
  resetAppStore();
  const store = useAppStore.getState();
  store.setLocale("en");
  store.openScanTab({ scanId: SUMMARY.scanId, targets: SUMMARY.targets });
  store.completeScan(SUMMARY);
}

describe("Task 12: DuplicatesTab", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    seedReadyTab();
    vi.mocked(ipc.startDuplicateScan).mockResolvedValue([GROUP_1]);
    vi.mocked(ipc.cancelDuplicateScan).mockResolvedValue(true);
    vi.mocked(ipc.smartSelectDuplicates).mockResolvedValue([12]);
    const deleteRes: DeleteNodesResult = {
      report: { succeeded: 2, freedBytes: 20 * 1024 * 1024, bytesProcessed: 20 * 1024 * 1024, errors: [] },
      tombstonedNodeIds: [11, 12],
      summary: { ...SUMMARY, totalFiles: 48, totalLogicalBytes: 80_000_000 },
    };
    vi.mocked(ipc.deleteNodes).mockResolvedValue(deleteRes);
    const dedupRes: DedupHardlinkResult = {
      report: { succeeded: 1, freedBytes: 10 * 1024 * 1024, bytesProcessed: 10 * 1024 * 1024, errors: [] },
      dedupedNodeIds: [12],
      summary: { ...SUMMARY, totalAllocatedBytes: 90_000_000 },
    };
    vi.mocked(ipc.dedupHardlink).mockResolvedValue(dedupRes);
    vi.mocked(ipc.openExplorer).mockResolvedValue(undefined);
  });

  it("scans with configurable minSize down to 0 B and supports smart-select and hardlink dedup", async () => {
    render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    const minSizeInput = screen.getByLabelText(/^minimum size$/i);
    expect((minSizeInput as HTMLInputElement).value).toBe("1");

    // Set min size to 0 B
    fireEvent.change(minSizeInput, { target: { value: "0" } });
    fireEvent.change(screen.getByLabelText(/^minimum size unit$/i), { target: { value: "b" } });

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    await waitFor(() => {
      expect(ipc.startDuplicateScan).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        minSize: 0,
      });
    });

    expect(await screen.findByText("D:\\Files\\copy_a.bin")).toBeInTheDocument();
    expect(screen.getByText("D:\\Files\\nested\\copy_b.bin")).toBeInTheDocument();

    // Smart-select shortest path -> selects [12], keeps [11]
    fireEvent.click(screen.getByRole("button", { name: /keep shortest path/i }));
    await waitFor(() => {
      expect(ipc.smartSelectDuplicates).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        groups: [GROUP_1],
        rule: { rule: "keepShortestPath" },
      });
    });

    const cbA = screen.getByRole("checkbox", { name: /copy_a\.bin/i }) as HTMLInputElement;
    const cbB = screen.getByRole("checkbox", { name: /copy_b\.bin/i }) as HTMLInputElement;
    await waitFor(() => {
      expect(cbA.checked).toBe(false);
      expect(cbB.checked).toBe(true);
    });

    // Hardlink deduplicate sends kept master 11 and duplicate [12]
    fireEvent.click(screen.getByRole("button", { name: /hardlink deduplicate/i }));
    await waitFor(() => {
      expect(ipc.dedupHardlink).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        groups: [{ masterNodeId: 11, duplicateNodeIds: [12] }],
      });
    });

    // Disabled Move hook for Task 13
    expect(screen.getByRole("button", { name: /^move$/i })).toBeDisabled();
  });

  it("blocks deleting ALL copies in a group until user confirms explicit warning modal", async () => {
    render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    await screen.findByText("D:\\Files\\copy_a.bin");

    // Manually check ALL copies in group 1
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_a\.bin/i }));
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_b\.bin/i }));

    // Hardlink deduplicate must NOT proceed when all copies of a group are checked, and must name the group
    fireEvent.click(screen.getByRole("button", { name: /hardlink deduplicate/i }));
    expect(ipc.dedupHardlink).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent(/#a1b2c3d4e5f6/i);
    expect(screen.getByRole("alert")).toHaveTextContent(/copy_a\.bin/i);
    expect(screen.getByRole("alert")).toHaveTextContent(/copy_b\.bin/i);

    // Clicking Recycle Bin must NOT delete directly — must show warning modal
    fireEvent.click(screen.getByRole("button", { name: /recycle bin/i }));
    expect(ipc.deleteNodes).not.toHaveBeenCalled();

    const modal = await screen.findByRole("dialog");
    expect(modal).toHaveTextContent(/all copies/i);

    // Cancel aborts without calling deleteNodes
    fireEvent.click(within(modal).getByRole("button", { name: /cancel/i }));
    expect(ipc.deleteNodes).not.toHaveBeenCalled();

    // Retry and explicitly confirm deletion of all copies
    fireEvent.click(screen.getByRole("button", { name: /recycle bin/i }));
    const modal2 = await screen.findByRole("dialog");
    fireEvent.click(within(modal2).getByRole("button", { name: /delete all copies/i }));

    await waitFor(() => {
      expect(ipc.deleteNodes).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        nodeIds: [11, 12],
        mode: "recycleBin",
      });
    });
  });

  it("shows 3-stage progress bar and supports Stop button cancellation", async () => {
    const holder: {
      handler: ((evt: { scanId: string; stage: number; processed: number; total: number }) => void) | null;
    } = { handler: null };
    vi.mocked(ipc.onDupProgress).mockImplementation(async (handler) => {
      holder.handler = handler;
      return () => {
        holder.handler = null;
      };
    });

    let rejectScan!: (reason?: unknown) => void;
    vi.mocked(ipc.startDuplicateScan).mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectScan = reject;
        }),
    );

    render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    const stopBtn = await screen.findByRole("button", { name: /^stop$/i });

    holder.handler?.({ scanId: SUMMARY.scanId, stage: 2, processed: 5, total: 10 });
    expect(await screen.findByText(/stage 2\/3/i)).toBeInTheDocument();
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");

    fireEvent.click(stopBtn);
    expect(ipc.cancelDuplicateScan).toHaveBeenCalledWith(SUMMARY.scanId);

    rejectScan(new Error("operation cancelled"));
    expect(await screen.findByText(/duplicate scan cancelled/i)).toBeInTheDocument();
  });

  it("cancels an active duplicate scan on unmount and scope change", async () => {
    vi.mocked(ipc.startDuplicateScan).mockImplementation(() => new Promise(() => {}));

    const { rerender, unmount } = render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    await screen.findByRole("button", { name: /^stop$/i });

    // Changing scope cancels the previous in-flight scan
    rerender(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={5}
        rootId={0}
      />,
    );
    expect(ipc.cancelDuplicateScan).toHaveBeenCalledTimes(1);
    expect(ipc.cancelDuplicateScan).toHaveBeenLastCalledWith(SUMMARY.scanId);

    // Starting a new scan and unmounting also cancels it
    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    await screen.findByRole("button", { name: /^stop$/i });
    unmount();
    expect(ipc.cancelDuplicateScan).toHaveBeenCalledTimes(2);
    expect(ipc.cancelDuplicateScan).toHaveBeenLastCalledWith(SUMMARY.scanId);
  });

  it("refuses to silently skip an all-checked group on Hardlink Deduplicate even when another group is valid", async () => {
    const group2: DuplicateGroupDto = {
      hashHex: "f0e1d2c3b4a5f0e1d2c3b4a5f0e1d2c3b4a5f0e1d2c3b4a5f0e1d2c3b4a5f0e1",
      fileSize: 5 * 1024 * 1024,
      wastedBytes: 5 * 1024 * 1024,
      nodeIds: [21, 22],
      paths: ["D:\\Files\\doc_1.pdf", "D:\\Files\\doc_2.pdf"],
      modifiedSecs: [1_730_000_000, 1_731_000_000],
    };
    vi.mocked(ipc.startDuplicateScan).mockResolvedValue([GROUP_1, group2]);

    render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    await screen.findByText("D:\\Files\\copy_a.bin");

    // Check ALL copies of GROUP_1, and only ONE copy of group2 (valid)
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_a\.bin/i }));
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_b\.bin/i }));
    fireEvent.click(screen.getByRole("checkbox", { name: /doc_2\.pdf/i }));

    fireEvent.click(screen.getByRole("button", { name: /hardlink deduplicate/i }));
    expect(ipc.dedupHardlink).not.toHaveBeenCalled();

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(/#a1b2c3d4e5f6/i);
    expect(alert).toHaveTextContent(/copy_a\.bin/i);
    expect(alert).toHaveTextContent(/copy_b\.bin/i);
    expect(alert).not.toHaveTextContent(/#f0e1d2c3b4a5/i);
    expect(useAppStore.getState().toastError).toMatch(/#a1b2c3d4e5f6/i);

    // Unchecking copy_a.bin resolves the block and allows hardlinking both groups
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_a\.bin/i }));
    fireEvent.click(screen.getByRole("button", { name: /hardlink deduplicate/i }));
    await waitFor(() => {
      expect(ipc.dedupHardlink).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        groups: [
          { masterNodeId: 11, duplicateNodeIds: [12] },
          { masterNodeId: 21, duplicateNodeIds: [22] },
        ],
      });
    });
  });

  it("blocks Permanent Delete of all copies until confirmed, and uses normal modal when >=1 copy stays", async () => {
    render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    await screen.findByText("D:\\Files\\copy_a.bin");

    // Check only one copy -> normal ConfirmDeleteModal
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_b\.bin/i }));
    fireEvent.click(screen.getByRole("button", { name: /permanent delete/i }));
    const normalModal = await screen.findByRole("dialog");
    expect(normalModal).not.toHaveTextContent(/all copies/i);
    fireEvent.click(within(normalModal).getByRole("button", { name: /cancel/i }));

    // Check second copy as well -> AllCopiesWarningModal for permanent deletion
    fireEvent.click(screen.getByRole("checkbox", { name: /copy_a\.bin/i }));
    fireEvent.click(screen.getByRole("button", { name: /permanent delete/i }));
    const warnModal = await screen.findByRole("dialog");
    expect(warnModal).toHaveTextContent(/all copies/i);
    expect(warnModal).toHaveTextContent(/permanent deletion/i);
    fireEvent.click(within(warnModal).getByRole("button", { name: /delete all copies/i }));

    await waitFor(() => {
      expect(ipc.deleteNodes).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        nodeIds: [11, 12],
        mode: "permanent",
      });
    });
  });

  it("RightWorkspace mounts DuplicatesTab when selected", async () => {
    render(
      <RightWorkspace
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("tab", { name: "Duplicates" }));
    expect(await screen.findByLabelText(/^minimum size$/i)).toBeInTheDocument();
  });
});
