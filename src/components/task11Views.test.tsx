import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  NODE_FLAGS,
  type DeleteNodesResult,
  type DevArtifactDto,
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
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import App from "../App";
import { RightWorkspace } from "./RightWorkspace";
import { Toolbar } from "./Toolbar";
import { DevSweeperTab } from "./tabs/DevSweeperTab";
import { SearchTab } from "./tabs/SearchTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-11",
  rootPath: "D:\\Workspace",
  targets: ["D:\\Workspace"],
  mode: "win32",
  rootId: 0,
  totalFiles: 100,
  totalFolders: 20,
  totalLogicalBytes: 5_000_000_000,
  totalAllocatedBytes: 5_200_000_000,
  elapsedMs: 180,
  hasFilter: false,
};

const ARTIFACT_NODE_MODULES: DevArtifactDto = {
  nodeId: 101,
  projectName: "web-app",
  projectPath: "D:\\Workspace\\web-app",
  artifactPath: "D:\\Workspace\\web-app\\node_modules",
  kind: "node_modules",
  logicalSize: 500 * 1024 * 1024, // 500.0 MB
  allocatedSize: 510 * 1024 * 1024,
  lastSourceActivitySecs: 1_730_000_000,
  staleDays: 45,
  isGlobalCache: false,
};

const ARTIFACT_TARGET: DevArtifactDto = {
  nodeId: 102,
  projectName: "rust-cli",
  projectPath: "D:\\Workspace\\rust-cli",
  artifactPath: "D:\\Workspace\\rust-cli\\target",
  kind: "target",
  logicalSize: 200 * 1024 * 1024, // 200.0 MB
  allocatedSize: 205 * 1024 * 1024,
  lastSourceActivitySecs: 1_734_000_000,
  staleDays: 10,
  isGlobalCache: false,
};

const ARTIFACT_GLOBAL_NPM: DevArtifactDto = {
  nodeId: null,
  projectName: "npm cache",
  projectPath: "C:\\Users\\Dev\\AppData\\Local\\npm-cache",
  artifactPath: "C:\\Users\\Dev\\AppData\\Local\\npm-cache",
  kind: "npm-cache",
  logicalSize: 1024 * 1024 * 1024, // 1.00 GB
  allocatedSize: 1024 * 1024 * 1024,
  lastSourceActivitySecs: 1_734_500_000,
  staleDays: 5,
  isGlobalCache: true,
};

const SEARCH_ROW_1: NodeRowDto = {
  nodeId: 201,
  parentId: 10,
  name: "backup.mkv",
  path: "D:\\Workspace\\videos\\backup.mkv",
  extension: "mkv",
  isDir: false,
  hasChildren: false,
  logicalSize: 1_500_000_000,
  allocatedSize: 1_500_000_000,
  percentOfParent: 30,
  fileCount: 1,
  folderCount: 0,
  mtimeSecs: 1_730_000_000,
  ctimeSecs: 1_729_000_000,
  atimeSecs: 1_731_000_000,
  attributes: "A",
  flags: NODE_FLAGS.ARCHIVE,
  compressionPercent: 0,
};

const SEARCH_ROW_2: NodeRowDto = {
  nodeId: 202,
  parentId: 10,
  name: "cache.tmp",
  path: "D:\\Workspace\\cache.tmp",
  extension: "tmp",
  isDir: false,
  hasChildren: false,
  logicalSize: 25_000_000,
  allocatedSize: 25_000_000,
  percentOfParent: 0.5,
  fileCount: 1,
  folderCount: 0,
  mtimeSecs: 1_700_000_000,
  ctimeSecs: 1_700_000_000,
  atimeSecs: 1_700_000_000,
  attributes: "H",
  flags: NODE_FLAGS.HIDDEN,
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

describe("Task 11: SearchTab, DevSweeperTab, and Live Tree Filter Bar", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    seedReadyTab();
    vi.mocked(ipc.getTreeChildren).mockResolvedValue(pageOf([]));
    vi.mocked(ipc.searchNodes).mockResolvedValue(pageOf([SEARCH_ROW_1, SEARCH_ROW_2]));
    vi.mocked(ipc.getDevSweeperItems).mockResolvedValue([
      ARTIFACT_NODE_MODULES,
      ARTIFACT_TARGET,
      ARTIFACT_GLOBAL_NPM,
    ]);
    const deleteRes: DeleteNodesResult = {
      report: {
        succeeded: 2,
        freedBytes: 1_500_000_000,
        bytesProcessed: 1_500_000_000,
        errors: [],
      },
      tombstonedNodeIds: [101],
      summary: {
        ...SUMMARY,
        totalFiles: 80,
        totalLogicalBytes: 4_500_000_000,
      },
    };
    vi.mocked(ipc.deleteNodes).mockResolvedValue(deleteRes);
    vi.mocked(ipc.setTreeFilter).mockResolvedValue({
      ...SUMMARY,
      totalFiles: 10,
      totalLogicalBytes: 1_500_000_000,
      hasFilter: true,
    });
    vi.mocked(ipc.clearTreeFilter).mockResolvedValue({
      ...SUMMARY,
      hasFilter: false,
    });
    vi.mocked(ipc.openExplorer).mockResolvedValue(undefined);
    vi.mocked(ipc.openTerminal).mockResolvedValue(undefined);
    vi.mocked(ipc.showProperties).mockResolvedValue(undefined);
    vi.mocked(ipc.rescanBranch).mockResolvedValue(SUMMARY);
  });

  describe("DevSweeperTab", () => {
    it("keeps global caches unchecked by default and sums checked reclaimable bytes accurately", async () => {
      render(
        <DevSweeperTab
          tabId={SUMMARY.scanId}
          scanId={SUMMARY.scanId}
          scopeNodeId={0}
          rootId={0}
        />,
      );

      await waitFor(() => {
        expect(ipc.getDevSweeperItems).toHaveBeenCalledWith(
          expect.objectContaining({
            scanId: SUMMARY.scanId,
            scopeNodeId: 0,
            includeGlobalCaches: true,
          }),
        );
      });

      // Project artifacts appear grouped by project
      expect(await screen.findByText("web-app")).toBeInTheDocument();
      expect(screen.getByText("rust-cli")).toBeInTheDocument();

      const nmCheckbox = screen.getByRole("checkbox", {
        name: /D:\\Workspace\\web-app\\node_modules/i,
      }) as HTMLInputElement;
      const targetCheckbox = screen.getByRole("checkbox", {
        name: /D:\\Workspace\\rust-cli\\target/i,
      }) as HTMLInputElement;
      expect(nmCheckbox.checked).toBe(true);
      expect(targetCheckbox.checked).toBe(true);

      // Global caches are in a collapsible section and UNCHECKED by default
      const globalSectionBtn = screen.getByRole("button", { name: /global dev caches/i });
      if (globalSectionBtn.getAttribute("aria-expanded") === "false") {
        fireEvent.click(globalSectionBtn);
      }
      const npmCheckbox = screen.getByRole("checkbox", {
        name: /npm-cache/i,
      }) as HTMLInputElement;
      expect(npmCheckbox.checked).toBe(false);

      // Initial reclaimable total = 500 MB + 200 MB = 700.0 MB (2 selected), NOT including 1 GB global cache
      const totalEl = screen.getByTestId("sweeper-reclaimable-total");
      expect(totalEl).toHaveTextContent(/2\s+items/i);
      expect(totalEl).toHaveTextContent(/700\.0 MB/i);

      // Uncheck rust-cli target (200 MB) -> 500.0 MB (1 item)
      fireEvent.click(targetCheckbox);
      expect(totalEl).toHaveTextContent(/1\s+item/i);
      expect(totalEl).toHaveTextContent(/500\.0 MB/i);

      // Check global npm-cache (1.00 GB) -> 500 MB + 1024 MB = 1524 MB = 1.49 GB (2 items)
      fireEvent.click(npmCheckbox);
      expect(totalEl).toHaveTextContent(/2\s+items/i);
      expect(totalEl).toHaveTextContent(/1\.49 GB/i);

      // Clicking Move to Recycle Bin sends both nodeIds ([101]) and extraPaths ([npm-cache])
      fireEvent.click(screen.getByRole("button", { name: /move to recycle bin/i }));
      await waitFor(() => {
        expect(ipc.deleteNodes).toHaveBeenCalledWith({
          scanId: SUMMARY.scanId,
          nodeIds: [101],
          extraPaths: ["C:\\Users\\Dev\\AppData\\Local\\npm-cache"],
          mode: "recycleBin",
        });
      });
    });

    it("supports stale-age pills, category filters, and ConfirmDeleteModal for permanent clean", async () => {
      render(
        <DevSweeperTab
          tabId={SUMMARY.scanId}
          scanId={SUMMARY.scanId}
          scopeNodeId={0}
          rootId={0}
        />,
      );

      await screen.findByText("web-app");

      // Stale-age pill > 30d re-queries backend with staleDays: 30
      fireEvent.click(screen.getByRole("button", { name: "> 30d" }));
      await waitFor(() => {
        expect(ipc.getDevSweeperItems).toHaveBeenLastCalledWith(
          expect.objectContaining({
            staleDays: 30,
          }),
        );
      });

      // Category pill node_modules hides rust-cli target
      fireEvent.click(screen.getByRole("button", { name: "node_modules" }));
      expect(screen.getByText("web-app")).toBeInTheDocument();
      expect(screen.queryByText("rust-cli")).not.toBeInTheDocument();

      // Deselect All clears project artifact selection
      fireEvent.click(screen.getByRole("button", { name: /deselect all/i }));
      expect(screen.getByTestId("sweeper-reclaimable-total")).toHaveTextContent(/0\s+items/i);

      // Select All selects visible project artifacts again
      fireEvent.click(screen.getByRole("button", { name: /^select all$/i }));
      expect(screen.getByTestId("sweeper-reclaimable-total")).toHaveTextContent(/500\.0 MB/i);

      // Permanent Delete opens ConfirmDeleteModal and submits mode: "permanent"
      fireEvent.click(screen.getByRole("button", { name: /delete permanently/i }));
      const dialog = await screen.findByRole("dialog");
      expect(
        within(dialog).getByText("D:\\Workspace\\web-app\\node_modules"),
      ).toBeInTheDocument();
      fireEvent.click(within(dialog).getByRole("button", { name: /delete permanently/i }));

      await waitFor(() => {
        expect(ipc.deleteNodes).toHaveBeenCalledWith({
          scanId: SUMMARY.scanId,
          nodeIds: [101],
          extraPaths: [],
          mode: "permanent",
        });
      });
    });
  });

  describe("SearchTab", () => {
    it("dispatches searchNodes when switching presets and applying multi-rule filters", async () => {
      render(
        <SearchTab
          tabId={SUMMARY.scanId}
          scanId={SUMMARY.scanId}
          scopeNodeId={0}
          rootId={0}
        />,
      );

      // Initial load uses preset: "largest"
      await waitFor(() => {
        expect(ipc.searchNodes).toHaveBeenCalledWith(
          expect.objectContaining({
            scanId: SUMMARY.scanId,
            scopeNodeId: 0,
            preset: "largest",
          }),
        );
      });

      expect(await screen.findByText("backup.mkv")).toBeInTheDocument();

      // Switch preset to Oldest Files
      fireEvent.click(screen.getByRole("button", { name: /oldest files/i }));
      await waitFor(() => {
        expect(ipc.searchNodes).toHaveBeenLastCalledWith(
          expect.objectContaining({
            preset: "oldest",
          }),
        );
      });

      // Switch preset to Temporary Files
      fireEvent.click(screen.getByRole("button", { name: /temporary files/i }));
      await waitFor(() => {
        expect(ipc.searchNodes).toHaveBeenLastCalledWith(
          expect.objectContaining({
            preset: "temp",
          }),
        );
      });

      // Switch to Custom and configure multi-rule filter builder
      fireEvent.click(screen.getByRole("button", { name: /custom/i }));
      const globInput = screen.getByLabelText(/include \/ exclude globs/i);
      fireEvent.change(globInput, { target: { value: "*.mkv;*.mp4 -*.tmp" } });

      const regexInput = screen.getByLabelText(/regex/i);
      fireEvent.change(regexInput, { target: { value: "^backup" } });

      const minSizeInput = screen.getByLabelText(/^min size$/i);
      fireEvent.change(minSizeInput, { target: { value: "100" } });

      const hiddenCheckbox = screen.getByRole("checkbox", { name: /hidden/i });
      fireEvent.click(hiddenCheckbox);

      fireEvent.click(screen.getByRole("button", { name: /files only/i }));

      fireEvent.click(screen.getByRole("button", { name: /^search$/i }));

      await waitFor(() => {
        expect(ipc.searchNodes).toHaveBeenLastCalledWith(
          expect.objectContaining({
            preset: "custom",
            searchSpec: expect.objectContaining({
              includeGlobs: ["*.mkv", "*.mp4"],
              excludeGlobs: ["*.tmp"],
              regex: "^backup",
              minSize: 100 * 1024 * 1024,
              requiredFlags: NODE_FLAGS.HIDDEN,
              filesOnly: true,
              foldersOnly: false,
            }),
          }),
        );
      });

      // Hook buttons for Task 13 (Move, Copy, Zip) are rendered disabled
      expect(screen.getByRole("button", { name: /^move$/i })).toBeDisabled();
      expect(screen.getByRole("button", { name: /^copy$/i })).toBeDisabled();
      expect(screen.getByRole("button", { name: /^zip$/i })).toBeDisabled();
    });

    it("RightWorkspace mounts SearchTab and DevSweeperTab when selected", async () => {
      render(
        <RightWorkspace
          tabId={SUMMARY.scanId}
          scanId={SUMMARY.scanId}
          scopeNodeId={0}
          rootId={0}
        />,
      );

      fireEvent.click(screen.getByRole("tab", { name: "Search" }));
      expect(await screen.findByRole("button", { name: /largest files/i })).toBeInTheDocument();

      fireEvent.click(screen.getByRole("tab", { name: "Dev Sweeper" }));
      expect(await screen.findByTestId("sweeper-reclaimable-total")).toBeInTheDocument();
    });
  });

  describe("Live Tree Filter Bar", () => {
    it("Toolbar Live Tree Filter applies setTreeFilter and clears via clearTreeFilter", async () => {
      const onApplyFilter = vi.fn(async (scanId: string, spec) => {
        const summary = await ipc.setTreeFilter(scanId, spec);
        useAppStore.getState().setTabFilter(scanId, spec);
        useAppStore.getState().setTabSummary(scanId, summary);
      });
      const onClearFilter = vi.fn(async (scanId: string) => {
        const summary = await ipc.clearTreeFilter(scanId);
        useAppStore.getState().setFilterBarText("");
        useAppStore.getState().setTabFilter(scanId, null);
        useAppStore.getState().setTabSummary(scanId, summary);
      });

      render(
        <Toolbar
          onScan={vi.fn()}
          onStop={vi.fn()}
          onRescan={vi.fn()}
          onPickFolder={vi.fn()}
          onRelaunchAdmin={vi.fn()}
          onApplyFilter={onApplyFilter}
          onClearFilter={onClearFilter}
        />,
      );

      const filterInput = screen.getByLabelText(/live tree filter/i);
      expect(filterInput).not.toBeDisabled();

      fireEvent.change(filterInput, { target: { value: "*.mp4;*.mkv -*.tmp" } });
      fireEvent.keyDown(filterInput, { key: "Enter" });

      await waitFor(() => {
        expect(ipc.setTreeFilter).toHaveBeenCalledWith(
          SUMMARY.scanId,
          expect.objectContaining({
            includeGlobs: ["*.mp4", "*.mkv"],
            excludeGlobs: ["*.tmp"],
          }),
        );
      });
      expect(useAppStore.getState().tabs[0].dataVersion).toBe(2);

      // Clear button clears filter via clearTreeFilter
      const clearBtn = screen.getByRole("button", { name: /clear filter/i });
      fireEvent.click(clearBtn);

      await waitFor(() => {
        expect(ipc.clearTreeFilter).toHaveBeenCalledWith(SUMMARY.scanId);
      });
      expect(useAppStore.getState().filterBarText).toBe("");
      expect(useAppStore.getState().tabs[0].dataVersion).toBe(3);
    });

    it("App wires Toolbar Live Tree Filter end-to-end with Advanced Filter popover", async () => {
      render(<App />);

      const filterInput = screen.getByLabelText(/live tree filter/i);
      fireEvent.change(filterInput, { target: { value: "*.log" } });

      // Open Advanced Filter popover
      fireEvent.click(screen.getByRole("button", { name: /advanced filter/i }));
      const popover = await screen.findByRole("dialog", { name: /advanced filter/i });

      fireEvent.change(within(popover).getByLabelText(/^min size$/i), {
        target: { value: "50" },
      });
      fireEvent.click(within(popover).getByRole("button", { name: /files only/i }));
      fireEvent.change(within(popover).getByLabelText(/regex/i), {
        target: { value: "err.*" },
      });
      fireEvent.click(within(popover).getByRole("button", { name: /^apply$/i }));

      await waitFor(() => {
        expect(ipc.setTreeFilter).toHaveBeenCalledWith(
          SUMMARY.scanId,
          expect.objectContaining({
            includeGlobs: ["*.log"],
            regex: "err.*",
            minSize: 50 * 1024 * 1024,
            filesOnly: true,
            foldersOnly: false,
          }),
        );
      });

      // Clear from Toolbar
      const toolbar = screen.getByRole("toolbar");
      fireEvent.click(within(toolbar).getByRole("button", { name: /clear filter/i }));
      await waitFor(() => {
        expect(ipc.clearTreeFilter).toHaveBeenCalledWith(SUMMARY.scanId);
      });
    });
  });
});
