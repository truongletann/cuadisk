import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BulkOpResult, NodeRowDto, ScanSummaryDto } from "../types/api";
import { resetAppStore, useAppStore } from "../store/appStore";

vi.mock("../lib/ipc", () => ({
  isTauriRuntime: () => true,
  pickFolder: vi.fn(),
  pickSaveFile: vi.fn(),
  moveNodes: vi.fn(),
  copyNodes: vi.fn(),
  zipNodes: vi.fn(),
  cancelOp: vi.fn(),
  searchNodes: vi.fn(),
  startDuplicateScan: vi.fn(),
  cancelDuplicateScan: vi.fn(),
  smartSelectDuplicates: vi.fn(),
  dedupHardlink: vi.fn(),
  deleteNodes: vi.fn(),
  openExplorer: vi.fn(),
  openTerminal: vi.fn(),
  showProperties: vi.fn(),
  rescanBranch: vi.fn(),
  onDupProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import { BulkOpsModal } from "./BulkOpsModal";
import { StatusBar } from "./StatusBar";
import { DuplicatesTab } from "./tabs/DuplicatesTab";
import { SearchTab } from "./tabs/SearchTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-13",
  rootPath: "D:\\Workspace",
  targets: ["D:\\Workspace"],
  mode: "win32",
  rootId: 0,
  totalFiles: 20,
  totalFolders: 4,
  totalLogicalBytes: 1_000_000,
  totalAllocatedBytes: 1_000_000,
  elapsedMs: 50,
  hasFilter: false,
};

const TARGET_1: NodeRowDto = {
  nodeId: 10,
  parentId: 0,
  name: "a.txt",
  path: "D:\\Workspace\\sub\\a.txt",
  extension: "txt",
  isDir: false,
  hasChildren: false,
  logicalSize: 512,
  allocatedSize: 4096,
  percentOfParent: 10,
  fileCount: 1,
  folderCount: 0,
  mtimeSecs: 1_735_000_000,
  ctimeSecs: 1_735_000_000,
  atimeSecs: 1_735_000_000,
  attributes: "A",
  flags: 64,
  compressionPercent: 0,
};

describe("Task 13: BulkOpsModal", () => {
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
  });

  it("defaults delete-originals-after-verify to unchecked in zip mode and invokes zipNodes", async () => {
    const res: BulkOpResult = {
      report: { succeeded: 1, freedBytes: 0, bytesProcessed: 512, errors: [] },
      tombstonedNodeIds: [],
      summary: SUMMARY,
    };
    vi.mocked(ipc.pickSaveFile).mockResolvedValue("D:\\Backups\\archive.zip");
    vi.mocked(ipc.zipNodes).mockResolvedValue(res);

    const onClose = vi.fn();
    render(
      <BulkOpsModal
        mode="zip"
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootPath={SUMMARY.rootPath}
        targets={[TARGET_1]}
        onClose={onClose}
      />,
    );

    const deleteCheckbox = screen.getByRole("checkbox", {
      name: /delete originals after verifying/i,
    }) as HTMLInputElement;
    expect(deleteCheckbox.checked).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: /browse/i }));
    await waitFor(() => {
      expect(ipc.pickSaveFile).toHaveBeenCalled();
    });

    fireEvent.click(screen.getByRole("button", { name: /create zip/i }));
    await waitFor(() => {
      expect(ipc.zipNodes).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        nodeIds: [10],
        destZip: "D:\\Backups\\archive.zip",
        structure: { preserveRelative: "D:\\Workspace" },
        deleteOriginalsAfterVerify: false,
        opId: expect.any(String),
      });
    });
    expect(onClose).toHaveBeenCalled();
  });

  it("picks destination folder and invokes moveNodes with structure and conflict policy", async () => {
    const res: BulkOpResult = {
      report: { succeeded: 1, freedBytes: 0, bytesProcessed: 512, errors: [] },
      tombstonedNodeIds: [10],
      summary: { ...SUMMARY, totalFiles: 19 },
    };
    vi.mocked(ipc.pickFolder).mockResolvedValue("E:\\Archive");
    vi.mocked(ipc.moveNodes).mockResolvedValue(res);

    const onClose = vi.fn();
    const onComplete = vi.fn();
    render(
      <BulkOpsModal
        mode="move"
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootPath={SUMMARY.rootPath}
        targets={[TARGET_1]}
        onClose={onClose}
        onComplete={onComplete}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /browse/i }));
    await waitFor(() => {
      expect(ipc.pickFolder).toHaveBeenCalled();
    });

    fireEvent.click(screen.getByRole("radio", { name: /flatten/i }));
    fireEvent.change(screen.getByLabelText(/conflict policy/i), {
      target: { value: "skip" },
    });

    fireEvent.click(screen.getByRole("button", { name: /^move$/i }));
    await waitFor(() => {
      expect(ipc.moveNodes).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        nodeIds: [10],
        destDir: "E:\\Archive",
        structure: "flatten",
        conflict: "skip",
        opId: expect.any(String),
      });
    });
    expect(onComplete).toHaveBeenCalledWith(res);
    expect(onClose).toHaveBeenCalled();
  });

  it("enables Move/Copy/Zip in SearchTab on selection, Move in DuplicatesTab, and shows operation status in StatusBar", async () => {
    vi.mocked(ipc.searchNodes).mockResolvedValue({
      items: [TARGET_1],
      total: 1,
      offset: 0,
      limit: 500,
    });
    vi.mocked(ipc.pickFolder).mockResolvedValue("E:\\Moved");
    vi.mocked(ipc.moveNodes).mockResolvedValue({
      report: { succeeded: 1, freedBytes: 0, bytesProcessed: 512, errors: [] },
      tombstonedNodeIds: [10],
      summary: { ...SUMMARY, totalFiles: 19 },
    });

    const { unmount } = render(
      <SearchTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    const rowText = await screen.findByText("a.txt");
    fireEvent.click(rowText);

    const moveBtn = screen.getByRole("button", { name: /^move$/i });
    const copyBtn = screen.getByRole("button", { name: /^copy$/i });
    const zipBtn = screen.getByRole("button", { name: /^zip$/i });
    expect(moveBtn).not.toBeDisabled();
    expect(copyBtn).not.toBeDisabled();
    expect(zipBtn).not.toBeDisabled();

    fireEvent.click(zipBtn);
    expect(await screen.findByRole("dialog", { name: /create \.zip archive/i })).toBeInTheDocument();
    unmount();

    // DuplicatesTab Move button enables when checked and opens BulkOpsModal
    vi.mocked(ipc.startDuplicateScan).mockResolvedValue([
      {
        hashHex: "abcd1234abcd1234abcd1234abcd1234",
        fileSize: 2048,
        wastedBytes: 2048,
        nodeIds: [10, 11],
        paths: ["D:\\Workspace\\sub\\a.txt", "D:\\Workspace\\sub\\b.txt"],
        modifiedSecs: [1_735_000_000, 1_735_000_100],
      },
    ]);

    const dupView = render(
      <DuplicatesTab
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /^scan$/i }));
    const dupCheckbox = await screen.findByRole("checkbox", { name: /a\.txt/i });
    fireEvent.click(dupCheckbox);
    const dupMoveBtn = screen.getByRole("button", { name: /^move$/i });
    expect(dupMoveBtn).not.toBeDisabled();
    fireEvent.click(dupMoveBtn);
    expect(await screen.findByRole("dialog", { name: /move items/i })).toBeInTheDocument();
    dupView.unmount();

    // StatusBar renders distinct Moving / Copying / Archiving labels
    useAppStore.getState().setActiveOp({
      opId: "op-1",
      operation: "zip",
      scanId: SUMMARY.scanId,
      processed: 2,
      total: 5,
      freedBytes: 1024,
      currentPath: "D:\\Workspace\\sub\\a.txt",
    });
    render(<StatusBar />);
    expect(screen.getByText(/archiving 2\/5/i)).toBeInTheDocument();
  });

  it("preserves user form inputs across parent re-renders passing a fresh targets array", () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <BulkOpsModal
        mode="zip"
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootPath={SUMMARY.rootPath}
        targets={[{ ...TARGET_1 }]}
        onClose={onClose}
      />,
    );

    const destInput = screen.getByLabelText(/destination \.zip file/i) as HTMLInputElement;
    fireEvent.change(destInput, { target: { value: "D:\\Backups\\keep-me.zip" } });
    fireEvent.click(screen.getByRole("radio", { name: /flatten/i }));
    const deleteCheckbox = screen.getByRole("checkbox", {
      name: /delete originals after verifying/i,
    }) as HTMLInputElement;
    fireEvent.click(deleteCheckbox);

    // Re-render with a new array identity while modal remains open.
    rerender(
      <BulkOpsModal
        mode="zip"
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootPath={SUMMARY.rootPath}
        targets={[{ ...TARGET_1 }]}
        onClose={onClose}
      />,
    );

    expect((screen.getByLabelText(/destination \.zip file/i) as HTMLInputElement).value).toBe(
      "D:\\Backups\\keep-me.zip",
    );
    expect((screen.getByRole("radio", { name: /flatten/i }) as HTMLInputElement).checked).toBe(
      true,
    );
    expect(
      (
        screen.getByRole("checkbox", {
          name: /delete originals after verifying/i,
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);
  });

  it("keeps Cancel enabled while busy and invokes cancelOp with the active opId", async () => {
    let resolveMove!: (value: BulkOpResult) => void;
    const pending = new Promise<BulkOpResult>((resolve) => {
      resolveMove = resolve;
    });
    vi.mocked(ipc.moveNodes).mockReturnValue(pending);
    vi.mocked(ipc.cancelOp).mockResolvedValue(true);

    const onClose = vi.fn();
    render(
      <BulkOpsModal
        mode="move"
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootPath={SUMMARY.rootPath}
        targets={[TARGET_1]}
        onClose={onClose}
      />,
    );

    fireEvent.change(screen.getByLabelText(/destination folder/i), {
      target: { value: "E:\\Archive" },
    });
    fireEvent.click(screen.getByRole("button", { name: /^move$/i }));

    await waitFor(() => {
      expect(ipc.moveNodes).toHaveBeenCalledTimes(1);
    });
    const sentOpId = vi.mocked(ipc.moveNodes).mock.calls[0][0].opId;
    expect(typeof sentOpId).toBe("string");

    const cancelBtn = screen.getByRole("button", { name: /cancel/i });
    expect(cancelBtn).not.toBeDisabled();
    fireEvent.click(cancelBtn);

    await waitFor(() => {
      expect(ipc.cancelOp).toHaveBeenCalledWith(sentOpId);
    });
    expect(onClose).not.toHaveBeenCalled();

    resolveMove({
      report: { succeeded: 0, freedBytes: 0, bytesProcessed: 0, errors: [] },
      tombstonedNodeIds: [],
      summary: SUMMARY,
    });
    await waitFor(() => {
      expect(onClose).toHaveBeenCalled();
    });
  });
});
