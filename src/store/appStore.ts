import { useSyncExternalStore } from "react";
import { buildTabLabel } from "../lib/format";
import { isRootPath, normalizePathKey } from "../lib/path";
import type {
  AppSettings,
  AppSettingsResponse,
  DensityMode,
  DiskAccessStatus,
  DriveInfo,
  FilterSpec,
  Locale,
  OpenSnapshotTabResult,
  OpsProgressEvent,
  PlatformCapabilities,
  ScanErrorEvent,
  ScanMode,
  ScanProgressEvent,
  ScanSummaryDto,
  SizeMode,
  SnapshotCompareResult,
  SnapshotMeta,
  ThemeMode,
  UnitMode,
  ViewTab,
} from "../types/api";

export const DEFAULT_WINDOWS_PLATFORM: PlatformCapabilities = {
  os: "windows",
  pathSeparator: "\\",
  titlebarStyle: "customWindows",
  elevationModel: "uacAdmin",
  dedupStrategy: "ntfsHardlink",
  supportsMft: true,
  supportsExplorerMenu: true,
  supportsPortableMode: true,
  supportsSystemBloat: true,
  fileManagerName: "Explorer",
  trashName: "Recycle Bin",
  shortcutModifier: "Ctrl",
};

export const MACOS_PLATFORM_PRESET: PlatformCapabilities = {
  os: "macos",
  pathSeparator: "/",
  titlebarStyle: "macosOverlay",
  elevationModel: "fullDiskAccess",
  dedupStrategy: "apfsClone",
  supportsMft: false,
  supportsExplorerMenu: false,
  supportsPortableMode: false,
  supportsSystemBloat: true,
  fileManagerName: "Finder",
  trashName: "Trash",
  shortcutModifier: "⌘",
};

export type ScanTabStatus = "scanning" | "ready" | "error" | "cancelled";

export interface ScanTabState {
  id: string;
  scanId: string;
  label: string;
  targets: string[];
  rootPath: string;
  mode: ScanMode | null;
  status: ScanTabStatus;
  errorMessage: string | null;
  progress: ScanProgressEvent | null;
  summary: ScanSummaryDto | null;
  activeScopeId: number;
  scopeHistory: number[];
  scopeHistoryIdx: number;
  scopeParents: Record<number, number>;
  scopePaths: Record<number, string>;
  activeFilter: FilterSpec | null;
  selectedNodeIds: number[];
  selectedBytes: number;
  elapsedMs: number;
  dataVersion: number;
  isSnapshot: boolean;
  isSsh: boolean;
  sshReadOnly: boolean;
  snapshotMeta: SnapshotMeta | null;
  compareResult: SnapshotCompareResult | null;
  baselineStatus: "savedFirst" | "compared" | null;
}

export interface StagedCleanupItem {
  scanId: string;
  nodeId: number | null;
  name: string;
  path: string;
  bytes: number;
  isDir: boolean;
  flags?: number;
  extension?: string;
  isSsh?: boolean;
}

export interface AppStoreState {
  tabs: ScanTabState[];
  activeTabId: string | null;
  activeView: ViewTab;
  drives: DriveInfo[];
  selectedTargets: string[];
  sizeMode: SizeMode;
  unit: UnitMode;
  theme: ThemeMode;
  density: DensityMode;
  locale: Locale;
  rightPaneOpen: boolean;
  treemapDockOpen: boolean;
  hoveredNodeId: number | null;
  platform: PlatformCapabilities;
  diskAccess: DiskAccessStatus | null;
  isElevated: boolean;
  filterBarText: string;
  activeOp: OpsProgressEvent | null;
  toastError: string | null;
  settings: AppSettings;
  settingsPath: string;
  portableMode: boolean;
  settingsLoaded: boolean;
  stagedItems: StagedCleanupItem[];
  stagedExpanded: boolean;

  setDrives: (drives: DriveInfo[]) => void;
  setPlatform: (platform: PlatformCapabilities) => void;
  setDiskAccess: (diskAccess: DiskAccessStatus | null) => void;
  setIsElevated: (elevated: boolean) => void;
  setSelectedTargets: (targets: string[]) => void;
  toggleTarget: (target: string) => void;
  setSizeMode: (mode: SizeMode) => void;
  setUnit: (unit: UnitMode) => void;
  setTheme: (theme: ThemeMode) => void;
  toggleTheme: () => void;
  setDensity: (density: DensityMode) => void;
  setRightPaneOpen: (open: boolean) => void;
  toggleRightPane: () => void;
  setTreemapDockOpen: (open: boolean) => void;
  toggleTreemapDock: () => void;
  setHoveredNodeId: (nodeId: number | null) => void;
  setLocale: (locale: Locale) => void;
  toggleLocale: () => void;
  setActiveView: (view: ViewTab) => void;
  setFilterBarText: (text: string) => void;
  setToastError: (message: string | null) => void;
  setSettings: (settings: AppSettings) => void;
  setSettingsState: (response: AppSettingsResponse) => void;

  openScanTab: (payload: {
    scanId: string;
    targets: string[];
    isSsh?: boolean;
    sshReadOnly?: boolean;
  }) => string;
  setTabSshReadOnly: (tabId: string, readOnly: boolean) => void;
  markTabScanning: (scanId: string) => void;
  updateScanProgress: (event: ScanProgressEvent) => void;
  completeScan: (summary: ScanSummaryDto) => void;
  failScan: (event: ScanErrorEvent) => void;
  setActiveTab: (tabId: string) => void;
  closeTab: (tabId: string) => string | null;
  setScope: (
    tabId: string,
    nodeId: number,
    meta?: { parentId: number; path: string },
  ) => void;
  navigateBack: (tabId: string) => void;
  navigateForward: (tabId: string) => void;
  registerNodeMeta: (
    tabId: string,
    entries: Array<{ nodeId: number; parentId: number; path: string }>,
  ) => void;
  setSelection: (tabId: string, nodeIds: number[], totalBytes: number) => void;
  setTabSummary: (tabId: string, summary: ScanSummaryDto) => void;
  setTabFilter: (tabId: string, filter: FilterSpec | null) => void;
  openSnapshotResult: (result: OpenSnapshotTabResult) => string;
  openCsvScanResult: (summary: ScanSummaryDto) => string;
  setCompareResult: (tabId: string, compareResult: SnapshotCompareResult | null) => void;
  setTabBaselineStatus: (tabId: string, status: "savedFirst" | "compared" | null) => void;
  clearCompareResult: (tabId: string) => void;
  bumpDataVersion: (tabId: string) => void;
  setActiveOp: (op: OpsProgressEvent | null) => void;
  stageItems: (items: StagedCleanupItem[]) => number;
  unstageItem: (path: string) => void;
  clearStagedItems: (scanId?: string) => void;
  setStagedExpanded: (expanded: boolean) => void;
}

type Listener = () => void;

interface PendingScanEvents {
  progress?: ScanProgressEvent;
  complete?: ScanSummaryDto;
  error?: ScanErrorEvent;
}

const listeners = new Set<Listener>();
const pendingScanEvents = new Map<string, PendingScanEvents>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

function updateState(updater: (prev: AppStoreState) => Partial<AppStoreState>): void {
  const patch = updater(state);
  state = { ...state, ...patch };
  emit();
}

function createInitialData() {
  return {
    tabs: [] as ScanTabState[],
    activeTabId: null as string | null,
    activeView: "details" as ViewTab,
    drives: [] as DriveInfo[],
    selectedTargets: [] as string[],
    sizeMode: "logical" as SizeMode,
    unit: "auto" as UnitMode,
    theme: "dark" as ThemeMode,
    density: "compact" as DensityMode,
    locale: "en" as Locale,
    rightPaneOpen: true,
    treemapDockOpen: false,
    hoveredNodeId: null as number | null,
    platform: DEFAULT_WINDOWS_PLATFORM,
    diskAccess: null as DiskAccessStatus | null,
    isElevated: false,
    filterBarText: "",
    activeOp: null as OpsProgressEvent | null,
    toastError: null as string | null,
    settings: {
      language: "en" as Locale,
      theme: "dark" as ThemeMode,
      alwaysElevate: false,
      excludePatterns: [] as string[],
      extensionGroups: {} as Record<string, string>,
      explorerMenuEnabled: false,
      snapshotIncludeAllFiles: false,
    } as AppSettings,
    settingsPath: "",
    portableMode: false,
    settingsLoaded: false,
    stagedItems: [] as StagedCleanupItem[],
    stagedExpanded: false,
  };
}

function createActions(): Omit<
  AppStoreState,
  keyof ReturnType<typeof createInitialData>
> {
  return {
    setDrives: (drives) =>
      updateState((prev) => ({
        drives,
        selectedTargets:
          prev.selectedTargets.length === 0 && drives.length > 0
            ? [drives[0].root]
            : prev.selectedTargets,
      })),

    setPlatform: (platform) => updateState(() => ({ platform })),

    setDiskAccess: (diskAccess) => updateState(() => ({ diskAccess })),

    setIsElevated: (isElevated) => updateState(() => ({ isElevated })),

    setSelectedTargets: (targets) =>
      updateState(() => ({
        selectedTargets: Array.from(new Set(targets.filter((t) => t.trim().length > 0))),
      })),

    toggleTarget: (target) =>
      updateState((prev) => {
        const targetKey = normalizePathKey(target);
        const exists = prev.selectedTargets.some(
          (item) => normalizePathKey(item) === targetKey,
        );
        return {
          selectedTargets: exists
            ? prev.selectedTargets.filter(
                (item) => normalizePathKey(item) !== targetKey,
              )
            : [...prev.selectedTargets, target],
        };
      }),

    setSizeMode: (sizeMode) => updateState(() => ({ sizeMode })),
    setUnit: (unit) => updateState(() => ({ unit })),
    setTheme: (theme) =>
      updateState((prev) => ({
        theme,
        settings: { ...prev.settings, theme },
      })),
    toggleTheme: () =>
      updateState((prev) => {
        const theme = prev.theme === "dark" ? "light" : "dark";
        return { theme, settings: { ...prev.settings, theme } };
      }),
    setDensity: (density) => updateState(() => ({ density })),
    setRightPaneOpen: (rightPaneOpen) => updateState(() => ({ rightPaneOpen })),
    toggleRightPane: () => updateState((prev) => ({ rightPaneOpen: !prev.rightPaneOpen })),
    setTreemapDockOpen: (treemapDockOpen) => updateState(() => ({ treemapDockOpen })),
    toggleTreemapDock: () => updateState((prev) => ({ treemapDockOpen: !prev.treemapDockOpen })),
    setHoveredNodeId: (hoveredNodeId) =>
      updateState((prev) => (prev.hoveredNodeId === hoveredNodeId ? {} : { hoveredNodeId })),
    setLocale: () =>
      updateState((prev) => ({
        locale: "en",
        settings: { ...prev.settings, language: "en" },
      })),
    toggleLocale: () =>
      updateState((prev) => ({
        locale: "en",
        settings: { ...prev.settings, language: "en" },
      })),
    setActiveView: (activeView) => updateState(() => ({ activeView })),
    setFilterBarText: (filterBarText) => updateState(() => ({ filterBarText })),
    setToastError: (toastError) => updateState(() => ({ toastError })),
    setSettings: (settings) =>
      updateState(() => ({
        settings: { ...settings, language: "en" },
        theme: settings.theme === "light" ? "light" : "dark",
        locale: "en",
      })),
    setSettingsState: (response) =>
      updateState(() => {
        const language: Locale = "en";
        const theme: ThemeMode = response.theme === "light" ? "light" : "dark";
        return {
          locale: language,
          theme,
          settings: {
            language,
            theme,
            alwaysElevate: Boolean(response.alwaysElevate),
            excludePatterns: response.excludePatterns ?? [],
            extensionGroups: response.extensionGroups ?? {},
            explorerMenuEnabled: Boolean(response.explorerMenuEnabled),
            snapshotIncludeAllFiles: Boolean(response.snapshotIncludeAllFiles),
          },
          settingsPath: response.settingsPath ?? "",
          portableMode: Boolean(response.portableMode),
          settingsLoaded: true,
        };
      }),

    openScanTab: ({ scanId, targets, isSsh = false, sshReadOnly = true }) => {
      const cleaned = targets.map((t) => t.trim()).filter(Boolean);
      const pending = pendingScanEvents.get(scanId);
      pendingScanEvents.delete(scanId);

      let tab: ScanTabState = {
        id: scanId,
        scanId,
        label: buildTabLabel(cleaned),
        targets: cleaned,
        rootPath: cleaned.length > 1 ? "[Combined]" : (cleaned[0] ?? ""),
        mode: isSsh ? "ssh" : cleaned.length > 1 ? "combined" : null,
        status: "scanning",
        errorMessage: null,
        progress: null,
        summary: null,
        activeScopeId: 0,
        scopeHistory: [0],
        scopeHistoryIdx: 0,
        scopeParents: {},
        scopePaths: {},
        activeFilter: null,
        selectedNodeIds: [],
        selectedBytes: 0,
        elapsedMs: 0,
        dataVersion: 0,
        isSnapshot: false,
        isSsh,
        sshReadOnly,
        snapshotMeta: null,
        compareResult: null,
        baselineStatus: null,
      };

      if (pending?.progress) {
        tab = {
          ...tab,
          mode: pending.progress.mode,
          elapsedMs: pending.progress.elapsedMs,
          progress: pending.progress,
        };
      }
      if (pending?.complete) {
        tab = {
          ...tab,
          label: buildTabLabel(pending.complete.targets, pending.complete.rootPath),
          targets: pending.complete.targets,
          rootPath: pending.complete.rootPath,
          mode: pending.complete.mode,
          status: "ready",
          errorMessage: null,
          summary: pending.complete,
          elapsedMs: pending.complete.elapsedMs,
        };
      } else if (pending?.error) {
        tab = {
          ...tab,
          status: pending.error.cancelled ? "cancelled" : "error",
          errorMessage: pending.error.message,
        };
      }

      updateState((prev) => ({
        tabs: [...prev.tabs, tab],
        activeTabId: scanId,
        toastError: null,
      }));
      return scanId;
    },

    markTabScanning: (scanId) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.scanId === scanId
            ? { ...tab, status: "scanning", errorMessage: null }
            : tab,
        ),
      })),

    updateScanProgress: (event) => {
      const hasTab = state.tabs.some((tab) => tab.scanId === event.scanId);
      if (!hasTab) {
        const pending = pendingScanEvents.get(event.scanId) ?? {};
        if (!pending.complete && !pending.error) {
          pendingScanEvents.set(event.scanId, { ...pending, progress: event });
        }
        return;
      }
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.scanId === event.scanId
            ? {
                ...tab,
                status: "scanning",
                mode: event.mode,
                elapsedMs: event.elapsedMs,
                progress: event,
              }
            : tab,
        ),
      }));
    },

    completeScan: (summary) => {
      const hasTab = state.tabs.some((tab) => tab.scanId === summary.scanId);
      if (!hasTab) {
        const pending = pendingScanEvents.get(summary.scanId) ?? {};
        pendingScanEvents.set(summary.scanId, {
          ...pending,
          complete: summary,
          error: undefined,
        });
        return;
      }
      pendingScanEvents.delete(summary.scanId);
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.scanId === summary.scanId
            ? {
                ...tab,
                label: buildTabLabel(summary.targets, summary.rootPath),
                targets: summary.targets,
                rootPath: summary.rootPath,
                mode: summary.mode,
                status: "ready",
                errorMessage: null,
                summary,
                elapsedMs: summary.elapsedMs,
                dataVersion: tab.dataVersion + 1,
              }
            : tab,
        ),
      }));
    },

    failScan: (event) => {
      const hasTab = state.tabs.some((tab) => tab.scanId === event.scanId);
      if (!hasTab) {
        const pending = pendingScanEvents.get(event.scanId) ?? {};
        pendingScanEvents.set(event.scanId, { ...pending, error: event });
        return;
      }
      pendingScanEvents.delete(event.scanId);
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) => {
          if (tab.scanId !== event.scanId) {
            return tab;
          }
          if (event.cancelled && tab.summary !== null) {
            return { ...tab, status: "ready", errorMessage: null };
          }
          return {
            ...tab,
            status: event.cancelled ? "cancelled" : "error",
            errorMessage: event.message,
          };
        }),
      }));
    },

    setActiveTab: (activeTabId) => updateState(() => ({ activeTabId })),

    closeTab: (tabId) => {
      let closedScanId: string | null = null;
      updateState((prev) => {
        const idx = prev.tabs.findIndex((tab) => tab.id === tabId);
        if (idx < 0) {
          return {};
        }
        closedScanId = prev.tabs[idx].scanId;
        pendingScanEvents.delete(closedScanId);
        const nextTabs = prev.tabs.filter((tab) => tab.id !== tabId);
        const nextStaged = prev.stagedItems.filter((item) => item.scanId !== closedScanId);
        let nextActive = prev.activeTabId;
        if (prev.activeTabId === tabId) {
          nextActive = nextTabs[Math.min(idx, nextTabs.length - 1)]?.id ?? null;
        }
        return {
          tabs: nextTabs,
          activeTabId: nextActive,
          stagedItems: nextStaged,
          stagedExpanded: nextStaged.length === 0 ? false : prev.stagedExpanded,
        };
      });
      return closedScanId;
    },

    setScope: (tabId, nodeId, meta) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) => {
          if (tab.id !== tabId) {
            return tab;
          }
          const nextParents =
            meta && tab.scopeParents[nodeId] !== meta.parentId
              ? { ...tab.scopeParents, [nodeId]: meta.parentId }
              : tab.scopeParents;
          const nextPaths =
            meta && tab.scopePaths[nodeId] !== meta.path
              ? { ...tab.scopePaths, [nodeId]: meta.path }
              : tab.scopePaths;
          let nextHistory = tab.scopeHistory;
          let nextHistoryIdx = tab.scopeHistoryIdx;
          if (tab.activeScopeId !== nodeId) {
            nextHistory = [...tab.scopeHistory.slice(0, tab.scopeHistoryIdx + 1), nodeId];
            nextHistoryIdx = nextHistory.length - 1;
          }
          return {
            ...tab,
            activeScopeId: nodeId,
            scopeHistory: nextHistory,
            scopeHistoryIdx: nextHistoryIdx,
            scopeParents: nextParents,
            scopePaths: nextPaths,
            selectedNodeIds: [],
            selectedBytes: 0,
          };
        }),
      })),

    navigateBack: (tabId) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) => {
          if (tab.id !== tabId || tab.scopeHistoryIdx <= 0) return tab;
          const nextIdx = tab.scopeHistoryIdx - 1;
          return {
            ...tab,
            scopeHistoryIdx: nextIdx,
            activeScopeId: tab.scopeHistory[nextIdx],
          };
        }),
      })),

    navigateForward: (tabId) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) => {
          if (tab.id !== tabId || tab.scopeHistoryIdx >= tab.scopeHistory.length - 1) return tab;
          const nextIdx = tab.scopeHistoryIdx + 1;
          return {
            ...tab,
            scopeHistoryIdx: nextIdx,
            activeScopeId: tab.scopeHistory[nextIdx],
          };
        }),
      })),

    registerNodeMeta: (tabId, entries) => {
      if (entries.length === 0) return;
      const targetTab = state.tabs.find((tab) => tab.id === tabId);
      if (!targetTab) return;
      let parentsChanged = false;
      let pathsChanged = false;
      let nextParents = targetTab.scopeParents;
      let nextPaths = targetTab.scopePaths;
      for (const entry of entries) {
        if (nextParents[entry.nodeId] !== entry.parentId) {
          if (!parentsChanged) {
            nextParents = { ...nextParents };
            parentsChanged = true;
          }
          nextParents[entry.nodeId] = entry.parentId;
        }
        if (entry.path && nextPaths[entry.nodeId] !== entry.path) {
          if (!pathsChanged) {
            nextPaths = { ...nextPaths };
            pathsChanged = true;
          }
          nextPaths[entry.nodeId] = entry.path;
        }
      }
      if (!parentsChanged && !pathsChanged) return;
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId
            ? { ...tab, scopeParents: nextParents, scopePaths: nextPaths }
            : tab,
        ),
      }));
    },

    setSelection: (tabId, nodeIds, totalBytes) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId
            ? { ...tab, selectedNodeIds: nodeIds, selectedBytes: totalBytes }
            : tab,
        ),
      })),

    setTabSummary: (tabId, summary) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId
            ? {
                ...tab,
                mode: summary.mode,
                summary,
                elapsedMs: summary.elapsedMs,
                dataVersion: tab.dataVersion + 1,
              }
            : tab,
        ),
      })),

    setTabFilter: (tabId, activeFilter) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId ? { ...tab, activeFilter } : tab,
        ),
      })),

    openSnapshotResult: (result) => {
      const { meta, summary } = result;
      const tab: ScanTabState = {
        id: summary.scanId,
        scanId: summary.scanId,
        label: buildTabLabel(summary.targets, summary.rootPath),
        targets: summary.targets,
        rootPath: summary.rootPath,
        mode: summary.mode,
        status: "ready",
        errorMessage: null,
        progress: null,
        summary: { ...summary, isSnapshot: true },
        activeScopeId: summary.rootId,
        scopeHistory: [summary.rootId],
        scopeHistoryIdx: 0,
        scopeParents: {},
        scopePaths: {},
        activeFilter: null,
        selectedNodeIds: [],
        selectedBytes: 0,
        elapsedMs: summary.elapsedMs,
        dataVersion: 0,
        isSnapshot: true,
        isSsh: false,
        sshReadOnly: true,
        snapshotMeta: meta,
        compareResult: null,
        baselineStatus: null,
      };
      updateState((prev) => ({
        tabs: [...prev.tabs, tab],
        activeTabId: tab.id,
        toastError: null,
      }));
      return tab.id;
    },

    openCsvScanResult: (summary) => {
      const tab: ScanTabState = {
        id: summary.scanId,
        scanId: summary.scanId,
        label: buildTabLabel(summary.targets, summary.rootPath),
        targets: summary.targets,
        rootPath: summary.rootPath,
        mode: summary.mode,
        status: "ready",
        errorMessage: null,
        progress: null,
        summary: { ...summary, isSnapshot: true },
        activeScopeId: summary.rootId,
        scopeHistory: [summary.rootId],
        scopeHistoryIdx: 0,
        scopeParents: {},
        scopePaths: {},
        activeFilter: null,
        selectedNodeIds: [],
        selectedBytes: 0,
        elapsedMs: summary.elapsedMs,
        dataVersion: 0,
        isSnapshot: true,
        isSsh: false,
        sshReadOnly: true,
        snapshotMeta: null,
        compareResult: null,
        baselineStatus: null,
      };
      updateState((prev) => ({
        tabs: [...prev.tabs, tab],
        activeTabId: tab.id,
        toastError: null,
      }));
      return tab.id;
    },

    setCompareResult: (tabId, compareResult) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId ? { ...tab, compareResult } : tab,
        ),
      })),

    setTabBaselineStatus: (tabId, baselineStatus) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId ? { ...tab, baselineStatus } : tab,
        ),
      })),

    setTabSshReadOnly: (tabId, sshReadOnly) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId ? { ...tab, sshReadOnly } : tab,
        ),
      })),

    clearCompareResult: (tabId) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId ? { ...tab, compareResult: null } : tab,
        ),
      })),

    bumpDataVersion: (tabId) =>
      updateState((prev) => ({
        tabs: prev.tabs.map((tab) =>
          tab.id === tabId ? { ...tab, dataVersion: tab.dataVersion + 1 } : tab,
        ),
      })),

    setActiveOp: (activeOp) => updateState(() => ({ activeOp })),

    stageItems: (items) => {
      let added = 0;

      updateState((prev) => {
        const existingKeys = new Set(prev.stagedItems.map((it) => normalizePathKey(it.path)));
        const next = [...prev.stagedItems];
        for (const item of items) {
          if (!item.path || isRootPath(item.path)) {
            continue;
          }
          const key = normalizePathKey(item.path);
          if (existingKeys.has(key)) {
            continue;
          }
          existingKeys.add(key);
          const ownerTab = prev.tabs.find((tb) => tb.scanId === item.scanId);
          const resolvedIsSsh =
            item.isSsh ?? (ownerTab ? ownerTab.mode === "ssh" || ownerTab.isSsh : undefined);
          next.push(
            resolvedIsSsh === undefined ? item : { ...item, isSsh: resolvedIsSsh },
          );
          added += 1;
        }
        if (added === 0) {
          return {};
        }
        return {
          stagedItems: next,
          stagedExpanded: true,
        };
      });
      return added;
    },

    unstageItem: (path) => {
      const target = normalizePathKey(path);
      updateState((prev) => {
        const next = prev.stagedItems.filter((it) => normalizePathKey(it.path) !== target);
        return {
          stagedItems: next,
          stagedExpanded: next.length === 0 ? false : prev.stagedExpanded,
        };
      });
    },

    clearStagedItems: (scanId) =>
      updateState((prev) => {
        const next = scanId
          ? prev.stagedItems.filter((it) => it.scanId !== scanId)
          : [];
        return {
          stagedItems: next,
          stagedExpanded: next.length === 0 ? false : prev.stagedExpanded,
        };
      }),

    setStagedExpanded: (stagedExpanded) => updateState(() => ({ stagedExpanded })),
  };
}

let state: AppStoreState = {
  ...createInitialData(),
  ...createActions(),
};

function subscribe(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function getState(): AppStoreState {
  return state;
}

export function resetAppStore(): void {
  pendingScanEvents.clear();
  state = {
    ...createInitialData(),
    ...createActions(),
  };
  emit();
}

export function getActiveTab(s: AppStoreState): ScanTabState | null {
  if (!s.activeTabId) {
    return null;
  }
  return s.tabs.find((tab) => tab.id === s.activeTabId) ?? null;
}

export function useAppStore<T>(selector: (s: AppStoreState) => T): T {
  return useSyncExternalStore(subscribe, () => selector(state), () => selector(state));
}

useAppStore.getState = getState;
useAppStore.subscribe = subscribe;
