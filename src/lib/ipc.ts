import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgeBucketDto,
  AppSettings,
  AppSettingsResponse,
  AutoBaselineResult,
  BloatItemDto,
  BulkOpResult,
  ChartSliceDto,
  ConflictPolicy,
  DateField,
  DedupHardlinkResult,
  DeleteMode,
  DeleteNodesResult,
  DevArtifactDto,
  DiskAccessStatus,
  DriveInfo,
  DuplicateGroupDto,
  DuplicateProgressEvent,
  ExportFormat,
  ExtensionBucketDto,
  FilterSpec,
  HardlinkGroupRequest,
  NodeRowDto,
  OpenSnapshotTabResult,
  OpsProgressEvent,
  OwnerBucketDto,
  OwnerProgressEvent,
  PageResult,
  PlatformCapabilities,
  ScanErrorEvent,
  ScanProgressEvent,
  ScanSummaryDto,
  SearchPreset,
  SizeMode,
  SmartSelectRule,
  SnapshotCompareResult,
  SnapshotMeta,
  SortColumn,
  SortDir,
  SshConfigHost,
  SshTargetConfig,
  StructureMode,
  TreemapRectDto,
} from "../types/api";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getPlatformCapabilities(): Promise<PlatformCapabilities> {
  return invoke<PlatformCapabilities>("get_platform_capabilities");
}

export function checkDiskAccess(): Promise<DiskAccessStatus> {
  return invoke<DiskAccessStatus>("check_disk_access");
}

export function openDiskAccessSettings(): Promise<void> {
  return invoke<void>("open_disk_access_settings");
}

export function isElevated(): Promise<boolean> {
  return invoke<boolean>("is_elevated");
}

export function getInitialTargets(): Promise<string[]> {
  return invoke<string[]>("get_initial_targets");
}

export function loadSettings(): Promise<AppSettingsResponse> {
  return invoke<AppSettingsResponse>("load_settings_cmd");
}

export function saveSettings(settings: AppSettings): Promise<AppSettingsResponse> {
  return invoke<AppSettingsResponse>("save_settings_cmd", { settings });
}

export function setExplorerContextMenu(enabled: boolean): Promise<boolean> {
  return invoke<boolean>("set_explorer_context_menu", { enabled });
}

export function relaunchAsAdmin(): Promise<void> {
  return invoke<void>("relaunch_as_admin");
}

export function pickFolder(): Promise<string | null> {
  return invoke<string | null>("pick_folder");
}

export function pickSaveFile(
  defaultName = "cuadisk-archive.zip",
  filterName = "ZIP Archive",
  filterExt = "zip",
): Promise<string | null> {
  return invoke<string | null>("pick_save_file", {
    defaultName,
    filterName,
    filterExt,
  });
}

export function pickOpenFile(
  filterName = "cuadisk Snapshot",
  filterExt = "cdsnap",
): Promise<string | null> {
  return invoke<string | null>("pick_open_file", {
    filterName,
    filterExt,
  });
}

export function getDrives(): Promise<DriveInfo[]> {
  return invoke<DriveInfo[]>("get_drives");
}

export function listSshHosts(): Promise<SshConfigHost[]> {
  return invoke<SshConfigHost[]>("list_ssh_hosts");
}

export function startSshScan(config: SshTargetConfig): Promise<string> {
  return invoke<string>("start_ssh_scan", { config });
}

export function setSshReadOnly(scanId: string, readOnly: boolean): Promise<boolean> {
  return invoke<boolean>("set_ssh_read_only", { scanId, readOnly });
}

export function openSshTerminal(scanId: string, remotePath: string): Promise<void> {
  return invoke<void>("open_ssh_terminal_cmd", { scanId, remotePath });
}

export function startScan(
  targets: string[],
  preferMft = true,
  excludeRules: string[] = [],
): Promise<string> {
  return invoke<string>("start_scan", { targets, preferMft, excludeRules });
}

export function cancelScan(scanId: string): Promise<boolean> {
  return invoke<boolean>("cancel_scan", { scanId });
}

export function rescanBranch(
  scanId: string,
  nodeId: number,
): Promise<ScanSummaryDto> {
  return invoke<ScanSummaryDto>("rescan_branch", { scanId, nodeId });
}

export function closeScan(scanId: string): Promise<boolean> {
  return invoke<boolean>("close_scan", { scanId });
}

export function setTreeFilter(
  scanId: string,
  filterSpec: FilterSpec,
): Promise<ScanSummaryDto> {
  return invoke<ScanSummaryDto>("set_tree_filter", { scanId, filterSpec });
}

export function clearTreeFilter(scanId: string): Promise<ScanSummaryDto> {
  return invoke<ScanSummaryDto>("clear_tree_filter", { scanId });
}

export function getTreeChildren(params: {
  scanId: string;
  parentId: number;
  sortBy?: SortColumn;
  sortDir?: SortDir;
  sizeMode?: SizeMode;
  offset?: number;
  limit?: number;
}): Promise<PageResult<NodeRowDto>> {
  return invoke<PageResult<NodeRowDto>>("get_tree_children", params);
}

export function getFileView(params: {
  scanId: string;
  scopeNodeId: number;
  query?: string | null;
  sortBy?: SortColumn;
  sortDir?: SortDir;
  sizeMode?: SizeMode;
  offset?: number;
  limit?: number;
}): Promise<PageResult<NodeRowDto>> {
  return invoke<PageResult<NodeRowDto>>("get_file_view", params);
}

export function getExtensionsSummary(params: {
  scanId: string;
  scopeNodeId: number;
  sizeMode?: SizeMode;
}): Promise<ExtensionBucketDto[]> {
  return invoke<ExtensionBucketDto[]>("get_extensions_summary", params);
}

export function getAgeDistribution(params: {
  scanId: string;
  scopeNodeId: number;
  dateField?: DateField;
  sizeMode?: SizeMode;
}): Promise<AgeBucketDto[]> {
  return invoke<AgeBucketDto[]>("get_age_distribution", params);
}

export function computeCharts(params: {
  scanId: string;
  scopeNodeId: number;
  sizeMode?: SizeMode;
  topN?: number;
}): Promise<ChartSliceDto[]> {
  return invoke<ChartSliceDto[]>("compute_charts", params);
}

export function computeTreemap(params: {
  scanId: string;
  scopeNodeId: number;
  width: number;
  height: number;
  sizeMode?: SizeMode;
  maxRects?: number;
}): Promise<TreemapRectDto[]> {
  return invoke<TreemapRectDto[]>("compute_treemap", params);
}

export function searchNodes(params: {
  scanId: string;
  scopeNodeId: number;
  preset?: SearchPreset;
  searchSpec?: FilterSpec;
  sortBy?: SortColumn;
  sortDir?: SortDir;
  sizeMode?: SizeMode;
  offset?: number;
  limit?: number;
}): Promise<PageResult<NodeRowDto>> {
  return invoke<PageResult<NodeRowDto>>("search_nodes", params);
}

export function getDevSweeperItems(params: {
  scanId: string;
  scopeNodeId: number;
  staleDays?: number;
  includeGlobalCaches?: boolean;
}): Promise<DevArtifactDto[]> {
  return invoke<DevArtifactDto[]>("get_dev_sweeper_items", params);
}

export function getSystemBloat(scanId?: string | null): Promise<BloatItemDto[]> {
  return invoke<BloatItemDto[]>("get_system_bloat", {
    scanId: scanId ?? null,
  });
}

export function getWindowsBloat(scanId?: string | null): Promise<BloatItemDto[]> {
  return invoke<BloatItemDto[]>("get_windows_bloat", {
    scanId: scanId ?? null,
  });
}

export function launchSystemTool(tool: string): Promise<void> {
  return invoke<void>("launch_system_tool", { tool });
}

export function launchWindowsTool(tool: string): Promise<void> {
  return invoke<void>("launch_windows_tool", { tool });
}

export function startDuplicateScan(params: {
  scanId: string;
  scopeNodeId: number;
  minSize: number;
}): Promise<DuplicateGroupDto[]> {
  return invoke<DuplicateGroupDto[]>("start_duplicate_scan", params);
}

export function cancelDuplicateScan(scanId: string): Promise<boolean> {
  return invoke<boolean>("cancel_duplicate_scan", { scanId });
}

export function smartSelectDuplicates(params: {
  scanId: string;
  groups: DuplicateGroupDto[];
  rule: SmartSelectRule;
}): Promise<number[]> {
  return invoke<number[]>("smart_select_duplicates", params);
}

export function dedupHardlink(params: {
  scanId: string;
  groups: HardlinkGroupRequest[];
}): Promise<DedupHardlinkResult> {
  return invoke<DedupHardlinkResult>("dedup_hardlink", params);
}

export function startOwnerScan(params: {
  scanId: string;
  scopeNodeId: number;
  sizeMode?: SizeMode;
}): Promise<OwnerBucketDto[]> {
  return invoke<OwnerBucketDto[]>("start_owner_scan", params);
}

export function cancelOwnerScan(scanId: string): Promise<boolean> {
  return invoke<boolean>("cancel_owner_scan", { scanId });
}

export function getNodesByIds(params: {
  scanId: string;
  scopeNodeId: number;
  nodeIds: number[];
  sortBy?: SortColumn;
  sortDir?: SortDir;
  sizeMode?: SizeMode;
  offset?: number;
  limit?: number;
}): Promise<PageResult<NodeRowDto>> {
  return invoke<PageResult<NodeRowDto>>("get_nodes_by_ids", params);
}

export function deleteNodes(params: {
  scanId: string;
  nodeIds: number[];
  extraPaths?: string[];
  mode: DeleteMode;
  opId?: string;
}): Promise<DeleteNodesResult> {
  return invoke<DeleteNodesResult>("delete_nodes", params);
}

export function moveNodes(params: {
  scanId: string;
  nodeIds: number[];
  destDir: string;
  structure: StructureMode;
  conflict: ConflictPolicy;
  opId?: string;
}): Promise<BulkOpResult> {
  return invoke<BulkOpResult>("move_nodes", params);
}

export function copyNodes(params: {
  scanId: string;
  nodeIds: number[];
  destDir: string;
  structure: StructureMode;
  conflict: ConflictPolicy;
  opId?: string;
}): Promise<BulkOpResult> {
  return invoke<BulkOpResult>("copy_nodes", params);
}

export function zipNodes(params: {
  scanId: string;
  nodeIds: number[];
  destZip: string;
  structure: StructureMode;
  deleteOriginalsAfterVerify: boolean;
  opId?: string;
}): Promise<BulkOpResult> {
  return invoke<BulkOpResult>("zip_nodes", params);
}

export function cancelOp(opId: string): Promise<boolean> {
  return invoke<boolean>("cancel_op", { opId });
}

export function openExplorer(path: string): Promise<void> {
  return invoke<void>("open_explorer", { path });
}

export function openTerminal(path: string): Promise<void> {
  return invoke<void>("open_terminal", { path });
}

export function showProperties(path: string): Promise<void> {
  return invoke<void>("show_properties", { path });
}

export function saveSnapshot(
  scanId: string,
  destPath: string,
  includeAllFiles: boolean,
): Promise<SnapshotMeta> {
  return invoke<SnapshotMeta>("save_snapshot_cmd", {
    scanId,
    destPath,
    includeAllFiles,
  });
}

export function openSnapshotTab(path: string): Promise<OpenSnapshotTabResult> {
  return invoke<OpenSnapshotTabResult>("open_snapshot_tab", { path });
}

export function compareSnapshot(
  baselinePath: string,
  currentScanId: string,
): Promise<SnapshotCompareResult> {
  return invoke<SnapshotCompareResult>("compare_snapshot_cmd", {
    baselinePath,
    currentScanId,
  });
}

export function syncAutoBaseline(scanId: string): Promise<AutoBaselineResult> {
  return invoke<AutoBaselineResult>("sync_auto_baseline_cmd", { scanId });
}

export function exportReport(params: {
  scanId: string;
  scopeNodeId: number;
  format: ExportFormat;
  destPath?: string | null;
}): Promise<string> {
  return invoke<string>("export_report", {
    scanId: params.scanId,
    scopeNodeId: params.scopeNodeId,
    format: params.format,
    destPath: params.destPath ?? null,
  });
}

export function importCsvScan(path: string): Promise<ScanSummaryDto> {
  return invoke<ScanSummaryDto>("import_csv_scan", { path });
}

export function onScanProgress(
  handler: (event: ScanProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<ScanProgressEvent>("scan:progress", (e) => handler(e.payload));
}

export function onScanComplete(
  handler: (summary: ScanSummaryDto) => void,
): Promise<UnlistenFn> {
  return listen<ScanSummaryDto>("scan:complete", (e) => handler(e.payload));
}

export function onScanError(
  handler: (event: ScanErrorEvent) => void,
): Promise<UnlistenFn> {
  return listen<ScanErrorEvent>("scan:error", (e) => handler(e.payload));
}

export function onOpsProgress(
  handler: (event: OpsProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<OpsProgressEvent>("ops:progress", (e) => handler(e.payload));
}

export function onDupProgress(
  handler: (event: DuplicateProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<DuplicateProgressEvent>("dup:progress", (e) => handler(e.payload));
}

export function onOwnerProgress(
  handler: (event: OwnerProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<OwnerProgressEvent>("owner:progress", (e) => handler(e.payload));
}
