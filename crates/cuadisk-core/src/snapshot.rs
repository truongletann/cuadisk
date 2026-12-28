use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::scanner::to_extended_path;
use crate::store::{NodeId, ScanMode, ScanStore};
use crate::{CoreError, CoreResult};

pub const SNAPSHOT_MAGIC: [u8; 4] = *b"CDSN";
pub const SNAPSHOT_VERSION: u16 = 1;
pub const COMPACT_MIN_FILE_BYTES: u64 = 1_048_576;
const MAX_DECOMPRESSED_BYTES: usize = 512 * 1024 * 1024;
const ZSTD_LEVEL: i32 = 3;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotMeta {
    pub version: u16,
    pub root_path: String,
    pub created_at_secs: i64,
    pub scan_mode: ScanMode,
    pub total_logical: u64,
    pub total_allocated: u64,
    pub include_all_files: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffStatus {
    New,
    Removed,
    Grown,
    Shrunk,
    Unchanged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDeltaDto {
    pub path: String,
    pub full_path: String,
    pub node_id: Option<u32>,
    pub delta_logical: i64,
    pub delta_allocated: i64,
    pub delta_files: i64,
    pub status: DiffStatus,
}

#[derive(Debug, Clone, Default)]
pub struct SnapshotDiff {
    pub root_delta_logical: i64,
    pub root_delta_allocated: i64,
    pub root_delta_files: i64,
    pub entries: HashMap<String, FolderDeltaDto>,
    by_rel_path: HashMap<String, FolderDeltaDto>,
    removed: Vec<FolderDeltaDto>,
}

impl SnapshotDiff {
    pub fn status_for(&self, rel_path: &str) -> Option<DiffStatus> {
        let key = normalize_rel_path(rel_path);
        self.by_rel_path.get(&key).map(|d| d.status)
    }

    pub fn top_growth(&self, limit: usize) -> Vec<FolderDeltaDto> {
        if limit == 0 {
            return Vec::new();
        }
        let mut items: Vec<FolderDeltaDto> = self
            .by_rel_path
            .iter()
            .filter(|(rel, d)| {
                !rel.is_empty()
                    && matches!(d.status, DiffStatus::Grown | DiffStatus::New)
                    && (d.delta_logical > 0 || d.delta_allocated > 0)
            })
            .map(|(_, d)| d.clone())
            .collect();
        items.sort_by(|a, b| {
            b.delta_logical
                .cmp(&a.delta_logical)
                .then_with(|| b.delta_allocated.cmp(&a.delta_allocated))
                .then_with(|| rel_depth(&a.path).cmp(&rel_depth(&b.path)))
                .then_with(|| a.path.cmp(&b.path))
        });
        items.truncate(limit);
        items
    }

    pub fn top_shrink(&self, limit: usize) -> Vec<FolderDeltaDto> {
        if limit == 0 {
            return Vec::new();
        }
        let mut items: Vec<FolderDeltaDto> = self
            .by_rel_path
            .iter()
            .filter(|(rel, d)| {
                !rel.is_empty()
                    && matches!(d.status, DiffStatus::Shrunk | DiffStatus::Removed)
                    && (d.delta_logical < 0 || d.delta_allocated < 0)
            })
            .map(|(_, d)| d.clone())
            .collect();
        items.sort_by(|a, b| {
            a.delta_logical
                .cmp(&b.delta_logical)
                .then_with(|| a.delta_allocated.cmp(&b.delta_allocated))
                .then_with(|| rel_depth(&a.path).cmp(&rel_depth(&b.path)))
                .then_with(|| a.path.cmp(&b.path))
        });
        items.truncate(limit);
        items
    }

    pub fn removed_folders(&self, limit: usize) -> Vec<FolderDeltaDto> {
        if limit == 0 {
            return Vec::new();
        }
        let mut items = self.removed.clone();
        items.sort_by(|a, b| {
            a.delta_logical
                .cmp(&b.delta_logical)
                .then_with(|| a.delta_allocated.cmp(&b.delta_allocated))
                .then_with(|| rel_depth(&a.path).cmp(&rel_depth(&b.path)))
                .then_with(|| a.path.cmp(&b.path))
        });
        items.truncate(limit);
        items
    }
}

#[derive(Serialize, Deserialize)]
struct SnapshotPayload {
    meta: SnapshotMeta,
    store: ScanStore,
}

fn current_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn prepare_snapshot(store: &ScanStore, include_all_files: bool) -> (SnapshotMeta, ScanStore) {
    let min_file_size = if include_all_files {
        None
    } else {
        Some(COMPACT_MIN_FILE_BYTES)
    };
    let compact_store = store.compact_copy(min_file_size);
    let root = compact_store.node(compact_store.root_id());
    let meta = SnapshotMeta {
        version: SNAPSHOT_VERSION,
        root_path: compact_store.root_path().to_owned(),
        created_at_secs: current_epoch_secs(),
        scan_mode: compact_store.scan_mode(),
        total_logical: root.logical_size,
        total_allocated: root.allocated_size,
        include_all_files,
    };
    (meta, compact_store)
}

pub fn write_prepared_snapshot(
    meta: &SnapshotMeta,
    prepared_store: &ScanStore,
    dest: &Path,
) -> CoreResult<()> {
    let payload = SnapshotPayload {
        meta: meta.clone(),
        store: prepared_store.clone(),
    };
    let encoded = postcard::to_allocvec(&payload)
        .map_err(|e| CoreError::Other(format!("failed to encode snapshot: {e}")))?;

    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(to_extended_path(parent))?;
        }
    }

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("snapshot.cdsnap");
    let tmp_path = dest.with_file_name(format!("{base_name}.{}.{seq}.tmp", std::process::id()));
    let ext_tmp = to_extended_path(&tmp_path);
    let ext_dest = to_extended_path(dest);

    let write_res = (|| -> CoreResult<()> {
        let file = File::create(&ext_tmp)?;
        let mut writer = BufWriter::new(file);
        writer.write_all(&SNAPSHOT_MAGIC)?;
        writer.write_all(&SNAPSHOT_VERSION.to_le_bytes())?;
        {
            let mut encoder = zstd::stream::write::Encoder::new(&mut writer, ZSTD_LEVEL)
                .map_err(|e| CoreError::Other(format!("failed to create zstd encoder: {e}")))?;
            encoder.write_all(&encoded)?;
            encoder
                .finish()
                .map_err(|e| CoreError::Other(format!("failed to finish zstd stream: {e}")))?;
        }
        writer.flush()?;
        let file = writer
            .into_inner()
            .map_err(|e| CoreError::Io(e.into_error()))?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&ext_tmp);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&ext_tmp, &ext_dest) {
        let _ = std::fs::remove_file(&ext_tmp);
        return Err(CoreError::Io(err));
    }

    Ok(())
}

pub fn save_snapshot(
    store: &ScanStore,
    dest: &Path,
    include_all_files: bool,
) -> CoreResult<SnapshotMeta> {
    let (meta, prepared_store) = prepare_snapshot(store, include_all_files);
    write_prepared_snapshot(&meta, &prepared_store, dest)?;
    Ok(meta)
}

pub fn load_snapshot(src: &Path) -> CoreResult<(SnapshotMeta, ScanStore)> {
    let file = File::open(to_extended_path(src))?;
    let mut reader = BufReader::new(file);

    let mut header = [0u8; 6];
    if let Err(err) = reader.read_exact(&mut header) {
        return Err(CoreError::InvalidInput(format!(
            "invalid snapshot header: {err}"
        )));
    }
    if header[0..4] != SNAPSHOT_MAGIC {
        return Err(CoreError::InvalidInput(
            "invalid snapshot file: bad magic bytes".into(),
        ));
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version != SNAPSHOT_VERSION {
        return Err(CoreError::InvalidInput(format!(
            "unsupported snapshot version: {version}"
        )));
    }

    let decoder = zstd::stream::read::Decoder::new(reader).map_err(|e| {
        CoreError::InvalidInput(format!("corrupt snapshot compression header: {e}"))
    })?;
    let mut limited = decoder.take((MAX_DECOMPRESSED_BYTES as u64) + 1);
    let mut decompressed = Vec::new();
    limited
        .read_to_end(&mut decompressed)
        .map_err(|e| CoreError::InvalidInput(format!("corrupt snapshot payload: {e}")))?;
    if decompressed.len() > MAX_DECOMPRESSED_BYTES {
        return Err(CoreError::InvalidInput(
            "snapshot payload exceeds maximum allowed size".into(),
        ));
    }

    let payload: SnapshotPayload = postcard::from_bytes(&decompressed)
        .map_err(|e| CoreError::InvalidInput(format!("corrupt snapshot data: {e}")))?;
    if payload.meta.version != SNAPSHOT_VERSION {
        return Err(CoreError::InvalidInput(format!(
            "mismatched snapshot metadata version: {}",
            payload.meta.version
        )));
    }
    payload.store.validate_integrity()?;

    Ok((payload.meta, payload.store))
}

#[derive(Clone)]
struct FolderRecord {
    norm_rel: String,
    display_rel: String,
    full_path: String,
    node_id: u32,
    logical_size: u64,
    allocated_size: u64,
    file_count: u64,
}

fn normalize_rel_path(raw: &str) -> String {
    let mut s = raw.trim().replace('/', "\\");
    while let Some(rest) = s.strip_prefix(".\\") {
        s = rest.to_owned();
    }
    s.trim_matches('\\').to_lowercase()
}

fn rel_depth(rel: &str) -> usize {
    if rel.is_empty() {
        0
    } else {
        rel.matches('\\').count() + 1
    }
}

fn folder_display_rel(store: &ScanStore, id: NodeId) -> String {
    if id == store.root_id() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut cur = id;
    while cur.is_some() && cur != store.root_id() {
        parts.push(store.name(cur));
        cur = store.node(cur).parent;
    }
    parts.reverse();
    let mut out = String::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 && !out.ends_with(['\\', '/']) {
            out.push('\\');
        }
        out.push_str(part);
    }
    out
}

fn collect_folders(store: &ScanStore) -> Vec<FolderRecord> {
    if store.is_empty() || store.node(store.root_id()).is_tombstoned() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut stack = vec![store.root_id()];
    while let Some(id) = stack.pop() {
        let node = store.node(id);
        if node.is_tombstoned() || !node.is_dir() {
            continue;
        }
        let display_rel = folder_display_rel(store, id);
        let norm_rel = normalize_rel_path(&display_rel);
        out.push(FolderRecord {
            norm_rel,
            display_rel,
            full_path: store.node_path(id),
            node_id: id.0,
            logical_size: node.logical_size,
            allocated_size: node.allocated_size,
            file_count: node.file_count as u64,
        });

        let children: Vec<NodeId> = store
            .children_of(id)
            .filter(|&cid| store.node(cid).is_dir())
            .collect();
        for &cid in children.iter().rev() {
            stack.push(cid);
        }
    }
    out
}

#[inline]
fn u64_to_i64_sat(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

#[inline]
fn neg_u64_to_i64_sat(v: u64) -> i64 {
    if v >= i64::MAX as u64 {
        -i64::MAX
    } else {
        -(v as i64)
    }
}

#[inline]
fn signed_diff(curr: u64, base: u64) -> i64 {
    if curr >= base {
        u64_to_i64_sat(curr - base)
    } else {
        neg_u64_to_i64_sat(base - curr)
    }
}

pub fn compare_stores(baseline: &ScanStore, current: &ScanStore) -> SnapshotDiff {
    let base_records = collect_folders(baseline);
    let curr_records = collect_folders(current);

    let mut base_map: HashMap<String, FolderRecord> = HashMap::with_capacity(base_records.len());
    for rec in base_records {
        base_map.entry(rec.norm_rel.clone()).or_insert(rec);
    }

    let mut diff = SnapshotDiff::default();
    let mut seen_base: HashSet<String> = HashSet::with_capacity(base_map.len());

    for curr in curr_records {
        let (delta_logical, delta_allocated, delta_files, status) =
            if let Some(base) = base_map.get(&curr.norm_rel) {
                seen_base.insert(curr.norm_rel.clone());
                let dl = signed_diff(curr.logical_size, base.logical_size);
                let da = signed_diff(curr.allocated_size, base.allocated_size);
                let df = signed_diff(curr.file_count, base.file_count);
                let st = if dl > 0 || (dl == 0 && (da > 0 || (da == 0 && df > 0))) {
                    DiffStatus::Grown
                } else if dl < 0 || da < 0 || df < 0 {
                    DiffStatus::Shrunk
                } else {
                    DiffStatus::Unchanged
                };
                (dl, da, df, st)
            } else {
                (
                    u64_to_i64_sat(curr.logical_size),
                    u64_to_i64_sat(curr.allocated_size),
                    u64_to_i64_sat(curr.file_count),
                    DiffStatus::New,
                )
            };

        if curr.norm_rel.is_empty() {
            diff.root_delta_logical = delta_logical;
            diff.root_delta_allocated = delta_allocated;
            diff.root_delta_files = delta_files;
        }

        let dto = FolderDeltaDto {
            path: curr.display_rel,
            full_path: curr.full_path.clone(),
            node_id: Some(curr.node_id),
            delta_logical,
            delta_allocated,
            delta_files,
            status,
        };
        diff.entries.insert(curr.full_path, dto.clone());
        diff.by_rel_path.entry(curr.norm_rel).or_insert(dto);
    }

    for (norm_rel, base) in base_map {
        if seen_base.contains(&norm_rel) || norm_rel.is_empty() {
            continue;
        }
        let dto = FolderDeltaDto {
            path: base.display_rel,
            full_path: base.full_path,
            node_id: None,
            delta_logical: neg_u64_to_i64_sat(base.logical_size),
            delta_allocated: neg_u64_to_i64_sat(base.allocated_size),
            delta_files: neg_u64_to_i64_sat(base.file_count),
            status: DiffStatus::Removed,
        };
        diff.removed.push(dto.clone());
        diff.by_rel_path.insert(norm_rel, dto);
    }

    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::NodeFlags;

    fn build_snapshot_store_v1() -> ScanStore {
        let mut store = ScanStore::new(r"D:\work", ScanMode::Win32);
        let root = store.root_id();
        let a = store.add_node(root, "A", NodeFlags::DIR, 0, 0, 100, 100, 100, 1);
        store.add_node(a, "a1.bin", NodeFlags::empty(), 1_048_576, 1_048_576, 100, 100, 100, 2);
        let b = store.add_node(root, "B", NodeFlags::DIR, 0, 0, 100, 100, 100, 3);
        store.add_node(b, "b1.bin", NodeFlags::empty(), 524_288, 524_288, 100, 100, 100, 4);
        let keep = store.add_node(root, "Keep", NodeFlags::DIR, 0, 0, 100, 100, 100, 5);
        store.add_node(keep, "k.txt", NodeFlags::empty(), 2_048, 4_096, 100, 100, 100, 6);
        store.finalize_aggregation();
        store
    }

    fn build_snapshot_store_v2() -> ScanStore {
        let mut store = ScanStore::new(r"D:\work", ScanMode::Win32);
        let root = store.root_id();
        let a = store.add_node(root, "A", NodeFlags::DIR, 0, 0, 200, 200, 200, 1);
        store.add_node(a, "a1.bin", NodeFlags::empty(), 1_048_576, 1_048_576, 100, 100, 100, 2);
        store.add_node(a, "a2.bin", NodeFlags::empty(), 2_097_152, 2_097_152, 200, 200, 200, 7);
        let c = store.add_node(root, "C", NodeFlags::DIR, 0, 0, 200, 200, 200, 8);
        store.add_node(c, "c1.bin", NodeFlags::empty(), 1_024, 4_096, 200, 200, 200, 9);
        let keep = store.add_node(root, "Keep", NodeFlags::DIR, 0, 0, 100, 100, 100, 5);
        store.add_node(keep, "k.txt", NodeFlags::empty(), 2_048, 4_096, 100, 100, 100, 6);
        store.finalize_aggregation();
        store
    }

    #[test]
    fn snapshot_roundtrip_and_diff_detects_growth_and_removals() {
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("base.cdsnap");
        let base = build_snapshot_store_v1();
        let curr = build_snapshot_store_v2(); // folder A grew +2MB, folder B removed, folder C added
        save_snapshot(&base, &snap_path, true).unwrap();
        let (_meta, loaded) = load_snapshot(&snap_path).unwrap();
        let diff = compare_stores(&loaded, &curr);
        assert_eq!(diff.status_for("A"), Some(DiffStatus::Grown));
        assert_eq!(diff.status_for("B"), Some(DiffStatus::Removed));
        assert_eq!(diff.status_for("C"), Some(DiffStatus::New));
        assert_eq!(diff.status_for("Keep"), Some(DiffStatus::Unchanged));
        assert_eq!(diff.top_growth(5)[0].path, "A");
    }

    #[test]
    fn compact_snapshot_omits_small_files_while_preserving_exact_folder_totals() {
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("compact.cdsnap");
        let mut store = ScanStore::new(r"D:\work", ScanMode::Win32);
        let root = store.root_id();
        let sub = store.add_node(root, "logs", NodeFlags::DIR, 0, 0, 100, 100, 100, 1);
        for i in 0..10 {
            store.add_node(
                sub,
                &format!("tiny_{i}.log"),
                NodeFlags::empty(),
                50_000,
                53_248,
                100,
                100,
                100,
                10 + i,
            );
        }
        store.add_node(
            sub,
            "huge.bin",
            NodeFlags::empty(),
            2_000_000,
            2_002_944,
            100,
            100,
            100,
            99,
        );
        store.finalize_aggregation();

        let meta = save_snapshot(&store, &snap_path, false).unwrap();
        assert!(!meta.include_all_files);
        assert_eq!(meta.total_logical, 2_500_000);

        let (_loaded_meta, loaded) = load_snapshot(&snap_path).unwrap();
        let loaded_sub = loaded
            .children_of(loaded.root_id())
            .find(|&id| loaded.name(id) == "logs")
            .expect("directory must be preserved");
        assert_eq!(loaded.node(loaded_sub).logical_size, 2_500_000);
        assert_eq!(loaded.node(loaded_sub).file_count, 11);
        let kept_files: Vec<_> = loaded
            .children_of(loaded_sub)
            .map(|id| loaded.name(id).to_owned())
            .collect();
        assert_eq!(kept_files, vec!["huge.bin".to_owned()]);

        let diff = compare_stores(&loaded, &store);
        assert_eq!(diff.status_for("logs"), Some(DiffStatus::Unchanged));
    }

    #[test]
    fn load_snapshot_rejects_corrupt_magic_version_and_truncated_payload() {
        let tmp = tempfile::tempdir().unwrap();

        let bad_magic = tmp.path().join("bad_magic.cdsnap");
        std::fs::write(&bad_magic, b"NOPE\x01\x00payload").unwrap();
        assert!(matches!(load_snapshot(&bad_magic), Err(CoreError::InvalidInput(_))));

        let bad_ver = tmp.path().join("bad_ver.cdsnap");
        std::fs::write(&bad_ver, b"CDSN\x63\x00payload").unwrap();
        assert!(matches!(load_snapshot(&bad_ver), Err(CoreError::InvalidInput(_))));

        let truncated = tmp.path().join("truncated.cdsnap");
        std::fs::write(&truncated, b"CDS").unwrap();
        assert!(matches!(load_snapshot(&truncated), Err(CoreError::InvalidInput(_))));

        let bad_zstd = tmp.path().join("bad_zstd.cdsnap");
        std::fs::write(&bad_zstd, b"CDSN\x01\x00not_valid_zstd").unwrap();
        assert!(matches!(load_snapshot(&bad_zstd), Err(CoreError::InvalidInput(_))));
    }

    #[test]
    fn compare_stores_matches_case_insensitively_and_tracks_shrink() {
        let mut base = ScanStore::new(r"D:\Projects", ScanMode::Win32);
        let b_root = base.root_id();
        let dir_b = base.add_node(b_root, "Cache", NodeFlags::DIR, 0, 0, 10, 10, 10, 1);
        base.add_node(dir_b, "big.dat", NodeFlags::empty(), 5_000_000, 5_000_000, 10, 10, 10, 2);
        base.finalize_aggregation();

        let mut curr = ScanStore::new(r"E:\Mirror", ScanMode::Win32);
        let c_root = curr.root_id();
        let dir_c = curr.add_node(c_root, "cache", NodeFlags::DIR, 0, 0, 20, 20, 20, 1);
        curr.add_node(dir_c, "big.dat", NodeFlags::empty(), 1_000_000, 1_000_000, 20, 20, 20, 2);
        curr.finalize_aggregation();

        let diff = compare_stores(&base, &curr);
        assert_eq!(diff.status_for("CACHE"), Some(DiffStatus::Shrunk));
        let shrink = diff.top_shrink(5);
        assert_eq!(shrink.len(), 1);
        assert_eq!(shrink[0].delta_logical, -4_000_000);
        assert!(diff.entries.contains_key(r"E:\Mirror\cache"));
    }

    #[test]
    fn full_snapshot_omits_tombstoned_nodes_and_preserves_remaining_files() {
        let tmp = tempfile::tempdir().unwrap();
        let snap_path = tmp.path().join("full.cdsnap");
        let mut store = build_snapshot_store_v1();
        let b = store
            .children_of(store.root_id())
            .find(|&id| store.name(id) == "B")
            .unwrap();
        store.tombstone_subtree(b);

        let meta = save_snapshot(&store, &snap_path, true).unwrap();
        assert!(meta.include_all_files);
        let (_meta, loaded) = load_snapshot(&snap_path).unwrap();
        assert!(loaded
            .children_of(loaded.root_id())
            .all(|id| loaded.name(id) != "B"));
        let keep = loaded
            .children_of(loaded.root_id())
            .find(|&id| loaded.name(id) == "Keep")
            .unwrap();
        assert_eq!(loaded.children_of(keep).count(), 1);
        assert_eq!(loaded.node(loaded.root_id()).logical_size, 1_050_624);
    }

    #[test]
    fn snapshot_dtos_serialize_with_camel_case_keys() {
        let meta = SnapshotMeta {
            version: SNAPSHOT_VERSION,
            root_path: r"D:\work".into(),
            created_at_secs: 1_730_000_000,
            scan_mode: ScanMode::Win32,
            total_logical: 100,
            total_allocated: 128,
            include_all_files: false,
        };
        let meta_json = serde_json::to_string(&meta).unwrap();
        assert!(meta_json.contains("rootPath"));
        assert!(meta_json.contains("createdAtSecs"));
        assert!(meta_json.contains("scanMode"));
        assert!(meta_json.contains("totalLogical"));
        assert!(meta_json.contains("totalAllocated"));
        assert!(meta_json.contains("includeAllFiles"));

        let delta = FolderDeltaDto {
            path: "A".into(),
            full_path: r"D:\work\A".into(),
            node_id: Some(1),
            delta_logical: 1024,
            delta_allocated: 4096,
            delta_files: 2,
            status: DiffStatus::Grown,
        };
        let delta_json = serde_json::to_string(&delta).unwrap();
        assert!(delta_json.contains("fullPath"));
        assert!(delta_json.contains("nodeId"));
        assert!(delta_json.contains("deltaLogical"));
        assert!(delta_json.contains("deltaAllocated"));
        assert!(delta_json.contains("deltaFiles"));
        assert!(delta_json.contains("\"grown\""));
    }
}
