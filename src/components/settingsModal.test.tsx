import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetAppStore, useAppStore } from "../store/appStore";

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
    excludePatterns: ["*.tmp"],
    extensionGroups: {},
    explorerMenuEnabled: false,
    snapshotIncludeAllFiles: false,
    settingsPath: "D:\\portable\\settings.json",
    portableMode: true,
  }),
  saveSettings: vi.fn().mockImplementation(async (settings) => ({
    ...settings,
    settingsPath: "D:\\portable\\settings.json",
    portableMode: true,
  })),
  setExplorerContextMenu: vi.fn().mockResolvedValue(true),
  startScan: vi.fn().mockResolvedValue("scan-cli-1"),
  cancelScan: vi.fn(),
  rescanBranch: vi.fn(),
  closeScan: vi.fn(),
  setTreeFilter: vi.fn(),
  clearTreeFilter: vi.fn(),
  getTreeChildren: vi.fn().mockResolvedValue({ items: [], total: 0, offset: 0, limit: 500 }),
  getFileView: vi.fn().mockResolvedValue({ items: [], total: 0, offset: 0, limit: 500 }),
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
  exportReport: vi.fn(),
  importCsvScan: vi.fn(),
  onScanProgress: vi.fn().mockResolvedValue(() => {}),
  onScanComplete: vi.fn().mockResolvedValue(() => {}),
  onScanError: vi.fn().mockResolvedValue(() => {}),
  onOpsProgress: vi.fn().mockResolvedValue(() => {}),
}));

import * as ipc from "../lib/ipc";
import App from "../App";
import { SettingsModal } from "./SettingsModal";

describe("Task 18: SettingsModal, Portable Info, Explorer Toggle, Exclude Patterns & CLI Startup", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    resetAppStore();
    useAppStore.getState().setLocale("en");
  });

  it("renders settings modal with portable status, toggles Explorer HKCU menu, edits exclude patterns, and persists settings", async () => {
    const store = useAppStore.getState();
    store.setSettingsState?.({
      language: "en",
      theme: "dark",
      alwaysElevate: false,
      excludePatterns: ["*.tmp"],
      extensionGroups: {},
      explorerMenuEnabled: false,
      snapshotIncludeAllFiles: false,
      settingsPath: "D:\\portable\\settings.json",
      portableMode: true,
    });

    const onClose = vi.fn();
    render(<SettingsModal open onClose={onClose} />);

    expect(screen.getByRole("dialog", { name: /settings/i })).toBeInTheDocument();
    expect(screen.getByText(/D:\\portable\\settings\.json/i)).toBeInTheDocument();
    expect(screen.getByText(/cuadisk\.portable/i)).toBeInTheDocument();

    const explorerCheckbox = screen.getByLabelText(/windows explorer/i);
    fireEvent.click(explorerCheckbox);
    await waitFor(() => {
      expect(ipc.setExplorerContextMenu).toHaveBeenCalledWith(true);
      expect(ipc.saveSettings).toHaveBeenCalledWith(
        expect.objectContaining({ explorerMenuEnabled: true }),
      );
    });

    const excludeInput = screen.getByPlaceholderText(/node_modules/i);
    fireEvent.change(excludeInput, { target: { value: "target/**" } });
    fireEvent.click(screen.getByRole("button", { name: /^add$/i }));

    await waitFor(() => {
      expect(ipc.saveSettings).toHaveBeenCalledWith(
        expect.objectContaining({ excludePatterns: ["*.tmp", "target/**"] }),
      );
    });
    expect(screen.getByText("target/**")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /remove exclude target\/\*\*/i }));
    await waitFor(() => {
      expect(ipc.saveSettings).toHaveBeenCalledWith(
        expect.objectContaining({ excludePatterns: ["*.tmp"] }),
      );
    });
  });

  it("loads settings & initial CLI targets on mount, auto-starts scan with excludePatterns, and wires Ctrl+,, Ctrl+F, F5 shortcuts", async () => {
    vi.mocked(ipc.getInitialTargets).mockResolvedValueOnce(["D:\\Projects"]);
    vi.mocked(ipc.rescanBranch).mockResolvedValueOnce({
      scanId: "scan-cli-1",
      rootPath: "D:\\Projects",
      targets: ["D:\\Projects"],
      mode: "win32",
      rootId: 0,
      totalFiles: 5,
      totalFolders: 1,
      totalLogicalBytes: 1024,
      totalAllocatedBytes: 4096,
      elapsedMs: 12,
      hasFilter: false,
    });
    render(<App />);

    await waitFor(() => {
      expect(ipc.loadSettings).toHaveBeenCalled();
      expect(ipc.getInitialTargets).toHaveBeenCalled();
      expect(ipc.startScan).toHaveBeenCalledWith(["D:\\Projects"], true, ["*.tmp"]);
    });

    // Mark the scan complete so Ctrl+F filter input and F5 rescan are enabled.
    useAppStore.getState().completeScan({
      scanId: "scan-cli-1",
      rootPath: "D:\\Projects",
      targets: ["D:\\Projects"],
      mode: "win32",
      rootId: 0,
      totalFiles: 5,
      totalFolders: 1,
      totalLogicalBytes: 1024,
      totalAllocatedBytes: 4096,
      elapsedMs: 12,
      hasFilter: false,
    });

    const filterInput = await screen.findByLabelText(/live tree filter/i);
    await waitFor(() => expect(filterInput).not.toBeDisabled());
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    expect(document.activeElement).toBe(filterInput);

    fireEvent.keyDown(window, { key: "F5" });
    await waitFor(() => {
      expect(ipc.rescanBranch).toHaveBeenCalledWith("scan-cli-1", 0);
    });

    fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    expect(await screen.findByRole("dialog", { name: /settings/i })).toBeInTheDocument();
  });
});
