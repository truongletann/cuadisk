import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BloatItemDto, PageResult, NodeRowDto, ScanSummaryDto } from "../types/api";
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
  getWindowsBloat: vi.fn(),
  launchWindowsTool: vi.fn(),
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
import { WindowsBloatTab } from "./tabs/WindowsBloatTab";

const SUMMARY: ScanSummaryDto = {
  scanId: "scan-16",
  rootPath: "C:\\",
  targets: ["C:\\"],
  mode: "win32",
  rootId: 0,
  totalFiles: 100,
  totalFolders: 20,
  totalLogicalBytes: 50_000_000_000,
  totalAllocatedBytes: 51_000_000_000,
  elapsedMs: 120,
  hasFilter: false,
};

const BLOAT_ITEMS: BloatItemDto[] = [
  {
    id: "hiberfil",
    title: "Hibernation File (hiberfil.sys)",
    path: "C:\\hiberfil.sys",
    bytes: 8_000_000_000,
    explanationKey: "bloat.explain.hiberfil",
    safeAction: { kind: "copyCommand", value: "powercfg /h off" },
  },
  {
    id: "recycle_bin",
    title: "Recycle Bin ($Recycle.Bin)",
    path: "C:\\$Recycle.Bin",
    bytes: 2_500_000_000,
    explanationKey: "bloat.explain.recycleBin",
    safeAction: { kind: "launchTool", value: "cleanmgr.exe" },
  },
  {
    id: "user_temp",
    title: "User Temp (%TEMP%)",
    path: "C:\\Users\\Travis\\AppData\\Local\\Temp",
    bytes: 500_000_000,
    explanationKey: "bloat.explain.userTemp",
    safeAction: { kind: "openPath", value: "C:\\Users\\Travis\\AppData\\Local\\Temp" },
  },
];

function pageOf(items: NodeRowDto[]): PageResult<NodeRowDto> {
  return { items, total: items.length, offset: 0, limit: 500 };
}

function seedReadyTab() {
  resetAppStore();
  const store = useAppStore.getState();
  store.setLocale("en");
  store.openScanTab({ scanId: SUMMARY.scanId, targets: SUMMARY.targets });
  store.completeScan(SUMMARY);
}

describe("Task 16: WindowsBloatTab (Read-Only Windows Bloat Inspector)", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    seedReadyTab();
    vi.mocked(ipc.getWindowsBloat).mockResolvedValue(BLOAT_ITEMS);
    vi.mocked(ipc.launchWindowsTool).mockResolvedValue();
    vi.mocked(ipc.openExplorer).mockResolvedValue();
    vi.mocked(ipc.getTreeChildren).mockResolvedValue(pageOf([]));

    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: vi.fn().mockResolvedValue(undefined),
      },
      configurable: true,
    });
  });

  it("renders diagnostic cards, total bloat summary, copies commands, launches allowlisted tools, and opens temp folders", async () => {
    render(<WindowsBloatTab tabId={SUMMARY.scanId} scanId={SUMMARY.scanId} />);

    await waitFor(() => {
      expect(ipc.getWindowsBloat).toHaveBeenCalledWith(SUMMARY.scanId);
    });

    expect(await screen.findByText("Hibernation File (hiberfil.sys)")).toBeInTheDocument();
    expect(screen.getByText("Recycle Bin ($Recycle.Bin)")).toBeInTheDocument();
    expect(screen.getByText("User Temp (%TEMP%)")).toBeInTheDocument();
    expect(screen.getByTestId("bloat-total-summary")).toHaveTextContent("3");

    // Copy command action
    const copyBtn = screen.getByTestId("bloat-action-hiberfil");
    fireEvent.click(copyBtn);
    await waitFor(() => {
      expect(navigator.clipboard.writeText).toHaveBeenCalledWith("powercfg /h off");
    });
    expect(await screen.findByText(/copied/i)).toBeInTheDocument();

    // Launch allowlisted Windows tool action
    const launchBtn = screen.getByTestId("bloat-action-recycle_bin");
    fireEvent.click(launchBtn);
    await waitFor(() => {
      expect(ipc.launchWindowsTool).toHaveBeenCalledWith("cleanmgr.exe");
    });

    // Open folder action
    const openBtn = screen.getByTestId("bloat-action-user_temp");
    fireEvent.click(openBtn);
    await waitFor(() => {
      expect(ipc.openExplorer).toHaveBeenCalledWith("C:\\Users\\Travis\\AppData\\Local\\Temp");
    });
  });

  it("RightWorkspace mounts WindowsBloatTab when Windows Bloat tab is selected", async () => {
    render(
      <RightWorkspace
        tabId={SUMMARY.scanId}
        scanId={SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    fireEvent.click(screen.getByRole("tab", { name: "Windows Bloat" }));
    expect(await screen.findByText("Hibernation File (hiberfil.sys)")).toBeInTheDocument();
  });
});
