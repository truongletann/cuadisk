use thiserror::Error;

pub mod bloat;
pub mod drives;
pub mod duplicates;
pub mod explorer_menu;
pub mod export;
pub mod file_ops;
pub mod filter;
pub mod owners;
pub mod platform;
pub mod query;
pub mod scanner;
pub mod settings;
pub mod snapshot;
pub mod store;
pub mod sweeper;

pub use bloat::{
    inspect_bloat_from_cache, inspect_bloat_layout, inspect_system_bloat,
    inspect_system_bloat_from_cache, inspect_windows_bloat, snapshot_bloat_from_store,
    snapshot_system_bloat_from_store, BloatAction, BloatItemDto, BloatRoots, StoreBloatCache,
    SystemBloatCache,
};
pub use drives::{list_drives, DriveInfo};
pub use duplicates::{
    collect_duplicate_candidates, deduplicate_hardlink, deduplicate_hardlink_detailed,
    find_duplicates, find_duplicates_from_candidates, smart_select, DuplicateCandidate,
    DuplicateGroup, DuplicateProgress, HardlinkBatchOutcome, SmartSelectRule,
};
pub use explorer_menu::{
    explorer_menu_entries, is_explorer_context_menu_enabled, set_explorer_context_menu,
    ExplorerMenuEntry,
};
pub use export::{export_scan, import_wiztree_csv, ExportFormat, JsonExportDocument, JsonExportItem};
pub use file_ops::{
    bulk_transfer, bulk_zip, delete_paths, open_in_explorer, open_terminal_at,
    show_properties_dialog, BatchOpReport, ConflictPolicy, DeleteMode, StructureMode,
};
pub use filter::{DateField, FilterOverlay, FilterSpec};
pub use owners::{
    collect_owner_candidates, scan_owners, scan_owners_from_candidates, OwnerBucketDto,
    OwnerCandidate, OwnerProgress,
};
pub use platform::{
    check_disk_access, current_platform_capabilities, open_disk_access_settings, DedupStrategy,
    DiskAccessStatus, ElevationModel, PlatformCapabilities, PlatformOs, TitlebarStyle,
};
pub use query::{
    classify_extension, classify_extension_with_overrides, compute_charts, compute_treemap,
    get_age_distribution, get_extensions_summary, get_file_view, get_nodes_by_ids,
    get_tree_children, search_nodes, search_nodes_with_preset, AgeBucketDto, ChartSliceDto,
    ExtensionBucketDto, NodeRowDto, PageResult, SearchPreset, SizeMode, SortColumn, SortDir,
    TreemapRectDto,
};
pub use scanner::{
    scan_targets, strip_extended_prefix, to_extended_path, ScanCancelToken, ScanOptions,
    ScanProgress, TopChildPreview,
};
pub use scanner::ssh::{
    delete_ssh_paths, inspect_ssh_bloat, is_protected_linux_path, list_ssh_config_hosts,
    open_ssh_terminal, parse_ssh_config, scan_ssh_target, validate_ssh_config, SshConfigHost,
    SshTargetConfig,
};
pub use settings::{
    is_portable_mode, load_settings, resolve_settings_path, save_settings, AppSettings,
    PORTABLE_MARKER_FILE, SETTINGS_FILE_NAME,
};
pub use snapshot::{
    compare_stores, load_snapshot, prepare_snapshot, save_snapshot, write_prepared_snapshot,
    DiffStatus, FolderDeltaDto, SnapshotDiff, SnapshotMeta, COMPACT_MIN_FILE_BYTES,
    SNAPSHOT_MAGIC, SNAPSHOT_VERSION,
};
pub use store::{ExtensionId, ExtensionTable, NameSpan, Node, NodeFlags, NodeId, ScanMode, ScanStore};
pub use sweeper::{
    find_dev_artifacts, measure_off_store_global_caches, snapshot_dev_sweeper_from_store,
    DevArtifactDto, DevSweeperSnapshot,
};

pub const APP_NAME: &str = "cuadisk";

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("access denied: {0}")]
    AccessDenied(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("operation cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

impl serde::Serialize for CoreError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type CoreResult<T> = Result<T, CoreError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_exposes_version_and_error() {
        assert_eq!(APP_NAME, "cuadisk");
        let err = CoreError::NotFound("x".into());
        assert!(err.to_string().contains("x"));
    }

    #[test]
    fn core_error_implements_serialize_and_result_alias() {
        fn assert_serialize<T: serde::Serialize>() {}
        assert_serialize::<CoreError>();

        let ok: CoreResult<&str> = Ok(APP_NAME);
        assert_eq!(ok.unwrap(), "cuadisk");
    }
}
