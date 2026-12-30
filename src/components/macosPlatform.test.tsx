import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../lib/i18n";
import {
  MACOS_PLATFORM_PRESET,
  resetAppStore,
  useAppStore,
} from "../store/appStore";
import type { BloatItemDto, NodeRowDto, ScanSummaryDto } from "../types/api";

vi.mock("../lib/ipc", () => ({
  isTauriRuntime: () => true,
  getPlatformCapabilities: vi.fn(),
  checkDiskAccess: vi.fn(),
  openDiskAccessSettings: vi.fn(),
  isElevated: vi.fn().mockResolvedValue(false),
  relaunchAsAdmin: vi.fn(),
  getInitialTargets: vi.fn().mockResolvedValue([]),
  loadSettings: vi.fn().mockResolvedValue({
    language: "en",
    theme: "dark",
    alwaysElevate: false,
    excludePatterns: [],
    extensionGroups: {},
    explorerMenuEnabled: false,
    snapshotIncludeAllFiles: false,
    settingsPath: "/Users/alice/Library/Application Support/cuadisk/settings.json",
    portableMode: false,
  }),
  saveSettings: vi.fn().mockImplementation(async (settings) => ({
    ...settings,
    settingsPath: "/Users/alice/Library/Application Support/cuadisk/settings.json",
    portableMode: false,
  })),
  setExplorerContextMenu: vi.fn(),
  pickFolder: vi.fn(),
  pickSaveFile: vi.fn(),
  pickOpenFile: vi.fn(),
  getDrives: vi.fn().mockResolvedValue([]),
  listSshHosts: vi.fn().mockResolvedValue([]),
  startScan: vi.fn(),
  startSshScan: vi.fn(),
  cancelScan: vi.fn(),
  rescanBranch: vi.fn(),
  closeScan: vi.fn(),
  setTreeFilter: vi.fn(),
  clearTreeFilter: vi.fn(),
  getTreeChildren: vi.fn().mockResolvedValue({ items: [], total: 0, offset: 0, limit: 500 }),
  getFileView: vi.fn().mockResolvedValue({ items: [], total: 0, offset: 0, limit: 500 }),
  getExtensionsSummary: vi.fn().mockResolvedValue([]),
  getAgeDistribution: vi.fn().mockResolvedValue([]),
  computeCharts: vi.fn().mockResolvedValue([]),
  computeTreemap: vi.fn().mockResolvedValue([]),
  searchNodes: vi.fn().mockResolvedValue({ items: [], total: 0, offset: 0, limit: 500 }),
  getDevSweeperItems: vi.fn().mockResolvedValue([]),
  getSystemBloat: vi.fn(),
  getWindowsBloat: vi.fn(),
  launchSystemTool: vi.fn(),
  launchWindowsTool: vi.fn(),
  startDuplicateScan: vi.fn().mockResolvedValue([]),
  cancelDuplicateScan: vi.fn().mockResolvedValue(true),
  smartSelectDuplicates: vi.fn().mockResolvedValue([]),
  dedupHardlink: vi.fn(),
  startOwnerScan: vi.fn().mockResolvedValue([]),
  cancelOwnerScan: vi.fn().mockResolvedValue(true),
  getNodesByIds: vi.fn().mockResolvedValue({ items: [], total: 0, offset: 0, limit: 500 }),
  deleteNodes: vi.fn(),
  openExplorer: vi.fn().mockResolvedValue(undefined),
  openTerminal: vi.fn().mockResolvedValue(undefined),
  openSshTerminal: vi.fn().mockResolvedValue(undefined),
  showProperties: vi.fn().mockResolvedValue(undefined),
  saveSnapshot: vi.fn(),
  openSnapshotTab: vi.fn(),
  compareSnapshot: vi.fn(),
  syncAutoBaseline: vi.fn().mockResolvedValue({
    status: "skipped",
    compareResult: null,
    baselineSavedAtSecs: 0,
  }),
  exportReport: vi.fn(),
  importCsvScan: vi.fn(),
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
  onDupProgress: vi.fn().mockResolvedValue(() => {}),
  onOwnerProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import App from "../App";
import { AboutModal } from "./AboutModal";
import { ContextMenu } from "./ContextMenu";
import { SettingsModal } from "./SettingsModal";
import { SshConnectModal } from "./SshConnectModal";
import { StagingCollector } from "./StagingCollector";
import { Toolbar } from "./Toolbar";
import { DuplicatesTab } from "./tabs/DuplicatesTab";
import { WindowsBloatTab } from "./tabs/WindowsBloatTab";

const MACOS_SUMMARY: ScanSummaryDto = {
  scanId: "scan-macos-1",
  rootPath: "/",
  targets: ["/"],
  mode: "apfs",
  rootId: 0,
  totalFiles: 1200,
  totalFolders: 140,
  totalLogicalBytes: 42_000_000_000,
  totalAllocatedBytes: 40_000_000_000,
  elapsedMs: 185,
  hasFilter: false,
  accessDeniedCount: 14,
};

const SAMPLE_NODE: NodeRowDto = {
  nodeId: 42,
  parentId: 0,
  name: "DerivedData",
  path: "/Users/alice/Library/Developer/Xcode/DerivedData",
  extension: "",
  isDir: true,
  hasChildren: true,
  logicalSize: 5_000_000_000,
  allocatedSize: 5_000_000_000,
  percentOfParent: 50,
  fileCount: 300,
  folderCount: 24,
  mtimeSecs: 1_735_000_000,
  ctimeSecs: 1_735_000_000,
  atimeSecs: 1_735_000_000,
  attributes: "",
  flags: 1,
  compressionPercent: 0,
};

describe("Task 8: macOS Native Platform UI/UX", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetAppStore();
    const store = useAppStore.getState();
    store.setPlatform(MACOS_PLATFORM_PRESET);
    store.setDiskAccess({
      granted: false,
      model: "fullDiskAccess",
      canOpenSettings: true,
      detail: "Needs Full Disk Access",
    });
    vi.mocked(ipc.getPlatformCapabilities).mockResolvedValue(MACOS_PLATFORM_PRESET);
    vi.mocked(ipc.checkDiskAccess).mockResolvedValue({
      granted: false,
      model: "fullDiskAccess",
      canOpenSettings: true,
    });
    vi.mocked(ipc.openDiskAccessSettings).mockResolvedValue(undefined);
    vi.mocked(ipc.getSystemBloat).mockResolvedValue([]);
    vi.mocked(ipc.launchSystemTool).mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
    resetAppStore();
  });

  it("toolbar_uses_macos_overlay_and_hides_windows_caption_buttons", async () => {
    const { rerender } = render(
      <Toolbar
        onScan={vi.fn()}
        onStop={vi.fn()}
        onRescan={vi.fn()}
        onPickFolder={vi.fn()}
        onRelaunchAdmin={vi.fn()}
        onSettingsClick={vi.fn()}
      />,
    );

    const header = screen.getByRole("toolbar", { name: "cuadisk toolbar" });
    expect(header).toHaveClass("macos-overlay-titlebar");

    // Windows caption buttons must NOT be rendered on macOS Overlay titlebar
    expect(screen.queryByRole("button", { name: "Minimize" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Maximize" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Close" })).toBeNull();

    // Full Disk Access CTA calls openDiskAccessSettings on click when not granted
    const fdaBtn = screen.getByRole("button", { name: /Grant Full Disk Access/i });
    expect(fdaBtn).toBeInTheDocument();
    fireEvent.click(fdaBtn);
    await waitFor(() => {
      expect(ipc.openDiskAccessSettings).toHaveBeenCalledTimes(1);
    });

    // Settings tooltip reflects ⌘ modifier
    expect(screen.getByRole("button", { name: "Settings" })).toHaveAttribute(
      "title",
      expect.stringContaining("⌘"),
    );

    // When Full Disk Access is granted, show ready badge and remove Grant CTA
    useAppStore.getState().setDiskAccess({
      granted: true,
      model: "fullDiskAccess",
      canOpenSettings: true,
    });
    rerender(
      <Toolbar
        onScan={vi.fn()}
        onStop={vi.fn()}
        onRescan={vi.fn()}
        onPickFolder={vi.fn()}
        onRelaunchAdmin={vi.fn()}
        onSettingsClick={vi.fn()}
      />,
    );

    expect(screen.queryByRole("button", { name: /Grant Full Disk Access/i })).toBeNull();
    expect(screen.getByLabelText("Full Disk Access")).toBeInTheDocument();
  });

  it("settings_modal_hides_windows_only_controls_on_macos", () => {
    useAppStore.getState().setSettingsState({
      language: "en",
      theme: "dark",
      alwaysElevate: false,
      excludePatterns: ["**/DerivedData/**"],
      extensionGroups: {},
      explorerMenuEnabled: false,
      snapshotIncludeAllFiles: false,
      settingsPath: "/Users/alice/Library/Application Support/cuadisk/settings.json",
      portableMode: false,
    });

    render(<SettingsModal open onClose={vi.fn()} />);

    // Windows-only options hidden
    expect(screen.queryByText(/Always launch as Administrator/i)).toBeNull();
    expect(screen.queryByText(/Windows Explorer/i)).toBeNull();
    expect(screen.queryByText(/Portable Mode/i)).toBeNull();
    expect(screen.queryByText(/%APPDATA%/i)).toBeNull();

    // Cross-platform options rendered
    expect(screen.getByText("Theme")).toBeInTheDocument();
    expect(screen.getByText("Row density")).toBeInTheDocument();
    expect(screen.getByText(/Include all files in snapshots by default/i)).toBeInTheDocument();
    expect(screen.getByText(/Exclude Patterns/i)).toBeInTheDocument();
    expect(screen.getByText("**/DerivedData/**")).toBeInTheDocument();
    expect(screen.getByText(/⌘/)).toBeInTheDocument();
  });

  it("bloat_tab_renders_macos_title_and_size_label_for_timemachine_snapshots", async () => {
    const store = useAppStore.getState();
    store.openScanTab({ scanId: MACOS_SUMMARY.scanId, targets: ["/"] });
    store.completeScan(MACOS_SUMMARY);

    const macosBloatItems: BloatItemDto[] = [
      {
        id: "xcode_derived_data",
        title: "Xcode DerivedData",
        path: "/Users/alice/Library/Developer/Xcode/DerivedData",
        bytes: 5_000_000_000,
        explanationKey: "bloat.explain.macosXcodeDerivedData",
        safeAction: {
          kind: "openPath",
          value: "/Users/alice/Library/Developer/Xcode/DerivedData",
        },
      },
      {
        id: "timemachine_snapshots",
        title: "APFS Local Time Machine Snapshots",
        path: "/",
        bytes: 0,
        sizeLabel: "3 snapshots · APFS purgeable",
        explanationKey: "bloat.explain.macosTimeMachineSnapshots",
        safeAction: {
          kind: "copyCommand",
          value: "tmutil thinlocalsnapshots / 10000000000 4",
        },
      },
    ];
    vi.mocked(ipc.getSystemBloat).mockResolvedValue(macosBloatItems);

    render(<WindowsBloatTab tabId={MACOS_SUMMARY.scanId} scanId={MACOS_SUMMARY.scanId} />);

    await waitFor(() => {
      expect(ipc.getSystemBloat).toHaveBeenCalledWith(MACOS_SUMMARY.scanId);
    });

    // Header shows macOS System Bloat title
    expect(await screen.findByText(/macOS System Bloat/i)).toBeInTheDocument();

    // Total counts 2 items and sums only real 5_000_000_000 bytes (4.66 GB)
    const summary = screen.getByTestId("bloat-total-summary");
    expect(summary).toHaveTextContent("2 items");
    expect(summary).toHaveTextContent("4.66 GB");

    // Time Machine snapshot card displays custom sizeLabel instead of "0 B"
    const tmSize = screen.getByTestId("bloat-size-timemachine_snapshots");
    expect(tmSize).toHaveTextContent("3 snapshots · APFS purgeable");
    expect(tmSize).not.toHaveTextContent("0 B");

    // Open path button uses Finder terminology on macOS
    expect(screen.getByTestId("bloat-action-xcode_derived_data")).toHaveTextContent(
      /Reveal in Finder/i,
    );

    // All 9 macOS bloat explanation keys have real EN and VI copy
    const nineKeys = [
      "bloat.explain.macosXcodeDerivedData",
      "bloat.explain.macosXcodeSimulators",
      "bloat.explain.macosXcodeDeviceSupport",
      "bloat.explain.macosTimeMachineSnapshots",
      "bloat.explain.macosDockerRaw",
      "bloat.explain.macosHomebrewCache",
      "bloat.explain.macosUserCaches",
      "bloat.explain.macosUserTrash",
      "bloat.explain.macosVmSwap",
    ];
    for (const key of nineKeys) {
      expect(t("en", key)).not.toBe(key);
      expect(t("vi", key)).not.toBe(key);
      expect(t("vi", key)).not.toBe(t("en", key));
    }
  });

  it("context_menu_and_duplicates_use_macos_terminology", () => {
    const store = useAppStore.getState();
    store.openScanTab({ scanId: MACOS_SUMMARY.scanId, targets: ["/"] });
    store.completeScan(MACOS_SUMMARY);

    const { unmount } = render(
      <ContextMenu
        menu={{ x: 100, y: 100, primary: SAMPLE_NODE, targets: [SAMPLE_NODE] }}
        rootId={0}
        onClose={vi.fn()}
        onOpenExplorer={vi.fn()}
        onOpenTerminal={vi.fn()}
        onCopyPath={vi.fn()}
        onShowProperties={vi.fn()}
        onRescanFolder={vi.fn()}
        onRecycleBin={vi.fn()}
        onDeletePermanent={vi.fn()}
      />,
    );

    const menu = screen.getByRole("menu");
    expect(within(menu).getByText("Reveal in Finder")).toBeInTheDocument();
    expect(within(menu).getByText("Move to Trash")).toBeInTheDocument();
    expect(within(menu).getByText("Get Info")).toBeInTheDocument();
    expect(within(menu).queryByText("Open in Explorer")).toBeNull();
    expect(within(menu).queryByText("Move to Recycle Bin")).toBeNull();

    // Vietnamese macOS strings exist cleanly
    expect(t("vi", "ctx.revealFinder")).toBe("Mở trong Finder");
    expect(t("vi", "ctx.moveToTrash")).toBe("Chuyển vào Thùng rác");
    expect(t("vi", "ctx.getInfo")).toBe("Thông tin (Get Info)");

    unmount();

    render(
      <DuplicatesTab
        tabId={MACOS_SUMMARY.scanId}
        scanId={MACOS_SUMMARY.scanId}
        scopeNodeId={0}
        rootId={0}
      />,
    );

    expect(
      screen.getByRole("button", { name: /APFS Clone \(Copy-on-Write\)/i }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Trash$/i })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Hardlink Deduplicate/i })).toBeNull();
  });

  it("staging_collector_reveals_macos_posix_paths_in_finder_and_hides_for_ssh", async () => {
    const store = useAppStore.getState();
    store.openScanTab({ scanId: "scan-mac-local", targets: ["/Users/alice"] });
    store.stageItems([
      {
        scanId: "scan-mac-local",
        nodeId: 10,
        name: "DerivedData",
        path: "/Users/alice/Library/Developer/Xcode/DerivedData",
        bytes: 2_097_152,
        isDir: true,
      },
    ]);
    store.setStagedExpanded(true);

    const { rerender } = render(<StagingCollector />);
    const revealBtn = screen.getByRole("button", { name: "Reveal in Finder" });
    expect(revealBtn).toBeInTheDocument();
    fireEvent.click(revealBtn);
    await waitFor(() => {
      expect(ipc.openExplorer).toHaveBeenCalledWith(
        "/Users/alice/Library/Developer/Xcode/DerivedData",
      );
    });
    expect(screen.getByRole("button", { name: /Move to Trash \(1\)/i })).toBeInTheDocument();

    // SSH tab with POSIX path must still hide the local Reveal button
    resetAppStore();
    const s2 = useAppStore.getState();
    s2.setPlatform(MACOS_PLATFORM_PRESET);
    s2.openScanTab({
      scanId: "scan-ssh-1",
      targets: ["ssh://root@prod:/var"],
      isSsh: true,
      sshReadOnly: true,
    });
    s2.stageItems([
      {
        scanId: "scan-ssh-1",
        nodeId: 20,
        name: "log",
        path: "/var/log",
        bytes: 1_048_576,
        isDir: true,
      },
    ]);
    s2.setStagedExpanded(true);

    rerender(<StagingCollector />);
    expect(screen.queryByRole("button", { name: "Reveal in Finder" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Open location" })).toBeNull();
  });

  it("adapts ssh placeholder, about modal FDA status, and app access-denied FDA tip on macOS", async () => {
    // 1. SshConnectModal uses POSIX ~/.ssh/id_ed25519 placeholders
    const { unmount: unmountSsh } = render(
      <SshConnectModal open onClose={vi.fn()} onConnect={vi.fn()} />,
    );
    expect(screen.getByLabelText(/SSH Command/i)).toHaveAttribute(
      "placeholder",
      expect.stringContaining("~/.ssh/id_ed25519"),
    );
    fireEvent.click(screen.getByRole("button", { name: /Manual fields/i }));
    expect(screen.getByLabelText(/Identity File/i)).toHaveAttribute(
      "placeholder",
      "e.g. ~/.ssh/id_ed25519",
    );
    unmountSsh();

    // 2. AboutModal shows Full Disk Access status and ⌘ shortcuts
    const { unmount: unmountAbout } = render(<AboutModal open initialTab="about" onClose={vi.fn()} />);
    expect(screen.getByText(/Full Disk Access/i)).toBeInTheDocument();
    expect(screen.getByText("Rust · Tauri v2 · APFS getattrlistbulk")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("tab", { name: "Shortcuts" }));
    expect(screen.getByText(/⌘ \+ F/)).toBeInTheDocument();
    unmountAbout();

    // 3. App shows actionable FDA tip banner when accessDeniedCount > 0 on macOS and wires ⌘,
    const store = useAppStore.getState();
    store.openScanTab({ scanId: MACOS_SUMMARY.scanId, targets: ["/"] });
    store.completeScan(MACOS_SUMMARY);

    render(<App />);
    const banner = await screen.findByRole("status", { name: /Full Disk Access/i });
    expect(banner).toHaveTextContent("14");
    fireEvent.click(within(banner).getByRole("button", { name: /Grant Full Disk Access/i }));
    await waitFor(() => {
      expect(ipc.openDiskAccessSettings).toHaveBeenCalled();
    });

    fireEvent.keyDown(window, { key: ",", metaKey: true });
    expect(await screen.findByRole("dialog", { name: /settings/i })).toBeInTheDocument();
  });
});
