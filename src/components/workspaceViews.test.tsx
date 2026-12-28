import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeleteNodesResult, NodeRowDto, PageResult, ScanSummaryDto } from "../types/api";
import { resetAppStore, useAppStore } from "../store/appStore";

const scrollToIndexSpy = vi.fn();

vi.mock("@tanstack/react-virtual", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@tanstack/react-virtual")>();
  return {
    ...actual,
    useVirtualizer: (opts: Parameters<typeof actual.useVirtualizer>[0]) => {
      const virtualizer = actual.useVirtualizer(opts);
      const origScrollToIndex = virtualizer.scrollToIndex.bind(virtualizer);
      virtualizer.scrollToIndex = (index: number, options?: Parameters<typeof origScrollToIndex>[1]) => {
        scrollToIndexSpy(index);
        return origScrollToIndex(index, options);
      };
      return virtualizer;
    },
  };
});

vi.mock("../lib/ipc", () => ({
  isTauriRuntime: () => true,
  getTreeChildren: vi.fn(),
  getFileView: vi.fn(),
  deleteNodes: vi.fn(),
  openExplorer: vi.fn(),
  openTerminal: vi.fn(),
  showProperties: vi.fn(),
  rescanBranch: vi.fn(),
  getWindowsBloat: vi.fn().mockResolvedValue([]),
  launchWindowsTool: vi.fn().mockResolvedValue(undefined),
}));

import * as ipc from "../lib/ipc";
import { FolderTree } from "./FolderTree";
import { RightWorkspace } from "./RightWorkspace";
import { DetailsTab } from "./tabs/DetailsTab";
import { FileViewTab } from "./tabs/FileViewTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-1",
  rootPath: "D:\\Projects",
  targets: ["D:\\Projects"],
  mode: "win32",
  rootId: 0,
  totalFiles: 12,
  totalFolders: 3,
  totalLogicalBytes: 2_000_000_000,
  totalAllocatedBytes: 2_100_000_000,
  elapsedMs: 140,
  hasFilter: false,
};

const ROW_FOLDER_A: NodeRowDto = {
  nodeId: 10,
  parentId: 0,
  name: "alpha",
  path: "D:\\Projects\\alpha",
  extension: "",
  isDir: true,
  hasChildren: true,
  logicalSize: 1_200_000_000,
  allocatedSize: 1_250_000_000,
  percentOfParent: 60,
  fileCount: 8,
  folderCount: 1,
  mtimeSecs: 1_735_000_000,
  ctimeSecs: 1_730_000_000,
  atimeSecs: 1_735_100_000,
  attributes: "D",
  flags: 1,
  compressionPercent: 0,
};

const ROW_SUBFOLDER: NodeRowDto = {
  nodeId: 11,
  parentId: 10,
  name: "sub",
  path: "D:\\Projects\\alpha\\sub",
  extension: "",
  isDir: true,
  hasChildren: false,
  logicalSize: 600_000_000,
  allocatedSize: 610_000_000,
  percentOfParent: 50,
  fileCount: 4,
  folderCount: 0,
  mtimeSecs: 1_735_000_000,
  ctimeSecs: 1_730_000_000,
  atimeSecs: 1_735_100_000,
  attributes: "",
  flags: 1,
  compressionPercent: 0,
};

const ROW_FILE_LARGE: NodeRowDto = {
  nodeId: 20,
  parentId: 0,
  name: "movie.mkv",
  path: "D:\\Projects\\movie.mkv",
  extension: "mkv",
  isDir: false,
  hasChildren: false,
  logicalSize: 1_500_000_000,
  allocatedSize: 1_500_000_000,
  percentOfParent: 75,
  fileCount: 1,
  folderCount: 0,
  mtimeSecs: 1_735_000_000,
  ctimeSecs: 1_730_000_000,
  atimeSecs: 1_735_100_000,
  attributes: "A",
  flags: 64,
  compressionPercent: 0,
};

const ROW_FILE_SMALL: NodeRowDto = {
  nodeId: 21,
  parentId: 0,
  name: "notes.txt",
  path: "D:\\Projects\\notes.txt",
  extension: "txt",
  isDir: false,
  hasChildren: false,
  logicalSize: 200_000_000,
  allocatedSize: 200_000_000,
  percentOfParent: 10,
  fileCount: 1,
  folderCount: 0,
  mtimeSecs: 1_734_000_000,
  ctimeSecs: 1_730_000_000,
  atimeSecs: 1_734_500_000,
  attributes: "A",
  flags: 64,
  compressionPercent: 0,
};

function seedReadyTab() {
  resetAppStore();
  const store = useAppStore.getState();
  store.setLocale("en");
  store.openScanTab({ scanId: SUMMARY.scanId, targets: SUMMARY.targets });
  store.completeScan(SUMMARY);
}

function pageOf(items: NodeRowDto[], total = items.length): PageResult<NodeRowDto> {
  return { items, total, offset: 0, limit: 500 };
}

describe("Task 9 workspace views", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    seedReadyTab();
    vi.mocked(ipc.getTreeChildren).mockImplementation(async ({ parentId }) => {
      if (parentId === 0) return pageOf([ROW_FOLDER_A, ROW_FILE_LARGE, ROW_FILE_SMALL]);
      if (parentId === 10) return pageOf([ROW_SUBFOLDER]);
      return pageOf([]);
    });
    vi.mocked(ipc.getFileView).mockResolvedValue(pageOf([ROW_FILE_LARGE, ROW_FILE_SMALL]));
    vi.mocked(ipc.openExplorer).mockResolvedValue(undefined);
    vi.mocked(ipc.openTerminal).mockResolvedValue(undefined);
    vi.mocked(ipc.showProperties).mockResolvedValue(undefined);
    vi.mocked(ipc.rescanBranch).mockResolvedValue(SUMMARY);
    const deleteRes: DeleteNodesResult = {
      report: { succeeded: 1, freedBytes: 1_500_000_000, bytesProcessed: 1_500_000_000, errors: [] },
      tombstonedNodeIds: [20],
      summary: {
        ...SUMMARY,
        totalFiles: 11,
        totalLogicalBytes: 500_000_000,
      },
    };
    vi.mocked(ipc.deleteNodes).mockResolvedValue(deleteRes);
  });

  it("Shift+Delete opens explicit confirmation modal before permanent delete, while Delete uses recycleBin", async () => {
    render(<DetailsTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    const fileRow = await screen.findByText("movie.mkv");
    fireEvent.click(fileRow);

    await waitFor(() => {
      const tab = useAppStore.getState().tabs[0];
      expect(tab.selectedNodeIds).toEqual([20]);
      expect(tab.selectedBytes).toBe(1_500_000_000);
    });

    const grid = screen.getByRole("table");
    fireEvent.keyDown(grid, { key: "Delete", shiftKey: true });

    const dialog = await screen.findByRole("dialog");
    expect(dialog).toBeInTheDocument();
    expect(within(dialog).getByText("D:\\Projects\\movie.mkv")).toBeInTheDocument();
    expect(ipc.deleteNodes).not.toHaveBeenCalled();

    fireEvent.click(within(dialog).getByRole("button", { name: /delete permanently/i }));

    await waitFor(() => {
      expect(ipc.deleteNodes).toHaveBeenCalledTimes(1);
      expect(ipc.deleteNodes).toHaveBeenCalledWith({
        scanId: "scan-1",
        nodeIds: [20],
        mode: "permanent",
      });
    });
    expect(useAppStore.getState().activeOp).toBeNull();

    // Now test plain Delete -> immediate recycleBin call
    const notesRow = await screen.findByText("notes.txt");
    fireEvent.click(notesRow);
    fireEvent.keyDown(grid, { key: "Delete", shiftKey: false });

    await waitFor(() => {
      expect(ipc.deleteNodes).toHaveBeenCalledTimes(2);
      expect(ipc.deleteNodes).toHaveBeenLastCalledWith({
        scanId: "scan-1",
        nodeIds: [21],
        mode: "recycleBin",
      });
    });
  });

  it("supports multi-select (Ctrl+Click, Shift+Click) and double-click drill-in on DetailsTab", async () => {
    render(<DetailsTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    const folderText = await screen.findByText("alpha");
    const largeText = await screen.findByText("movie.mkv");
    const smallText = await screen.findByText("notes.txt");

    // Inline % bar renders with exact percentage width
    const alphaRow = folderText.closest("[data-node-id]");
    expect(alphaRow).not.toBeNull();
    const pctBar = alphaRow!.querySelector(".tree-pct-bar") as HTMLElement | null;
    expect(pctBar?.style.width).toBe("60%");

    fireEvent.click(folderText);
    fireEvent.click(smallText, { shiftKey: true });
    expect(useAppStore.getState().tabs[0].selectedNodeIds).toEqual([10, 20, 21]);

    // Ctrl+Click toggles off movie.mkv
    fireEvent.click(largeText, { ctrlKey: true });
    expect(useAppStore.getState().tabs[0].selectedNodeIds).toEqual([10, 21]);

    // Double-click folder drills into it, updating activeScopeId
    fireEvent.doubleClick(folderText);
    expect(useAppStore.getState().tabs[0].activeScopeId).toBe(10);
  });

  it("FolderTree renders inline % bars, expands/collapses children, selects scope, toggles columns, and renders compareOverlay", async () => {
    render(
      <FolderTree
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootId={0}
        rootLabel="D:\\Projects"
        compareOverlay={{
          "D:\\Projects\\alpha": {
            deltaLogical: 104_857_600,
            deltaAllocated: 104_857_600,
            deltaFiles: 2,
            status: "modified",
          },
        }}
      />,
    );

    const alphaLabel = await screen.findByText("alpha");
    const alphaRow = alphaLabel.closest("[data-node-id]");
    expect(alphaRow).not.toBeNull();
    const bar = alphaRow!.querySelector(".tree-pct-bar") as HTMLElement | null;
    expect(bar?.style.width).toBe("60%");

    // Compare overlay renders +Δ size and file delta
    expect(within(alphaRow as HTMLElement).getByText(/\+100\.0 MB/)).toBeInTheDocument();
    expect(within(alphaRow as HTMLElement).getByText(/\+2/)).toBeInTheDocument();

    // Selecting row updates activeScopeId
    fireEvent.click(alphaLabel);
    expect(useAppStore.getState().tabs[0].activeScopeId).toBe(10);

    // Expanding folder fetches children and displays subfolder
    const expandBtn = within(alphaRow as HTMLElement).getByRole("button", { name: /expand/i });
    fireEvent.click(expandBtn);
    expect(await screen.findByText("sub")).toBeInTheDocument();

    // Collapsing hides subfolder
    const collapseBtn = within(alphaRow as HTMLElement).getByRole("button", { name: /collapse/i });
    fireEvent.click(collapseBtn);
    expect(screen.queryByText("sub")).not.toBeInTheDocument();

    // Column picker toggles extra column (e.g. Attributes)
    fireEvent.click(screen.getByRole("button", { name: /columns/i }));
    const attrCheckbox = screen.getByRole("checkbox", { name: /attributes/i });
    fireEvent.click(attrCheckbox);
    expect(screen.getByRole("columnheader", { name: /attributes/i })).toBeInTheDocument();
  });

  it("FileViewTab defaults to size DESC, dispatches typed inline filter query, and applies quick chips", async () => {
    render(<FileViewTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} />);

    await waitFor(() => {
      expect(ipc.getFileView).toHaveBeenCalledWith(
        expect.objectContaining({
          scanId: "scan-1",
          scopeNodeId: 0,
          sortBy: "size",
          sortDir: "desc",
        }),
      );
    });

    const input = screen.getByPlaceholderText(/\*\.mp4/i);
    fireEvent.change(input, { target: { value: "*.mp4;*.mkv -*sample*" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(ipc.getFileView).toHaveBeenLastCalledWith(
        expect.objectContaining({
          scanId: "scan-1",
          scopeNodeId: 0,
          query: "*.mp4;*.mkv -*sample*",
          sortBy: "size",
          sortDir: "desc",
        }),
      );
    });

    // Quick size chip > 1 GB filters out the 200 MB file while keeping 1.5 GB file
    fireEvent.click(screen.getByRole("button", { name: "> 1 GB" }));
    expect(await screen.findByText("movie.mkv")).toBeInTheDocument();
    expect(screen.queryByText("notes.txt")).not.toBeInTheDocument();

    // Typing Delete in filter input must NOT invoke deleteNodes
    fireEvent.keyDown(input, { key: "Delete" });
    expect(ipc.deleteNodes).not.toHaveBeenCalled();

    // Extension chip Video merges video globs into getFileView query
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.click(screen.getByRole("button", { name: "Video" }));
    await waitFor(() => {
      expect(ipc.getFileView).toHaveBeenLastCalledWith(
        expect.objectContaining({
          query: expect.stringContaining("*.mp4"),
        }),
      );
    });
  });

  it("ContextMenu invokes shell actions and rescanBranch, and RightWorkspace shows all 10 tabs", async () => {
    render(<RightWorkspace tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    const tabs = screen.getAllByRole("tab");
    expect(tabs).toHaveLength(10);
    expect(tabs.map((el) => el.textContent?.trim())).toEqual([
      "Details",
      "File View",
      "Charts",
      "Extensions",
      "Age of Files",
      "Users",
      "Search",
      "Duplicates",
      "Dev Sweeper",
      "Windows Bloat",
    ]);

    const fileRow = await screen.findByText("movie.mkv");
    fireEvent.contextMenu(fileRow);

    const menu = await screen.findByRole("menu");
    expect(within(menu).getByText(/open in explorer/i)).toBeInTheDocument();
    expect(within(menu).getByText(/open terminal here/i)).toBeInTheDocument();
    expect(within(menu).getByText(/copy path/i)).toBeInTheDocument();
    expect(within(menu).getByText(/properties/i)).toBeInTheDocument();
    expect(within(menu).getByText(/rescan folder/i)).toBeInTheDocument();
    expect(within(menu).getByText(/move to recycle bin/i)).toBeInTheDocument();
    expect(within(menu).getByText(/delete permanently/i)).toBeInTheDocument();

    fireEvent.click(within(menu).getByText(/open in explorer/i));
    expect(ipc.openExplorer).toHaveBeenCalledWith("D:\\Projects\\movie.mkv");

    fireEvent.contextMenu(fileRow);
    fireEvent.click(within(await screen.findByRole("menu")).getByText(/rescan folder/i));
    await waitFor(() => {
      expect(ipc.rescanBranch).toHaveBeenCalledWith("scan-1", 0);
    });

    // Switch to live Windows Bloat tab
    fireEvent.click(screen.getByRole("tab", { name: "Windows Bloat" }));
    expect(await screen.findByTestId("bloat-total-summary")).toBeInTheDocument();
  });

  it("DetailsTab Up button navigates to true parent when subfolder was selected from FolderTree (including empty subfolder)", async () => {
    const ROW_SUB_WITH_LEAF: NodeRowDto = {
      ...ROW_SUBFOLDER,
      hasChildren: true,
      folderCount: 1,
    };
    const ROW_SUB_LEAF: NodeRowDto = {
      ...ROW_SUBFOLDER,
      nodeId: 12,
      parentId: 11,
      name: "leaf",
      path: "D:\\Projects\\alpha\\sub\\leaf",
      hasChildren: false,
      folderCount: 0,
    };
    const ROW_LEAF_CHILD: NodeRowDto = {
      ...ROW_FILE_SMALL,
      nodeId: 25,
      parentId: 12,
      name: "inside.txt",
      path: "D:\\Projects\\alpha\\sub\\leaf\\inside.txt",
    };

    vi.mocked(ipc.getTreeChildren).mockImplementation(async ({ parentId }) => {
      if (parentId === 0) return pageOf([ROW_FOLDER_A]);
      if (parentId === 10) return pageOf([ROW_SUB_WITH_LEAF]);
      if (parentId === 11) return pageOf([ROW_SUB_LEAF]);
      if (parentId === 12) return pageOf([ROW_LEAF_CHILD]);
      return pageOf([]);
    });

    function SyncedHarness() {
      const scopeNodeId = useAppStore((s) => s.tabs[0]?.activeScopeId ?? 0);
      return (
        <>
          <FolderTree
            tabId={SUMMARY.scanId}
            scanId={SUMMARY.scanId}
            rootId={0}
            rootLabel="D:\\Projects"
          />
          <DetailsTab
            tabId={SUMMARY.scanId}
            scanId={SUMMARY.scanId}
            scopeNodeId={scopeNodeId}
            rootId={0}
          />
        </>
      );
    }

    render(<SyncedHarness />);

    const alphaRow = (await screen.findAllByText("alpha"))[0].closest("[data-node-id]") as HTMLElement;
    fireEvent.click(within(alphaRow).getByRole("button", { name: /expand/i }));
    const subLabel = await screen.findByText("sub");
    const subRow = subLabel.closest("[data-node-id]") as HTMLElement;
    fireEvent.click(within(subRow).getByRole("button", { name: /expand/i }));
    const leafLabel = await screen.findByText("leaf");

    // Select nested subfolder `leaf` (parent = 11, NOT 0!) from FolderTree
    fireEvent.click(leafLabel);
    await waitFor(() => {
      expect(useAppStore.getState().tabs[0].activeScopeId).toBe(12);
    });
    expect(await screen.findByText("inside.txt")).toBeInTheDocument();

    // Clicking Up in DetailsTab must go to `sub` (nodeId 11), NOT stay on 12 or jump straight to root 0
    fireEvent.click(screen.getByRole("button", { name: /^up$/i }));
    await waitFor(() => {
      expect(useAppStore.getState().tabs[0].activeScopeId).toBe(11);
    });

    // Backspace goes from `sub` (11) to `alpha` (10)
    const detailsGrid = screen.getByRole("table", { name: "Details" });
    fireEvent.keyDown(detailsGrid, { key: "Backspace" });
    await waitFor(() => {
      expect(useAppStore.getState().tabs[0].activeScopeId).toBe(10);
    });
  });

  it("FolderTree ArrowDown scrolls to the exact flatItems index when a loadMore row precedes the target", async () => {
    scrollToIndexSpy.mockClear();
    const ROW_FOLDER_B: NodeRowDto = {
      ...ROW_FOLDER_A,
      nodeId: 30,
      parentId: 0,
      name: "beta",
      path: "D:\\Projects\\beta",
      hasChildren: false,
      folderCount: 0,
    };

    vi.mocked(ipc.getTreeChildren).mockImplementation(async ({ parentId }) => {
      if (parentId === 0) {
        return pageOf([ROW_FOLDER_A, ROW_FOLDER_B], 2);
      }
      if (parentId === 10) {
        // total > items.length inserts a `loadMore` row directly after `sub`!
        return { items: [ROW_SUBFOLDER], total: 600, offset: 0, limit: 500 };
      }
      return pageOf([]);
    });

    render(
      <FolderTree
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootId={0}
        rootLabel="D:\\Projects"
      />,
    );

    const alphaLabel = await screen.findByText("alpha");
    const alphaRow = alphaLabel.closest("[data-node-id]") as HTMLElement;
    fireEvent.click(within(alphaRow).getByRole("button", { name: /expand/i }));
    const subLabel = await screen.findByText("sub");
    expect(await screen.findByText(/load more/i)).toBeInTheDocument();

    // flatItems: [0: root, 1: alpha, 2: sub, 3: loadMore, 4: beta]
    fireEvent.click(subLabel);
    expect(useAppStore.getState().tabs[0].activeScopeId).toBe(11);

    const treeGrid = screen.getByRole("table", { name: "Folders" });
    fireEvent.keyDown(treeGrid, { key: "ArrowDown" });
    await waitFor(() => {
      expect(useAppStore.getState().tabs[0].activeScopeId).toBe(30);
    });
    expect(scrollToIndexSpy).toHaveBeenLastCalledWith(4);
  });

  it("FolderTree ignores stale fetchBranch finally cleanup when a newer generation is in flight", async () => {
    const deferred = () => {
      let resolve!: (val: PageResult<NodeRowDto>) => void;
      const promise = new Promise<PageResult<NodeRowDto>>((res) => {
        resolve = res;
      });
      return { promise, resolve };
    };

    const req1 = deferred();
    const req2 = deferred();
    let callCount = 0;
    vi.mocked(ipc.getTreeChildren).mockImplementation(() => {
      callCount += 1;
      return callCount === 1 ? req1.promise : req2.promise;
    });

    render(
      <FolderTree
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        rootId={0}
        rootLabel={"D:\\Projects"}
      />,
    );

    expect(callCount).toBe(1);
    // Trigger generation 2 by toggling sort order while req1 is still pending.
    fireEvent.click(screen.getByRole("columnheader", { name: /size/i }));
    await waitFor(() => expect(callCount).toBe(2));

    // Resolve stale req1 first: spinner must remain because req2 is still in flight.
    req1.resolve(pageOf([ROW_FOLDER_A]));
    await new Promise((r) => setTimeout(r, 20));
    const rootCollapseBtn = screen.getByRole("button", { name: /collapse d:\\projects/i });
    expect(rootCollapseBtn.querySelector(".animate-spin")).not.toBeNull();

    // Resolving current req2 clears the spinner.
    req2.resolve(pageOf([ROW_FOLDER_A]));
    await waitFor(() => {
      expect(rootCollapseBtn.querySelector(".animate-spin")).toBeNull();
    });
  });
});
