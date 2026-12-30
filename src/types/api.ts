export type ScanMode =
  | "ntfsMft"
  | "win32"
  | "apfs"
  | "posix"
  | "combined"
  | "importedCsv"
  | "ssh";
export type PlatformOs = "windows" | "macos" | "linux";
export type ElevationModel = "uacAdmin" | "fullDiskAccess" | "none";
export type DedupStrategy = "ntfsHardlink" | "apfsClone" | "posixHardlink";
export type TitlebarStyle = "customWindows" | "macosOverlay" | "native";

export interface PlatformCapabilities {
  os: PlatformOs;
  pathSeparator: string;
  titlebarStyle: TitlebarStyle;
  elevationModel: ElevationModel;
  dedupStrategy: DedupStrategy;
  supportsMft: boolean;
  supportsExplorerMenu: boolean;
  supportsPortableMode: boolean;
  supportsSystemBloat: boolean;
  fileManagerName: string;
  trashName: string;
  shortcutModifier: string;
}

export interface DiskAccessStatus {
  granted: boolean;
  model: ElevationModel;
  canOpenSettings: boolean;
  detail?: string | null;
}

export type SizeMode = "logical" | "allocated";
export type UnitMode = "auto" | "gb" | "mb" | "kb";
export type ThemeMode = "dark" | "light";
export type DensityMode = "compact" | "comfortable";
export type Locale = "vi" | "en";

export type ViewTab =
  | "details"
  | "fileView"
  | "charts"
  | "extensions"
  | "age"
  | "users"
  | "search"
  | "duplicates"
  | "devSweeper"
  | "windowsBloat";

export type SortColumn =
  | "name"
  | "path"
  | "extension"
  | "size"
  | "allocated"
  | "percent"
  | "files"
  | "folders"
  | "modified"
  | "created"
  | "accessed"
  | "attributes"
  | "compression";

export type SortDir = "asc" | "desc";
export type SearchPreset = "largest" | "oldest" | "temp" | "custom";
export type DateField = "modified" | "created" | "accessed";
export type DeleteMode = "recycleBin" | "permanent";
export type BulkOpMode = "move" | "copy" | "zip";
export type ConflictPolicy = "skip" | "autoRename" | "overwrite";
export type StructureMode = "flatten" | { preserveRelative: string };

export const NODE_FLAGS = {
  DIR: 1 << 0,
  REPARSE: 1 << 1,
  SYMLINK: 1 << 2,
  HIDDEN: 1 << 3,
  SYSTEM: 1 << 4,
  READONLY: 1 << 5,
  ARCHIVE: 1 << 6,
  COMPRESSED: 1 << 7,
  SPARSE: 1 << 8,
  CLOUD_OFFLINE: 1 << 9,
  HARDLINK_DEDUPED: 1 << 10,
  TOMBSTONED: 1 << 11,
} as const;

export interface DriveInfo {
  root: string;
  label: string;
  fsType: string;
  totalBytes: number;
  freeBytes: number;
  clusterSize: number;
  mftEligible: boolean;
  storagePoolId?: string;
}

export interface TopChildPreview {
  name: string;
  bytes: number;
  isDir: boolean;
}

export interface ScanProgressEvent {
  scanId: string;
  mode: ScanMode;
  filesScanned: number;
  foldersScanned: number;
  bytesScanned: number;
  elapsedMs: number;
  accessDeniedCount?: number;
  topChildren: TopChildPreview[];
}

export interface ScanErrorEvent {
  scanId: string;
  cancelled: boolean;
  message: string;
}

export interface ScanSummaryDto {
  scanId: string;
  rootPath: string;
  targets: string[];
  mode: ScanMode;
  rootId: number;
  totalFiles: number;
  totalFolders: number;
  totalLogicalBytes: number;
  totalAllocatedBytes: number;
  elapsedMs: number;
  hasFilter: boolean;
  isSnapshot?: boolean;
  accessDeniedCount?: number;
}

export interface AutoBaselineResult {
  status: "savedFirst" | "compared" | "skipped";
  compareResult: SnapshotCompareResult | null;
  baselineSavedAtSecs: number;
}

export interface SshConfigHost {
  alias: string;
  hostName: string | null;
  user: string | null;
  port: number | null;
  identityFile: string | null;
}

export interface SshTargetConfig {
  host: string;
  user?: string | null;
  port?: number | null;
  identityFile?: string | null;
  remotePath: string;
  oneFileSystem: boolean;
  readOnly: boolean;
}

export interface FilterSpec {
  includeGlobs?: string[];
  excludeGlobs?: string[];
  regex?: string | null;
  minSize?: number | null;
  maxSize?: number | null;
  dateField?: DateField;
  minDateSecs?: number | null;
  maxDateSecs?: number | null;
  requiredFlags?: number;
  excludedFlags?: number;
  filesOnly?: boolean;
  foldersOnly?: boolean;
}

export interface PageResult<T> {
  items: T[];
  total: number;
  offset: number;
  limit: number;
}

export interface NodeRowDto {
  nodeId: number;
  parentId: number;
  name: string;
  path: string;
  extension: string;
  isDir: boolean;
  hasChildren: boolean;
  logicalSize: number;
  allocatedSize: number;
  percentOfParent: number;
  fileCount: number;
  folderCount: number;
  mtimeSecs: number;
  ctimeSecs: number;
  atimeSecs: number;
  attributes: string;
  flags: number;
  compressionPercent: number;
}

export interface ExtensionBucketDto {
  extension: string;
  extensionGroup: string;
  logicalSize: number;
  allocatedSize: number;
  bytes: number;
  fileCount: number;
  percent: number;
}

export interface AgeBucketDto {
  label: string;
  minDays: number;
  maxDays: number | null;
  bytes: number;
  fileCount: number;
  percent: number;
}

export interface ChartSliceDto {
  nodeId: number | null;
  label: string;
  bytes: number;
  fileCount: number;
  isDir: boolean;
  percent: number;
}

export interface TreemapRectDto {
  nodeId: number;
  name: string;
  path: string;
  isDir: boolean;
  extensionGroup: string;
  bytes: number;
  x: number;
  y: number;
  w: number;
  h: number;
  depth: number;
}

export interface DevArtifactDto {
  nodeId: number | null;
  projectName: string;
  projectPath: string;
  artifactPath: string;
  kind: string;
  logicalSize: number;
  allocatedSize: number;
  lastSourceActivitySecs: number;
  staleDays: number;
  isGlobalCache: boolean;
}

export interface BatchOpReport {
  succeeded: number;
  freedBytes: number;
  bytesProcessed: number;
  errors: Array<[string, string]>;
}

export interface OpsProgressEvent {
  opId: string;
  operation: string;
  scanId: string;
  processed: number;
  total: number;
  freedBytes: number;
  currentPath: string;
}

export interface DeleteNodesResult {
  report: BatchOpReport;
  tombstonedNodeIds: number[];
  summary: ScanSummaryDto;
}

export interface BulkOpResult {
  report: BatchOpReport;
  tombstonedNodeIds: number[];
  summary: ScanSummaryDto;
}

export interface DuplicateGroupDto {
  hashHex: string;
  fileSize: number;
  wastedBytes: number;
  nodeIds: number[];
  paths: string[];
  modifiedSecs: number[];
}

export interface DuplicateProgressEvent {
  scanId: string;
  stage: number;
  processed: number;
  total: number;
}

export type SmartSelectRule =
  | { rule: "keepNewest" }
  | { rule: "keepOldest" }
  | { rule: "keepShortestPath" }
  | { rule: "keepInFolder"; folder: string };

export interface HardlinkGroupRequest {
  masterNodeId: number;
  duplicateNodeIds: number[];
}

export interface DedupHardlinkResult {
  report: BatchOpReport;
  dedupedNodeIds: number[];
  summary: ScanSummaryDto;
}

export interface OwnerBucketDto {
  owner: string;
  logicalSize: number;
  allocatedSize: number;
  fileCount: number;
  percent: number;
  sampleNodeIds: number[];
}

export interface OwnerProgressEvent {
  scanId: string;
  processed: number;
  total: number;
}

export type DiffStatus = "new" | "removed" | "grown" | "shrunk" | "unchanged";

export interface SnapshotMeta {
  version: number;
  rootPath: string;
  createdAtSecs: number;
  scanMode: ScanMode;
  totalLogical: number;
  totalAllocated: number;
  includeAllFiles: boolean;
}

export interface FolderDeltaDto {
  path: string;
  fullPath: string;
  nodeId: number | null;
  deltaLogical: number;
  deltaAllocated: number;
  deltaFiles: number;
  status: DiffStatus;
}

export interface SnapshotCompareResult {
  baselineMeta: SnapshotMeta;
  baselinePath: string;
  rootDeltaLogical: number;
  rootDeltaAllocated: number;
  rootDeltaFiles: number;
  entries: Record<string, FolderDeltaDto>;
  topGrowth: FolderDeltaDto[];
  topShrink: FolderDeltaDto[];
  removedFolders: FolderDeltaDto[];
}

export interface OpenSnapshotTabResult {
  meta: SnapshotMeta;
  summary: ScanSummaryDto;
}

export type BloatAction =
  | { kind: "openPath"; value: string }
  | { kind: "launchTool"; value: string }
  | { kind: "copyCommand"; value: string };

export type ExportFormat =
  | "csvExcelBom"
  | "wizTreeCsv"
  | "json"
  | "htmlReport"
  | "clipboardTsv";

export interface BloatItemDto {
  id: string;
  title: string;
  path: string;
  bytes: number;
  sizeLabel?: string;
  explanationKey: string;
  safeAction: BloatAction;
}

export interface AppSettings {
  language: Locale;
  theme: ThemeMode;
  alwaysElevate: boolean;
  excludePatterns: string[];
  extensionGroups: Record<string, string>;
  explorerMenuEnabled: boolean;
  snapshotIncludeAllFiles: boolean;
}

export interface AppSettingsResponse extends AppSettings {
  settingsPath: string;
  portableMode: boolean;
}
