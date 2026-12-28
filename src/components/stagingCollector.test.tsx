import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetAppStore, useAppStore } from "../store/appStore";
import { StagingCollector } from "./StagingCollector";

const deleteNodesMock = vi.fn();

vi.mock("../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/ipc")>();
  return {
    ...actual,
    deleteNodes: (...args: unknown[]) => deleteNodesMock(...args),
  };
});

describe("DaisyDisk-style StagingCollector", () => {
  beforeEach(() => {
    resetAppStore();
    deleteNodesMock.mockReset();
    useAppStore.getState().setLocale("en");
  });

  afterEach(() => {
    cleanup();
  });

  it("deduplicates staged items, refuses bare drive roots, sums reclaimable bytes, and runs batch Recycle Bin", async () => {
    const tabId = useAppStore.getState().openScanTab({ scanId: "scan-1", targets: ["D:\\"] });
    expect(tabId).toBeTruthy();

    const added = useAppStore.getState().stageItems([
      {
        scanId: "scan-1",
        nodeId: 10,
        name: "node_modules",
        path: "D:\\app\\node_modules",
        bytes: 1_048_576,
        isDir: true,
      },
      {
        scanId: "scan-1",
        nodeId: 10,
        name: "node_modules",
        path: "d:/app/node_modules/",
        bytes: 1_048_576,
        isDir: true,
      },
      {
        scanId: "scan-1",
        nodeId: 0,
        name: "D:\\",
        path: "D:\\",
        bytes: 999_999,
        isDir: true,
      },
      {
        scanId: "scan-1",
        nodeId: 11,
        name: "old.iso",
        path: "D:\\Downloads\\old.iso",
        bytes: 2_097_152,
        isDir: false,
        extension: "iso",
      },
    ]);

    expect(added).toBe(2);

    deleteNodesMock.mockResolvedValue({
      report: { succeeded: 2, freedBytes: 3_145_728, bytesProcessed: 3_145_728, errors: [] },
      summary: null,
    });

    render(<StagingCollector />);
    expect(screen.getByText(/2 queued/i)).toBeInTheDocument();
    expect(screen.getByText(/3\.0+ MB/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Recycle Bin \(2\)/i }));

    await waitFor(() => {
      expect(deleteNodesMock).toHaveBeenCalledWith({
        scanId: "scan-1",
        nodeIds: [10, 11],
        extraPaths: [],
        mode: "recycleBin",
      });
    });

    await waitFor(() => {
      expect(useAppStore.getState().stagedItems).toHaveLength(0);
    });
  });

  it("guards Permanent Delete behind explicit ConfirmDeleteModal", async () => {
    useAppStore.getState().openScanTab({ scanId: "scan-2", targets: ["D:\\"] });
    useAppStore.getState().stageItems([
      {
        scanId: "scan-2",
        nodeId: 21,
        name: "target",
        path: "D:\\rust-proj\\target",
        bytes: 5_242_880,
        isDir: true,
      },
    ]);

    deleteNodesMock.mockResolvedValue({
      report: { succeeded: 1, freedBytes: 5_242_880, bytesProcessed: 5_242_880, errors: [] },
      summary: null,
    });

    render(<StagingCollector />);
    fireEvent.click(screen.getByRole("button", { name: /Delete Permanently/i }));

    // Modal must open before deleteNodes is invoked
    expect(deleteNodesMock).not.toHaveBeenCalled();
    const dialog = screen.getByRole("dialog");
    expect(dialog).toBeInTheDocument();

    const confirmBtn = screen.getAllByRole("button", { name: /Delete Permanently/i }).pop()!;
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(deleteNodesMock).toHaveBeenCalledWith({
        scanId: "scan-2",
        nodeIds: [21],
        extraPaths: [],
        mode: "permanent",
      });
    });
  });

  it("clears staged items belonging to a scan tab when that tab is closed", () => {
    const tabId = useAppStore.getState().openScanTab({ scanId: "scan-close", targets: ["D:\\"] });
    useAppStore.getState().stageItems([
      {
        scanId: "scan-close",
        nodeId: 42,
        name: "cache",
        path: "D:\\proj\\cache",
        bytes: 4096,
        isDir: true,
      },
    ]);
    expect(useAppStore.getState().stagedItems).toHaveLength(1);

    useAppStore.getState().closeTab(tabId);
    expect(useAppStore.getState().stagedItems).toHaveLength(0);
  });

  it("avoids double-counting parent + nested child and protects Cloud-only items from quick delete", async () => {
    useAppStore.getState().openScanTab({ scanId: "scan-dedup", targets: ["D:\\"] });
    useAppStore.getState().stageItems([
      {
        scanId: "scan-dedup",
        nodeId: 100,
        name: "core47-v2",
        path: "D:\\Workspace\\core47-v2",
        bytes: 64 * 1024 * 1024,
        isDir: true,
      },
      {
        scanId: "scan-dedup",
        nodeId: 101,
        name: "target",
        path: "D:\\Workspace\\core47-v2\\target",
        bytes: 34 * 1024 * 1024,
        isDir: true,
      },
      {
        scanId: "scan-dedup",
        nodeId: 102,
        name: "synced.vhdx",
        path: "D:\\OneDrive\\synced.vhdx",
        bytes: 12 * 1024 * 1024,
        isDir: false,
        flags: 1 << 9, // NODE_FLAGS.CLOUD_OFFLINE
      },
    ]);

    deleteNodesMock.mockResolvedValue({
      report: { succeeded: 1, freedBytes: 64 * 1024 * 1024, bytesProcessed: 64 * 1024 * 1024, errors: [] },
      summary: null,
    });

    render(<StagingCollector />);
    // 64 MB counted once (NOT 98 MB or 110 MB)
    expect(screen.getByText(/64\.0+ MB reclaimable/i)).toBeInTheDocument();
    expect(screen.getByText(/Included in core47-v2/i)).toBeInTheDocument();
    expect(screen.getByText(/Cloud-only \(open Explorer\)/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Recycle Bin \(1\)/i }));

    await waitFor(() => {
      expect(deleteNodesMock).toHaveBeenCalledWith({
        scanId: "scan-dedup",
        nodeIds: [100],
        extraPaths: [],
        mode: "recycleBin",
      });
    });

    // Cloud-only item remains protected in tray while local parent + child were cleared
    await waitFor(() => {
      expect(useAppStore.getState().stagedItems.map((i) => i.name)).toEqual(["synced.vhdx"]);
    });
  });
});
