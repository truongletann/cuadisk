import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgeBucketDto,
  ChartSliceDto,
  DeleteNodesResult,
  ExtensionBucketDto,
  NodeRowDto,
  PageResult,
  ScanSummaryDto,
  TreemapRectDto,
} from "../types/api";
import { resetAppStore, useAppStore } from "../store/appStore";

vi.mock("@tanstack/react-virtual", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@tanstack/react-virtual")>();
  return actual;
});

vi.mock("../lib/ipc", () => ({
  isTauriRuntime: () => true,
  getTreeChildren: vi.fn(),
  getFileView: vi.fn(),
  getExtensionsSummary: vi.fn(),
  getAgeDistribution: vi.fn(),
  computeCharts: vi.fn(),
  computeTreemap: vi.fn(),
  searchNodes: vi.fn(),
  deleteNodes: vi.fn(),
  openExplorer: vi.fn(),
  openTerminal: vi.fn(),
  showProperties: vi.fn(),
  rescanBranch: vi.fn(),
}));

import * as ipc from "../lib/ipc";
import { RightWorkspace } from "./RightWorkspace";
import { AgeTab } from "./tabs/AgeTab";
import { ChartsTab, hitTestTreemap } from "./tabs/ChartsTab";
import { ExtensionsTab } from "./tabs/ExtensionsTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-10",
  rootPath: "D:\\Projects",
  targets: ["D:\\Projects"],
  mode: "win32",
  rootId: 0,
  totalFiles: 25,
  totalFolders: 5,
  totalLogicalBytes: 4_000_000_000,
  totalAllocatedBytes: 4_100_000_000,
  elapsedMs: 120,
  hasFilter: false,
};

const TREEMAP_RECTS: TreemapRectDto[] = [
  {
    nodeId: 10,
    name: "videos",
    path: "D:\\Projects\\videos",
    isDir: true,
    extensionGroup: "other",
    bytes: 2_500_000_000,
    x: 0,
    y: 0,
    w: 400,
    h: 300,
    depth: 1,
  },
  {
    nodeId: 11,
    name: "clip.mp4",
    path: "D:\\Projects\\videos\\clip.mp4",
    isDir: false,
    extensionGroup: "video",
    bytes: 1_800_000_000,
    x: 10,
    y: 10,
    w: 220,
    h: 180,
    depth: 2,
  },
  {
    nodeId: 12,
    name: "notes.md",
    path: "D:\\Projects\\notes.md",
    isDir: false,
    extensionGroup: "document",
    bytes: 500_000_000,
    x: 410,
    y: 0,
    w: 180,
    h: 300,
    depth: 1,
  },
];

const CHART_SLICES: ChartSliceDto[] = [
  { nodeId: 10, label: "videos", bytes: 2_500_000_000, fileCount: 8, isDir: true, percent: 62.5 },
  { nodeId: 12, label: "notes.md", bytes: 500_000_000, fileCount: 1, isDir: false, percent: 12.5 },
  { nodeId: null, label: "Other", bytes: 1_000_000_000, fileCount: 16, isDir: false, percent: 25.0 },
];

const EXT_BUCKETS: ExtensionBucketDto[] = [
  {
    extension: "mp4",
    extensionGroup: "video",
    logicalSize: 2_400_000_000,
    allocatedSize: 2_450_000_000,
    bytes: 2_400_000_000,
    fileCount: 6,
    percent: 60,
  },
  {
    extension: "zip",
    extensionGroup: "archive",
    logicalSize: 1_200_000_000,
    allocatedSize: 1_200_000_000,
    bytes: 1_200_000_000,
    fileCount: 3,
    percent: 30,
  },
  {
    extension: "ts",
    extensionGroup: "code",
    logicalSize: 400_000_000,
    allocatedSize: 450_000_000,
    bytes: 400_000_000,
    fileCount: 16,
    percent: 10,
  },
];

const AGE_BUCKETS_MODIFIED: AgeBucketDto[] = [
  { label: "<7d", minDays: 0, maxDays: 7, bytes: 1_000_000_000, fileCount: 4, percent: 25 },
  { label: "7-30d", minDays: 7, maxDays: 30, bytes: 1_500_000_000, fileCount: 8, percent: 37.5 },
  { label: "1-3m", minDays: 30, maxDays: 90, bytes: 500_000_000, fileCount: 3, percent: 12.5 },
  { label: "3-6m", minDays: 90, maxDays: 180, bytes: 0, fileCount: 0, percent: 0 },
  { label: "6-12m", minDays: 180, maxDays: 365, bytes: 0, fileCount: 0, percent: 0 },
  { label: "1-2y", minDays: 365, maxDays: 730, bytes: 500_000_000, fileCount: 5, percent: 12.5 },
  { label: "2-5y", minDays: 730, maxDays: 1825, bytes: 500_000_000, fileCount: 5, percent: 12.5 },
  { label: ">5y", minDays: 1825, maxDays: null, bytes: 0, fileCount: 0, percent: 0 },
];

const AGE_BUCKETS_CREATED: AgeBucketDto[] = AGE_BUCKETS_MODIFIED.map((b, idx) =>
  idx === 0
    ? { ...b, bytes: 2_000_000_000, fileCount: 10, percent: 50 }
    : idx === 1
      ? { ...b, bytes: 500_000_000, fileCount: 2, percent: 12.5 }
      : b,
);

const ROW_MP4: NodeRowDto = {
  nodeId: 11,
  parentId: 10,
  name: "clip.mp4",
  path: "D:\\Projects\\videos\\clip.mp4",
  extension: "mp4",
  isDir: false,
  hasChildren: false,
  logicalSize: 1_800_000_000,
  allocatedSize: 1_800_000_000,
  percentOfParent: 45,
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

describe("Task 10 analytics tabs (Charts, Extensions, Age)", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    seedReadyTab();
    vi.mocked(ipc.computeTreemap).mockResolvedValue(TREEMAP_RECTS);
    vi.mocked(ipc.computeCharts).mockResolvedValue(CHART_SLICES);
    vi.mocked(ipc.getExtensionsSummary).mockResolvedValue(EXT_BUCKETS);
    vi.mocked(ipc.getAgeDistribution).mockImplementation(async ({ dateField }) =>
      dateField === "created" ? AGE_BUCKETS_CREATED : AGE_BUCKETS_MODIFIED,
    );
    vi.mocked(ipc.getFileView).mockResolvedValue(pageOf([ROW_MP4]));
    vi.mocked(ipc.searchNodes).mockResolvedValue(pageOf([ROW_MP4]));
    vi.mocked(ipc.getTreeChildren).mockResolvedValue(pageOf([]));
    const deleteRes: DeleteNodesResult = {
      report: { succeeded: 1, freedBytes: 1_800_000_000, bytesProcessed: 1_800_000_000, errors: [] },
      tombstonedNodeIds: [11],
      summary: { ...SUMMARY, totalFiles: 24, totalLogicalBytes: 2_200_000_000 },
    };
    vi.mocked(ipc.deleteNodes).mockResolvedValue(deleteRes);
  });

  it("hitTestTreemap returns deepest rectangle under cursor and null outside", () => {
    const simpleHit = hitTestTreemap(
      [{ nodeId: 7, x: 10, y: 10, w: 100, h: 50, label: "a.mp4", size: 100, group: "video" }],
      25,
      25,
    );
    expect(simpleHit?.nodeId).toBe(7);

    const nestedHit = hitTestTreemap(TREEMAP_RECTS, 50, 50);
    expect(nestedHit?.nodeId).toBe(11);

    const parentHit = hitTestTreemap(TREEMAP_RECTS, 300, 250);
    expect(parentHit?.nodeId).toBe(10);

    const miss = hitTestTreemap(TREEMAP_RECTS, 900, 900);
    expect(miss).toBeNull();
  });

  it("ChartsTab switches between Treemap, Pie, and Bar modes and drills down on folder slices", async () => {
    render(<ChartsTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    await waitFor(() => {
      expect(ipc.computeTreemap).toHaveBeenCalledWith(
        expect.objectContaining({ scanId: SUMMARY.scanId, scopeNodeId: 0 }),
      );
    });

    const canvas = screen.getByTestId("treemap-canvas");
    vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 800,
      bottom: 480,
      width: 800,
      height: 480,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    // Click leaf file rect -> selects node 11
    fireEvent.click(canvas, { clientX: 50, clientY: 50 });
    expect(useAppStore.getState().tabs[0].selectedNodeIds).toEqual([11]);

    // Double-click directory rect -> drills down into node 10
    fireEvent.doubleClick(canvas, { clientX: 300, clientY: 250 });
    expect(useAppStore.getState().tabs[0].activeScopeId).toBe(10);

    // Switch to Pie mode -> calls computeCharts and renders SVG pie slices
    fireEvent.click(screen.getByRole("button", { name: "Pie" }));
    await waitFor(() => {
      expect(ipc.computeCharts).toHaveBeenCalled();
    });
    expect(screen.getByTestId("charts-pie-svg")).toBeInTheDocument();

    // Clicking a file slice in legend selects it; clicking a folder slice drills down
    fireEvent.click(await screen.findByTestId("chart-legend-12"));
    expect(useAppStore.getState().tabs[0].selectedNodeIds).toEqual([12]);

    // Switch to Bar mode -> renders SVG bar chart
    fireEvent.click(screen.getByRole("button", { name: "Bar" }));
    expect(screen.getByTestId("charts-bar-svg")).toBeInTheDocument();

    // Switch to Sunburst mode -> renders concentric SVG and lets user stage a slice to Collector
    fireEvent.click(screen.getByRole("button", { name: "Sunburst" }));
    expect(screen.getByTestId("charts-sunburst-svg")).toBeInTheDocument();

    fireEvent.click(await screen.findByTestId("chart-stage-10"));
    expect(useAppStore.getState().stagedItems).toHaveLength(1);
    expect(useAppStore.getState().stagedItems[0].nodeId).toBe(10);

    const videosLabel = await screen.findByTestId("chart-legend-10");
    fireEvent.click(videosLabel);
    expect(useAppStore.getState().tabs[0].activeScopeId).toBe(10);
  });

  it("ExtensionsTab renders group summary, sortable breakdown, and drills down via getFileView with delete support", async () => {
    render(<ExtensionsTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    await waitFor(() => {
      expect(ipc.getExtensionsSummary).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        sizeMode: "logical",
      });
    });

    expect(screen.getByTestId("ext-group-summary")).toBeInTheDocument();
    const mp4Cell = await screen.findByText(".mp4");
    expect(screen.getByText(".zip")).toBeInTheDocument();

    // Click .mp4 to drill down into matching files
    fireEvent.click(mp4Cell);

    await waitFor(() => {
      expect(ipc.getFileView).toHaveBeenCalledWith(
        expect.objectContaining({
          scanId: SUMMARY.scanId,
          scopeNodeId: 0,
          query: "*.mp4",
        }),
      );
    });

    const drillFile = await screen.findByText("clip.mp4");
    fireEvent.contextMenu(drillFile);
    const menu = await screen.findByRole("menu");
    expect(within(menu).getByText("Move to Recycle Bin")).toBeInTheDocument();

    fireEvent.click(within(menu).getByText("Move to Recycle Bin"));
    await waitFor(() => {
      expect(ipc.deleteNodes).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        nodeIds: [11],
        mode: "recycleBin",
      });
    });
  });

  it("AgeTab switches dateField (modified -> created) and drills down into bucket via searchNodes", async () => {
    render(<AgeTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    await waitFor(() => {
      expect(ipc.getAgeDistribution).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        dateField: "modified",
        sizeMode: "logical",
      });
    });

    expect((await screen.findAllByText("<7d")).length).toBe(2);
    expect(screen.getAllByText(">5y").length).toBe(2);

    // Switch dateField to Created
    fireEvent.click(screen.getByRole("button", { name: "Created" }));

    await waitFor(() => {
      expect(ipc.getAgeDistribution).toHaveBeenCalledWith({
        scanId: SUMMARY.scanId,
        scopeNodeId: 0,
        dateField: "created",
        sizeMode: "logical",
      });
    });

    // Click 7-30d bucket to drill down via searchNodes
    fireEvent.click(screen.getByTestId("age-bucket-row-7-30d"));

    await waitFor(() => {
      expect(ipc.searchNodes).toHaveBeenCalledWith(
        expect.objectContaining({
          scanId: SUMMARY.scanId,
          scopeNodeId: 0,
          preset: "custom",
          searchSpec: expect.objectContaining({
            dateField: "created",
            filesOnly: true,
            minDateSecs: expect.any(Number),
            maxDateSecs: expect.any(Number),
          }),
        }),
      );
    });

    expect(await screen.findByText("clip.mp4")).toBeInTheDocument();
  });

  it("RightWorkspace mounts Charts, Extensions, and Age tabs instead of placeholders", async () => {
    render(<RightWorkspace tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} scopeNodeId={0} rootId={0} />);

    fireEvent.click(screen.getByRole("tab", { name: "Charts" }));
    expect(await screen.findByTestId("treemap-canvas")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "Extensions" }));
    expect(await screen.findByTestId("ext-group-summary")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "Age of Files" }));
    expect(await screen.findByRole("button", { name: "Last Modified" })).toBeInTheDocument();
  });
});
