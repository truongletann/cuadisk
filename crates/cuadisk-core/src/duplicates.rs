use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::file_ops::BatchOpReport;
use crate::scanner::{strip_extended_prefix, to_extended_path, ScanCancelToken};
use crate::store::{NodeFlags, NodeId, ScanMode, ScanStore};
use crate::{CoreError, CoreResult};

const PARTIAL_CHUNK_BYTES: usize = 4096;
const PARTIAL_FULL_THRESHOLD: u64 = (PARTIAL_CHUNK_BYTES * 2) as u64;
const STREAM_BUF_BYTES: usize = 64 * 1024;
const PROGRESS_INTERVAL: usize = 16;

#[cfg(windows)]
static TEMP_LINK_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub hash_hex: String,
    pub file_size: u64,
    pub node_ids: Vec<NodeId>,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateProgress {
    pub stage: u8,
    pub processed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "rule", content = "folder", rename_all = "camelCase")]
pub enum SmartSelectRule {
    KeepNewest,
    KeepOldest,
    KeepShortestPath,
    KeepInFolder(String),
}

#[derive(Debug, Default)]
pub struct HardlinkBatchOutcome {
    pub report: BatchOpReport,
    pub succeeded_paths: Vec<String>,
    pub already_linked_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateCandidate {
    pub node_id: NodeId,
    pub path: String,
    pub file_size: u64,
    pub mtime_secs: i64,
}

fn normalize_path_cmp(raw: &str) -> String {
    strip_extended_prefix(raw.trim())
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn volume_key_for_path(raw: &str) -> String {
    let clean = normalize_path_cmp(raw);
    let bytes = clean.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return clean[..2].to_owned();
    }
    if let Some(rest) = clean.strip_prefix("\\\\") {
        let mut parts = rest.split('\\');
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            if !server.is_empty() && !share.is_empty() {
                return format!("\\\\{server}\\{share}");
            }
        }
    }
    clean
}

fn emit_throttled(
    on_progress: &(impl Fn(DuplicateProgress) + Sync),
    stage: u8,
    processed: usize,
    total: usize,
) {
    if processed == 1 || processed == total || processed % PROGRESS_INTERVAL == 0 {
        on_progress(DuplicateProgress {
            stage,
            processed,
            total,
        });
    }
}

pub fn collect_duplicate_candidates(
    store: &ScanStore,
    scope: NodeId,
    min_size: u64,
) -> Vec<DuplicateCandidate> {
    if scope.is_none() || scope.index() >= store.len() {
        return Vec::new();
    }

    let root = store.root_id();
    let is_combined = store.scan_mode() == ScanMode::Combined;
    // APFS and POSIX walkers already deduplicate hardlinks accurately by full (st_dev, st_ino)
    // and mark duplicates with `NodeFlags::HARDLINK_DEDUPED`. Skipping the secondary
    // `(default_volume, node.frn)` set avoids false collisions across mounted APFS volumes
    // (e.g. SSV vs Data under `/`) that share the same inode number.
    let walker_deduped_hardlinks = matches!(store.scan_mode(), ScanMode::Apfs | ScanMode::Posix);
    let default_volume = volume_key_for_path(store.root_path());
    let skip_flags = NodeFlags::REPARSE
        | NodeFlags::SYMLINK
        | NodeFlags::CLOUD_OFFLINE
        | NodeFlags::HARDLINK_DEDUPED
        | NodeFlags::TOMBSTONED;

    let mut candidates: Vec<DuplicateCandidate> = Vec::new();
    let mut seen_hardlinks: HashSet<(String, u64)> = HashSet::new();

    let mut stack = vec![scope];
    while let Some(id) = stack.pop() {
        if !store.is_node_visible(id) {
            continue;
        }
        let node = store.node(id);
        if node.is_dir() {
            if node.flags.intersects(NodeFlags::REPARSE | NodeFlags::SYMLINK) {
                continue;
            }
            for child in store.children_of(id) {
                stack.push(child);
            }
            continue;
        }

        if node.flags.intersects(skip_flags) {
            continue;
        }
        if node.logical_size < min_size || node.logical_size == 0 {
            continue;
        }

        let path = store.node_path(id);
        if path.is_empty() {
            continue;
        }

        if !walker_deduped_hardlinks && node.frn != 0 {
            let vol = if is_combined && id != root {
                volume_key_for_path(&path)
            } else {
                default_volume.clone()
            };
            if !seen_hardlinks.insert((vol, node.frn)) {
                continue;
            }
        }

        candidates.push(DuplicateCandidate {
            node_id: id,
            path,
            file_size: node.logical_size,
            mtime_secs: node.mtime_secs,
        });
    }

    candidates
}

fn open_for_hashing(path: &Path) -> Option<File> {
    #[cfg(target_os = "macos")]
    if crate::platform::macos::dedup::is_dataless_path(path) {
        return None;
    }
    let ext = to_extended_path(path);
    #[cfg(unix)]
    let file = {
        use std::fs::OpenOptions;
        use std::os::unix::fs::OpenOptionsExt;
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(ext)
            .ok()?
    };
    #[cfg(not(unix))]
    let file = File::open(ext).ok()?;
    Some(file)
}

fn partial_blake3(path: &Path, expected_size: u64, cancel: &ScanCancelToken) -> Option<[u8; 32]> {
    if cancel.is_cancelled() {
        return None;
    }
    let mut file = open_for_hashing(path)?;
    let meta = file.metadata().ok()?;
    #[cfg(target_os = "macos")]
    if crate::platform::macos::dedup::is_dataless_metadata(&meta) {
        return None;
    }
    if !meta.is_file() || meta.len() != expected_size {
        return None;
    }

    let mut hasher = blake3::Hasher::new();
    if expected_size <= PARTIAL_FULL_THRESHOLD {
        let mut buf = [0u8; STREAM_BUF_BYTES];
        let mut total_read = 0u64;
        loop {
            if cancel.is_cancelled() {
                return None;
            }
            let n = file.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            total_read += n as u64;
        }
        if total_read != expected_size {
            return None;
        }
    } else {
        let mut head = [0u8; PARTIAL_CHUNK_BYTES];
        file.read_exact(&mut head).ok()?;
        hasher.update(&head);

        if cancel.is_cancelled() {
            return None;
        }

        let mut tail = [0u8; PARTIAL_CHUNK_BYTES];
        file.seek(SeekFrom::End(-(PARTIAL_CHUNK_BYTES as i64))).ok()?;
        file.read_exact(&mut tail).ok()?;
        hasher.update(&tail);
    }
    Some(*hasher.finalize().as_bytes())
}

pub(crate) fn full_blake3(
    path: &Path,
    expected_size: Option<u64>,
    cancel: &ScanCancelToken,
) -> Option<[u8; 32]> {
    if cancel.is_cancelled() {
        return None;
    }
    let mut file = open_for_hashing(path)?;
    let meta = file.metadata().ok()?;
    #[cfg(target_os = "macos")]
    if crate::platform::macos::dedup::is_dataless_metadata(&meta) {
        return None;
    }
    if !meta.is_file() {
        return None;
    }
    if let Some(expected) = expected_size {
        if meta.len() != expected {
            return None;
        }
    }

    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; STREAM_BUF_BYTES];
    let mut total_read = 0u64;
    loop {
        if cancel.is_cancelled() {
            return None;
        }
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total_read += n as u64;
    }
    if let Some(expected) = expected_size {
        if total_read != expected {
            return None;
        }
    } else if total_read != meta.len() {
        return None;
    }
    Some(*hasher.finalize().as_bytes())
}

pub fn find_duplicates(
    store: &ScanStore,
    scope: NodeId,
    min_size: u64,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(DuplicateProgress) + Sync,
) -> CoreResult<Vec<DuplicateGroup>> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let candidates = collect_duplicate_candidates(store, scope, min_size);
    find_duplicates_from_candidates(candidates, cancel, on_progress)
}

pub fn find_duplicates_from_candidates(
    candidates: Vec<DuplicateCandidate>,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(DuplicateProgress) + Sync,
) -> CoreResult<Vec<DuplicateGroup>> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    // Stage 1: Group candidate files by exact logical_size.
    let scanned_files = candidates.len();
    let mut size_buckets: HashMap<u64, Vec<DuplicateCandidate>> = HashMap::new();
    for cand in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        size_buckets.entry(cand.file_size).or_default().push(cand);
    }
    size_buckets.retain(|_, list| list.len() >= 2);

    let stage2_candidates: Vec<DuplicateCandidate> = size_buckets.into_values().flatten().collect();
    on_progress(DuplicateProgress {
        stage: 1,
        processed: stage2_candidates.len(),
        total: scanned_files,
    });

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if stage2_candidates.is_empty() {
        return Ok(Vec::new());
    }

    // Stage 2: Parallel partial BLAKE3 hash (first 4 KB + last 4 KB, or full file if <= 8 KB).
    let stage2_total = stage2_candidates.len();
    let stage2_done = AtomicUsize::new(0);
    let stage2_results: Vec<Option<(DuplicateCandidate, [u8; 32])>> = stage2_candidates
        .into_par_iter()
        .map(|cand| {
            let hash = partial_blake3(Path::new(&cand.path), cand.file_size, cancel);
            let done = stage2_done.fetch_add(1, Ordering::Relaxed) + 1;
            emit_throttled(&on_progress, 2, done, stage2_total);
            hash.map(|h| (cand, h))
        })
        .collect();

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let mut partial_buckets: HashMap<(u64, [u8; 32]), Vec<DuplicateCandidate>> = HashMap::new();
    for item in stage2_results.into_iter().flatten() {
        let key = (item.0.file_size, item.1);
        partial_buckets.entry(key).or_default().push(item.0);
    }
    partial_buckets.retain(|_, list| list.len() >= 2);

    if partial_buckets.is_empty() {
        return Ok(Vec::new());
    }

    // Stage 3: Parallel full streaming BLAKE3 (64 KB buffer) for files > 8 KB.
    // Files <= 8 KB already have their complete BLAKE3 digest from Stage 2.
    let stage3_total: usize = partial_buckets.values().map(Vec::len).sum();
    let stage3_done = AtomicUsize::new(0);
    let mut full_buckets: HashMap<(u64, [u8; 32]), Vec<DuplicateCandidate>> = HashMap::new();
    let mut large_candidates: Vec<DuplicateCandidate> = Vec::new();

    for ((file_size, partial_hash), cands) in partial_buckets {
        if file_size <= PARTIAL_FULL_THRESHOLD {
            let count = cands.len();
            full_buckets.insert((file_size, partial_hash), cands);
            let done = stage3_done.fetch_add(count, Ordering::Relaxed) + count;
            on_progress(DuplicateProgress {
                stage: 3,
                processed: done,
                total: stage3_total,
            });
        } else {
            large_candidates.extend(cands);
        }
    }

    if !large_candidates.is_empty() {
        let stage3_results: Vec<Option<(DuplicateCandidate, [u8; 32])>> = large_candidates
            .into_par_iter()
            .map(|cand| {
                let hash = full_blake3(Path::new(&cand.path), Some(cand.file_size), cancel);
                let done = stage3_done.fetch_add(1, Ordering::Relaxed) + 1;
                emit_throttled(&on_progress, 3, done, stage3_total);
                hash.map(|h| (cand, h))
            })
            .collect();

        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        for item in stage3_results.into_iter().flatten() {
            let key = (item.0.file_size, item.1);
            full_buckets.entry(key).or_default().push(item.0);
        }
    }

    let mut groups: Vec<DuplicateGroup> = full_buckets
        .into_iter()
        .filter_map(|((file_size, hash), mut cands)| {
            if cands.len() < 2 {
                return None;
            }
            cands.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.node_id.cmp(&b.node_id)));
            #[cfg(target_os = "macos")]
            let cands = filter_shared_extent_candidates(cands, |a, b| {
                crate::platform::macos::dedup::files_share_apfs_extents(a, b)
            });
            if cands.len() < 2 {
                return None;
            }
            let hash_hex = blake3::Hash::from_bytes(hash).to_hex().to_string();
            let node_ids = cands.iter().map(|c| c.node_id).collect();
            let paths = cands.into_iter().map(|c| c.path).collect();
            Some(DuplicateGroup {
                hash_hex,
                file_size,
                node_ids,
                paths,
            })
        })
        .collect();

    groups.sort_by(|a, b| {
        let waste_a = a
            .file_size
            .saturating_mul(a.node_ids.len().saturating_sub(1) as u64);
        let waste_b = b
            .file_size
            .saturating_mul(b.node_ids.len().saturating_sub(1) as u64);
        waste_b.cmp(&waste_a).then_with(|| a.hash_hex.cmp(&b.hash_hex))
    });

    Ok(groups)
}

/// Keep one representative per shared-extent equivalence class so APFS clones
/// that already share physical data blocks are not re-flagged as redundant duplicates.
#[cfg(any(target_os = "macos", test))]
fn filter_shared_extent_candidates<F>(
    cands: Vec<DuplicateCandidate>,
    mut shares_extents: F,
) -> Vec<DuplicateCandidate>
where
    F: FnMut(&Path, &Path) -> bool,
{
    let mut kept: Vec<DuplicateCandidate> = Vec::with_capacity(cands.len());
    for cand in cands {
        let cand_path = Path::new(&cand.path);
        let already_cloned = kept
            .iter()
            .any(|existing| shares_extents(Path::new(&existing.path), cand_path));
        if !already_cloned {
            kept.push(cand);
        }
    }
    kept
}

fn path_is_inside_folder(file_path_norm: &str, folder_norm: &str) -> bool {
    if folder_norm.is_empty() {
        return false;
    }
    file_path_norm
        .strip_prefix(folder_norm)
        .is_some_and(|rest| rest.starts_with('\\'))
}

fn choose_keep_index(group: &DuplicateGroup, store: &ScanStore, rule: &SmartSelectRule) -> usize {
    let count = group.node_ids.len().min(group.paths.len());
    if count <= 1 {
        return 0;
    }

    let entry_meta = |idx: usize| -> (i64, usize, String, NodeId) {
        let id = group.node_ids[idx];
        let mtime = if id.is_some() && id.index() < store.len() {
            store.node(id).mtime_secs
        } else {
            0
        };
        let path_norm = normalize_path_cmp(&group.paths[idx]);
        (mtime, group.paths[idx].len(), path_norm, id)
    };

    match rule {
        SmartSelectRule::KeepNewest => (0..count)
            .max_by(|&i, &j| {
                let (mi, li, pi, idi) = entry_meta(i);
                let (mj, lj, pj, idj) = entry_meta(j);
                mi.cmp(&mj)
                    .then_with(|| lj.cmp(&li))
                    .then_with(|| pj.cmp(&pi))
                    .then_with(|| idj.cmp(&idi))
            })
            .unwrap_or(0),
        SmartSelectRule::KeepOldest => (0..count)
            .min_by(|&i, &j| {
                let (mi, li, pi, idi) = entry_meta(i);
                let (mj, lj, pj, idj) = entry_meta(j);
                mi.cmp(&mj)
                    .then_with(|| li.cmp(&lj))
                    .then_with(|| pi.cmp(&pj))
                    .then_with(|| idi.cmp(&idj))
            })
            .unwrap_or(0),
        SmartSelectRule::KeepShortestPath => (0..count)
            .min_by(|&i, &j| {
                let (_, li, pi, idi) = entry_meta(i);
                let (_, lj, pj, idj) = entry_meta(j);
                li.cmp(&lj).then_with(|| pi.cmp(&pj)).then_with(|| idi.cmp(&idj))
            })
            .unwrap_or(0),
        SmartSelectRule::KeepInFolder(folder) => {
            let folder_norm = normalize_path_cmp(folder);
            let preferred = (0..count)
                .filter(|&i| {
                    let (_, _, ref path_norm, _) = entry_meta(i);
                    path_is_inside_folder(path_norm, &folder_norm)
                })
                .min_by(|&i, &j| {
                    let (_, li, pi, idi) = entry_meta(i);
                    let (_, lj, pj, idj) = entry_meta(j);
                    li.cmp(&lj).then_with(|| pi.cmp(&pj)).then_with(|| idi.cmp(&idj))
                });
            preferred
                .unwrap_or_else(|| choose_keep_index(group, store, &SmartSelectRule::KeepShortestPath))
        }
    }
}

pub fn smart_select(
    groups: &[DuplicateGroup],
    store: &ScanStore,
    rule: &SmartSelectRule,
) -> Vec<NodeId> {
    let mut selected = Vec::new();
    for group in groups {
        if group.node_ids.len() < 2 {
            continue;
        }
        let keep_idx = choose_keep_index(group, store, rule);
        for (i, &id) in group.node_ids.iter().enumerate() {
            if i != keep_idx {
                selected.push(id);
            }
        }
    }
    selected
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    volume_serial: u32,
    file_index: u64,
    file_size: u64,
    is_dir: bool,
    is_reparse: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HardlinkCheck {
    Ok,
    CrossVolume { master_vol: u32, dup_vol: u32 },
    AlreadyLinked,
    SizeMismatch { master_size: u64, dup_size: u64 },
    IsDirectory,
    IsReparsePoint,
}

fn validate_hardlink_pair(master: FileIdentity, dup: FileIdentity) -> HardlinkCheck {
    if master.is_reparse || dup.is_reparse {
        return HardlinkCheck::IsReparsePoint;
    }
    if master.is_dir || dup.is_dir {
        return HardlinkCheck::IsDirectory;
    }
    if master.volume_serial != dup.volume_serial {
        return HardlinkCheck::CrossVolume {
            master_vol: master.volume_serial,
            dup_vol: dup.volume_serial,
        };
    }
    if master.file_index != 0 && master.file_index == dup.file_index {
        return HardlinkCheck::AlreadyLinked;
    }
    if master.file_size != dup.file_size {
        return HardlinkCheck::SizeMismatch {
            master_size: master.file_size,
            dup_size: dup.file_size,
        };
    }
    HardlinkCheck::Ok
}

pub fn deduplicate_hardlink(master_path: &str, duplicate_paths: &[String]) -> BatchOpReport {
    deduplicate_hardlink_detailed(master_path, duplicate_paths).report
}

pub fn deduplicate_hardlink_detailed(
    master_path: &str,
    duplicate_paths: &[String],
) -> HardlinkBatchOutcome {
    #[cfg(windows)]
    {
        win32_dedup::deduplicate_hardlink_win32(master_path, duplicate_paths)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        crate::platform::posix_common::deduplicate_posix_hardlink_detailed(
            master_path,
            duplicate_paths,
        )
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::dedup::deduplicate_apfs_clone_detailed(
            master_path,
            duplicate_paths,
        )
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = master_path;
        let mut outcome = HardlinkBatchOutcome::default();
        for dup in duplicate_paths {
            outcome
                .report
                .errors
                .push((dup.clone(), "NTFS hardlink deduplication is Windows-only".into()));
        }
        outcome
    }
}

#[cfg(windows)]
mod win32_dedup {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, CreateHardLinkW, DeleteFileW, GetFileInformationByHandle, ReplaceFileW,
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        REPLACEFILE_IGNORE_MERGE_ERRORS,
    };

    use super::{
        full_blake3, normalize_path_cmp, validate_hardlink_pair, FileIdentity,
        HardlinkBatchOutcome, HardlinkCheck, TEMP_LINK_COUNTER,
    };
    use crate::scanner::{to_extended_path, ScanCancelToken};

    fn to_wide_null(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    struct TempLinkGuard {
        wide_path: Vec<u16>,
        armed: bool,
    }

    impl TempLinkGuard {
        fn disarm(&mut self) {
            self.armed = false;
        }
    }

    impl Drop for TempLinkGuard {
        fn drop(&mut self) {
            if self.armed {
                unsafe {
                    let _ = DeleteFileW(PCWSTR(self.wide_path.as_ptr()));
                }
            }
        }
    }

    fn query_file_identity(
        path: &Path,
        desired_access: u32,
        share_mode: FILE_SHARE_MODE,
    ) -> Result<(FileIdentity, OwnedHandle), String> {
        let ext = to_extended_path(path);
        let wide = to_wide_null(&ext);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                desired_access,
                share_mode,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .map_err(|e| format!("failed to open file info handle: {e}"))?;
        let owned = OwnedHandle(handle);

        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(owned.0, &mut info) }
            .map_err(|e| format!("GetFileInformationByHandle failed: {e}"))?;

        let identity = FileIdentity {
            volume_serial: info.dwVolumeSerialNumber,
            file_index: ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64),
            file_size: ((info.nFileSizeHigh as u64) << 32) | (info.nFileSizeLow as u64),
            is_dir: (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0,
            is_reparse: (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0,
        };
        Ok((identity, owned))
    }

    fn build_temp_link_path(dup_ext: &Path) -> Result<(PathBuf, Vec<u16>), String> {
        let parent = dup_ext
            .parent()
            .ok_or_else(|| "duplicate path has no parent directory".to_owned())?;
        let pid = std::process::id();
        for _ in 0..64 {
            let seq = TEMP_LINK_COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".cuadisk_hl_{pid}_{seq}.tmp"));
            if !candidate.exists() {
                let wide = to_wide_null(&candidate);
                return Ok((candidate, wide));
            }
        }
        Err("could not allocate unique temporary hardlink name".into())
    }

    pub fn deduplicate_hardlink_win32(
        master_path: &str,
        duplicate_paths: &[String],
    ) -> HardlinkBatchOutcome {
        let mut outcome = HardlinkBatchOutcome::default();
        if duplicate_paths.is_empty() {
            return outcome;
        }
        if master_path.trim().is_empty() {
            for dup in duplicate_paths {
                outcome
                    .report
                    .errors
                    .push((dup.clone(), "master path is empty".into()));
            }
            return outcome;
        }

        let master_ext = to_extended_path(Path::new(master_path));
        let master_wide = to_wide_null(&master_ext);
        let master_norm = normalize_path_cmp(master_path);

        // Inspect master without following reparse points first.
        let (master_id, master_attr_handle) = match query_file_identity(
            &master_ext,
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ,
        ) {
            Ok(pair) => pair,
            Err(err) => {
                for dup in duplicate_paths {
                    outcome
                        .report
                        .errors
                        .push((dup.clone(), format!("master unavailable: {err}")));
                }
                return outcome;
            }
        };
        drop(master_attr_handle);

        if master_id.is_reparse {
            for dup in duplicate_paths {
                outcome
                    .report
                    .errors
                    .push((dup.clone(), "master path is a reparse point".into()));
            }
            return outcome;
        }
        if master_id.is_dir {
            for dup in duplicate_paths {
                outcome
                    .report
                    .errors
                    .push((dup.clone(), "master path is a directory".into()));
            }
            return outcome;
        }

        // Hold a FILE_SHARE_READ-only GENERIC_READ handle on master while hashing and creating
        // temp hardlinks so another process cannot mutate or replace master mid-dedup (TOCTOU guard).
        let (master_locked_id, master_handle) =
            match query_file_identity(&master_ext, GENERIC_READ.0, FILE_SHARE_READ) {
                Ok(pair) => pair,
                Err(err) => {
                    for dup in duplicate_paths {
                        outcome
                            .report
                            .errors
                            .push((dup.clone(), format!("master unavailable for read lock: {err}")));
                    }
                    return outcome;
                }
            };
        if master_locked_id.is_reparse || master_locked_id.is_dir {
            for dup in duplicate_paths {
                outcome
                    .report
                    .errors
                    .push((dup.clone(), "master path changed to a reparse point or directory".into()));
            }
            return outcome;
        }
        let master_id = master_locked_id;
        let mut master_guard = Some(master_handle);

        let cancel = ScanCancelToken::new();
        let Some(master_hash) = full_blake3(&master_ext, Some(master_id.file_size), &cancel) else {
            for dup in duplicate_paths {
                outcome
                    .report
                    .errors
                    .push((dup.clone(), "failed to read master file for verification".into()));
            }
            return outcome;
        };

        for (idx, dup_path) in duplicate_paths.iter().enumerate() {
            let dup_norm = normalize_path_cmp(dup_path);
            if dup_norm.is_empty() {
                outcome
                    .report
                    .errors
                    .push((dup_path.clone(), "duplicate path is empty".into()));
                continue;
            }
            if dup_norm == master_norm {
                outcome
                    .report
                    .errors
                    .push((dup_path.clone(), "cannot hardlink a file to itself".into()));
                continue;
            }

            let dup_ext = to_extended_path(Path::new(dup_path));
            let (dup_id, dup_info_handle) = match query_file_identity(
                &dup_ext,
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            ) {
                Ok(pair) => pair,
                Err(err) => {
                    outcome.report.errors.push((dup_path.clone(), err));
                    continue;
                }
            };
            drop(dup_info_handle);

            match validate_hardlink_pair(master_id, dup_id) {
                HardlinkCheck::Ok => {}
                HardlinkCheck::CrossVolume { master_vol, dup_vol } => {
                    outcome.report.errors.push((
                        dup_path.clone(),
                        format!(
                            "cross-volume hardlink rejected (master volume 0x{master_vol:08X} != duplicate volume 0x{dup_vol:08X})"
                        ),
                    ));
                    continue;
                }
                HardlinkCheck::AlreadyLinked => {
                    outcome.already_linked_paths.push(dup_path.clone());
                    continue;
                }
                HardlinkCheck::SizeMismatch {
                    master_size,
                    dup_size,
                } => {
                    outcome.report.errors.push((
                        dup_path.clone(),
                        format!("size mismatch ({dup_size} != {master_size}); file may have changed"),
                    ));
                    continue;
                }
                HardlinkCheck::IsDirectory => {
                    outcome
                        .report
                        .errors
                        .push((dup_path.clone(), "cannot hardlink a directory".into()));
                    continue;
                }
                HardlinkCheck::IsReparsePoint => {
                    outcome
                        .report
                        .errors
                        .push((dup_path.clone(), "cannot hardlink a reparse point".into()));
                    continue;
                }
            }

            // Re-verify duplicate content hash before replacing.
            let Some(dup_hash) = full_blake3(&dup_ext, Some(master_id.file_size), &cancel) else {
                outcome.report.errors.push((
                    dup_path.clone(),
                    "duplicate file is locked or unreadable".into(),
                ));
                continue;
            };
            if dup_hash != master_hash {
                outcome.report.errors.push((
                    dup_path.clone(),
                    "content hash mismatch; duplicate file was modified after scan".into(),
                ));
                continue;
            }

            let (_tmp_path, tmp_wide) = match build_temp_link_path(&dup_ext) {
                Ok(pair) => pair,
                Err(err) => {
                    outcome.report.errors.push((dup_path.clone(), err));
                    continue;
                }
            };

            let create_res = unsafe {
                CreateHardLinkW(
                    PCWSTR(tmp_wide.as_ptr()),
                    PCWSTR(master_wide.as_ptr()),
                    None,
                )
            };
            if let Err(err) = create_res {
                outcome.report.errors.push((
                    dup_path.clone(),
                    format!("CreateHardLinkW failed: {err}"),
                ));
                continue;
            }

            let mut guard = TempLinkGuard {
                wide_path: tmp_wide,
                armed: true,
            };
            let dup_wide = to_wide_null(&dup_ext);

            // ReplaceFileW needs DELETE/WRITE share on the replacement hardlink (same MFT record
            // as master), so temporarily release the FILE_SHARE_READ-only guard only for the atomic
            // swap, then immediately re-acquire and verify master identity before continuing.
            drop(master_guard.take());

            let replace_res = unsafe {
                ReplaceFileW(
                    PCWSTR(dup_wide.as_ptr()),
                    PCWSTR(guard.wide_path.as_ptr()),
                    PCWSTR::null(),
                    REPLACEFILE_IGNORE_MERGE_ERRORS,
                    None,
                    None,
                )
            };
            match replace_res {
                Ok(()) => {
                    guard.disarm();
                    outcome.report.succeeded += 1;
                    outcome.report.freed_bytes = outcome
                        .report
                        .freed_bytes
                        .saturating_add(dup_id.file_size);
                    outcome.report.bytes_processed = outcome
                        .report
                        .bytes_processed
                        .saturating_add(dup_id.file_size);
                    outcome.succeeded_paths.push(dup_path.clone());
                }
                Err(err) => {
                    // Guard drops and deletes the temporary hardlink, leaving dup_path intact.
                    outcome.report.errors.push((
                        dup_path.clone(),
                        format!("ReplaceFileW failed (original preserved): {err}"),
                    ));
                }
            }

            if idx + 1 < duplicate_paths.len() {
                match query_file_identity(&master_ext, GENERIC_READ.0, FILE_SHARE_READ) {
                    Ok((recheck_id, reacquired))
                        if recheck_id.volume_serial == master_id.volume_serial
                            && recheck_id.file_index == master_id.file_index
                            && !recheck_id.is_reparse
                            && !recheck_id.is_dir =>
                    {
                        master_guard = Some(reacquired);
                    }
                    Ok(_) => {
                        for rem in &duplicate_paths[idx + 1..] {
                            outcome.report.errors.push((
                                rem.clone(),
                                "master file changed during deduplication; aborted remaining items"
                                    .into(),
                            ));
                        }
                        break;
                    }
                    Err(err) => {
                        for rem in &duplicate_paths[idx + 1..] {
                            outcome.report.errors.push((
                                rem.clone(),
                                format!("master unavailable for read lock: {err}"),
                            ));
                        }
                        break;
                    }
                }
            }
        }

        outcome
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;

    use super::*;
    use crate::scanner::{scan_targets, ScanOptions};
    use crate::store::{NodeFlags, ScanMode};
    use crate::CoreError;

    fn scan_dir(dir: &Path) -> ScanStore {
        let opts = ScanOptions {
            targets: vec![dir.to_string_lossy().into_owned()],
            prefer_mft: false,
            exclude_patterns: Vec::new(),
        };
        scan_targets(&opts, &ScanCancelToken::new(), |_| {}).unwrap()
    }

    #[cfg(windows)]
    fn file_identity_for_test(path: &Path) -> (u32, u64) {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
            FILE_ATTRIBUTE_NORMAL, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_EXISTING,
        };

        let ext = crate::scanner::to_extended_path(path);
        let wide: Vec<u16> = ext.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let handle = CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .expect("open file for identity");
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            let res = GetFileInformationByHandle(handle, &mut info);
            let _ = CloseHandle(handle);
            res.expect("GetFileInformationByHandle");
            let index = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
            (info.dwVolumeSerialNumber, index)
        }
    }

    #[test]
    fn finds_exact_duplicates_keeps_at_least_one_and_hardlinks_safely_with_locked_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.bin");
        let b = tmp.path().join("b.bin");
        let c = tmp.path().join("c_diff_tail.bin");
        let d_small = tmp.path().join("tiny.bin");
        let mut data = vec![7u8; 16_384];
        std::fs::write(&a, &data).unwrap();
        std::fs::write(&b, &data).unwrap();
        // Same first 4096 bytes, different last 4096 bytes -> must fail Stage 2 partial hash!
        data[16_383] = 9;
        std::fs::write(&c, &data).unwrap();
        // Below min_size
        std::fs::write(&d_small, vec![7u8; 100]).unwrap();

        let store = scan_dir(tmp.path());
        let events = Mutex::new(Vec::new());
        let groups = find_duplicates(
            &store,
            store.root_id(),
            1024,
            &ScanCancelToken::new(),
            |p| events.lock().unwrap().push(p),
        )
        .unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].file_size, 16_384);
        assert_eq!(groups[0].node_ids.len(), 2);
        let paths_lower: Vec<String> = groups[0].paths.iter().map(|p| p.to_lowercase()).collect();
        assert!(paths_lower.iter().any(|p| p.ends_with("a.bin")));
        assert!(paths_lower.iter().any(|p| p.ends_with("b.bin")));
        assert!(!paths_lower.iter().any(|p| p.ends_with("c_diff_tail.bin")));
        assert_eq!(
            groups[0].hash_hex,
            blake3::hash(&vec![7u8; 16_384]).to_hex().as_str()
        );

        let recorded = events.lock().unwrap();
        assert!(recorded.iter().any(|e| e.stage == 1));
        assert!(recorded.iter().any(|e| e.stage == 2));
        assert!(recorded.iter().any(|e| e.stage == 3));

        // smart_select always keeps >= 1 copy per group
        let selected = smart_select(&groups, &store, &SmartSelectRule::KeepShortestPath);
        assert_eq!(selected.len(), 1);
        assert!(groups[0].node_ids.contains(&selected[0]));

        // Real NTFS atomic hardlink dedup
        let report = deduplicate_hardlink(
            &a.to_string_lossy(),
            &[b.to_string_lossy().into_owned()],
        );
        assert_eq!(report.succeeded, 1, "errors: {:?}", report.errors);
        assert!(report.errors.is_empty());
        assert_eq!(report.freed_bytes, 16_384);

        #[cfg(windows)]
        {
            let (vol_a, idx_a) = file_identity_for_test(&a);
            let (vol_b, idx_b) = file_identity_for_test(&b);
            assert_eq!(vol_a, vol_b);
            assert_eq!(idx_a, idx_b, "b.bin must share NTFS file index with a.bin");
        }

        // Calling dedup again on already-hardlinked pair skips cleanly without error or double-free
        let second = deduplicate_hardlink_detailed(
            &a.to_string_lossy(),
            &[b.to_string_lossy().into_owned()],
        );
        assert_eq!(second.report.succeeded, 0);
        assert_eq!(second.report.freed_bytes, 0);
        assert!(second.report.errors.is_empty());
        assert_eq!(second.already_linked_paths.len(), 1);

        // Locked file rollback: exclusive handle AND share-read handle (hits ReplaceFileW cleanup!)
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;

            let b2 = tmp.path().join("b2_locked.bin");
            let orig_bytes = vec![7u8; 16_384];
            std::fs::write(&b2, &orig_bytes).unwrap();

            let exclusive_lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&b2)
                .unwrap();

            let locked_report = deduplicate_hardlink(
                &a.to_string_lossy(),
                &[b2.to_string_lossy().into_owned()],
            );
            assert_eq!(locked_report.succeeded, 0);
            assert_eq!(locked_report.errors.len(), 1);
            drop(exclusive_lock);
            assert_eq!(std::fs::read(&b2).unwrap(), orig_bytes);

            // Now hold a read+write handle with FILE_SHARE_READ so re-hash passes and ReplaceFileW must roll back temp link
            let share_read_lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(1) // FILE_SHARE_READ
                .open(&b2)
                .unwrap();

            let replace_fail = deduplicate_hardlink(
                &a.to_string_lossy(),
                &[b2.to_string_lossy().into_owned()],
            );
            assert_eq!(replace_fail.succeeded, 0);
            assert_eq!(replace_fail.errors.len(), 1);
            drop(share_read_lock);
            assert_eq!(std::fs::read(&b2).unwrap(), orig_bytes);

            let leftovers: Vec<_> = std::fs::read_dir(tmp.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with(".cuadisk_hl_"))
                .collect();
            assert!(leftovers.is_empty(), "temp hardlink leaked: {:?}", leftovers);
        }
    }

    #[test]
    fn stage_three_catches_files_with_identical_head_and_tail_but_different_middle() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.bin");
        let b = tmp.path().join("b.bin");
        let c = tmp.path().join("c_diff_mid.bin");
        let mut data = vec![42u8; 16_384];
        std::fs::write(&a, &data).unwrap();
        std::fs::write(&b, &data).unwrap();
        // Same first 4096 bytes and last 4096 bytes, different byte in middle
        data[8_000] = 99;
        std::fs::write(&c, &data).unwrap();

        let store = scan_dir(tmp.path());
        let groups =
            find_duplicates(&store, store.root_id(), 0, &ScanCancelToken::new(), |_| {}).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].node_ids.len(), 2);
        let paths_lower: Vec<String> = groups[0].paths.iter().map(|p| p.to_lowercase()).collect();
        assert!(!paths_lower.iter().any(|p| p.ends_with("c_diff_mid.bin")));
    }

    #[test]
    fn smart_select_respects_all_rules_and_never_selects_all_copies() {
        let mut store = ScanStore::new(r"D:\root", ScanMode::Win32);
        let root = store.root_id();
        let keep_dir = store.add_node(root, "keep", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let keep_sub = store.add_node(root, "keep2", NodeFlags::DIR, 0, 0, 10, 10, 10, 0);
        let a = store.add_node(root, "a.bin", NodeFlags::empty(), 100, 128, 100, 10, 10, 0);
        let b = store.add_node(
            keep_sub,
            "middle.bin",
            NodeFlags::empty(),
            100,
            128,
            200,
            10,
            10,
            0,
        );
        let c = store.add_node(
            keep_dir,
            "very_long_name_file.bin",
            NodeFlags::empty(),
            100,
            128,
            300,
            10,
            10,
            0,
        );
        store.finalize_aggregation();

        let groups = vec![DuplicateGroup {
            hash_hex: "deadbeef".into(),
            file_size: 100,
            node_ids: vec![a, b, c],
            paths: vec![store.node_path(a), store.node_path(b), store.node_path(c)],
        }];

        let newest = smart_select(&groups, &store, &SmartSelectRule::KeepNewest);
        assert_eq!(newest.len(), 2);
        assert!(!newest.contains(&c));

        let oldest = smart_select(&groups, &store, &SmartSelectRule::KeepOldest);
        assert_eq!(oldest.len(), 2);
        assert!(!oldest.contains(&a));

        let shortest = smart_select(&groups, &store, &SmartSelectRule::KeepShortestPath);
        assert_eq!(shortest.len(), 2);
        assert!(!shortest.contains(&a));

        // Folder boundary check: keep must match D:\root\keep, NOT D:\root\keep2
        let in_keep = smart_select(
            &groups,
            &store,
            &SmartSelectRule::KeepInFolder(r"D:\root\keep".into()),
        );
        assert_eq!(in_keep.len(), 2);
        assert!(!in_keep.contains(&c));

        // Missing folder still keeps at least 1 copy
        let in_missing = smart_select(
            &groups,
            &store,
            &SmartSelectRule::KeepInFolder(r"D:\nonexistent".into()),
        );
        assert_eq!(in_missing.len(), 2);

        // Single-entry group selects nothing
        let single = vec![DuplicateGroup {
            hash_hex: "abcd".into(),
            file_size: 100,
            node_ids: vec![a],
            paths: vec![store.node_path(a)],
        }];
        assert!(smart_select(&single, &store, &SmartSelectRule::KeepNewest).is_empty());
    }

    #[test]
    fn skips_existing_hardlinks_reparse_cloud_offline_and_deduped_nodes() {
        let tmp = tempfile::tempdir().unwrap();
        let real_a = tmp.path().join("real_a.bin");
        let real_b = tmp.path().join("real_b.bin");
        let payload = vec![5u8; 4096];
        std::fs::write(&real_a, &payload).unwrap();
        std::fs::write(&real_b, &payload).unwrap();

        let mut store = ScanStore::new(tmp.path().to_string_lossy(), ScanMode::NtfsMft);
        let root = store.root_id();
        let _n1 = store.add_node(
            root,
            "real_a.bin",
            NodeFlags::empty(),
            4096,
            4096,
            10,
            10,
            10,
            777,
        );
        let _n2 = store.add_node(
            root,
            "real_b.bin",
            NodeFlags::empty(),
            4096,
            4096,
            10,
            10,
            10,
            777,
        );
        let _n3 = store.add_node(
            root,
            "real_a.bin",
            NodeFlags::CLOUD_OFFLINE,
            4096,
            4096,
            10,
            10,
            10,
            888,
        );
        let _n4 = store.add_node(
            root,
            "real_b.bin",
            NodeFlags::HARDLINK_DEDUPED,
            4096,
            0,
            10,
            10,
            10,
            999,
        );
        let _n5 = store.add_node(
            root,
            "real_b.bin",
            NodeFlags::REPARSE,
            4096,
            4096,
            10,
            10,
            10,
            1000,
        );
        store.finalize_aggregation();

        let groups = find_duplicates(&store, root, 0, &ScanCancelToken::new(), |_| {}).unwrap();
        assert!(groups.is_empty());
    }

    #[test]
    fn find_duplicates_honors_cancel_token_and_small_files_and_sorts_by_wasted_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let s1 = tmp.path().join("s1.txt");
        let s2 = tmp.path().join("s2.txt");
        std::fs::write(&s1, b"hello").unwrap();
        std::fs::write(&s2, b"hello").unwrap();

        let b1 = tmp.path().join("b1.bin");
        let b2 = tmp.path().join("b2.bin");
        std::fs::write(&b1, vec![3u8; 1000]).unwrap();
        std::fs::write(&b2, vec![3u8; 1000]).unwrap();

        let store = scan_dir(tmp.path());

        let groups =
            find_duplicates(&store, store.root_id(), 0, &ScanCancelToken::new(), |_| {}).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].file_size, 1000);
        assert_eq!(groups[1].file_size, 5);
        assert_eq!(groups[1].hash_hex, blake3::hash(b"hello").to_hex().as_str());

        let cancelled = ScanCancelToken::new();
        cancelled.cancel();
        let err = find_duplicates(&store, store.root_id(), 0, &cancelled, |_| {}).unwrap_err();
        assert!(matches!(err, CoreError::Cancelled));
    }

    #[test]
    fn deduplicate_hardlink_rejects_cross_volume_same_path_and_modified_content() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.bin");
        let b = tmp.path().join("diff.bin");
        std::fs::write(&a, vec![1u8; 4096]).unwrap();
        std::fs::write(&b, vec![2u8; 4096]).unwrap();

        // Same path rejected
        let same_report =
            deduplicate_hardlink(&a.to_string_lossy(), &[a.to_string_lossy().into_owned()]);
        assert_eq!(same_report.succeeded, 0);
        assert_eq!(same_report.errors.len(), 1);

        // Modified / different content rejected without overwriting b
        let diff_report =
            deduplicate_hardlink(&a.to_string_lossy(), &[b.to_string_lossy().into_owned()]);
        assert_eq!(diff_report.succeeded, 0);
        assert_eq!(diff_report.errors.len(), 1);
        assert_eq!(std::fs::read(&b).unwrap(), vec![2u8; 4096]);

        // Cross-volume validation unit check (deterministic even on single-drive hosts)
        let m = FileIdentity {
            volume_serial: 0xAAAA_0001,
            file_index: 100,
            file_size: 4096,
            is_dir: false,
            is_reparse: false,
        };
        let d_cross = FileIdentity {
            volume_serial: 0xBBBB_0002,
            file_index: 200,
            file_size: 4096,
            is_dir: false,
            is_reparse: false,
        };
        assert!(matches!(
            validate_hardlink_pair(m, d_cross),
            HardlinkCheck::CrossVolume {
                master_vol: 0xAAAA_0001,
                dup_vol: 0xBBBB_0002
            }
        ));

        let d_same_idx = FileIdentity {
            volume_serial: 0xAAAA_0001,
            file_index: 100,
            file_size: 4096,
            is_dir: false,
            is_reparse: false,
        };
        assert_eq!(
            validate_hardlink_pair(m, d_same_idx),
            HardlinkCheck::AlreadyLinked
        );

        let d_diff_size = FileIdentity {
            volume_serial: 0xAAAA_0001,
            file_index: 201,
            file_size: 2048,
            is_dir: false,
            is_reparse: false,
        };
        assert!(matches!(
            validate_hardlink_pair(m, d_diff_size),
            HardlinkCheck::SizeMismatch {
                master_size: 4096,
                dup_size: 2048
            }
        ));

        let d_reparse = FileIdentity {
            is_reparse: true,
            ..d_same_idx
        };
        assert_eq!(
            validate_hardlink_pair(m, d_reparse),
            HardlinkCheck::IsReparsePoint
        );

        let d_dir = FileIdentity {
            is_dir: true,
            ..d_same_idx
        };
        assert_eq!(validate_hardlink_pair(m, d_dir), HardlinkCheck::IsDirectory);
    }

    #[cfg(windows)]
    #[test]
    fn deduplicate_hardlink_rejects_real_ntfs_junction_reparse_point() {
        let tmp = tempfile::tempdir().unwrap();
        let master = tmp.path().join("master.bin");
        let target_dir = tmp.path().join("target_dir");
        let target_file = target_dir.join("inside.bin");
        let junction = tmp.path().join("junction_link");
        std::fs::write(&master, vec![9u8; 4096]).unwrap();
        std::fs::create_dir(&target_dir).unwrap();
        std::fs::write(&target_file, vec![9u8; 4096]).unwrap();

        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &target_dir.to_string_lossy(),
            ])
            .status()
            .expect("invoke mklink /J");
        assert!(status.success(), "mklink /J failed");

        // Reject junction as duplicate without touching target_dir or inside.bin.
        let as_dup = deduplicate_hardlink(
            &master.to_string_lossy(),
            &[junction.to_string_lossy().into_owned()],
        );
        assert_eq!(as_dup.succeeded, 0);
        assert_eq!(as_dup.errors.len(), 1);
        assert!(
            as_dup.errors[0].1.to_lowercase().contains("reparse"),
            "expected reparse point error, got: {:?}",
            as_dup.errors
        );
        assert!(target_dir.exists());
        assert_eq!(std::fs::read(&target_file).unwrap(), vec![9u8; 4096]);

        // Reject junction as master as well.
        let as_master = deduplicate_hardlink(
            &junction.to_string_lossy(),
            &[master.to_string_lossy().into_owned()],
        );
        assert_eq!(as_master.succeeded, 0);
        assert_eq!(as_master.errors.len(), 1);
        assert!(
            as_master.errors[0].1.to_lowercase().contains("reparse"),
            "expected reparse point error, got: {:?}",
            as_master.errors
        );
        assert_eq!(std::fs::read(&master).unwrap(), vec![9u8; 4096]);
    }

    #[test]
    fn duplicates_stage3_excludes_cloud_offline_nodes() {
        let mut store = ScanStore::new("/Users/alice/iCloud".to_owned(), ScanMode::Apfs);
        let root = store.root_id();
        let local_a = store.add_node(
            root,
            "local_a.bin",
            NodeFlags::empty(),
            16_384,
            16_384,
            100,
            100,
            100,
            1,
        );
        let local_b = store.add_node(
            root,
            "local_b.bin",
            NodeFlags::empty(),
            16_384,
            16_384,
            100,
            100,
            100,
            2,
        );
        let cloud_a = store.add_node(
            root,
            "icloud_a.bin",
            NodeFlags::CLOUD_OFFLINE,
            16_384,
            0,
            100,
            100,
            100,
            3,
        );
        let cloud_b = store.add_node(
            root,
            "icloud_b.bin",
            NodeFlags::CLOUD_OFFLINE,
            16_384,
            0,
            100,
            100,
            100,
            4,
        );
        store.finalize_aggregation();

        let candidates = collect_duplicate_candidates(&store, root, 0);
        let ids: Vec<NodeId> = candidates.iter().map(|c| c.node_id).collect();
        assert!(ids.contains(&local_a));
        assert!(ids.contains(&local_b));
        assert!(
            !ids.contains(&cloud_a) && !ids.contains(&cloud_b),
            "CLOUD_OFFLINE iCloud dataless files must never be collected for hashing: {candidates:?}"
        );
        assert_eq!(candidates.len(), 2);
    }

    #[test]
    fn filter_shared_extent_candidates_drops_already_cloned_pairs_and_keeps_distinct_copies() {
        let make = |idx: u32, path: &str| DuplicateCandidate {
            node_id: NodeId(idx),
            path: path.to_owned(),
            file_size: 16_384,
            mtime_secs: 100,
        };

        // Pair that already shares extents collapses to 1 candidate (excluded from duplicates).
        let cloned_pair = vec![make(1, "/data/a.bin"), make(2, "/data/b.bin")];
        let kept_pair = filter_shared_extent_candidates(cloned_pair, |a, b| {
            matches!(
                (a.to_str(), b.to_str()),
                (Some("/data/a.bin"), Some("/data/b.bin"))
            )
        });
        assert_eq!(kept_pair.len(), 1);
        assert_eq!(kept_pair[0].path, "/data/a.bin");

        // Group where {a, b} share extents while c is an independent copy keeps [a, c].
        let mixed = vec![
            make(1, "/data/a.bin"),
            make(2, "/data/b.bin"),
            make(3, "/data/c.bin"),
        ];
        let kept_mixed = filter_shared_extent_candidates(mixed, |a, b| {
            matches!(
                (a.to_str(), b.to_str()),
                (Some("/data/a.bin"), Some("/data/b.bin"))
            )
        });
        let kept_paths: Vec<&str> = kept_mixed.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(kept_paths, vec!["/data/a.bin", "/data/c.bin"]);
    }

    #[test]
    fn apfs_and_posix_candidates_rely_on_walker_hardlink_flag_not_frn_dedup() {
        let mut store = ScanStore::new("/", ScanMode::Apfs);
        let root = store.root_id();
        // Same inode (frn = 42) on two different volumes (e.g. SSV vs Data) without HARDLINK_DEDUPED
        let ssv_file = store.add_node(root, "ssv.bin", NodeFlags::empty(), 4096, 4096, 1, 1, 1, 42);
        let data_file = store.add_node(root, "data.bin", NodeFlags::empty(), 4096, 4096, 1, 1, 1, 42);
        // True hardlink duplicate marked by the walker IS skipped
        let hardlink_dup = store.add_node(
            root,
            "hardlink.bin",
            NodeFlags::HARDLINK_DEDUPED,
            4096,
            0,
            1,
            1,
            1,
            42,
        );
        store.finalize_aggregation();

        let candidates = collect_duplicate_candidates(&store, root, 0);
        let ids: Vec<NodeId> = candidates.iter().map(|c| c.node_id).collect();
        assert!(ids.contains(&ssv_file));
        assert!(ids.contains(&data_file));
        assert!(!ids.contains(&hardlink_dup));
        assert_eq!(ids.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn hashing_refuses_symlinks_without_following() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("real.bin");
        let link = tmp.path().join("link.bin");
        std::fs::write(&target, vec![7u8; 4096]).unwrap();
        symlink(&target, &link).unwrap();

        let cancel = ScanCancelToken::new();
        assert!(partial_blake3(&target, 4096, &cancel).is_some());
        assert!(full_blake3(&target, Some(4096), &cancel).is_some());
        assert!(partial_blake3(&link, 4096, &cancel).is_none());
        assert!(full_blake3(&link, Some(4096), &cancel).is_none());
    }
}
