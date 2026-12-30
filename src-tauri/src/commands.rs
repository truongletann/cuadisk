use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cuadisk_core::{
    bulk_transfer, bulk_zip, check_disk_access as core_check_disk_access,
    collect_duplicate_candidates, collect_owner_candidates, compare_stores,
    compute_charts as core_compute_charts, compute_treemap as core_compute_treemap,
    current_platform_capabilities, deduplicate_hardlink_detailed, delete_paths, delete_ssh_paths,
    export_scan, find_duplicates_from_candidates,
    get_age_distribution as core_get_age_distribution,
    get_extensions_summary as core_get_extensions_summary, get_file_view as core_get_file_view,
    get_nodes_by_ids as core_get_nodes_by_ids, get_tree_children as core_get_tree_children,
    import_wiztree_csv, inspect_ssh_bloat, inspect_system_bloat, inspect_system_bloat_from_cache,
    is_explorer_context_menu_enabled, is_portable_mode, list_drives, list_ssh_config_hosts,
    load_settings, load_snapshot, measure_off_store_global_caches,
    open_disk_access_settings as core_open_disk_access_settings, open_in_explorer,
    open_ssh_terminal, open_terminal_at, prepare_snapshot, resolve_settings_path, save_settings,
    scan_owners_from_candidates, scan_ssh_target, scan_targets, search_nodes_with_preset,
    set_explorer_context_menu as core_set_explorer_context_menu, show_properties_dialog,
    smart_select, snapshot_dev_sweeper_from_store, snapshot_system_bloat_from_store,
    strip_extended_prefix, validate_ssh_config, write_prepared_snapshot, AgeBucketDto, AppSettings,
    BatchOpReport, BloatItemDto, ChartSliceDto, ConflictPolicy, CoreError, CoreResult, DateField,
    DeleteMode, DevArtifactDto, DiskAccessStatus, DriveInfo, DuplicateGroup, ExportFormat,
    ExtensionBucketDto, FilterSpec, FolderDeltaDto, NodeFlags, NodeId, NodeRowDto, OwnerBucketDto,
    PageResult, PlatformCapabilities, ScanCancelToken, ScanMode, ScanOptions, ScanProgress,
    ScanStore, SearchPreset, SizeMode, SmartSelectRule, SnapshotMeta, SortColumn, SortDir,
    SshConfigHost, SshTargetConfig, StructureMode, TopChildPreview, TreemapRectDto,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::{DialogExt, FilePath};

const PROGRESS_THROTTLE: Duration = Duration::from_millis(80);

pub struct ScanEntry {
    pub store: Arc<RwLock<ScanStore>>,
    pub targets: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub elapsed_ms: AtomicU64,
    pub is_snapshot: bool,
    pub ssh_config: Option<RwLock<SshTargetConfig>>,
}

pub struct AppState {
    next_scan_id: AtomicU64,
    next_op_id: AtomicU64,
    scans: RwLock<HashMap<String, Arc<ScanEntry>>>,
    active_scans: RwLock<HashMap<String, Arc<ScanCancelToken>>>,
    active_dup_scans: RwLock<HashMap<String, Arc<ScanCancelToken>>>,
    active_owner_scans: RwLock<HashMap<String, Arc<ScanCancelToken>>>,
    active_ops: Mutex<HashMap<String, Arc<ScanCancelToken>>>,
    initial_targets: Mutex<Vec<String>>,
    settings_path: PathBuf,
    portable_mode: bool,
    settings_lock: Mutex<()>,
}

impl Default for AppState {
    fn default() -> Self {
        let exe_dir = current_exe_dir();
        Self::with_startup(
            Vec::new(),
            resolve_settings_path(&exe_dir),
            is_portable_mode(&exe_dir),
        )
    }
}

impl AppState {
    pub fn with_startup(
        initial_targets: Vec<String>,
        settings_path: PathBuf,
        portable_mode: bool,
    ) -> Self {
        let cleaned_targets: Vec<String> = initial_targets
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            next_scan_id: AtomicU64::new(0),
            next_op_id: AtomicU64::new(0),
            scans: RwLock::new(HashMap::new()),
            active_scans: RwLock::new(HashMap::new()),
            active_dup_scans: RwLock::new(HashMap::new()),
            active_owner_scans: RwLock::new(HashMap::new()),
            active_ops: Mutex::new(HashMap::new()),
            initial_targets: Mutex::new(cleaned_targets),
            settings_path,
            portable_mode,
            settings_lock: Mutex::new(()),
        }
    }
    fn alloc_scan_id(&self) -> String {
        let id = self.next_scan_id.fetch_add(1, Ordering::Relaxed) + 1;
        format!("scan-{id}")
    }

    fn alloc_op_id(&self) -> String {
        let id = self.next_op_id.fetch_add(1, Ordering::Relaxed) + 1;
        format!("op-{id}")
    }

    fn get_scan(&self, scan_id: &str) -> CoreResult<Arc<ScanEntry>> {
        read_unpoison(&self.scans)
            .get(scan_id)
            .cloned()
            .ok_or_else(|| CoreError::NotFound(format!("scan '{scan_id}' not found")))
    }

    fn register_active_scan(&self, scan_id: String, token: Arc<ScanCancelToken>) {
        if let Some(prev) = write_unpoison(&self.active_scans).insert(scan_id, token) {
            prev.cancel();
        }
    }

    fn try_register_active_scan(&self, scan_id: String, token: Arc<ScanCancelToken>) -> bool {
        let mut active = write_unpoison(&self.active_scans);
        if active.contains_key(&scan_id) {
            false
        } else {
            active.insert(scan_id, token);
            true
        }
    }

    fn finish_scan_if_open(
        &self,
        scan_id: &str,
        token: &Arc<ScanCancelToken>,
        entry: Arc<ScanEntry>,
    ) -> bool {
        let mut active = write_unpoison(&self.active_scans);
        let matches = active
            .get(scan_id)
            .is_some_and(|existing| Arc::ptr_eq(existing, token));
        if matches {
            active.remove(scan_id);
            write_unpoison(&self.scans).insert(scan_id.to_owned(), entry);
            true
        } else {
            false
        }
    }

    fn clear_active_scan_if_same(&self, scan_id: &str, token: &Arc<ScanCancelToken>) {
        let mut active = write_unpoison(&self.active_scans);
        let matches = active
            .get(scan_id)
            .is_some_and(|existing| Arc::ptr_eq(existing, token));
        if matches {
            active.remove(scan_id);
        }
    }

    fn cancel_scan_token(&self, scan_id: &str) -> bool {
        if let Some(token) = read_unpoison(&self.active_scans).get(scan_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    fn register_active_dup_scan(&self, scan_id: String, token: Arc<ScanCancelToken>) {
        if let Some(prev) = write_unpoison(&self.active_dup_scans).insert(scan_id, token) {
            prev.cancel();
        }
    }

    fn clear_active_dup_scan_if_same(&self, scan_id: &str, token: &Arc<ScanCancelToken>) {
        let mut active = write_unpoison(&self.active_dup_scans);
        let matches = active
            .get(scan_id)
            .is_some_and(|existing| Arc::ptr_eq(existing, token));
        if matches {
            active.remove(scan_id);
        }
    }

    fn cancel_dup_scan_token(&self, scan_id: &str) -> bool {
        if let Some(token) = read_unpoison(&self.active_dup_scans).get(scan_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    fn register_active_owner_scan(&self, scan_id: String, token: Arc<ScanCancelToken>) {
        if let Some(prev) = write_unpoison(&self.active_owner_scans).insert(scan_id, token) {
            prev.cancel();
        }
    }

    fn clear_active_owner_scan_if_same(&self, scan_id: &str, token: &Arc<ScanCancelToken>) {
        let mut active = write_unpoison(&self.active_owner_scans);
        let matches = active
            .get(scan_id)
            .is_some_and(|existing| Arc::ptr_eq(existing, token));
        if matches {
            active.remove(scan_id);
        }
    }

    fn cancel_owner_scan_token(&self, scan_id: &str) -> bool {
        if let Some(token) = read_unpoison(&self.active_owner_scans).get(scan_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    fn register_active_op(&self, op_id: String, token: Arc<ScanCancelToken>) {
        if let Some(prev) = lock_unpoison(&self.active_ops).insert(op_id, token) {
            prev.cancel();
        }
    }

    fn clear_active_op_if_same(&self, op_id: &str, token: &Arc<ScanCancelToken>) {
        let mut active = lock_unpoison(&self.active_ops);
        let matches = active
            .get(op_id)
            .is_some_and(|existing| Arc::ptr_eq(existing, token));
        if matches {
            active.remove(op_id);
        }
    }

    fn cancel_op_token(&self, op_id: &str) -> bool {
        if let Some(token) = lock_unpoison(&self.active_ops).get(op_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    fn close_scan_entry(&self, scan_id: &str) -> bool {
        let cancelled = if let Some(token) = write_unpoison(&self.active_scans).remove(scan_id) {
            token.cancel();
            true
        } else {
            false
        };
        let dup_cancelled =
            if let Some(token) = write_unpoison(&self.active_dup_scans).remove(scan_id) {
                token.cancel();
                true
            } else {
                false
            };
        let owner_cancelled =
            if let Some(token) = write_unpoison(&self.active_owner_scans).remove(scan_id) {
                token.cancel();
                true
            } else {
                false
            };
        let removed = write_unpoison(&self.scans).remove(scan_id).is_some();
        cancelled || dup_cancelled || owner_cancelled || removed
    }

    pub(crate) fn cancel_all_active(&self) {
        for (_, token) in write_unpoison(&self.active_scans).drain() {
            token.cancel();
        }
        for (_, token) in write_unpoison(&self.active_dup_scans).drain() {
            token.cancel();
        }
        for (_, token) in write_unpoison(&self.active_owner_scans).drain() {
            token.cancel();
        }
        for (_, token) in lock_unpoison(&self.active_ops).drain() {
            token.cancel();
        }
    }
}

fn read_unpoison<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|e| e.into_inner())
}

fn write_unpoison<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

fn lock_unpoison<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

fn resolve_op_id(state: &AppState, op_id: Option<String>) -> String {
    op_id
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| state.alloc_op_id())
}

struct ActiveOpGuard<'a> {
    state: &'a AppState,
    op_id: String,
    token: Arc<ScanCancelToken>,
}

impl Drop for ActiveOpGuard<'_> {
    fn drop(&mut self) {
        self.state.clear_active_op_if_same(&self.op_id, &self.token);
    }
}

struct ActiveScanGuard<'a> {
    state: &'a AppState,
    scan_id: String,
    token: Arc<ScanCancelToken>,
}

impl Drop for ActiveScanGuard<'_> {
    fn drop(&mut self) {
        self.state
            .clear_active_scan_if_same(&self.scan_id, &self.token);
    }
}

struct ActiveDupScanGuard<'a> {
    state: &'a AppState,
    scan_id: String,
    token: Arc<ScanCancelToken>,
}

impl Drop for ActiveDupScanGuard<'_> {
    fn drop(&mut self) {
        self.state
            .clear_active_dup_scan_if_same(&self.scan_id, &self.token);
    }
}

struct ActiveOwnerScanGuard<'a> {
    state: &'a AppState,
    scan_id: String,
    token: Arc<ScanCancelToken>,
}

impl Drop for ActiveOwnerScanGuard<'_> {
    fn drop(&mut self) {
        self.state
            .clear_active_owner_scan_if_same(&self.scan_id, &self.token);
    }
}

/// IPC-friendly filter DTO accepting numeric `u16` bitmasks for `NodeFlags`
/// instead of `bitflags`' string-serialized JSON format.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterSpecDto {
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub regex: Option<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub date_field: DateField,
    pub min_date_secs: Option<i64>,
    pub max_date_secs: Option<i64>,
    pub required_flags: Option<u16>,
    pub excluded_flags: Option<u16>,
    pub files_only: bool,
    pub folders_only: bool,
}

impl FilterSpecDto {
    pub fn into_core(self) -> FilterSpec {
        FilterSpec {
            include_globs: self.include_globs,
            exclude_globs: self.exclude_globs,
            regex: self.regex,
            min_size: self.min_size,
            max_size: self.max_size,
            date_field: self.date_field,
            min_date_secs: self.min_date_secs,
            max_date_secs: self.max_date_secs,
            required_flags: NodeFlags::from_bits_truncate(self.required_flags.unwrap_or(0)),
            excluded_flags: NodeFlags::from_bits_truncate(self.excluded_flags.unwrap_or(0)),
            files_only: self.files_only,
            folders_only: self.folders_only,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummaryDto {
    pub scan_id: String,
    pub root_path: String,
    pub targets: Vec<String>,
    pub mode: ScanMode,
    pub root_id: u32,
    pub total_files: u64,
    pub total_folders: u64,
    pub total_logical_bytes: u64,
    pub total_allocated_bytes: u64,
    pub elapsed_ms: u64,
    pub has_filter: bool,
    #[serde(default)]
    pub is_snapshot: bool,
    #[serde(default)]
    pub access_denied_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotCompareResult {
    pub baseline_meta: SnapshotMeta,
    pub baseline_path: String,
    pub root_delta_logical: i64,
    pub root_delta_allocated: i64,
    pub root_delta_files: i64,
    pub entries: HashMap<String, FolderDeltaDto>,
    pub top_growth: Vec<FolderDeltaDto>,
    pub top_shrink: Vec<FolderDeltaDto>,
    pub removed_folders: Vec<FolderDeltaDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenSnapshotTabResult {
    pub meta: SnapshotMeta,
    pub summary: ScanSummaryDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgressEvent {
    pub scan_id: String,
    pub mode: ScanMode,
    pub files_scanned: u64,
    pub folders_scanned: u64,
    pub bytes_scanned: u64,
    pub elapsed_ms: u64,
    #[serde(default)]
    pub access_denied_count: u64,
    pub top_children: Vec<TopChildPreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBaselineResult {
    pub status: String,
    pub compare_result: Option<SnapshotCompareResult>,
    pub baseline_saved_at_secs: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanErrorEvent {
    pub scan_id: String,
    pub cancelled: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpsProgressEvent {
    pub op_id: String,
    pub operation: String,
    pub scan_id: String,
    pub processed: usize,
    pub total: usize,
    pub freed_bytes: u64,
    pub current_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteNodesResult {
    pub report: BatchOpReport,
    pub tombstoned_node_ids: Vec<u32>,
    pub summary: ScanSummaryDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkOpResult {
    pub report: BatchOpReport,
    pub tombstoned_node_ids: Vec<u32>,
    pub summary: ScanSummaryDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroupDto {
    pub hash_hex: String,
    pub file_size: u64,
    pub wasted_bytes: u64,
    pub node_ids: Vec<u32>,
    pub paths: Vec<String>,
    pub modified_secs: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateProgressEvent {
    pub scan_id: String,
    pub stage: u8,
    pub processed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerProgressEvent {
    pub scan_id: String,
    pub processed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardlinkGroupRequest {
    pub master_node_id: u32,
    pub duplicate_node_ids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupHardlinkResult {
    pub report: BatchOpReport,
    pub deduped_node_ids: Vec<u32>,
    pub summary: ScanSummaryDto,
}

#[derive(Debug, Clone, Default)]
struct DeleteTargetPlan {
    paths: Vec<String>,
    node_entries: Vec<(u32, String, String)>,
}

fn current_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn normalize_path_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('/') {
        let mut collapsed = String::with_capacity(trimmed.len());
        let mut prev_slash = false;
        for ch in trimmed.chars() {
            if ch == '/' {
                if !prev_slash {
                    collapsed.push('/');
                    prev_slash = true;
                }
            } else {
                collapsed.push(ch);
                prev_slash = false;
            }
        }
        while collapsed.len() > 1 && collapsed.ends_with('/') {
            collapsed.pop();
        }
        return collapsed.to_lowercase();
    }

    let slashes = strip_extended_prefix(trimmed).replace('/', "\\");
    let is_drive_root = slashes.len() == 3
        && slashes.as_bytes()[0].is_ascii_alphabetic()
        && slashes.as_bytes()[1] == b':'
        && slashes.as_bytes()[2] == b'\\';
    let normalized = if is_drive_root {
        slashes
    } else {
        slashes.trim_end_matches('\\').to_owned()
    };
    normalized.to_lowercase()
}

fn build_scan_summary(
    scan_id: &str,
    store: &ScanStore,
    targets: &[String],
    elapsed_ms: u64,
    is_snapshot: bool,
) -> ScanSummaryDto {
    let root = store.root_id();
    let (total_logical_bytes, total_allocated_bytes, total_files) = store.effective_sizes(root);
    let total_folders = if root.is_some() && root.index() < store.len() {
        store.node(root).folder_count as u64
    } else {
        0
    };
    ScanSummaryDto {
        scan_id: scan_id.to_owned(),
        root_path: store.root_path().to_owned(),
        targets: targets.to_vec(),
        mode: store.scan_mode(),
        root_id: root.0,
        total_files: total_files as u64,
        total_folders,
        total_logical_bytes,
        total_allocated_bytes,
        elapsed_ms,
        has_filter: store.active_filter().is_some(),
        is_snapshot,
        access_denied_count: store.access_denied_count(),
    }
}

fn resolve_delete_plan(
    store: &ScanStore,
    node_ids: &[u32],
    extra_paths: &[String],
) -> DeleteTargetPlan {
    let mut plan = DeleteTargetPlan::default();
    let mut seen_nodes = HashSet::new();
    let mut seen_keys = HashSet::new();

    for &raw_id in node_ids {
        if !seen_nodes.insert(raw_id) {
            continue;
        }
        let id = NodeId(raw_id);
        if id.is_none() || id.index() >= store.len() || store.node(id).is_tombstoned() {
            continue;
        }
        let path = store.node_path(id);
        if path.trim().is_empty() {
            continue;
        }
        let key = normalize_path_key(&path);
        plan.node_entries.push((raw_id, path.clone(), key.clone()));
        if seen_keys.insert(key) {
            plan.paths.push(path);
        }
    }

    for extra in extra_paths {
        let trimmed = extra.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = normalize_path_key(trimmed);
        if seen_keys.insert(key) {
            plan.paths.push(trimmed.to_owned());
        }
    }

    plan
}

fn has_failed_error_for_key(key: &str, failed_keys: &[String]) -> bool {
    if key.is_empty() {
        return false;
    }
    let sep = if key.starts_with('/') { '/' } else { '\\' };
    let prefix = if key.ends_with(sep) {
        key.to_owned()
    } else {
        format!("{key}{sep}")
    };
    failed_keys
        .iter()
        .any(|err_key| err_key == key || err_key.starts_with(&prefix))
}

fn path_is_absent(path: &str) -> bool {
    matches!(
        std::fs::symlink_metadata(cuadisk_core::to_extended_path(Path::new(path))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound
    )
}

fn tombstone_deleted_nodes(
    store: &mut ScanStore,
    plan: &DeleteTargetPlan,
    report: &BatchOpReport,
) -> Vec<u32> {
    tombstone_deleted_nodes_with_mode(store, plan, report, false)
}

fn tombstone_deleted_nodes_with_mode(
    store: &mut ScanStore,
    plan: &DeleteTargetPlan,
    report: &BatchOpReport,
    is_ssh: bool,
) -> Vec<u32> {
    let failed_keys: Vec<String> = report
        .errors
        .iter()
        .map(|(path, _)| normalize_path_key(path))
        .collect();

    let mut tombstoned = Vec::new();
    for (node_id, path, key) in &plan.node_entries {
        if has_failed_error_for_key(key, &failed_keys) {
            continue;
        }
        if !is_ssh && !path_is_absent(path) {
            continue;
        }
        let id = NodeId(*node_id);
        if id.is_some() && id.index() < store.len() && !store.node(id).is_tombstoned() {
            store.tombstone_subtree(id);
            tombstoned.push(*node_id);
        }
    }
    tombstoned
}

fn splice_branch_into_store(
    store: &mut ScanStore,
    target_id: NodeId,
    branch: &ScanStore,
) -> CoreResult<()> {
    if target_id.is_none() || target_id.index() >= store.len() {
        return Err(CoreError::NotFound(format!(
            "node {} not found",
            target_id.0
        )));
    }
    if store.node(target_id).is_tombstoned() || !store.node(target_id).is_dir() {
        return Err(CoreError::InvalidInput(format!(
            "node {} is not an active directory",
            target_id.0
        )));
    }

    let old_children: Vec<NodeId> = store.children_of(target_id).collect();
    for child in old_children {
        store.tombstone_subtree(child);
    }

    let branch_root = branch.root_id();
    let src_root = branch.node(branch_root);
    {
        let dst_root = store.node_mut(target_id);
        dst_root.mtime_secs = src_root.mtime_secs;
        dst_root.ctime_secs = src_root.ctime_secs;
        dst_root.atime_secs = src_root.atime_secs;
    }

    let mut stack = vec![(branch_root, target_id)];
    while let Some((src_parent, dst_parent)) = stack.pop() {
        for src_child in branch.children_of(src_parent) {
            let node = branch.node(src_child);
            if node.is_tombstoned() {
                continue;
            }
            let flags = node.flags.difference(NodeFlags::TOMBSTONED);
            let dst_child = store.add_node(
                dst_parent,
                branch.name(src_child),
                flags,
                node.logical_size,
                node.allocated_size,
                node.mtime_secs,
                node.ctime_secs,
                node.atime_secs,
                node.frn,
            );
            if node.is_dir() {
                stack.push((src_child, dst_child));
            }
        }
    }

    store.finalize_aggregation();
    Ok(())
}

fn validate_scope(store: &ScanStore, node_id: u32) -> CoreResult<NodeId> {
    let id = NodeId(node_id);
    if id.is_none() || id.index() >= store.len() || store.node(id).is_tombstoned() {
        return Err(CoreError::NotFound(format!("node {node_id} not found")));
    }
    Ok(id)
}

pub(crate) fn current_exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub(crate) fn is_process_elevated() -> bool {
    core_check_disk_access().granted
}

#[cfg(any(windows, test))]
fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

#[cfg(any(windows, test))]
pub(crate) fn format_windows_cmd_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote_win_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub(crate) fn launch_elevated_self_with_args(args: &[String]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| format!("failed to get executable path: {e}"))?;
    let exe_wide: Vec<u16> = exe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let verb_wide = to_wide_null("runas");
    let params_str = format_windows_cmd_args(args);
    let params_wide = (!params_str.is_empty()).then(|| to_wide_null(&params_str));

    let handle = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb_wide.as_ptr()),
            PCWSTR(exe_wide.as_ptr()),
            params_wide
                .as_ref()
                .map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = handle.0 as isize;
    if code <= 32 {
        if code == 5 {
            return Err("UAC elevation was cancelled or denied".into());
        }
        return Err(format!("failed to relaunch as administrator (code {code})"));
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn launch_elevated_self_with_args(_args: &[String]) -> Result<(), String> {
    Err("UAC elevation is only supported on Windows".into())
}

fn launch_elevated_self() -> Result<(), String> {
    launch_elevated_self_with_args(&["--elevated-relaunch".to_owned()])
}

fn file_path_to_string(selected: Option<FilePath>) -> Result<Option<String>, String> {
    match selected {
        None => Ok(None),
        Some(FilePath::Path(path)) => Ok(Some(path.to_string_lossy().into_owned())),
        Some(other) => other
            .into_path()
            .map(|path| Some(path.to_string_lossy().into_owned()))
            .map_err(|e| format!("selected path is not a local filesystem path: {e}")),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsResponse {
    #[serde(flatten)]
    pub settings: AppSettings,
    pub settings_path: String,
    pub portable_mode: bool,
}

#[tauri::command]
pub fn get_initial_targets(state: State<'_, AppState>) -> Vec<String> {
    state
        .initial_targets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
pub fn load_settings_cmd(state: State<'_, AppState>) -> CoreResult<AppSettingsResponse> {
    let _guard = state.settings_lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut settings = load_settings(&state.settings_path)?;
    settings.explorer_menu_enabled = is_explorer_context_menu_enabled();
    Ok(AppSettingsResponse {
        settings,
        settings_path: state.settings_path.to_string_lossy().into_owned(),
        portable_mode: state.portable_mode,
    })
}

#[tauri::command]
pub fn save_settings_cmd(
    state: State<'_, AppState>,
    mut settings: AppSettings,
) -> CoreResult<AppSettingsResponse> {
    let _guard = state.settings_lock.lock().unwrap_or_else(|e| e.into_inner());
    settings.exclude_patterns = settings
        .exclude_patterns
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if settings.language != "vi" && settings.language != "en" {
        settings.language = "vi".to_owned();
    }
    if settings.theme != "dark" && settings.theme != "light" {
        settings.theme = "dark".to_owned();
    }
    save_settings(&state.settings_path, &settings)?;
    Ok(AppSettingsResponse {
        settings,
        settings_path: state.settings_path.to_string_lossy().into_owned(),
        portable_mode: state.portable_mode,
    })
}

#[tauri::command]
pub fn set_explorer_context_menu(state: State<'_, AppState>, enabled: bool) -> CoreResult<bool> {
    let exe_path = std::env::current_exe()
        .map_err(|e| CoreError::Other(format!("failed to resolve current_exe: {e}")))?;
    core_set_explorer_context_menu(enabled, &exe_path)?;
    let _guard = state.settings_lock.lock().unwrap_or_else(|e| e.into_inner());
    if state.settings_path.exists() {
        if let Ok(mut current) = load_settings(&state.settings_path) {
            current.explorer_menu_enabled = enabled;
            let _ = save_settings(&state.settings_path, &current);
        }
    }
    Ok(is_explorer_context_menu_enabled())
}

#[tauri::command]
pub fn get_platform_capabilities() -> PlatformCapabilities {
    current_platform_capabilities()
}

#[tauri::command]
pub fn check_disk_access() -> DiskAccessStatus {
    core_check_disk_access()
}

#[tauri::command]
pub fn open_disk_access_settings() -> CoreResult<()> {
    core_open_disk_access_settings()
}

#[tauri::command]
pub fn is_elevated() -> bool {
    core_check_disk_access().granted
}

#[tauri::command]
pub fn relaunch_as_admin(app: AppHandle) -> Result<(), String> {
    launch_elevated_self()?;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        app.exit(0);
    });
    Ok(())
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let selected = app.dialog().file().blocking_pick_folder();
        file_path_to_string(selected)
    })
    .await
    .map_err(|e| format!("folder picker task failed: {e}"))?
}

#[tauri::command]
pub async fn pick_save_file(
    app: AppHandle,
    default_name: String,
    filter_name: String,
    filter_ext: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file();
        let ext_clean = filter_ext
            .trim()
            .trim_start_matches('*')
            .trim_start_matches('.');
        if !ext_clean.is_empty() {
            let label = if filter_name.trim().is_empty() {
                format!("{ext_clean} files")
            } else {
                filter_name.trim().to_owned()
            };
            dialog = dialog.add_filter(label, &[ext_clean]);
        }
        let default_trimmed = default_name.trim();
        if !default_trimmed.is_empty() {
            dialog = dialog.set_file_name(default_trimmed);
        }
        let selected = dialog.blocking_save_file();
        file_path_to_string(selected)
    })
    .await
    .map_err(|e| format!("save file picker task failed: {e}"))?
}

#[tauri::command]
pub async fn pick_open_file(
    app: AppHandle,
    filter_name: String,
    filter_ext: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file();
        let ext_clean = filter_ext
            .trim()
            .trim_start_matches('*')
            .trim_start_matches('.');
        if !ext_clean.is_empty() {
            let label = if filter_name.trim().is_empty() {
                format!("{ext_clean} files")
            } else {
                filter_name.trim().to_owned()
            };
            dialog = dialog.add_filter(label, &[ext_clean]);
        }
        let selected = dialog.blocking_pick_file();
        file_path_to_string(selected)
    })
    .await
    .map_err(|e| format!("open file picker task failed: {e}"))?
}

#[tauri::command]
pub async fn get_drives() -> CoreResult<Vec<DriveInfo>> {
    tauri::async_runtime::spawn_blocking(list_drives)
        .await
        .map_err(|e| CoreError::Other(format!("drive listing task failed: {e}")))?
}

#[tauri::command]
pub fn start_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    targets: Vec<String>,
    prefer_mft: Option<bool>,
    exclude_rules: Option<Vec<String>>,
) -> CoreResult<String> {
    let cleaned_targets: Vec<String> = targets
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if cleaned_targets.is_empty() {
        return Err(CoreError::InvalidInput("no scan targets provided".into()));
    }

    let prefer_mft = prefer_mft.unwrap_or(true);
    let exclude_patterns: Vec<String> = exclude_rules
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();

    let scan_id = state.alloc_scan_id();
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_scan(scan_id.clone(), Arc::clone(&cancel));

    let opts = ScanOptions {
        targets: cleaned_targets.clone(),
        prefer_mft,
        exclude_patterns: exclude_patterns.clone(),
    };
    let worker_scan_id = scan_id.clone();
    let worker_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;

        let started = Instant::now();
        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        let progress_app = worker_app.clone();
        let progress_scan_id = worker_scan_id.clone();

        let result = scan_targets(&opts, &cancel, |p: ScanProgress| {
            let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
            if last.elapsed() >= PROGRESS_THROTTLE {
                *last = Instant::now();
                let _ = progress_app.emit(
                    "scan:progress",
                    ScanProgressEvent {
                        scan_id: progress_scan_id.clone(),
                        mode: p.mode,
                        files_scanned: p.files_scanned,
                        folders_scanned: p.folders_scanned,
                        bytes_scanned: p.bytes_scanned,
                        elapsed_ms: p.elapsed_ms,
                        access_denied_count: p.access_denied_count,
                        top_children: p.top_children,
                    },
                );
            }
        });

        let elapsed_ms = started.elapsed().as_millis() as u64;
        let app_state = worker_app.state::<AppState>();

        match result {
            Ok(store) => {
                let summary = build_scan_summary(
                    &worker_scan_id,
                    &store,
                    &cleaned_targets,
                    elapsed_ms,
                    false,
                );
                let entry = Arc::new(ScanEntry {
                    store: Arc::new(RwLock::new(store)),
                    targets: cleaned_targets,
                    exclude_patterns,
                    elapsed_ms: AtomicU64::new(elapsed_ms),
                    is_snapshot: false,
            ssh_config: None,
                });
                if !cancel.is_cancelled()
                    && app_state.finish_scan_if_open(&worker_scan_id, &cancel, entry)
                {
                    let _ = worker_app.emit("scan:complete", summary);
                } else {
                    app_state.clear_active_scan_if_same(&worker_scan_id, &cancel);
                }
            }
            Err(err) => {
                app_state.clear_active_scan_if_same(&worker_scan_id, &cancel);
                let cancelled = matches!(err, CoreError::Cancelled);
                let _ = worker_app.emit(
                    "scan:error",
                    ScanErrorEvent {
                        scan_id: worker_scan_id,
                        cancelled,
                        message: err.to_string(),
                    },
                );
            }
        }
    });

    Ok(scan_id)
}

#[tauri::command]
pub async fn list_ssh_hosts() -> CoreResult<Vec<SshConfigHost>> {
    tauri::async_runtime::spawn_blocking(list_ssh_config_hosts)
        .await
        .map_err(|e| CoreError::Other(format!("SSH config listing failed: {e}")))
}

#[tauri::command]
pub fn start_ssh_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    config: SshTargetConfig,
) -> CoreResult<String> {
    let validated = validate_ssh_config(&config)?;
    let display_target = validated.display_target();
    let targets = vec![display_target];

    let scan_id = state.alloc_scan_id();
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_scan(scan_id.clone(), Arc::clone(&cancel));

    let worker_scan_id = scan_id.clone();
    let worker_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;

        let started = Instant::now();
        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        let progress_app = worker_app.clone();
        let progress_scan_id = worker_scan_id.clone();

        let result = scan_ssh_target(&validated, &cancel, |p: ScanProgress| {
            let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
            if last.elapsed() >= PROGRESS_THROTTLE {
                *last = Instant::now();
                let _ = progress_app.emit(
                    "scan:progress",
                    ScanProgressEvent {
                        scan_id: progress_scan_id.clone(),
                        mode: p.mode,
                        files_scanned: p.files_scanned,
                        folders_scanned: p.folders_scanned,
                        bytes_scanned: p.bytes_scanned,
                        elapsed_ms: p.elapsed_ms,
                        access_denied_count: p.access_denied_count,
                        top_children: p.top_children,
                    },
                );
            }
        });

        let elapsed_ms = started.elapsed().as_millis() as u64;
        let app_state = worker_app.state::<AppState>();

        match result {
            Ok(store) => {
                let summary =
                    build_scan_summary(&worker_scan_id, &store, &targets, elapsed_ms, false);
                let entry = Arc::new(ScanEntry {
                    store: Arc::new(RwLock::new(store)),
                    targets,
                    exclude_patterns: Vec::new(),
                    elapsed_ms: AtomicU64::new(elapsed_ms),
                    is_snapshot: false,
                    ssh_config: Some(RwLock::new(validated)),
                });
                if !cancel.is_cancelled()
                    && app_state.finish_scan_if_open(&worker_scan_id, &cancel, entry)
                {
                    let _ = worker_app.emit("scan:complete", summary);
                } else {
                    app_state.clear_active_scan_if_same(&worker_scan_id, &cancel);
                }
            }
            Err(err) => {
                app_state.clear_active_scan_if_same(&worker_scan_id, &cancel);
                let cancelled = matches!(err, CoreError::Cancelled);
                let _ = worker_app.emit(
                    "scan:error",
                    ScanErrorEvent {
                        scan_id: worker_scan_id,
                        cancelled,
                        message: err.to_string(),
                    },
                );
            }
        }
    });

    Ok(scan_id)
}

#[tauri::command]
pub fn set_ssh_read_only(
    state: State<'_, AppState>,
    scan_id: String,
    read_only: bool,
) -> CoreResult<bool> {
    let entry = state.get_scan(&scan_id)?;
    let Some(ref ssh_lock) = entry.ssh_config else {
        return Err(CoreError::InvalidInput("scan tab is not an SSH session".into()));
    };
    let mut cfg = write_unpoison(ssh_lock);
    cfg.read_only = read_only;
    Ok(cfg.read_only)
}

#[tauri::command]
pub fn open_ssh_terminal_cmd(
    state: State<'_, AppState>,
    scan_id: String,
    remote_path: String,
) -> CoreResult<()> {
    let entry = state.get_scan(&scan_id)?;
    let Some(ref ssh_lock) = entry.ssh_config else {
        return Err(CoreError::InvalidInput("scan tab is not an SSH session".into()));
    };
    let cfg = read_unpoison(ssh_lock).clone();
    open_ssh_terminal(&cfg, &remote_path)
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>, scan_id: String) -> bool {
    state.cancel_scan_token(&scan_id)
}

#[tauri::command]
pub async fn rescan_branch(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    node_id: u32,
) -> CoreResult<ScanSummaryDto> {
    let entry = state.get_scan(&scan_id)?;
    if entry.is_snapshot {
        return Err(CoreError::InvalidInput(
            "snapshot tab is read-only and cannot be rescanned".into(),
        ));
    }
    let (is_root, targets, branch_path, exclude_patterns) = {
        let store = read_unpoison(&entry.store);
        let id = validate_scope(&store, node_id)?;
        if !store.node(id).is_dir() {
            return Err(CoreError::InvalidInput(format!(
                "node {node_id} is not a directory"
            )));
        }
        let is_root = id == store.root_id();
        let path = store.node_path(id);
        let targets = if is_root {
            entry.targets.clone()
        } else {
            vec![path.clone()]
        };
        (is_root, targets, path, entry.exclude_patterns.clone())
    };

    let cancel = Arc::new(ScanCancelToken::new());
    if !state.try_register_active_scan(scan_id.clone(), Arc::clone(&cancel)) {
        return Err(CoreError::InvalidInput(format!(
            "scan '{scan_id}' already has an active scan or rescan"
        )));
    }
    let _active_guard = ActiveScanGuard {
        state: &state,
        scan_id: scan_id.clone(),
        token: Arc::clone(&cancel),
    };

    let ssh_cfg_for_rescan = entry
        .ssh_config
        .as_ref()
        .map(|lock| read_unpoison(lock).clone());

    let opts = ScanOptions {
        targets: targets.clone(),
        prefer_mft: is_root || is_single_drive_root(&branch_path),
        exclude_patterns,
    };
    let branch_path_for_ssh = branch_path.clone();
    let progress_app = app.clone();
    let progress_scan_id = scan_id.clone();
    let worker_cancel = Arc::clone(&cancel);

    let (mut branch_store, elapsed_ms) = tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();
        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        let emit_progress = |p: ScanProgress| {
            let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
            if last.elapsed() >= PROGRESS_THROTTLE {
                *last = Instant::now();
                let _ = progress_app.emit(
                    "scan:progress",
                    ScanProgressEvent {
                        scan_id: progress_scan_id.clone(),
                        mode: p.mode,
                        files_scanned: p.files_scanned,
                        folders_scanned: p.folders_scanned,
                        bytes_scanned: p.bytes_scanned,
                        elapsed_ms: p.elapsed_ms,
                        access_denied_count: p.access_denied_count,
                        top_children: p.top_children,
                    },
                );
            }
        };
        let store = if let Some(mut cfg) = ssh_cfg_for_rescan {
            if !is_root {
                cfg.remote_path = branch_path_for_ssh;
            }
            scan_ssh_target(&cfg, &worker_cancel, emit_progress)?
        } else {
            scan_targets(&opts, &worker_cancel, emit_progress)?
        };
        Ok::<(ScanStore, u64), CoreError>((store, started.elapsed().as_millis() as u64))
    })
    .await
    .map_err(|e| CoreError::Other(format!("rescan task failed: {e}")))??;

    if cancel.is_cancelled() || state.get_scan(&scan_id).is_err() {
        return Err(CoreError::Cancelled);
    }

    let summary = {
        let mut store = write_unpoison(&entry.store);
        if is_root {
            if let Some(current_filter) = store.active_filter().cloned() {
                let _ = branch_store.apply_filter(current_filter);
            }
            *store = branch_store;
            entry.elapsed_ms.store(elapsed_ms, Ordering::Relaxed);
        } else {
            splice_branch_into_store(&mut store, NodeId(node_id), &branch_store)?;
            entry.elapsed_ms.store(elapsed_ms, Ordering::Relaxed);
        }
        build_scan_summary(&scan_id, &store, &entry.targets, elapsed_ms, entry.is_snapshot)
    };

    if !cancel.is_cancelled() && state.get_scan(&scan_id).is_ok() {
        let _ = app.emit("scan:complete", summary.clone());
    }
    Ok(summary)
}

fn is_single_drive_root(path: &str) -> bool {
    let trimmed = path.trim().replace('/', "\\");
    trimmed.len() == 3
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
        && trimmed.as_bytes()[2] == b'\\'
}

#[tauri::command]
pub fn close_scan(state: State<'_, AppState>, scan_id: String) -> bool {
    state.close_scan_entry(&scan_id)
}

#[tauri::command]
pub async fn set_tree_filter(
    state: State<'_, AppState>,
    scan_id: String,
    filter_spec: FilterSpecDto,
) -> CoreResult<ScanSummaryDto> {
    let entry = state.get_scan(&scan_id)?;
    let filter_spec = filter_spec.into_core();
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = write_unpoison(&entry.store);
        if filter_spec.is_empty() {
            store.clear_filter();
        } else {
            store.apply_filter(filter_spec)?;
        }
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        Ok(build_scan_summary(
            &scan_id,
            &store,
            &entry.targets,
            elapsed,
            entry.is_snapshot,
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("filter task failed: {e}")))?
}

#[tauri::command]
pub async fn clear_tree_filter(
    state: State<'_, AppState>,
    scan_id: String,
) -> CoreResult<ScanSummaryDto> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = write_unpoison(&entry.store);
        store.clear_filter();
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        Ok(build_scan_summary(
            &scan_id,
            &store,
            &entry.targets,
            elapsed,
            entry.is_snapshot,
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("clear filter task failed: {e}")))?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn get_tree_children(
    state: State<'_, AppState>,
    scan_id: String,
    parent_id: u32,
    sort_by: Option<SortColumn>,
    sort_dir: Option<SortDir>,
    size_mode: Option<SizeMode>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CoreResult<PageResult<NodeRowDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(core_get_tree_children(
            &store,
            NodeId(parent_id),
            sort_by.unwrap_or_default(),
            sort_dir.unwrap_or_default(),
            size_mode.unwrap_or_default(),
            offset.unwrap_or(0),
            limit.unwrap_or(500),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("tree children task failed: {e}")))?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn get_file_view(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    query: Option<String>,
    sort_by: Option<SortColumn>,
    sort_dir: Option<SortDir>,
    size_mode: Option<SizeMode>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CoreResult<PageResult<NodeRowDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(core_get_file_view(
            &store,
            NodeId(scope_node_id),
            query.as_deref(),
            sort_by.unwrap_or_default(),
            sort_dir.unwrap_or_default(),
            size_mode.unwrap_or_default(),
            offset.unwrap_or(0),
            limit.unwrap_or(500),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("file view task failed: {e}")))?
}

#[tauri::command]
pub async fn get_extensions_summary(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    size_mode: Option<SizeMode>,
) -> CoreResult<Vec<ExtensionBucketDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(core_get_extensions_summary(
            &store,
            NodeId(scope_node_id),
            size_mode.unwrap_or_default(),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("extensions summary task failed: {e}")))?
}

#[tauri::command]
pub async fn get_age_distribution(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    date_field: Option<DateField>,
    size_mode: Option<SizeMode>,
) -> CoreResult<Vec<AgeBucketDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(core_get_age_distribution(
            &store,
            NodeId(scope_node_id),
            date_field.unwrap_or_default(),
            size_mode.unwrap_or_default(),
            current_epoch_secs(),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("age distribution task failed: {e}")))?
}

#[tauri::command]
pub async fn compute_charts(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    size_mode: Option<SizeMode>,
    top_n: Option<usize>,
) -> CoreResult<Vec<ChartSliceDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(core_compute_charts(
            &store,
            NodeId(scope_node_id),
            size_mode.unwrap_or_default(),
            top_n.unwrap_or(12),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("charts task failed: {e}")))?
}

#[tauri::command]
pub async fn compute_treemap(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    width: f32,
    height: f32,
    size_mode: Option<SizeMode>,
    max_rects: Option<usize>,
) -> CoreResult<Vec<TreemapRectDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(core_compute_treemap(
            &store,
            NodeId(scope_node_id),
            width,
            height,
            size_mode.unwrap_or_default(),
            max_rects.unwrap_or(1200),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("treemap task failed: {e}")))?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn search_nodes(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    preset: Option<SearchPreset>,
    search_spec: Option<FilterSpecDto>,
    sort_by: Option<SortColumn>,
    sort_dir: Option<SortDir>,
    size_mode: Option<SizeMode>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CoreResult<PageResult<NodeRowDto>> {
    let entry = state.get_scan(&scan_id)?;
    let spec = search_spec.map(FilterSpecDto::into_core).unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        Ok(search_nodes_with_preset(
            &store,
            NodeId(scope_node_id),
            preset.unwrap_or_default(),
            &spec,
            sort_by.unwrap_or_default(),
            sort_dir.unwrap_or_default(),
            size_mode.unwrap_or_default(),
            offset.unwrap_or(0),
            limit.unwrap_or(500),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("search task failed: {e}")))?
}

#[tauri::command]
pub async fn get_dev_sweeper_items(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    stale_days: Option<u32>,
    include_global_caches: Option<bool>,
) -> CoreResult<Vec<DevArtifactDto>> {
    let entry = state.get_scan(&scan_id)?;
    let stale_days = stale_days.unwrap_or(30);
    let include_global = if entry.ssh_config.is_some() {
        false
    } else {
        include_global_caches.unwrap_or(true)
    };
    let now_secs = current_epoch_secs();
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = {
            let store = read_unpoison(&entry.store);
            snapshot_dev_sweeper_from_store(
                &store,
                NodeId(scope_node_id),
                now_secs,
                stale_days,
                include_global,
            )
        };
        Ok(measure_off_store_global_caches(snapshot, now_secs))
    })
    .await
    .map_err(|e| CoreError::Other(format!("dev sweeper task failed: {e}")))?
}

#[tauri::command]
pub async fn delete_nodes(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    node_ids: Vec<u32>,
    extra_paths: Option<Vec<String>>,
    mode: DeleteMode,
    op_id: Option<String>,
) -> CoreResult<DeleteNodesResult> {
    let entry = state.get_scan(&scan_id)?;
    if entry.is_snapshot {
        return Err(CoreError::InvalidInput(
            "snapshot tab is read-only".into(),
        ));
    }
    let extra_paths = extra_paths.unwrap_or_default();
    let plan = {
        let store = read_unpoison(&entry.store);
        resolve_delete_plan(&store, &node_ids, &extra_paths)
    };

    if plan.paths.is_empty() {
        let store = read_unpoison(&entry.store);
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        return Ok(DeleteNodesResult {
            report: BatchOpReport::default(),
            tombstoned_node_ids: Vec::new(),
            summary: build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot),
        });
    }

    let op_id = resolve_op_id(&state, op_id);
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_op(op_id.clone(), Arc::clone(&cancel));
    let _op_guard = ActiveOpGuard {
        state: &state,
        op_id: op_id.clone(),
        token: Arc::clone(&cancel),
    };
    let total = plan.paths.len();
    let paths_for_worker = plan.paths.clone();
    let cancel_for_worker = Arc::clone(&cancel);
    let worker_app = app.clone();
    let worker_scan_id = scan_id.clone();
    let worker_op_id = op_id.clone();

    let ssh_cfg_snapshot = entry
        .ssh_config
        .as_ref()
        .map(|lock| read_unpoison(lock).clone());
    let is_ssh = ssh_cfg_snapshot.is_some();
    if let Some(ref ssh_cfg) = ssh_cfg_snapshot {
        if matches!(mode, DeleteMode::RecycleBin) {
            return Err(CoreError::InvalidInput(
                "Remote SSH servers do not have a Windows Recycle Bin. Use Permanent Delete after unlocking Remote Delete.".into(),
            ));
        }
        if ssh_cfg.read_only {
            return Err(CoreError::InvalidInput(
                "SSH tab is in read-only mode. Unlock Remote Delete in ScopeBar first.".into(),
            ));
        }
    }

    let report = tauri::async_runtime::spawn_blocking(move || {
        if let Some(ssh_cfg) = ssh_cfg_snapshot {
            return delete_ssh_paths(&ssh_cfg, &paths_for_worker).unwrap_or_else(|err| {
                let mut r = BatchOpReport::default();
                let msg = err.to_string();
                for path in &paths_for_worker {
                    r.errors.push((path.clone(), msg.clone()));
                }
                r
            });
        }
        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        delete_paths(
            &paths_for_worker,
            mode,
            &cancel_for_worker,
            |processed, freed_bytes, current_path| {
                let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                let is_edge = processed == 0 || processed >= total;
                if is_edge || last.elapsed() >= PROGRESS_THROTTLE {
                    *last = Instant::now();
                    let _ = worker_app.emit(
                        "ops:progress",
                        OpsProgressEvent {
                            op_id: worker_op_id.clone(),
                            operation: "delete".into(),
                            scan_id: worker_scan_id.clone(),
                            processed,
                            total,
                            freed_bytes,
                            current_path: current_path.to_owned(),
                        },
                    );
                }
            },
        )
    })
    .await
    .map_err(|e| CoreError::Other(format!("delete task failed: {e}")))?;

    let (tombstoned_node_ids, summary) = {
        let mut store = write_unpoison(&entry.store);
        let tombstoned = tombstone_deleted_nodes_with_mode(&mut store, &plan, &report, is_ssh);
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        let summary = build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot);
        (tombstoned, summary)
    };

    Ok(DeleteNodesResult {
        report,
        tombstoned_node_ids,
        summary,
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_bulk_transfer_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    node_ids: Vec<u32>,
    dest_dir: String,
    is_move: bool,
    structure: StructureMode,
    conflict: ConflictPolicy,
    op_id: Option<String>,
) -> CoreResult<BulkOpResult> {
    let entry = state.get_scan(&scan_id)?;
    if entry.ssh_config.is_some() {
        return Err(CoreError::InvalidInput(
            "Move and Copy are only supported on local Windows scans.".into(),
        ));
    }
    if entry.is_snapshot && is_move {
        return Err(CoreError::InvalidInput(
            "snapshot tab is read-only".into(),
        ));
    }
    let plan = {
        let store = read_unpoison(&entry.store);
        resolve_delete_plan(&store, &node_ids, &[])
    };

    if plan.paths.is_empty() {
        let store = read_unpoison(&entry.store);
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        return Ok(BulkOpResult {
            report: BatchOpReport::default(),
            tombstoned_node_ids: Vec::new(),
            summary: build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot),
        });
    }

    let op_id = resolve_op_id(&state, op_id);
    let op_name = if is_move { "move" } else { "copy" };
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_op(op_id.clone(), Arc::clone(&cancel));
    let _op_guard = ActiveOpGuard {
        state: &state,
        op_id: op_id.clone(),
        token: Arc::clone(&cancel),
    };
    let total = plan.paths.len();
    let paths_for_worker = plan.paths.clone();
    let cancel_for_worker = Arc::clone(&cancel);
    let worker_app = app.clone();
    let worker_scan_id = scan_id.clone();
    let worker_op_id = op_id.clone();

    let report = tauri::async_runtime::spawn_blocking(move || {
        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        bulk_transfer(
            &paths_for_worker,
            &dest_dir,
            is_move,
            &structure,
            conflict,
            &cancel_for_worker,
            |processed, bytes_processed, current_path| {
                let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                let is_edge = processed == 0 || processed >= total;
                if is_edge || last.elapsed() >= PROGRESS_THROTTLE {
                    *last = Instant::now();
                    let _ = worker_app.emit(
                        "ops:progress",
                        OpsProgressEvent {
                            op_id: worker_op_id.clone(),
                            operation: op_name.into(),
                            scan_id: worker_scan_id.clone(),
                            processed,
                            total,
                            freed_bytes: bytes_processed,
                            current_path: current_path.to_owned(),
                        },
                    );
                }
            },
        )
    })
    .await
    .map_err(|e| CoreError::Other(format!("{op_name} task failed: {e}")))?;

    let _ = app.emit(
        "ops:progress",
        OpsProgressEvent {
            op_id,
            operation: op_name.into(),
            scan_id: scan_id.clone(),
            processed: total,
            total,
            freed_bytes: report.bytes_processed,
            current_path: String::new(),
        },
    );

    let (tombstoned_node_ids, summary) = {
        let mut store = write_unpoison(&entry.store);
        let tombstoned = if is_move {
            tombstone_deleted_nodes(&mut store, &plan, &report)
        } else {
            Vec::new()
        };
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        let summary = build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot);
        (tombstoned, summary)
    };

    Ok(BulkOpResult {
        report,
        tombstoned_node_ids,
        summary,
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn move_nodes(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    node_ids: Vec<u32>,
    dest_dir: String,
    structure: StructureMode,
    conflict: ConflictPolicy,
    op_id: Option<String>,
) -> CoreResult<BulkOpResult> {
    run_bulk_transfer_cmd(
        app, state, scan_id, node_ids, dest_dir, true, structure, conflict, op_id,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn copy_nodes(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    node_ids: Vec<u32>,
    dest_dir: String,
    structure: StructureMode,
    conflict: ConflictPolicy,
    op_id: Option<String>,
) -> CoreResult<BulkOpResult> {
    run_bulk_transfer_cmd(
        app, state, scan_id, node_ids, dest_dir, false, structure, conflict, op_id,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn zip_nodes(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    node_ids: Vec<u32>,
    dest_zip: String,
    structure: StructureMode,
    delete_originals_after_verify: bool,
    op_id: Option<String>,
) -> CoreResult<BulkOpResult> {
    let entry = state.get_scan(&scan_id)?;
    if entry.ssh_config.is_some() {
        return Err(CoreError::InvalidInput(
            "Zip archiving is only supported on local Windows scans.".into(),
        ));
    }
    if entry.is_snapshot && delete_originals_after_verify {
        return Err(CoreError::InvalidInput(
            "snapshot tab is read-only".into(),
        ));
    }
    let plan = {
        let store = read_unpoison(&entry.store);
        resolve_delete_plan(&store, &node_ids, &[])
    };

    if plan.paths.is_empty() {
        let store = read_unpoison(&entry.store);
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        return Ok(BulkOpResult {
            report: BatchOpReport::default(),
            tombstoned_node_ids: Vec::new(),
            summary: build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot),
        });
    }

    let op_id = resolve_op_id(&state, op_id);
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_op(op_id.clone(), Arc::clone(&cancel));
    let _op_guard = ActiveOpGuard {
        state: &state,
        op_id: op_id.clone(),
        token: Arc::clone(&cancel),
    };
    let total = plan.paths.len();
    let paths_for_worker = plan.paths.clone();
    let cancel_for_worker = Arc::clone(&cancel);
    let worker_app = app.clone();
    let worker_scan_id = scan_id.clone();
    let worker_op_id = op_id.clone();

    let report = tauri::async_runtime::spawn_blocking(move || {
        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        bulk_zip(
            &paths_for_worker,
            &dest_zip,
            &structure,
            delete_originals_after_verify,
            &cancel_for_worker,
            |processed, bytes_processed, current_path| {
                let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                let is_edge = processed == 0 || processed >= total;
                if is_edge || last.elapsed() >= PROGRESS_THROTTLE {
                    *last = Instant::now();
                    let _ = worker_app.emit(
                        "ops:progress",
                        OpsProgressEvent {
                            op_id: worker_op_id.clone(),
                            operation: "zip".into(),
                            scan_id: worker_scan_id.clone(),
                            processed,
                            total,
                            freed_bytes: bytes_processed,
                            current_path: current_path.to_owned(),
                        },
                    );
                }
            },
        )
    })
    .await
    .map_err(|e| CoreError::Other(format!("zip task failed: {e}")))?;

    let _ = app.emit(
        "ops:progress",
        OpsProgressEvent {
            op_id,
            operation: "zip".into(),
            scan_id: scan_id.clone(),
            processed: total,
            total,
            freed_bytes: report.bytes_processed,
            current_path: String::new(),
        },
    );

    let (tombstoned_node_ids, summary) = {
        let mut store = write_unpoison(&entry.store);
        let tombstoned = if delete_originals_after_verify {
            tombstone_deleted_nodes(&mut store, &plan, &report)
        } else {
            Vec::new()
        };
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        let summary = build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot);
        (tombstoned, summary)
    };

    Ok(BulkOpResult {
        report,
        tombstoned_node_ids,
        summary,
    })
}

#[tauri::command]
pub fn cancel_op(state: State<'_, AppState>, op_id: String) -> bool {
    state.cancel_op_token(&op_id)
}

#[tauri::command]
pub async fn start_duplicate_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    min_size: Option<u64>,
) -> CoreResult<Vec<DuplicateGroupDto>> {
    let entry = state.get_scan(&scan_id)?;
    if entry.ssh_config.is_some() {
        return Err(CoreError::InvalidInput(
            "Duplicate hash scanning is only supported on local Windows scans.".into(),
        ));
    }
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_dup_scan(scan_id.clone(), Arc::clone(&cancel));
    let _guard = ActiveDupScanGuard {
        state: &state,
        scan_id: scan_id.clone(),
        token: Arc::clone(&cancel),
    };

    let worker_app = app.clone();
    let worker_scan_id = scan_id.clone();
    let worker_cancel = Arc::clone(&cancel);
    let min_bytes = min_size.unwrap_or(1024 * 1024);

    tauri::async_runtime::spawn_blocking(move || {
        let candidates = {
            let store = read_unpoison(&entry.store);
            collect_duplicate_candidates(&store, NodeId(scope_node_id), min_bytes)
        };
        let mtime_map: HashMap<u32, i64> = candidates
            .iter()
            .map(|c| (c.node_id.0, c.mtime_secs))
            .collect();

        let last_emit = Mutex::new((0u8, Instant::now() - PROGRESS_THROTTLE));
        let groups = find_duplicates_from_candidates(candidates, &worker_cancel, |progress| {
            let mut guard = last_emit.lock().unwrap_or_else(|e| e.into_inner());
            let (last_stage, last_at) = *guard;
            let is_edge = progress.stage != last_stage
                || progress.processed <= 1
                || progress.processed >= progress.total;
            if is_edge || last_at.elapsed() >= PROGRESS_THROTTLE {
                *guard = (progress.stage, Instant::now());
                let _ = worker_app.emit(
                    "dup:progress",
                    DuplicateProgressEvent {
                        scan_id: worker_scan_id.clone(),
                        stage: progress.stage,
                        processed: progress.processed,
                        total: progress.total,
                    },
                );
            }
        })?;

        let dtos = groups
            .into_iter()
            .map(|g| {
                let wasted_bytes = g
                    .file_size
                    .saturating_mul(g.node_ids.len().saturating_sub(1) as u64);
                let modified_secs = g
                    .node_ids
                    .iter()
                    .map(|id| mtime_map.get(&id.0).copied().unwrap_or(0))
                    .collect();
                let node_ids = g.node_ids.into_iter().map(|id| id.0).collect();
                DuplicateGroupDto {
                    hash_hex: g.hash_hex,
                    file_size: g.file_size,
                    wasted_bytes,
                    node_ids,
                    paths: g.paths,
                    modified_secs,
                }
            })
            .collect();
        Ok(dtos)
    })
    .await
    .map_err(|e| CoreError::Other(format!("duplicate scan task failed: {e}")))?
}

#[tauri::command]
pub fn cancel_duplicate_scan(state: State<'_, AppState>, scan_id: String) -> bool {
    state.cancel_dup_scan_token(&scan_id)
}

#[tauri::command]
pub async fn start_owner_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    size_mode: Option<SizeMode>,
) -> CoreResult<Vec<OwnerBucketDto>> {
    let entry = state.get_scan(&scan_id)?;
    if entry.ssh_config.is_some() {
        return Err(CoreError::InvalidInput(
            "Windows file owner scanning is only supported on local Windows scans.".into(),
        ));
    }
    let cancel = Arc::new(ScanCancelToken::new());
    state.register_active_owner_scan(scan_id.clone(), Arc::clone(&cancel));
    let _guard = ActiveOwnerScanGuard {
        state: &state,
        scan_id: scan_id.clone(),
        token: Arc::clone(&cancel),
    };

    let worker_app = app.clone();
    let worker_scan_id = scan_id.clone();
    let worker_cancel = Arc::clone(&cancel);
    let active_size_mode = size_mode.unwrap_or_default();

    tauri::async_runtime::spawn_blocking(move || {
        let candidates = {
            let store = read_unpoison(&entry.store);
            let _ = validate_scope(&store, scope_node_id)?;
            collect_owner_candidates(&store, NodeId(scope_node_id))
        };

        let last_emit = Mutex::new(Instant::now() - PROGRESS_THROTTLE);
        scan_owners_from_candidates(candidates, active_size_mode, &worker_cancel, |progress| {
            let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
            let is_edge = progress.processed <= 1 || progress.processed >= progress.total;
            if is_edge || last.elapsed() >= PROGRESS_THROTTLE {
                *last = Instant::now();
                let _ = worker_app.emit(
                    "owner:progress",
                    OwnerProgressEvent {
                        scan_id: worker_scan_id.clone(),
                        processed: progress.processed,
                        total: progress.total,
                    },
                );
            }
        })
    })
    .await
    .map_err(|e| CoreError::Other(format!("owner scan task failed: {e}")))?
}

#[tauri::command]
pub fn cancel_owner_scan(state: State<'_, AppState>, scan_id: String) -> bool {
    state.cancel_owner_scan_token(&scan_id)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn get_nodes_by_ids(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    node_ids: Vec<u32>,
    sort_by: Option<SortColumn>,
    sort_dir: Option<SortDir>,
    size_mode: Option<SizeMode>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> CoreResult<PageResult<NodeRowDto>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        let ids: Vec<NodeId> = node_ids.into_iter().map(NodeId).collect();
        Ok(core_get_nodes_by_ids(
            &store,
            NodeId(scope_node_id),
            &ids,
            sort_by.unwrap_or_default(),
            sort_dir.unwrap_or_default(),
            size_mode.unwrap_or_default(),
            offset.unwrap_or(0),
            limit.unwrap_or(500),
        ))
    })
    .await
    .map_err(|e| CoreError::Other(format!("get nodes by ids task failed: {e}")))?
}

#[tauri::command]
pub async fn smart_select_duplicates(
    state: State<'_, AppState>,
    scan_id: String,
    groups: Vec<DuplicateGroupDto>,
    rule: SmartSelectRule,
) -> CoreResult<Vec<u32>> {
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        let core_groups: Vec<DuplicateGroup> = groups
            .into_iter()
            .map(|g| DuplicateGroup {
                hash_hex: g.hash_hex,
                file_size: g.file_size,
                node_ids: g.node_ids.into_iter().map(NodeId).collect(),
                paths: g.paths,
            })
            .collect();
        let selected = smart_select(&core_groups, &store, &rule);
        Ok(selected.into_iter().map(|id| id.0).collect())
    })
    .await
    .map_err(|e| CoreError::Other(format!("smart select task failed: {e}")))?
}

struct ResolvedHardlinkGroup {
    master_path: String,
    dups: Vec<(u32, String)>,
}

fn resolve_hardlink_requests(
    store: &ScanStore,
    groups: Vec<HardlinkGroupRequest>,
) -> (Vec<ResolvedHardlinkGroup>, Vec<(String, String)>, usize) {
    let mut pre_errors: Vec<(String, String)> = Vec::new();
    let mut resolved_groups: Vec<ResolvedHardlinkGroup> = Vec::new();
    let mut total_dups: usize = 0;

    let all_master_ids: HashSet<u32> = groups
        .iter()
        .filter(|req| !req.duplicate_node_ids.is_empty())
        .map(|req| req.master_node_id)
        .collect();
    let mut seen_dup_ids: HashSet<u32> = HashSet::new();

    let invalid_flags = NodeFlags::REPARSE | NodeFlags::SYMLINK | NodeFlags::CLOUD_OFFLINE;

    for req in groups {
        if req.duplicate_node_ids.is_empty() {
            continue;
        }
        let master_id = NodeId(req.master_node_id);
        if master_id.is_none() || master_id.index() >= store.len() {
            pre_errors.push((
                format!("node:{}", req.master_node_id),
                "master node not found in scan store".into(),
            ));
            continue;
        }
        let master_node = store.node(master_id);
        let master_path = store.node_path(master_id);
        if !store.is_node_visible(master_id)
            || master_node.is_dir()
            || master_node.flags.intersects(invalid_flags)
            || master_path.is_empty()
        {
            pre_errors.push((master_path, "master node is not a valid regular file".into()));
            continue;
        }

        let mut dups = Vec::new();
        for dup_raw in req.duplicate_node_ids {
            if dup_raw == req.master_node_id {
                pre_errors.push((
                    master_path.clone(),
                    "cannot hardlink a file to itself".into(),
                ));
                continue;
            }
            if all_master_ids.contains(&dup_raw) {
                let path = if NodeId(dup_raw).index() < store.len() {
                    store.node_path(NodeId(dup_raw))
                } else {
                    format!("node:{dup_raw}")
                };
                pre_errors.push((
                    path,
                    "cannot hardlink a master node as a duplicate".into(),
                ));
                continue;
            }
            if !seen_dup_ids.insert(dup_raw) {
                continue;
            }
            let dup_id = NodeId(dup_raw);
            if dup_id.is_none() || dup_id.index() >= store.len() {
                pre_errors.push((
                    format!("node:{dup_raw}"),
                    "duplicate node not found in scan store".into(),
                ));
                continue;
            }
            let dup_node = store.node(dup_id);
            let dup_path = store.node_path(dup_id);
            if !store.is_node_visible(dup_id)
                || dup_node.is_dir()
                || dup_node.flags.intersects(invalid_flags)
                || dup_path.is_empty()
            {
                pre_errors.push((dup_path, "duplicate node is not a valid regular file".into()));
                continue;
            }
            dups.push((dup_raw, dup_path));
        }
        total_dups += dups.len();
        if !dups.is_empty() {
            resolved_groups.push(ResolvedHardlinkGroup { master_path, dups });
        }
    }

    (resolved_groups, pre_errors, total_dups)
}

#[tauri::command]
pub async fn dedup_hardlink(
    app: AppHandle,
    state: State<'_, AppState>,
    scan_id: String,
    groups: Vec<HardlinkGroupRequest>,
) -> CoreResult<DedupHardlinkResult> {
    let entry = state.get_scan(&scan_id)?;
    if entry.ssh_config.is_some() {
        return Err(CoreError::InvalidInput(
            "NTFS hardlink deduplication is only supported on local Windows scans.".into(),
        ));
    }
    if entry.is_snapshot {
        return Err(CoreError::InvalidInput(
            "snapshot tab is read-only".into(),
        ));
    }

    let (resolved_groups, mut pre_errors, total_dups) = {
        let store = read_unpoison(&entry.store);
        resolve_hardlink_requests(&store, groups)
    };

    if resolved_groups.is_empty() {
        let store = read_unpoison(&entry.store);
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        return Ok(DedupHardlinkResult {
            report: BatchOpReport {
                errors: pre_errors,
                ..Default::default()
            },
            deduped_node_ids: Vec::new(),
            summary: build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot),
        });
    }

    let op_id = state.alloc_op_id();
    let worker_app = app.clone();
    let worker_scan_id = scan_id.clone();

    let (mut report, deduped_ids) = tauri::async_runtime::spawn_blocking(move || {
        let mut combined = BatchOpReport::default();
        let mut deduped: Vec<u32> = Vec::new();
        let mut processed = 0usize;
        let mut last_emit = Instant::now() - PROGRESS_THROTTLE;

        for group in resolved_groups {
            let paths: Vec<String> = group.dups.iter().map(|(_, p)| p.clone()).collect();
            let outcome = deduplicate_hardlink_detailed(&group.master_path, &paths);
            let succeeded_keys: HashSet<String> = outcome
                .succeeded_paths
                .iter()
                .chain(outcome.already_linked_paths.iter())
                .map(|p| normalize_path_key(p))
                .collect();

            for (dup_id, dup_path) in &group.dups {
                if succeeded_keys.contains(&normalize_path_key(dup_path)) {
                    deduped.push(*dup_id);
                }
            }

            combined.succeeded += outcome.report.succeeded;
            combined.freed_bytes = combined
                .freed_bytes
                .saturating_add(outcome.report.freed_bytes);
            combined.bytes_processed = combined
                .bytes_processed
                .saturating_add(outcome.report.bytes_processed);
            combined.errors.extend(outcome.report.errors);

            processed += group.dups.len();
            if processed >= total_dups || last_emit.elapsed() >= PROGRESS_THROTTLE {
                last_emit = Instant::now();
                let current_path = group
                    .dups
                    .last()
                    .map(|(_, p)| p.clone())
                    .unwrap_or_default();
                let _ = worker_app.emit(
                    "ops:progress",
                    OpsProgressEvent {
                        op_id: op_id.clone(),
                        operation: "hardlink".into(),
                        scan_id: worker_scan_id.clone(),
                        processed,
                        total: total_dups,
                        freed_bytes: combined.freed_bytes,
                        current_path,
                    },
                );
            }
        }

        (combined, deduped)
    })
    .await
    .map_err(|e| CoreError::Other(format!("hardlink dedup task failed: {e}")))?;

    if !pre_errors.is_empty() {
        pre_errors.append(&mut report.errors);
        report.errors = pre_errors;
    }

    let summary = {
        let mut store = write_unpoison(&entry.store);
        for &dup_id in &deduped_ids {
            store.mark_hardlink_deduped(NodeId(dup_id));
        }
        let elapsed = entry.elapsed_ms.load(Ordering::Relaxed);
        build_scan_summary(&scan_id, &store, &entry.targets, elapsed, entry.is_snapshot)
    };

    Ok(DedupHardlinkResult {
        report,
        deduped_node_ids: deduped_ids,
        summary,
    })
}

#[tauri::command]
pub async fn save_snapshot_cmd(
    state: State<'_, AppState>,
    scan_id: String,
    dest_path: String,
    include_all_files: bool,
) -> CoreResult<SnapshotMeta> {
    let clean_dest = dest_path.trim().to_owned();
    if clean_dest.is_empty() {
        return Err(CoreError::InvalidInput("snapshot destination path is empty".into()));
    }
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (meta, prepared_store) = {
            let store = read_unpoison(&entry.store);
            prepare_snapshot(&store, include_all_files)
        };
        write_prepared_snapshot(&meta, &prepared_store, Path::new(&clean_dest))?;
        Ok(meta)
    })
    .await
    .map_err(|e| CoreError::Other(format!("save snapshot task failed: {e}")))?
}

#[tauri::command]
pub async fn open_snapshot_tab(
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<OpenSnapshotTabResult> {
    let clean_path = path.trim().to_owned();
    if clean_path.is_empty() {
        return Err(CoreError::InvalidInput("snapshot path is empty".into()));
    }
    let (meta, store) =
        tauri::async_runtime::spawn_blocking(move || load_snapshot(Path::new(&clean_path)))
            .await
            .map_err(|e| CoreError::Other(format!("open snapshot task failed: {e}")))??;

    let scan_id = state.alloc_scan_id();
    let targets = vec![meta.root_path.clone()];
    let summary = build_scan_summary(&scan_id, &store, &targets, 0, true);
    let entry = Arc::new(ScanEntry {
        store: Arc::new(RwLock::new(store)),
        targets,
        exclude_patterns: Vec::new(),
        elapsed_ms: AtomicU64::new(0),
        is_snapshot: true,
            ssh_config: None,
    });
    write_unpoison(&state.scans).insert(scan_id, entry);
    Ok(OpenSnapshotTabResult { meta, summary })
}

#[tauri::command]
pub async fn compare_snapshot_cmd(
    state: State<'_, AppState>,
    baseline_path: String,
    current_scan_id: String,
) -> CoreResult<SnapshotCompareResult> {
    let clean_path = baseline_path.trim().to_owned();
    if clean_path.is_empty() {
        return Err(CoreError::InvalidInput("baseline snapshot path is empty".into()));
    }
    let entry = state.get_scan(&current_scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (baseline_meta, baseline_store) = load_snapshot(Path::new(&clean_path))?;
        let diff = {
            let current_store = read_unpoison(&entry.store);
            compare_stores(&baseline_store, &current_store)
        };
        Ok(SnapshotCompareResult {
            baseline_meta,
            baseline_path: clean_path,
            root_delta_logical: diff.root_delta_logical,
            root_delta_allocated: diff.root_delta_allocated,
            root_delta_files: diff.root_delta_files,
            top_growth: diff.top_growth(25),
            top_shrink: diff.top_shrink(25),
            removed_folders: diff.removed_folders(25),
            entries: diff.entries,
        })
    })
    .await
    .map_err(|e| CoreError::Other(format!("compare snapshot task failed: {e}")))?
}

fn baseline_file_path(settings_path: &Path, targets: &[String]) -> PathBuf {
    let mut keys: Vec<String> = targets.iter().map(|t| normalize_path_key(t)).collect();
    keys.sort();
    keys.dedup();
    let joined = keys.join("|");
    // Deterministic 64-bit FNV-1a hash for local baseline filename.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in joined.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let dir = settings_path
        .parent()
        .map(|p| p.join("baselines"))
        .unwrap_or_else(|| PathBuf::from("baselines"));
    dir.join(format!("baseline-{hash:016x}.cdsnap"))
}

fn sync_auto_baseline_inner(
    settings_path: &Path,
    targets: &[String],
    store: &ScanStore,
) -> CoreResult<AutoBaselineResult> {
    let baseline_path = baseline_file_path(settings_path, targets);
    let baseline_path_str = baseline_path.to_string_lossy().into_owned();

    let compare_result = if baseline_path.is_file() {
        match load_snapshot(&baseline_path) {
            Ok((baseline_meta, baseline_store)) => {
                let diff = compare_stores(&baseline_store, store);
                Some(SnapshotCompareResult {
                    baseline_meta,
                    baseline_path: baseline_path_str,
                    root_delta_logical: diff.root_delta_logical,
                    root_delta_allocated: diff.root_delta_allocated,
                    root_delta_files: diff.root_delta_files,
                    top_growth: diff.top_growth(25),
                    top_shrink: diff.top_shrink(25),
                    removed_folders: diff.removed_folders(25),
                    entries: diff.entries,
                })
            }
            Err(_) => None,
        }
    } else {
        None
    };

    if let Some(parent) = baseline_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let (new_meta, prepared_store) = prepare_snapshot(store, false);
    let tmp_path = baseline_path.with_extension("cdsnap.tmp");
    write_prepared_snapshot(&new_meta, &prepared_store, &tmp_path)?;
    if baseline_path.exists() {
        let _ = std::fs::remove_file(&baseline_path);
    }
    std::fs::rename(&tmp_path, &baseline_path)
        .map_err(|e| CoreError::Other(format!("failed to replace baseline snapshot: {e}")))?;

    Ok(AutoBaselineResult {
        status: if compare_result.is_some() {
            "compared".to_owned()
        } else {
            "savedFirst".to_owned()
        },
        compare_result,
        baseline_saved_at_secs: new_meta.created_at_secs,
    })
}

#[tauri::command]
pub async fn sync_auto_baseline_cmd(
    state: State<'_, AppState>,
    scan_id: String,
) -> CoreResult<AutoBaselineResult> {
    let entry = state.get_scan(&scan_id)?;
    if entry.is_snapshot {
        return Ok(AutoBaselineResult {
            status: "skipped".to_owned(),
            compare_result: None,
            baseline_saved_at_secs: 0,
        });
    }
    let settings_path = state.settings_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        sync_auto_baseline_inner(&settings_path, &entry.targets, &store)
    })
    .await
    .map_err(|e| CoreError::Other(format!("auto-baseline sync task failed: {e}")))?
}

#[tauri::command]
pub async fn export_report(
    state: State<'_, AppState>,
    scan_id: String,
    scope_node_id: u32,
    format: ExportFormat,
    dest_path: Option<String>,
) -> CoreResult<String> {
    let clean_dest = match dest_path {
        Some(raw) => {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() {
                return Err(CoreError::InvalidInput(
                    "export destination path is empty".into(),
                ));
            }
            Some(trimmed)
        }
        None => None,
    };
    let entry = state.get_scan(&scan_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = read_unpoison(&entry.store);
        let scope = validate_scope(&store, scope_node_id)?;
        export_scan(&store, scope, format, clean_dest.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| CoreError::Other(format!("export report task failed: {e}")))?
}

#[tauri::command]
pub async fn import_csv_scan(
    state: State<'_, AppState>,
    path: String,
) -> CoreResult<ScanSummaryDto> {
    let clean_path = path.trim().to_owned();
    if clean_path.is_empty() {
        return Err(CoreError::InvalidInput("CSV path is empty".into()));
    }
    let store =
        tauri::async_runtime::spawn_blocking(move || import_wiztree_csv(Path::new(&clean_path)))
            .await
            .map_err(|e| CoreError::Other(format!("import CSV task failed: {e}")))??;

    let scan_id = state.alloc_scan_id();
    let targets = vec![store.root_path().to_owned()];
    let summary = build_scan_summary(&scan_id, &store, &targets, 0, true);
    let entry = Arc::new(ScanEntry {
        store: Arc::new(RwLock::new(store)),
        targets,
        exclude_patterns: Vec::new(),
        elapsed_ms: AtomicU64::new(0),
        is_snapshot: true,
            ssh_config: None,
    });
    write_unpoison(&state.scans).insert(scan_id, entry);
    Ok(summary)
}

#[tauri::command]
pub fn open_explorer(path: String) -> CoreResult<()> {
    open_in_explorer(&path)
}

#[tauri::command]
pub fn open_terminal(path: String) -> CoreResult<()> {
    open_terminal_at(&path)
}

#[tauri::command]
pub fn show_properties(path: String) -> CoreResult<()> {
    show_properties_dialog(&path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AllowedSystemTool {
    Cleanmgr,
    StorageSense,
    SysdmCpl,
    MacosStorageSettings,
    MacosFdaSettings,
}

impl AllowedSystemTool {
    #[cfg(any(windows, test))]
    fn windows_shell_target(self) -> Option<&'static str> {
        match self {
            Self::Cleanmgr => Some("cleanmgr.exe"),
            Self::StorageSense => Some("ms-settings:storagesense"),
            Self::SysdmCpl => Some("sysdm.cpl"),
            Self::MacosStorageSettings | Self::MacosFdaSettings => None,
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn macos_open_url(self) -> Option<&'static str> {
        match self {
            Self::MacosStorageSettings => {
                Some("x-apple.systempreferences:com.apple.settings.Storage")
            }
            Self::MacosFdaSettings => {
                Some("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            }
            Self::Cleanmgr | Self::StorageSense | Self::SysdmCpl => None,
        }
    }
}

fn parse_allowed_system_tool(tool: &str) -> CoreResult<AllowedSystemTool> {
    match tool {
        "cleanmgr.exe" => Ok(AllowedSystemTool::Cleanmgr),
        "ms-settings:storagesense" => Ok(AllowedSystemTool::StorageSense),
        "sysdm.cpl" => Ok(AllowedSystemTool::SysdmCpl),
        "macos-storage-settings" => Ok(AllowedSystemTool::MacosStorageSettings),
        "macos-fda-settings" => Ok(AllowedSystemTool::MacosFdaSettings),
        _ => Err(CoreError::InvalidInput(format!(
            "tool '{tool}' is not in the system tool allowlist"
        ))),
    }
}

#[cfg(windows)]
fn spawn_allowed_system_tool(tool: AllowedSystemTool) -> CoreResult<()> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let Some(target) = tool.windows_shell_target() else {
        return Err(CoreError::Other(
            "macOS system tools are only supported on macOS".into(),
        ));
    };

    let verb_wide = to_wide_null("open");
    let target_wide = to_wide_null(target);
    let handle = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb_wide.as_ptr()),
            PCWSTR(target_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = handle.0 as isize;
    if code <= 32 {
        return Err(CoreError::Other(format!(
            "failed to launch '{target}' (code {code})"
        )));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn spawn_allowed_system_tool(tool: AllowedSystemTool) -> CoreResult<()> {
    let Some(url) = tool.macos_open_url() else {
        return Err(CoreError::Other(
            "Windows tools are only supported on Windows".into(),
        ));
    };

    std::process::Command::new("/usr/bin/open")
        .arg(url)
        .spawn()
        .map_err(|err| CoreError::Other(format!("failed to launch '{url}': {err}")))?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn spawn_allowed_system_tool(_tool: AllowedSystemTool) -> CoreResult<()> {
    Err(CoreError::Other(
        "system tools are only supported on Windows and macOS".into(),
    ))
}

#[tauri::command]
pub async fn get_system_bloat(
    state: State<'_, AppState>,
    scan_id: Option<String>,
) -> CoreResult<Vec<BloatItemDto>> {
    let entry = match scan_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => Some(state.get_scan(id)?),
        None => None,
    };

    tauri::async_runtime::spawn_blocking(move || {
        if let Some(entry) = entry {
            if let Some(ref ssh_lock) = entry.ssh_config {
                let cfg = read_unpoison(ssh_lock).clone();
                return inspect_ssh_bloat(&cfg);
            }
            let cache = {
                let store = read_unpoison(&entry.store);
                snapshot_system_bloat_from_store(&store)
            };
            Ok(inspect_system_bloat_from_cache(&cache))
        } else {
            Ok(inspect_system_bloat(None))
        }
    })
    .await
    .map_err(|e| CoreError::Other(format!("system bloat task failed: {e}")))?
}

#[tauri::command]
pub async fn get_windows_bloat(
    state: State<'_, AppState>,
    scan_id: Option<String>,
) -> CoreResult<Vec<BloatItemDto>> {
    get_system_bloat(state, scan_id).await
}

#[tauri::command]
pub fn launch_system_tool(tool: String) -> CoreResult<()> {
    let allowed = parse_allowed_system_tool(&tool)?;
    spawn_allowed_system_tool(allowed)
}

#[tauri::command]
pub fn launch_windows_tool(tool: String) -> CoreResult<()> {
    launch_system_tool(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_fixture_store() -> ScanStore {
        let mut store = ScanStore::new(r"D:\root", ScanMode::Win32);
        let root = store.root_id();
        let proj = store.add_node(root, "proj", NodeFlags::DIR, 0, 0, 100, 100, 100, 1);
        store.add_node(proj, "a.bin", NodeFlags::empty(), 1000, 4096, 100, 100, 100, 2);
        store.add_node(proj, "b.tmp", NodeFlags::empty(), 500, 4096, 110, 110, 110, 3);
        let other = store.add_node(root, "other", NodeFlags::DIR, 0, 0, 90, 90, 90, 4);
        store.add_node(other, "keep.txt", NodeFlags::empty(), 250, 4096, 90, 90, 90, 5);
        store.finalize_aggregation();
        store
    }

    #[test]
    fn normalize_path_key_strips_extended_prefixes_and_trailing_slashes() {
        assert_eq!(normalize_path_key(r"\\?\C:\Foo\Bar\"), r"c:\foo\bar");
        assert_eq!(normalize_path_key("D:/"), r"d:\");
        assert_eq!(normalize_path_key(r"\\?\UNC\server\share\dir\"), r"\\server\share\dir");
    }

    #[test]
    fn filter_spec_dto_deserializes_numeric_bitmask_flags() {
        let json = r#"{ "requiredFlags": 8, "excludedFlags": 0, "includeGlobs": ["*.rs"] }"#;
        let dto: FilterSpecDto = serde_json::from_str(json).expect("FilterSpecDto should parse u16 flags");
        let spec = dto.into_core();
        assert_eq!(spec.required_flags, NodeFlags::HIDDEN);
        assert!(spec.excluded_flags.is_empty());
        assert_eq!(spec.include_globs, vec!["*.rs"]);
    }

    #[test]
    fn app_state_registers_looks_up_and_closes_scans() {
        let state = AppState::default();
        let id = state.alloc_scan_id();
        assert_eq!(id, "scan-1");
        let token = Arc::new(ScanCancelToken::new());
        state.register_active_scan(id.clone(), Arc::clone(&token));
        let entry = Arc::new(ScanEntry {
            store: Arc::new(RwLock::new(build_fixture_store())),
            targets: vec![r"D:\root".into()],
            exclude_patterns: Vec::new(),
            elapsed_ms: AtomicU64::new(42),
            is_snapshot: false,
            ssh_config: None,
        });
        assert!(state.finish_scan_if_open(&id, &token, entry));

        assert!(state.get_scan(&id).is_ok());
        // Overlapping rescan guard rejects a second active token until the first clears.
        let rescan_tok = Arc::new(ScanCancelToken::new());
        assert!(state.try_register_active_scan(id.clone(), Arc::clone(&rescan_tok)));
        let dup_tok = Arc::new(ScanCancelToken::new());
        assert!(!state.try_register_active_scan(id.clone(), Arc::clone(&dup_tok)));
        // Dropping/clearing with a non-matching token must not clear the active rescan token.
        state.clear_active_scan_if_same(&id, &dup_tok);
        assert!(state.cancel_scan_token(&id));
        assert!(rescan_tok.is_cancelled());
        state.clear_active_scan_if_same(&id, &rescan_tok);

        assert!(state.close_scan_entry(&id));
        assert!(!token.is_cancelled());
        assert!(state.get_scan(&id).is_err());
        assert!(!state.close_scan_entry(&id));

        // Closing an in-flight scan cancels its token and prevents late re-insertion.
        let id2 = state.alloc_scan_id();
        let token2 = Arc::new(ScanCancelToken::new());
        state.register_active_scan(id2.clone(), Arc::clone(&token2));
        assert!(state.close_scan_entry(&id2));
        assert!(token2.is_cancelled());
        let late_entry = Arc::new(ScanEntry {
            store: Arc::new(RwLock::new(build_fixture_store())),
            targets: vec![r"D:\root".into()],
            exclude_patterns: Vec::new(),
            elapsed_ms: AtomicU64::new(10),
            is_snapshot: false,
            ssh_config: None,
        });
        assert!(!state.finish_scan_if_open(&id2, &token2, late_entry));
        assert!(state.get_scan(&id2).is_err());
    }

    #[test]
    fn delete_plan_dedupes_and_tombstones_only_successful_nodes() {
        let mut store = build_fixture_store();
        let root = store.root_id();
        let proj = store
            .children_of(root)
            .find(|&id| store.name(id) == "proj")
            .unwrap();
        let a_id = store
            .children_of(proj)
            .find(|&id| store.name(id) == "a.bin")
            .unwrap();
        let b_id = store
            .children_of(proj)
            .find(|&id| store.name(id) == "b.tmp")
            .unwrap();

        let plan = resolve_delete_plan(
            &store,
            &[a_id.0, a_id.0, b_id.0],
            &[r"D:\global-cache\npm".into(), r"D:\root\proj\a.bin".into()],
        );
        assert_eq!(plan.paths.len(), 3);

        let report = BatchOpReport {
            succeeded: 2,
            freed_bytes: 1000,
            bytes_processed: 1000,
            errors: vec![(r"\\?\d:\root\proj\b.tmp\".into(), "access denied".into())],
        };

        let tombstoned = tombstone_deleted_nodes(&mut store, &plan, &report);
        assert_eq!(tombstoned, vec![a_id.0]);
        assert!(store.node(a_id).is_tombstoned());
        assert!(!store.node(b_id).is_tombstoned());
        assert_eq!(store.node(root).logical_size, 750);
    }

    #[test]
    fn tombstone_skips_directory_when_descendant_path_failed() {
        let mut store = build_fixture_store();
        let root = store.root_id();
        let proj = store
            .children_of(root)
            .find(|&id| store.name(id) == "proj")
            .unwrap();
        let other = store
            .children_of(root)
            .find(|&id| store.name(id) == "other")
            .unwrap();

        let plan = resolve_delete_plan(&store, &[proj.0, other.0], &[]);
        let report = BatchOpReport {
            succeeded: 1,
            freed_bytes: 250,
            bytes_processed: 250,
            errors: vec![(r"\\?\d:\root\proj\locked.bin".into(), "access denied".into())],
        };

        let tombstoned = tombstone_deleted_nodes(&mut store, &plan, &report);
        assert_eq!(tombstoned, vec![other.0]);
        assert!(!store.node(proj).is_tombstoned());
        assert!(store.node(other).is_tombstoned());
        assert_eq!(store.node(root).logical_size, 1500);
    }

    #[test]
    fn tombstone_verifies_absence_on_disk_even_when_unlisted_in_errors() {
        let temp_dir = std::env::temp_dir();
        let root_str = temp_dir.to_string_lossy().into_owned();
        let mut store = ScanStore::new(root_str, ScanMode::Win32);
        let root = store.root_id();
        let file_name = format!("cuadisk-keep-{}.tmp", std::process::id());
        let file_path = temp_dir.join(&file_name);
        std::fs::write(&file_path, b"still here").unwrap();

        let node_id = store.add_node(root, &file_name, NodeFlags::empty(), 10, 4096, 1, 1, 1, 1);
        store.finalize_aggregation();

        let plan = resolve_delete_plan(&store, &[node_id.0], &[]);
        let report = BatchOpReport {
            succeeded: 1,
            freed_bytes: 10,
            bytes_processed: 10,
            errors: Vec::new(),
        };
        let tombstoned = tombstone_deleted_nodes(&mut store, &plan, &report);
        let _ = std::fs::remove_file(&file_path);

        assert!(tombstoned.is_empty());
        assert!(!store.node(node_id).is_tombstoned());
    }

    #[test]
    fn splice_branch_replaces_children_and_updates_ancestor_sizes() {
        let mut store = build_fixture_store();
        let root = store.root_id();
        let proj = store
            .children_of(root)
            .find(|&id| store.name(id) == "proj")
            .unwrap();

        let mut filter = FilterSpec::default();
        filter.include_globs.push("*.bin".into());
        store.apply_filter(filter).unwrap();
        assert_eq!(store.effective_sizes(root).0, 1000);

        let mut branch = ScanStore::new(r"D:\root\proj", ScanMode::Win32);
        let b_root = branch.root_id();
        branch.add_node(b_root, "new.bin", NodeFlags::empty(), 2000, 4096, 200, 200, 200, 9);
        branch.add_node(b_root, "note.txt", NodeFlags::empty(), 300, 4096, 200, 200, 200, 10);
        branch.finalize_aggregation();

        splice_branch_into_store(&mut store, proj, &branch).unwrap();
        assert_eq!(store.node(root).logical_size, 2550);
        assert_eq!(store.effective_sizes(root).0, 2000);
    }

    #[test]
    fn duplicate_hashing_runs_lock_free_after_candidate_snapshot() {
        let base = std::env::temp_dir().join(format!("cuadisk-dup-lockfree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let a = base.join("a.bin");
        let b = base.join("b.bin");
        let payload = vec![11u8; 16_384];
        std::fs::write(&a, &payload).unwrap();
        std::fs::write(&b, &payload).unwrap();

        let opts = ScanOptions {
            targets: vec![base.to_string_lossy().into_owned()],
            prefer_mft: false,
            exclude_patterns: Vec::new(),
        };
        let store = scan_targets(&opts, &ScanCancelToken::new(), |_| {}).unwrap();
        let lock = Arc::new(RwLock::new(store));

        // Acquire read lock ONLY to snapshot candidates, then drop immediately.
        let candidates = {
            let guard = read_unpoison(&lock);
            collect_duplicate_candidates(&guard, guard.root_id(), 0)
        };
        assert_eq!(candidates.len(), 2);

        // Acquiring an exclusive write lock while hashing proves no store lock is held during Stages 2-3.
        let mut _write_guard = lock.try_write().expect("store lock must be released before hashing");
        let groups =
            find_duplicates_from_candidates(candidates, &ScanCancelToken::new(), |_| {}).unwrap();
        let _ = std::fs::remove_dir_all(&base);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].node_ids.len(), 2);
    }

    #[test]
    fn owner_scan_runs_lock_free_after_candidate_snapshot() {
        let base =
            std::env::temp_dir().join(format!("cuadisk-owner-lockfree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("owned.txt"), b"owner payload").unwrap();

        let opts = ScanOptions {
            targets: vec![base.to_string_lossy().into_owned()],
            prefer_mft: false,
            exclude_patterns: Vec::new(),
        };
        let store = scan_targets(&opts, &ScanCancelToken::new(), |_| {}).unwrap();
        let lock = Arc::new(RwLock::new(store));

        let candidates = {
            let guard = read_unpoison(&lock);
            collect_owner_candidates(&guard, guard.root_id())
        };
        assert_eq!(candidates.len(), 1);

        let mut _write_guard = lock
            .try_write()
            .expect("store lock must be released before Win32 owner syscalls");
        let buckets = scan_owners_from_candidates(
            candidates,
            SizeMode::Logical,
            &ScanCancelToken::new(),
            |_| {},
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&base);

        assert_eq!(buckets.len(), 1);
        assert_eq!(buckets[0].file_count, 1);
        assert_eq!(buckets[0].logical_size, 13);
    }

    #[test]
    fn resolve_hardlink_requests_rejects_master_in_duplicates_and_cloud_offline() {
        let mut store = build_fixture_store();
        let root = store.root_id();
        let proj = store
            .children_of(root)
            .find(|&id| store.name(id) == "proj")
            .unwrap();
        let a_id = store
            .children_of(proj)
            .find(|&id| store.name(id) == "a.bin")
            .unwrap();
        let b_id = store
            .children_of(proj)
            .find(|&id| store.name(id) == "b.tmp")
            .unwrap();
        let cloud_dup_id = store.add_node(
            proj,
            "onedrive_dup.bin",
            NodeFlags::CLOUD_OFFLINE,
            1000,
            0,
            120,
            120,
            120,
            98,
        );
        let cloud_master_id = store.add_node(
            proj,
            "onedrive_master.bin",
            NodeFlags::CLOUD_OFFLINE,
            1000,
            0,
            120,
            120,
            120,
            99,
        );
        let other = store
            .children_of(root)
            .find(|&id| store.name(id) == "other")
            .unwrap();
        let c_id = store
            .children_of(other)
            .find(|&id| store.name(id) == "keep.txt")
            .unwrap();

        let (resolved, errors, total) = resolve_hardlink_requests(
            &store,
            vec![
                HardlinkGroupRequest {
                    master_node_id: a_id.0,
                    duplicate_node_ids: vec![a_id.0, b_id.0, cloud_dup_id.0],
                },
                HardlinkGroupRequest {
                    master_node_id: c_id.0,
                    duplicate_node_ids: vec![a_id.0],
                },
                HardlinkGroupRequest {
                    master_node_id: cloud_master_id.0,
                    duplicate_node_ids: vec![b_id.0],
                },
            ],
        );

        assert_eq!(resolved.len(), 1);
        assert_eq!(total, 1);
        assert_eq!(resolved[0].dups.len(), 1);
        assert_eq!(resolved[0].dups[0].0, b_id.0);
        assert_eq!(errors.len(), 4);
        assert!(errors[0].1.contains("itself"));
        assert!(errors[1].1.contains("not a valid regular file"));
        assert!(errors[2].1.contains("master"));
        assert!(errors[3].1.contains("not a valid regular file"));

        // Master node must never be marked HARDLINK_DEDUPED.
        store.mark_hardlink_deduped(b_id);
        assert!(!store.node(a_id).flags.contains(NodeFlags::HARDLINK_DEDUPED));
        assert!(store.node(b_id).flags.contains(NodeFlags::HARDLINK_DEDUPED));
    }

    #[test]
    fn bulk_move_and_verified_zip_tombstone_only_removed_nodes_in_store() {
        let base_dir = std::env::temp_dir().join(format!(
            "cuadisk-bulk-cmd-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base_dir);
        let root_dir = base_dir.join("workspace");
        let dest_dir = base_dir.join("dest");
        std::fs::create_dir_all(&root_dir).unwrap();
        std::fs::create_dir_all(&dest_dir).unwrap();

        let moved_path = root_dir.join("moved.txt");
        let skipped_path = root_dir.join("skipped.txt");
        let zipped_path = root_dir.join("zipped.txt");
        std::fs::write(&moved_path, b"12345").unwrap();
        std::fs::write(&skipped_path, b"67890").unwrap();
        std::fs::write(&zipped_path, b"abcde").unwrap();
        // Pre-create skipped.txt in dest so Skip leaves original on disk.
        std::fs::write(dest_dir.join("skipped.txt"), b"existing").unwrap();

        let mut store = ScanStore::new(root_dir.to_string_lossy().into_owned(), ScanMode::Win32);
        let root = store.root_id();
        let moved_id = store.add_node(root, "moved.txt", NodeFlags::empty(), 5, 4096, 1, 1, 1, 1);
        let skipped_id = store.add_node(root, "skipped.txt", NodeFlags::empty(), 5, 4096, 1, 1, 1, 1);
        let zipped_id = store.add_node(root, "zipped.txt", NodeFlags::empty(), 5, 4096, 1, 1, 1, 1);
        store.finalize_aggregation();

        let move_plan = resolve_delete_plan(&store, &[moved_id.0, skipped_id.0], &[]);
        let move_report = bulk_transfer(
            &move_plan.paths,
            &dest_dir.to_string_lossy(),
            true,
            &StructureMode::Flatten,
            ConflictPolicy::Skip,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(move_report.errors.is_empty());
        let moved_tombstones = tombstone_deleted_nodes(&mut store, &move_plan, &move_report);
        assert_eq!(moved_tombstones, vec![moved_id.0]);
        assert!(store.node(moved_id).is_tombstoned());
        assert!(!store.node(skipped_id).is_tombstoned());

        let zip_path = base_dir.join("archive.zip");
        let zip_plan = resolve_delete_plan(&store, &[zipped_id.0], &[]);
        let zip_report = bulk_zip(
            &zip_plan.paths,
            &zip_path.to_string_lossy(),
            &StructureMode::Flatten,
            true,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(zip_report.errors.is_empty());
        let zip_tombstones = tombstone_deleted_nodes(&mut store, &zip_plan, &zip_report);
        let _ = std::fs::remove_dir_all(&base_dir);
        assert_eq!(zip_tombstones, vec![zipped_id.0]);
        assert!(store.node(zipped_id).is_tombstoned());
        assert_eq!(store.node(root).logical_size, 5);
    }

    #[test]
    fn snapshot_prepare_and_compare_release_store_lock_before_disk_io() {
        let snap_path = std::env::temp_dir().join(format!(
            "cuadisk-snap-lockfree-{}.cdsnap",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&snap_path);
        let lock = Arc::new(RwLock::new(build_fixture_store()));

        // Hold read lock only for in-memory prepare_snapshot, then drop before disk I/O.
        let (meta, prepared) = {
            let guard = read_unpoison(&lock);
            prepare_snapshot(&guard, false)
        };
        let _write_guard = lock
            .try_write()
            .expect("store lock must be released before zstd compression & file write");
        write_prepared_snapshot(&meta, &prepared, &snap_path).unwrap();
        drop(_write_guard);

        let (loaded_meta, loaded_store) = load_snapshot(&snap_path).unwrap();
        let _ = std::fs::remove_file(&snap_path);
        let diff = {
            let guard = read_unpoison(&lock);
            compare_stores(&loaded_store, &guard)
        };
        let result = SnapshotCompareResult {
            baseline_meta: loaded_meta,
            baseline_path: snap_path.to_string_lossy().into_owned(),
            root_delta_logical: diff.root_delta_logical,
            root_delta_allocated: diff.root_delta_allocated,
            root_delta_files: diff.root_delta_files,
            top_growth: diff.top_growth(5),
            top_shrink: diff.top_shrink(5),
            removed_folders: diff.removed_folders(5),
            entries: diff.entries,
        };
        let json = serde_json::to_string(&result).unwrap();
        assert!(json.contains("baselineMeta"));
        assert!(json.contains("topGrowth"));
        assert!(json.contains("removedFolders"));
    }

    #[test]
    fn launch_windows_tool_allowlist_rejects_arbitrary_commands() {
        assert_eq!(
            parse_allowed_system_tool("cleanmgr.exe").unwrap(),
            AllowedSystemTool::Cleanmgr
        );
        assert_eq!(
            parse_allowed_system_tool("ms-settings:storagesense").unwrap(),
            AllowedSystemTool::StorageSense
        );
        assert_eq!(
            parse_allowed_system_tool("sysdm.cpl").unwrap(),
            AllowedSystemTool::SysdmCpl
        );

        for bad in [
            "",
            "cmd.exe",
            "powershell.exe",
            "cleanmgr.exe & calc.exe",
            "sysdm.cpl ",
            "ms-settings:windowsupdate",
        ] {
            let err = parse_allowed_system_tool(bad).unwrap_err();
            assert!(
                matches!(err, CoreError::InvalidInput(_)),
                "expected InvalidInput for '{bad}'"
            );
        }
    }

    #[test]
    fn windows_bloat_snapshot_releases_store_lock_before_disk_checks() {
        let mut store = ScanStore::new(r"C:\", ScanMode::NtfsMft);
        let root = store.root_id();
        store.add_node(root, "hiberfil.sys", NodeFlags::SYSTEM, 4096, 4096, 0, 0, 0, 1);
        store.finalize_aggregation();
        let lock = Arc::new(RwLock::new(store));

        let cache = {
            let guard = read_unpoison(&lock);
            cuadisk_core::snapshot_bloat_from_store(&guard)
        };
        let _write_guard = lock
            .try_write()
            .expect("store lock must be released before bloat fallback disk checks");
        let expected_key = normalize_path_key(&cache.roots.hiberfil.to_string_lossy());
        #[cfg(windows)]
        assert_eq!(expected_key, r"c:\hiberfil.sys");
        assert_eq!(cache.sizes.get(&expected_key), Some(&4096));
    }

    #[test]
    fn imported_csv_scan_entry_is_marked_snapshot_readonly_and_exports_cleanly() {
        let tmp = std::env::temp_dir().join(format!("cuadisk-cmd-csv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let csv_path = tmp.join("sample.csv");

        let store = build_fixture_store();
        export_scan(&store, store.root_id(), ExportFormat::WizTreeCsv, Some(&csv_path)).unwrap();
        let imported = import_wiztree_csv(&csv_path).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);

        let state = AppState::default();
        let scan_id = state.alloc_scan_id();
        let targets = vec![imported.root_path().to_owned()];
        let summary = build_scan_summary(&scan_id, &imported, &targets, 0, true);
        assert!(summary.is_snapshot);
        assert_eq!(summary.mode, ScanMode::ImportedCsv);
        assert_eq!(summary.total_logical_bytes, 1750);

        let entry = Arc::new(ScanEntry {
            store: Arc::new(RwLock::new(imported)),
            targets,
            exclude_patterns: Vec::new(),
            elapsed_ms: AtomicU64::new(0),
            is_snapshot: true,
            ssh_config: None,
        });
        write_unpoison(&state.scans).insert(scan_id.clone(), entry);
        assert!(state.get_scan(&scan_id).unwrap().is_snapshot);
    }

    #[test]
    fn windows_cmd_args_quoting_handles_trailing_backslashes_and_spaces() {
        let formatted = format_windows_cmd_args(&[
            "--elevated-relaunch".into(),
            r"C:\".into(),
            r"D:\My Projects\App\".into(),
        ]);
        assert_eq!(
            formatted,
            r#"--elevated-relaunch C:\ "D:\My Projects\App\\""#
        );
    }

    #[test]
    fn dev_sweeper_snapshot_releases_store_lock_before_disk_checks() {
        let mut store = ScanStore::new(r"D:\Projects", ScanMode::Win32);
        let root = store.root_id();
        let proj = store.add_node(root, "app", NodeFlags::DIR, 0, 0, 100, 100, 100, 1);
        store.add_node(proj, "package.json", NodeFlags::empty(), 128, 4096, 100, 100, 100, 2);
        let nm = store.add_node(proj, "node_modules", NodeFlags::DIR, 0, 0, 100, 100, 100, 3);
        store.add_node(nm, "a.js", NodeFlags::empty(), 4096, 4096, 100, 100, 100, 4);
        store.finalize_aggregation();
        let lock = Arc::new(RwLock::new(store));

        let snapshot = {
            let guard = read_unpoison(&lock);
            snapshot_dev_sweeper_from_store(&guard, NodeId(0), 100 + 40 * 86_400, 30, true)
        };
        let _write_guard = lock
            .try_write()
            .expect("store lock must be released before off-store cache measurement");
        assert_eq!(snapshot.items.len(), 1);
        assert_eq!(snapshot.items[0].kind, "node_modules");
    }

    #[test]
    fn normalize_path_key_handles_lowercase_unc_prefix() {
        assert_eq!(
            normalize_path_key(r"\\?\unc\Server\Share\Folder\"),
            r"\\server\share\folder"
        );
        assert_eq!(
            normalize_path_key(r"\\?\UNC\Server\Share\"),
            r"\\server\share"
        );
    }

    #[test]
    fn path_is_absent_handles_long_extended_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let mut dir = tmp.path().to_path_buf();
        while dir.to_string_lossy().len() < 265 {
            dir.push("segment_1234567890_abcdef");
        }
        let ext_dir = cuadisk_core::to_extended_path(&dir);
        std::fs::create_dir_all(&ext_dir).unwrap();
        let file = dir.join("long.txt");
        let ext_file = cuadisk_core::to_extended_path(&file);
        std::fs::write(&ext_file, b"present").unwrap();

        let file_str = file.to_string_lossy().into_owned();
        assert!(file_str.len() > 260, "expected >260 char path, got {}", file_str.len());
        assert!(!path_is_absent(&file_str));

        std::fs::remove_file(&ext_file).unwrap();
        assert!(path_is_absent(&file_str));
        let _ = std::fs::remove_dir_all(cuadisk_core::to_extended_path(tmp.path()));
    }

    #[test]
    fn active_ops_register_cancel_and_guard_cleanup_with_ptr_eq() {
        let state = AppState::default();
        let op_id = "op-test-1".to_owned();
        let tok1 = Arc::new(ScanCancelToken::new());
        state.register_active_op(op_id.clone(), Arc::clone(&tok1));
        assert!(!tok1.is_cancelled());
        assert!(state.cancel_op_token(&op_id));
        assert!(tok1.is_cancelled());

        // Replacing same op_id cancels the old token; dropping old guard must not evict new token.
        let tok2 = Arc::new(ScanCancelToken::new());
        {
            let _g1 = ActiveOpGuard {
                state: &state,
                op_id: op_id.clone(),
                token: Arc::clone(&tok1),
            };
            state.register_active_op(op_id.clone(), Arc::clone(&tok2));
        }
        assert!(!tok2.is_cancelled());
        assert!(state.cancel_op_token(&op_id));
        assert!(tok2.is_cancelled());

        {
            let _g2 = ActiveOpGuard {
                state: &state,
                op_id: op_id.clone(),
                token: Arc::clone(&tok2),
            };
        }
        assert!(!state.cancel_op_token(&op_id));
    }

    #[test]
    fn auto_baseline_saves_first_and_compares_second_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let settings_path = tmp.path().join("settings.json");
        let targets = vec![r"D:\Workspace".to_owned()];

        let mut store1 = ScanStore::new(r"D:\Workspace", ScanMode::Win32);
        let root1 = store1.root_id();
        let proj1 = store1.add_node(root1, "core47", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store1.add_node(proj1, "a.bin", NodeFlags::empty(), 1000, 4096, 0, 0, 0, 0);
        store1.finalize_aggregation();

        let first = sync_auto_baseline_inner(&settings_path, &targets, &store1).unwrap();
        assert_eq!(first.status, "savedFirst");
        assert!(first.compare_result.is_none());

        let mut store2 = ScanStore::new(r"D:\Workspace", ScanMode::Win32);
        let root2 = store2.root_id();
        let proj2 = store2.add_node(root2, "core47", NodeFlags::DIR, 0, 0, 0, 0, 0, 0);
        store2.add_node(proj2, "a.bin", NodeFlags::empty(), 1000, 4096, 0, 0, 0, 0);
        store2.add_node(proj2, "b.bin", NodeFlags::empty(), 2500, 4096, 0, 0, 0, 0);
        store2.finalize_aggregation();

        let second = sync_auto_baseline_inner(&settings_path, &targets, &store2).unwrap();
        assert_eq!(second.status, "compared");
        let cmp = second.compare_result.expect("expected compare result on 2nd scan");
        assert_eq!(cmp.root_delta_logical, 2500);
        assert_eq!(cmp.root_delta_allocated, 4096);
    }

    #[test]
    fn parse_allowed_system_tool_accepts_windows_and_macos_allowlists() {
        assert_eq!(
            parse_allowed_system_tool("cleanmgr.exe").unwrap(),
            AllowedSystemTool::Cleanmgr
        );
        assert_eq!(
            parse_allowed_system_tool("ms-settings:storagesense").unwrap(),
            AllowedSystemTool::StorageSense
        );
        assert_eq!(
            parse_allowed_system_tool("sysdm.cpl").unwrap(),
            AllowedSystemTool::SysdmCpl
        );
        assert_eq!(
            parse_allowed_system_tool("macos-storage-settings").unwrap(),
            AllowedSystemTool::MacosStorageSettings
        );
        assert_eq!(
            parse_allowed_system_tool("macos-fda-settings").unwrap(),
            AllowedSystemTool::MacosFdaSettings
        );
        assert_eq!(
            AllowedSystemTool::Cleanmgr.windows_shell_target(),
            Some("cleanmgr.exe")
        );
        assert_eq!(
            AllowedSystemTool::StorageSense.windows_shell_target(),
            Some("ms-settings:storagesense")
        );
        assert_eq!(
            AllowedSystemTool::SysdmCpl.windows_shell_target(),
            Some("sysdm.cpl")
        );
        assert_eq!(
            AllowedSystemTool::MacosStorageSettings.windows_shell_target(),
            None
        );
        assert_eq!(
            AllowedSystemTool::MacosStorageSettings.macos_open_url(),
            Some("x-apple.systempreferences:com.apple.settings.Storage")
        );
        assert_eq!(
            AllowedSystemTool::MacosFdaSettings.macos_open_url(),
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
        );
        assert_eq!(AllowedSystemTool::Cleanmgr.macos_open_url(), None);

        for bad in [
            "",
            "sh -c rm",
            "/bin/bash",
            "cmd.exe",
            "powershell.exe",
            "cleanmgr.exe & calc.exe",
            "sysdm.cpl ",
            "ms-settings:windowsupdate",
            "x-apple.systempreferences:com.apple.settings.Storage",
        ] {
            let err = parse_allowed_system_tool(bad).unwrap_err();
            assert!(
                matches!(err, CoreError::InvalidInput(_)),
                "expected InvalidInput for '{bad}'"
            );
        }
    }

    #[test]
    fn get_platform_capabilities_returns_valid_os_profile() {
        let caps = get_platform_capabilities();
        #[cfg(windows)]
        {
            assert_eq!(caps.path_separator, "\\");
            assert!(caps.supports_system_bloat);
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(caps.path_separator, "/");
            assert!(caps.supports_system_bloat);
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            assert_eq!(caps.path_separator, "/");
            assert!(!caps.supports_system_bloat);
        }
    }

    #[test]
    fn app_state_cancel_all_active_cancels_all_inflight_work() {
        let state = AppState::default();
        let scan_tok = Arc::new(ScanCancelToken::new());
        let dup_tok = Arc::new(ScanCancelToken::new());
        let owner_tok = Arc::new(ScanCancelToken::new());
        let op_tok = Arc::new(ScanCancelToken::new());

        state.register_active_scan("scan-1".into(), Arc::clone(&scan_tok));
        state.register_active_dup_scan("scan-1".into(), Arc::clone(&dup_tok));
        state.register_active_owner_scan("scan-1".into(), Arc::clone(&owner_tok));
        state.register_active_op("op-1".into(), Arc::clone(&op_tok));

        state.cancel_all_active();

        assert!(scan_tok.is_cancelled());
        assert!(dup_tok.is_cancelled());
        assert!(owner_tok.is_cancelled());
        assert!(op_tok.is_cancelled());
    }

    #[test]
    fn normalize_path_key_preserves_posix_paths_and_root() {
        assert_eq!(normalize_path_key("/"), "/");
        assert_eq!(normalize_path_key("///"), "/");
        assert_eq!(normalize_path_key(" /Users//Alice/ "), "/users/alice");
        assert_eq!(
            normalize_path_key("/Users/Alice/Documents/Report.pdf"),
            "/users/alice/documents/report.pdf"
        );
        // Existing Windows drive & UNC behavior remains intact.
        assert_eq!(normalize_path_key(r"C:\"), r"c:\");
        assert_eq!(normalize_path_key(r"\\?\C:\Users\Alice\"), r"c:\users\alice");
        assert_eq!(
            normalize_path_key(r"\\?\UNC\Server\Share\Folder\"),
            r"\\server\share\folder"
        );
    }

    #[test]
    fn has_failed_error_for_key_matches_posix_descendants_without_false_positives() {
        let failed = vec![
            normalize_path_key("/Users/Alice/dir/file.txt"),
            normalize_path_key("/Users/Alice/dir2/other.txt"),
        ];

        assert!(has_failed_error_for_key(
            &normalize_path_key("/Users/Alice/dir/file.txt"),
            &failed
        ));
        assert!(has_failed_error_for_key(
            &normalize_path_key("/Users/Alice/dir/"),
            &failed
        ));
        assert!(has_failed_error_for_key(
            &normalize_path_key("/"),
            &failed
        ));
        // Must not match sibling directory sharing prefix ("dir" vs "dir2" or "di").
        assert!(!has_failed_error_for_key(
            &normalize_path_key("/Users/Alice/di"),
            &failed
        ));
        assert!(!has_failed_error_for_key(
            &normalize_path_key("/Users/Bob"),
            &failed
        ));
        // Empty key must never match anything.
        assert!(!has_failed_error_for_key("", &failed));
        // POSIX root must not match Windows failed keys.
        let win_failed = vec![normalize_path_key(r"C:\Temp\locked.bin")];
        assert!(!has_failed_error_for_key("/", &win_failed));
        assert!(has_failed_error_for_key(r"c:\temp", &win_failed));
        assert!(!has_failed_error_for_key(r"c:\tem", &win_failed));
    }
}
