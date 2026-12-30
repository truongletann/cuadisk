#[cfg(target_os = "macos")]
use std::cell::RefCell;
#[cfg(target_os = "macos")]
use std::collections::HashSet;
#[cfg(target_os = "macos")]
use std::ffi::CString;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "macos")]
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "macos")]
use std::sync::{Mutex, OnceLock};
#[cfg(target_os = "macos")]
use std::time::Instant;

#[cfg(target_os = "macos")]
use globset::GlobSet;

use crate::platform::path::normalize_display_target;
#[cfg(target_os = "macos")]
use crate::platform::posix_common::walk_posix_dir_into;
#[cfg(target_os = "macos")]
use crate::scanner::win32_walker::build_excludes;
#[cfg(target_os = "macos")]
use crate::scanner::{ScanCancelToken, ScanMode, ScanOptions, ScanProgress, TopChildPreview};
#[cfg(target_os = "macos")]
use crate::{CoreError, CoreResult, NodeId, ScanStore};
use crate::NodeFlags;

// Darwin <sys/attr.h> attribute mask bits (identical to libc on macOS, defined here
// as pure u32 constants so the binary buffer parser is unit-tested on all OSes).
pub const DARWIN_ATTR_CMN_NAME: u32 = 0x0000_0001;
pub const DARWIN_ATTR_CMN_DEVID: u32 = 0x0000_0002;
pub const DARWIN_ATTR_CMN_OBJTYPE: u32 = 0x0000_0008;
pub const DARWIN_ATTR_CMN_CRTIME: u32 = 0x0000_0200;
pub const DARWIN_ATTR_CMN_MODTIME: u32 = 0x0000_0400;
pub const DARWIN_ATTR_CMN_ACCTIME: u32 = 0x0000_1000;
pub const DARWIN_ATTR_CMN_ACCESSMASK: u32 = 0x0002_0000;
pub const DARWIN_ATTR_CMN_FLAGS: u32 = 0x0004_0000;
pub const DARWIN_ATTR_CMN_FILEID: u32 = 0x0200_0000;
pub const DARWIN_ATTR_CMN_ERROR: u32 = 0x2000_0000;
pub const DARWIN_ATTR_CMN_RETURNED_ATTRS: u32 = 0x8000_0000;

pub const DARWIN_ATTR_DIR_MOUNTSTATUS: u32 = 0x0000_0004;
pub const DARWIN_DIR_MNTSTATUS_MNTPOINT: u32 = 0x0000_0001;
pub const DARWIN_DIR_MNTSTATUS_TRIGGER: u32 = 0x0000_0002;

pub const DARWIN_ATTR_FILE_LINKCOUNT: u32 = 0x0000_0001;
pub const DARWIN_ATTR_FILE_ALLOCSIZE: u32 = 0x0000_0004;
pub const DARWIN_ATTR_FILE_DATALENGTH: u32 = 0x0000_0200;

// Darwin <sys/vnode.h> enum vtype (fsobj_type_t = u32).
pub const DARWIN_VREG: u32 = 1;
pub const DARWIN_VDIR: u32 = 2;
pub const DARWIN_VLNK: u32 = 5;

// Darwin <sys/stat.h> BSD st_flags constants.
pub const UF_IMMUTABLE: u32 = 0x0000_0002;
pub const UF_COMPRESSED: u32 = 0x0000_0020;
pub const UF_HIDDEN: u32 = 0x0000_8000;
pub const SF_IMMUTABLE: u32 = 0x0002_0000;
pub const SF_DATALESS: u32 = 0x4000_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBulkEntry {
    pub entry_len: usize,
    pub error: Option<u32>,
    pub name: Option<String>,
    pub dev: Option<i32>,
    pub obj_type: Option<u32>,
    pub crtime_secs: Option<i64>,
    pub mtime_secs: Option<i64>,
    pub atime_secs: Option<i64>,
    pub access_mask: Option<u32>,
    pub bsd_flags: u32,
    pub file_id: Option<u64>,
    pub mount_status: Option<u32>,
    pub link_count: Option<u32>,
    pub alloc_size: Option<u64>,
    pub data_length: Option<u64>,
}

/// Prevent APFS firmlink double-counting and virtual/external mount traversal on macOS.
///
/// On macOS 10.15+, `/` (Signed System Volume) firmlinks `/Users`, `/Applications`,
/// `/Library`, `/private/var`, etc. into `/System/Volumes/Data`. When scanning `/`
/// (or any ancestor of `/System/Volumes`), skip `/System/Volumes/*` so user/app data
/// is never counted twice, and skip `/dev`, `/Volumes`, `/net`, `/home`.
/// When the user explicitly targets `/Volumes/ExternalSSD` or `/System/Volumes/Data`,
/// paths inside that explicit target are scanned normally.
pub fn should_skip_macos_scan_path(scan_root: &str, candidate_path: &str) -> bool {
    let root = normalize_display_target(scan_root);
    let cand = normalize_display_target(candidate_path);
    if cand.is_empty() || cand == "/" {
        return false;
    }
    let root_lower = root.to_ascii_lowercase();
    let cand_lower = cand.to_ascii_lowercase();

    if root_lower == "/" {
        for virtual_root in ["/dev", "/volumes", "/net", "/home"] {
            if cand_lower == virtual_root
                || cand_lower
                    .strip_prefix(virtual_root)
                    .is_some_and(|rest| rest.starts_with('/'))
            {
                return true;
            }
        }
    }

    if let Some(sub) = cand_lower.strip_prefix("/system/volumes/")
        && !sub.is_empty()
    {
        let sub_vol_name = sub.split('/').next().unwrap_or("");
        let sub_vol_prefix = format!("/system/volumes/{sub_vol_name}");
        let root_in_same_subvol = root_lower == sub_vol_prefix
            || root_lower
                .strip_prefix(&sub_vol_prefix)
                .is_some_and(|rest| rest.starts_with('/'));
        if !root_in_same_subvol {
            return true;
        }
    }

    false
}

/// Map Darwin BSD `st_flags` (`ATTR_CMN_FLAGS`) and file size metrics into `NodeFlags`.
///
/// - `SF_DATALESS` (`0x40000000`) -> `NodeFlags::CLOUD_OFFLINE` (never triggers iCloud download)
/// - `UF_HIDDEN` (`0x8000`) or leading `.` -> `NodeFlags::HIDDEN`
/// - `UF_COMPRESSED` (`0x20`) -> `NodeFlags::COMPRESSED`
/// - `UF_IMMUTABLE` / `SF_IMMUTABLE` -> `NodeFlags::READONLY`
/// - `logical > 0 && allocated < logical` (when neither `CLOUD_OFFLINE` nor `COMPRESSED`) -> `NodeFlags::SPARSE`
pub fn map_darwin_bsd_flags(
    bsd_flags: u32,
    name: &str,
    logical: u64,
    allocated: u64,
) -> NodeFlags {
    let mut flags = NodeFlags::empty();
    if (bsd_flags & SF_DATALESS) != 0 {
        flags |= NodeFlags::CLOUD_OFFLINE;
    }
    if (bsd_flags & UF_HIDDEN) != 0 || name.starts_with('.') {
        flags |= NodeFlags::HIDDEN;
    }
    if (bsd_flags & UF_COMPRESSED) != 0 {
        flags |= NodeFlags::COMPRESSED;
    }
    if (bsd_flags & (UF_IMMUTABLE | SF_IMMUTABLE)) != 0 {
        flags |= NodeFlags::READONLY;
    }
    if !flags.contains(NodeFlags::CLOUD_OFFLINE)
        && !flags.contains(NodeFlags::COMPRESSED)
        && logical > 0
        && allocated < logical
    {
        flags |= NodeFlags::SPARSE;
    }
    flags
}

/// Determine whether a directory's `st_dev` is permitted during a macOS scan.
///
/// Allows staying on `root_dev`, plus crossing from the Signed System Volume (`/`)
/// into its paired APFS Data volume (`data_dev`) via firmlinks, while blocking any
/// unrelated mounted filesystem.
#[inline]
pub fn is_allowed_macos_dev(entry_dev: u64, root_dev: u64, data_dev: Option<u64>) -> bool {
    entry_dev == root_dev || data_dev.is_some_and(|d| entry_dev == d)
}

/// Decide whether a discovered macOS directory should be opened and enumerated.
///
/// Evicted Apple FileProvider directories (iCloud Drive, OneDrive, Dropbox) carry
/// `SF_DATALESS` (`NodeFlags::CLOUD_OFFLINE`). We still record the directory node
/// itself, but must not open or enumerate it so scanning never triggers cloud hydration.
#[inline]
pub fn should_recurse_macos_dir(flags: NodeFlags) -> bool {
    flags.contains(NodeFlags::DIR) && !flags.contains(NodeFlags::CLOUD_OFFLINE)
}

#[inline]
fn read_u32_ne(buf: &[u8], cursor: &mut usize) -> Option<u32> {
    let end = cursor.checked_add(4)?;
    let bytes: [u8; 4] = buf.get(*cursor..end)?.try_into().ok()?;
    *cursor = end;
    Some(u32::from_ne_bytes(bytes))
}

#[inline]
fn read_i32_ne(buf: &[u8], cursor: &mut usize) -> Option<i32> {
    let end = cursor.checked_add(4)?;
    let bytes: [u8; 4] = buf.get(*cursor..end)?.try_into().ok()?;
    *cursor = end;
    Some(i32::from_ne_bytes(bytes))
}

#[inline]
fn read_u64_ne(buf: &[u8], cursor: &mut usize) -> Option<u64> {
    let end = cursor.checked_add(8)?;
    let bytes: [u8; 8] = buf.get(*cursor..end)?.try_into().ok()?;
    *cursor = end;
    Some(u64::from_ne_bytes(bytes))
}

#[inline]
fn read_i64_ne(buf: &[u8], cursor: &mut usize) -> Option<i64> {
    let end = cursor.checked_add(8)?;
    let bytes: [u8; 8] = buf.get(*cursor..end)?.try_into().ok()?;
    *cursor = end;
    Some(i64::from_ne_bytes(bytes))
}

#[inline]
fn read_timespec_secs_ne(buf: &[u8], cursor: &mut usize) -> Option<i64> {
    let tv_sec = read_i64_ne(buf, cursor)?;
    let _tv_nsec = read_i64_ne(buf, cursor)?;
    Some(tv_sec)
}

/// Parse a single entry from a Darwin `getattrlistbulk(2)` output buffer.
///
/// Follows the exact XNU packed 4-byte-aligned wire format:
/// 1. `u32 length` (total entry length in bytes, including this field)
/// 2. `ATTR_CMN_RETURNED_ATTRS` (`attribute_set_t`, 5 x `u32` = 20 bytes) — always first
/// 3. `ATTR_CMN_ERROR` (`u32`, 4 bytes) — per `getattrlistbulk(2)`, immediately follows
///    `ATTR_CMN_RETURNED_ATTRS` when set in `returned.commonattr`
/// 4. Remaining requested `commonattr` bits in ascending bit order
/// 5. Requested `dirattr` bits in ascending bit order (`ATTR_DIR_MOUNTSTATUS`)
/// 6. Requested `fileattr` bits in ascending bit order (`LINKCOUNT`, `ALLOCSIZE`, `DATALENGTH`)
///
/// Uses unaligned byte-slice reads (`from_ne_bytes`) so 8-byte values packed at 4-byte
/// boundaries never incur undefined behavior.
pub fn parse_getattrlistbulk_entry(entry_slice: &[u8]) -> Option<ParsedBulkEntry> {
    if entry_slice.len() < 24 {
        return None;
    }
    let mut cursor = 0usize;
    let entry_len = read_u32_ne(entry_slice, &mut cursor)? as usize;
    if entry_len < 24 || entry_len > entry_slice.len() {
        return None;
    }
    let entry = &entry_slice[..entry_len];

    // ATTR_CMN_RETURNED_ATTRS (attribute_set_t = 5 x u32)
    let returned_common = read_u32_ne(entry, &mut cursor)?;
    let _returned_vol = read_u32_ne(entry, &mut cursor)?;
    let returned_dir = read_u32_ne(entry, &mut cursor)?;
    let returned_file = read_u32_ne(entry, &mut cursor)?;
    let _returned_fork = read_u32_ne(entry, &mut cursor)?;

    if (returned_common & DARWIN_ATTR_CMN_RETURNED_ATTRS) == 0 {
        return None;
    }

    let mut parsed = ParsedBulkEntry {
        entry_len,
        error: None,
        name: None,
        dev: None,
        obj_type: None,
        crtime_secs: None,
        mtime_secs: None,
        atime_secs: None,
        access_mask: None,
        bsd_flags: 0,
        file_id: None,
        mount_status: None,
        link_count: None,
        alloc_size: None,
        data_length: None,
    };

    // Per Apple's getattrlistbulk(2) man page:
    // "The ATTR_CMN_ERROR attribute will be after ATTR_CMN_RETURNED_ATTRS attribute
    //  in the returned buffer."
    if (returned_common & DARWIN_ATTR_CMN_ERROR) != 0 {
        let err_code = read_u32_ne(entry, &mut cursor)?;
        if err_code != 0 {
            parsed.error = Some(err_code);
        }
    }

    if (returned_common & DARWIN_ATTR_CMN_NAME) != 0 {
        let ref_pos = cursor;
        let data_offset = read_i32_ne(entry, &mut cursor)?;
        let data_len = read_u32_ne(entry, &mut cursor)? as usize;
        if data_offset >= 0 && data_len > 0 {
            let name_start = ref_pos.checked_add(data_offset as usize)?;
            let name_end = name_start.checked_add(data_len)?;
            if name_end <= entry_len {
                let raw = &entry[name_start..name_end];
                let trimmed = raw.split(|&b| b == 0).next().unwrap_or(raw);
                parsed.name = Some(String::from_utf8_lossy(trimmed).into_owned());
            }
        }
    }

    if parsed.error.is_some() {
        return Some(parsed);
    }

    if (returned_common & DARWIN_ATTR_CMN_DEVID) != 0 {
        parsed.dev = Some(read_i32_ne(entry, &mut cursor)?);
    }
    if (returned_common & DARWIN_ATTR_CMN_OBJTYPE) != 0 {
        parsed.obj_type = Some(read_u32_ne(entry, &mut cursor)?);
    }
    if (returned_common & DARWIN_ATTR_CMN_CRTIME) != 0 {
        parsed.crtime_secs = Some(read_timespec_secs_ne(entry, &mut cursor)?);
    }
    if (returned_common & DARWIN_ATTR_CMN_MODTIME) != 0 {
        parsed.mtime_secs = Some(read_timespec_secs_ne(entry, &mut cursor)?);
    }
    if (returned_common & DARWIN_ATTR_CMN_ACCTIME) != 0 {
        parsed.atime_secs = Some(read_timespec_secs_ne(entry, &mut cursor)?);
    }
    if (returned_common & DARWIN_ATTR_CMN_ACCESSMASK) != 0 {
        parsed.access_mask = Some(read_u32_ne(entry, &mut cursor)?);
    }
    if (returned_common & DARWIN_ATTR_CMN_FLAGS) != 0 {
        parsed.bsd_flags = read_u32_ne(entry, &mut cursor)?;
    }
    if (returned_common & DARWIN_ATTR_CMN_FILEID) != 0 {
        parsed.file_id = Some(read_u64_ne(entry, &mut cursor)?);
    }

    // dirattr in ascending bit order
    if (returned_dir & DARWIN_ATTR_DIR_MOUNTSTATUS) != 0 {
        parsed.mount_status = Some(read_u32_ne(entry, &mut cursor)?);
    }

    // fileattr in strict ascending bit order: LINKCOUNT (0x1), ALLOCSIZE (0x4), DATALENGTH (0x200)
    if (returned_file & DARWIN_ATTR_FILE_LINKCOUNT) != 0 {
        parsed.link_count = Some(read_u32_ne(entry, &mut cursor)?);
    }
    if (returned_file & DARWIN_ATTR_FILE_ALLOCSIZE) != 0 {
        let raw = read_i64_ne(entry, &mut cursor)?;
        parsed.alloc_size = Some(raw.max(0) as u64);
    }
    if (returned_file & DARWIN_ATTR_FILE_DATALENGTH) != 0 {
        let raw = read_i64_ne(entry, &mut cursor)?;
        parsed.data_length = Some(raw.max(0) as u64);
    }

    Some(parsed)
}

#[cfg(target_os = "macos")]
const PROGRESS_INTERVAL_MS: u64 = 100;
#[cfg(target_os = "macos")]
const TOP_CHILDREN_LIMIT: usize = 10;
#[cfg(target_os = "macos")]
const BULK_BUF_SIZE: usize = 64 * 1024;

#[cfg(target_os = "macos")]
#[repr(align(8))]
struct AlignedBulkBuf([u8; BULK_BUF_SIZE]);

#[cfg(target_os = "macos")]
thread_local! {
    static THREAD_BULK_BUF: RefCell<Box<AlignedBulkBuf>> =
        RefCell::new(Box::new(AlignedBulkBuf([0u8; BULK_BUF_SIZE])));
}

#[cfg(target_os = "macos")]
struct OwnedFdGuard(libc::c_int);

#[cfg(target_os = "macos")]
impl Drop for OwnedFdGuard {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe {
                libc::close(self.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[inline]
fn is_permission_denied(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(code) if code == libc::EACCES || code == libc::EPERM)
}

#[cfg(target_os = "macos")]
fn join_posix_child(display_dir: &str, name: &str) -> String {
    if display_dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", display_dir.trim_end_matches('/'))
    }
}

#[cfg(target_os = "macos")]
struct PendingEntry {
    name: String,
    flags: NodeFlags,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
    ctime_secs: i64,
    atime_secs: i64,
    frn: u64,
    display_path: Option<String>,
    fs_path: Option<PathBuf>,
}

#[cfg(target_os = "macos")]
struct TopBucket {
    name: String,
    is_dir: bool,
    bytes: AtomicU64,
}

#[cfg(target_os = "macos")]
struct MacosWalkState<'a> {
    store: &'a Mutex<ScanStore>,
    mode: ScanMode,
    excludes: Option<&'a GlobSet>,
    seen_hardlinks: &'a Mutex<HashSet<(u64, u64)>>,
    cancel: &'a ScanCancelToken,
    on_progress: &'a (dyn Fn(ScanProgress) + Send + Sync),
    start: Instant,
    last_emit_ms: AtomicU64,
    files_scanned: AtomicU64,
    folders_scanned: AtomicU64,
    bytes_scanned: AtomicU64,
    access_denied: &'a AtomicU64,
    top_buckets: OnceLock<Vec<TopBucket>>,
}

#[cfg(target_os = "macos")]
impl<'a> MacosWalkState<'a> {
    fn maybe_emit_progress(&self) {
        let elapsed_ms = self.start.elapsed().as_millis() as u64;
        let last = self.last_emit_ms.load(Ordering::Relaxed);
        if elapsed_ms.saturating_sub(last) < PROGRESS_INTERVAL_MS {
            return;
        }
        if self
            .last_emit_ms
            .compare_exchange(last, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let top_children = self.snapshot_top_buckets();
        (self.on_progress)(ScanProgress {
            mode: self.mode,
            files_scanned: self.files_scanned.load(Ordering::Relaxed),
            folders_scanned: self.folders_scanned.load(Ordering::Relaxed),
            bytes_scanned: self.bytes_scanned.load(Ordering::Relaxed),
            elapsed_ms,
            access_denied_count: self.access_denied.load(Ordering::Relaxed),
            top_children,
        });
    }

    fn snapshot_top_buckets(&self) -> Vec<TopChildPreview> {
        let Some(buckets) = self.top_buckets.get() else {
            return Vec::new();
        };
        let mut items: Vec<TopChildPreview> = buckets
            .iter()
            .map(|b| TopChildPreview {
                name: b.name.clone(),
                bytes: b.bytes.load(Ordering::Relaxed),
                is_dir: b.is_dir,
            })
            .collect();
        items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        items.truncate(TOP_CHILDREN_LIMIT);
        items
    }
}

#[cfg(target_os = "macos")]
fn final_top_children(store: &ScanStore) -> Vec<TopChildPreview> {
    let mut items: Vec<TopChildPreview> = store
        .children_of(store.root_id())
        .map(|id| {
            let node = store.node(id);
            TopChildPreview {
                name: store.name(id).to_string(),
                bytes: node.logical_size,
                is_dir: node.is_dir(),
            }
        })
        .collect();
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    items.truncate(TOP_CHILDREN_LIMIT);
    items
}

#[cfg(target_os = "macos")]
struct TargetInfo {
    display: String,
    fs_path: PathBuf,
    root_dev: u64,
    data_dev: Option<u64>,
}

#[cfg(target_os = "macos")]
fn validate_macos_target(raw: &str) -> CoreResult<TargetInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput("empty scan target".into()));
    }
    let display = normalize_display_target(trimmed);
    let fs_path = PathBuf::from(&display);
    let meta = match std::fs::metadata(&fs_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(CoreError::NotFound(display));
        }
        Err(err) if is_permission_denied(&err) => {
            return Err(CoreError::AccessDenied(display));
        }
        Err(err) => return Err(CoreError::Io(err)),
    };
    if !meta.is_dir() {
        return Err(CoreError::InvalidInput(format!(
            "scan target is not a directory: {display}"
        )));
    }
    let root_dev = meta.dev();
    let ssv_root_dev = std::fs::metadata("/").ok().map(|m| m.dev());
    let data_dev = if ssv_root_dev == Some(root_dev) {
        std::fs::metadata("/System/Volumes/Data")
            .ok()
            .map(|m| m.dev())
    } else {
        None
    };
    Ok(TargetInfo {
        display,
        fs_path,
        root_dev,
        data_dev,
    })
}

#[cfg(target_os = "macos")]
pub fn scan_macos_targets(
    opts: &ScanOptions,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(ScanProgress) + Send + Sync,
) -> CoreResult<ScanStore> {
    if opts.targets.is_empty() {
        return Err(CoreError::InvalidInput("no scan targets provided".into()));
    }
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let excludes = build_excludes(&opts.exclude_patterns)?;
    let mut targets = Vec::with_capacity(opts.targets.len());
    for raw in &opts.targets {
        targets.push(validate_macos_target(raw)?);
    }

    let is_combined = targets.len() > 1;
    let mode = if is_combined {
        ScanMode::Combined
    } else {
        ScanMode::Apfs
    };
    let root_label = if is_combined {
        "[Combined Scan]".to_string()
    } else {
        targets[0].display.clone()
    };

    let mut store = ScanStore::new(root_label, mode);
    let root_id = store.root_id();

    let mut initial_tasks = Vec::with_capacity(targets.len());
    let top_buckets = OnceLock::new();

    if is_combined {
        let mut buckets = Vec::with_capacity(targets.len());
        for (idx, target) in targets.into_iter().enumerate() {
            let child_id = store.add_node(
                root_id,
                &target.display,
                NodeFlags::DIR,
                0,
                0,
                0,
                0,
                0,
                0,
            );
            buckets.push(TopBucket {
                name: target.display.clone(),
                is_dir: true,
                bytes: AtomicU64::new(0),
            });
            let scan_root = target.display.clone();
            initial_tasks.push((
                child_id,
                scan_root,
                target.display,
                target.fs_path,
                target.root_dev,
                target.data_dev,
                Some(idx),
                false,
            ));
        }
        let _ = top_buckets.set(buckets);
    } else {
        let target = targets.into_iter().next().unwrap();
        let scan_root = target.display.clone();
        initial_tasks.push((
            root_id,
            scan_root,
            target.display,
            target.fs_path,
            target.root_dev,
            target.data_dev,
            None,
            true,
        ));
    }

    let store_mutex = Mutex::new(store);
    let seen_hardlinks = Mutex::new(HashSet::new());
    let access_denied = AtomicU64::new(0);

    let state = MacosWalkState {
        store: &store_mutex,
        mode,
        excludes: excludes.as_ref(),
        seen_hardlinks: &seen_hardlinks,
        cancel,
        on_progress: &on_progress,
        start: Instant::now(),
        last_emit_ms: AtomicU64::new(0),
        files_scanned: AtomicU64::new(0),
        folders_scanned: AtomicU64::new(if is_combined {
            initial_tasks.len() as u64
        } else {
            0
        }),
        bytes_scanned: AtomicU64::new(0),
        access_denied: &access_denied,
        top_buckets,
    };

    rayon::scope(|scope| {
        for (
            dir_id,
            scan_root,
            display,
            fs_path,
            root_dev,
            data_dev,
            bucket_idx,
            is_single_root,
        ) in initial_tasks
        {
            let state_ref = &state;
            scope.spawn(move |s| {
                walk_macos_dir_scoped(
                    s,
                    state_ref,
                    dir_id,
                    scan_root,
                    display,
                    fs_path,
                    root_dev,
                    data_dev,
                    bucket_idx,
                    is_single_root,
                    true,
                );
            });
        }
    });

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let denied = access_denied.load(Ordering::Relaxed);
    let elapsed_ms = state.start.elapsed().as_millis() as u64;
    let mut store = store_mutex
        .into_inner()
        .map_err(|_| CoreError::Other("scan store mutex poisoned".into()))?;
    store.set_access_denied_count(denied);
    store.finalize_aggregation();

    let root = store.node(store.root_id());
    let top_children = final_top_children(&store);
    on_progress(ScanProgress {
        mode,
        files_scanned: u64::from(root.file_count),
        folders_scanned: u64::from(root.folder_count),
        bytes_scanned: root.logical_size,
        elapsed_ms,
        access_denied_count: denied,
        top_children,
    });

    Ok(store)
}

#[cfg(target_os = "macos")]
#[allow(clippy::too_many_arguments)]
fn read_dir_with_getattrlistbulk(
    fd: libc::c_int,
    dir_dev: u64,
    scan_root: &str,
    display_dir: &str,
    fs_dir: &Path,
    root_dev: u64,
    data_dev: Option<u64>,
    ctx: &MacosWalkState<'_>,
) -> Result<(Vec<PendingEntry>, u64, u64, u64), i32> {
    let mut attrlist: libc::attrlist = unsafe { std::mem::zeroed() };
    attrlist.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    attrlist.commonattr = DARWIN_ATTR_CMN_RETURNED_ATTRS
        | DARWIN_ATTR_CMN_ERROR
        | DARWIN_ATTR_CMN_NAME
        | DARWIN_ATTR_CMN_DEVID
        | DARWIN_ATTR_CMN_OBJTYPE
        | DARWIN_ATTR_CMN_CRTIME
        | DARWIN_ATTR_CMN_MODTIME
        | DARWIN_ATTR_CMN_ACCTIME
        | DARWIN_ATTR_CMN_ACCESSMASK
        | DARWIN_ATTR_CMN_FLAGS
        | DARWIN_ATTR_CMN_FILEID;
    attrlist.dirattr = DARWIN_ATTR_DIR_MOUNTSTATUS;
    attrlist.fileattr =
        DARWIN_ATTR_FILE_LINKCOUNT | DARWIN_ATTR_FILE_ALLOCSIZE | DARWIN_ATTR_FILE_DATALENGTH;

    let mut entries = Vec::new();
    let mut local_files = 0u64;
    let mut local_folders = 0u64;
    let mut local_bytes = 0u64;

    THREAD_BULK_BUF.with(|cell| {
        let mut fallback_buf;
        let mut borrowed = cell.try_borrow_mut().ok();
        let buf: &mut [u8] = if let Some(ref mut b) = borrowed {
            &mut b.0
        } else {
            fallback_buf = Box::new(AlignedBulkBuf([0u8; BULK_BUF_SIZE]));
            &mut fallback_buf.0
        };

        loop {
            if ctx.cancel.is_cancelled() {
                return Ok((Vec::new(), 0, 0, 0));
            }

            let count = unsafe {
                libc::getattrlistbulk(
                    fd,
                    (&mut attrlist as *mut libc::attrlist).cast::<libc::c_void>(),
                    buf.as_mut_ptr().cast::<libc::c_void>(),
                    buf.len(),
                    0u64,
                )
            };

            if count == 0 {
                break;
            }
            if count < 0 {
                let raw = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if raw == libc::EINTR {
                    continue;
                }
                if raw == libc::EACCES || raw == libc::EPERM {
                    ctx.access_denied.fetch_add(1, Ordering::Relaxed);
                    break;
                }
                if entries.is_empty()
                    && matches!(
                        raw,
                        libc::ENOTSUP | libc::EOPNOTSUPP | libc::EINVAL | libc::ERANGE
                    )
                {
                    return Err(raw);
                }
                break;
            }

            let mut cursor = 0usize;
            for _ in 0..(count as usize) {
                if ctx.cancel.is_cancelled() {
                    return Ok((Vec::new(), 0, 0, 0));
                }
                if cursor >= buf.len() {
                    break;
                }
                let Some(parsed) = parse_getattrlistbulk_entry(&buf[cursor..]) else {
                    break;
                };
                cursor = cursor.saturating_add(parsed.entry_len);

                if let Some(err_code) = parsed.error {
                    if err_code == libc::EACCES as u32 || err_code == libc::EPERM as u32 {
                        ctx.access_denied.fetch_add(1, Ordering::Relaxed);
                    }
                    continue;
                }

                let Some(name) = parsed.name else {
                    continue;
                };
                if name.is_empty() || name == "." || name == ".." {
                    continue;
                }

                let child_display = join_posix_child(display_dir, &name);
                if should_skip_macos_scan_path(scan_root, &child_display) {
                    continue;
                }
                if ctx
                    .excludes
                    .is_some_and(|set| set.is_match(&name) || set.is_match(&child_display))
                {
                    continue;
                }

                let obj_type = parsed.obj_type.unwrap_or(0);
                let is_symlink = obj_type == DARWIN_VLNK;
                let is_dir = obj_type == DARWIN_VDIR;
                let is_regular = obj_type == DARWIN_VREG;

                // Skip nested mountpoints / autofs triggers without calling open() on them.
                if is_dir
                    && parsed.mount_status.is_some_and(|status| {
                        (status & (DARWIN_DIR_MNTSTATUS_MNTPOINT | DARWIN_DIR_MNTSTATUS_TRIGGER))
                            != 0
                    })
                {
                    continue;
                }

                let entry_dev = parsed.dev.map(|d| i64::from(d) as u64).unwrap_or(dir_dev);
                if is_dir && !is_allowed_macos_dev(entry_dev, root_dev, data_dev) {
                    continue;
                }

                let (logical_size, allocated_size, flags, frn) = if is_regular {
                    let logical = parsed.data_length.unwrap_or(0);
                    let mut allocated = parsed.alloc_size.unwrap_or(0);
                    let mut flags = map_darwin_bsd_flags(parsed.bsd_flags, &name, logical, allocated);
                    if flags.contains(NodeFlags::CLOUD_OFFLINE) {
                        allocated = 0;
                    }
                    if parsed.access_mask.is_some_and(|mode| (mode & 0o222) == 0) {
                        flags |= NodeFlags::READONLY;
                    }

                    let ino = parsed.file_id.unwrap_or(0);
                    let link_count = parsed.link_count.unwrap_or(1);
                    if link_count > 1 && ino != 0 {
                        let key = (entry_dev, ino);
                        let first_seen = ctx
                            .seen_hardlinks
                            .lock()
                            .map(|mut set| set.insert(key))
                            .unwrap_or(true);
                        if !first_seen {
                            flags |= NodeFlags::HARDLINK_DEDUPED;
                            flags.remove(NodeFlags::SPARSE);
                            allocated = 0;
                        }
                    }

                    (logical, allocated, flags, ino)
                } else {
                    let mut flags = map_darwin_bsd_flags(parsed.bsd_flags, &name, 0, 0);
                    if is_dir {
                        flags |= NodeFlags::DIR;
                    }
                    if is_symlink {
                        flags |= NodeFlags::SYMLINK;
                    }
                    if !is_symlink && parsed.access_mask.is_some_and(|mode| (mode & 0o222) == 0) {
                        flags |= NodeFlags::READONLY;
                    }
                    (0, 0, flags, 0)
                };

                let mtime_secs = parsed.mtime_secs.unwrap_or(0);
                let ctime_secs = parsed.crtime_secs.unwrap_or(mtime_secs);
                let atime_secs = parsed.atime_secs.unwrap_or(0);

                let (next_display, next_path) = if is_dir {
                    local_folders += 1;
                    if should_recurse_macos_dir(flags) {
                        (Some(child_display), Some(fs_dir.join(&name)))
                    } else {
                        (None, None)
                    }
                } else {
                    local_files += 1;
                    local_bytes = local_bytes.saturating_add(logical_size);
                    (None, None)
                };

                entries.push(PendingEntry {
                    name,
                    flags,
                    logical_size,
                    allocated_size,
                    mtime_secs,
                    ctime_secs,
                    atime_secs,
                    frn,
                    display_path: next_display,
                    fs_path: next_path,
                });
            }
        }

        Ok((entries, local_files, local_folders, local_bytes))
    })
}

#[cfg(target_os = "macos")]
#[allow(clippy::too_many_arguments)]
fn walk_macos_dir_scoped<'scope>(
    scope: &rayon::Scope<'scope>,
    ctx: &'scope MacosWalkState<'scope>,
    parent_id: NodeId,
    scan_root: String,
    display_dir: String,
    fs_dir: PathBuf,
    root_dev: u64,
    data_dev: Option<u64>,
    bucket_idx: Option<usize>,
    is_single_root: bool,
    is_target_root: bool,
) {
    if ctx.cancel.is_cancelled() {
        return;
    }

    let Ok(c_path) = CString::new(fs_dir.as_os_str().as_bytes()) else {
        return;
    };

    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        if is_permission_denied(&err) {
            ctx.access_denied.fetch_add(1, Ordering::Relaxed);
        }
        return;
    }

    let (dir_dev, bulk_result) = {
        let _fd_guard = OwnedFdGuard(fd);
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let dir_dev = if unsafe { libc::fstat(fd, &mut st) } == 0 {
            i64::from(st.st_dev) as u64
        } else {
            root_dev
        };

        // Defense-in-depth mount boundary guard after open() (catches mountpoints
        // even on filesystems that omit ATTR_DIR_MOUNTSTATUS, while permitting APFS
        // firmlinks from SSV root into the paired Data volume).
        if !is_target_root && !is_allowed_macos_dev(dir_dev, root_dev, data_dev) {
            return;
        }

        let res = read_dir_with_getattrlistbulk(
            fd,
            dir_dev,
            &scan_root,
            &display_dir,
            &fs_dir,
            root_dev,
            data_dev,
            ctx,
        );
        (dir_dev, res)
    };

    let (entries, local_files, local_folders, local_bytes) = match bulk_result {
        Ok(res) => res,
        Err(_) => {
            // Filesystem does not support getattrlistbulk (e.g. SMB/NFS/exFAT/FUSE):
            // fall back cleanly to the portable POSIX walker for this subtree.
            let skip_root = scan_root.clone();
            let skip_pred = move |candidate: &str| should_skip_macos_scan_path(&skip_root, candidate);
            walk_posix_dir_into(
                &fs_dir,
                &display_dir,
                parent_id,
                ctx.store,
                dir_dev,
                false,
                &skip_pred,
                ctx.excludes,
                ctx.seen_hardlinks,
                ctx.access_denied,
                ctx.cancel,
                ctx.on_progress,
                ctx.mode,
            );
            return;
        }
    };

    if entries.is_empty() || ctx.cancel.is_cancelled() {
        return;
    }

    let mut subdirs = Vec::new();
    let mut root_buckets = if is_single_root {
        Some(Vec::with_capacity(entries.len()))
    } else {
        None
    };

    {
        let Ok(mut store) = ctx.store.lock() else {
            return;
        };
        for (idx, entry) in entries.into_iter().enumerate() {
            let child_is_dir = entry.flags.contains(NodeFlags::DIR);
            let child_bucket = if let Some(ref mut buckets) = root_buckets {
                buckets.push(TopBucket {
                    name: entry.name.clone(),
                    is_dir: child_is_dir,
                    bytes: AtomicU64::new(entry.logical_size),
                });
                Some(idx)
            } else {
                bucket_idx
            };

            let child_id = store.add_node(
                parent_id,
                &entry.name,
                entry.flags,
                entry.logical_size,
                entry.allocated_size,
                entry.mtime_secs,
                entry.ctime_secs,
                entry.atime_secs,
                entry.frn,
            );

            if let (Some(child_display), Some(child_path)) = (entry.display_path, entry.fs_path) {
                subdirs.push((child_id, child_display, child_path, child_bucket));
            }
        }
    }

    if let Some(buckets) = root_buckets {
        let _ = ctx.top_buckets.set(buckets);
    } else if let (Some(idx), Some(buckets)) = (bucket_idx, ctx.top_buckets.get())
        && local_bytes > 0
    {
        buckets[idx].bytes.fetch_add(local_bytes, Ordering::Relaxed);
    }

    ctx.files_scanned.fetch_add(local_files, Ordering::Relaxed);
    ctx.folders_scanned
        .fetch_add(local_folders, Ordering::Relaxed);
    ctx.bytes_scanned.fetch_add(local_bytes, Ordering::Relaxed);
    ctx.maybe_emit_progress();

    for (child_id, child_display, child_path, child_bucket) in subdirs {
        if ctx.cancel.is_cancelled() {
            return;
        }
        let next_scan_root = scan_root.clone();
        scope.spawn(move |s| {
            walk_macos_dir_scoped(
                s,
                ctx,
                child_id,
                next_scan_root,
                child_display,
                child_path,
                root_dev,
                data_dev,
                child_bucket,
                false,
                false,
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_ne_bytes());
    }

    fn push_i32(buf: &mut Vec<u8>, v: i32) {
        buf.extend_from_slice(&v.to_ne_bytes());
    }

    fn push_u64(buf: &mut Vec<u8>, v: u64) {
        buf.extend_from_slice(&v.to_ne_bytes());
    }

    fn push_i64(buf: &mut Vec<u8>, v: i64) {
        buf.extend_from_slice(&v.to_ne_bytes());
    }

    struct MockBulkEntry<'a> {
        commonattr: u32,
        dirattr: u32,
        fileattr: u32,
        error: Option<u32>,
        name: Option<&'a str>,
        dev: Option<i32>,
        obj_type: Option<u32>,
        crtime: Option<i64>,
        mtime: Option<i64>,
        atime: Option<i64>,
        access_mask: Option<u32>,
        bsd_flags: Option<u32>,
        file_id: Option<u64>,
        mount_status: Option<u32>,
        link_count: Option<u32>,
        alloc_size: Option<i64>,
        data_length: Option<i64>,
    }

    fn build_mock_bulk_entry(e: &MockBulkEntry<'_>) -> Vec<u8> {
        let mut buf = Vec::new();
        // Placeholder for entry length (u32)
        push_u32(&mut buf, 0);
        // ATTR_CMN_RETURNED_ATTRS (attribute_set_t = 5 * u32)
        push_u32(&mut buf, e.commonattr | DARWIN_ATTR_CMN_RETURNED_ATTRS);
        push_u32(&mut buf, 0); // volattr
        push_u32(&mut buf, e.dirattr);
        push_u32(&mut buf, e.fileattr);
        push_u32(&mut buf, 0); // forkattr

        // ATTR_CMN_ERROR immediately follows ATTR_CMN_RETURNED_ATTRS per getattrlistbulk(2)
        if e.commonattr & DARWIN_ATTR_CMN_ERROR != 0 {
            push_u32(&mut buf, e.error.unwrap_or(0));
        }

        let name_ref_pos = if e.commonattr & DARWIN_ATTR_CMN_NAME != 0 {
            let pos = buf.len();
            push_i32(&mut buf, 0); // attr_dataoffset placeholder
            push_u32(&mut buf, 0); // attr_length placeholder
            Some(pos)
        } else {
            None
        };

        if e.commonattr & DARWIN_ATTR_CMN_DEVID != 0 {
            push_i32(&mut buf, e.dev.unwrap_or(0));
        }
        if e.commonattr & DARWIN_ATTR_CMN_OBJTYPE != 0 {
            push_u32(&mut buf, e.obj_type.unwrap_or(0));
        }
        if e.commonattr & DARWIN_ATTR_CMN_CRTIME != 0 {
            push_i64(&mut buf, e.crtime.unwrap_or(0));
            push_i64(&mut buf, 123_456);
        }
        if e.commonattr & DARWIN_ATTR_CMN_MODTIME != 0 {
            push_i64(&mut buf, e.mtime.unwrap_or(0));
            push_i64(&mut buf, 654_321);
        }
        if e.commonattr & DARWIN_ATTR_CMN_ACCTIME != 0 {
            push_i64(&mut buf, e.atime.unwrap_or(0));
            push_i64(&mut buf, 0);
        }
        if e.commonattr & DARWIN_ATTR_CMN_ACCESSMASK != 0 {
            push_u32(&mut buf, e.access_mask.unwrap_or(0o644));
        }
        if e.commonattr & DARWIN_ATTR_CMN_FLAGS != 0 {
            push_u32(&mut buf, e.bsd_flags.unwrap_or(0));
        }
        if e.commonattr & DARWIN_ATTR_CMN_FILEID != 0 {
            push_u64(&mut buf, e.file_id.unwrap_or(0));
        }

        if e.dirattr & DARWIN_ATTR_DIR_MOUNTSTATUS != 0 {
            push_u32(&mut buf, e.mount_status.unwrap_or(0));
        }

        // fileattr in strict ascending bit order: LINKCOUNT (0x1), ALLOCSIZE (0x4), DATALENGTH (0x200)
        if e.fileattr & DARWIN_ATTR_FILE_LINKCOUNT != 0 {
            push_u32(&mut buf, e.link_count.unwrap_or(1));
        }
        if e.fileattr & DARWIN_ATTR_FILE_ALLOCSIZE != 0 {
            push_i64(&mut buf, e.alloc_size.unwrap_or(0));
        }
        if e.fileattr & DARWIN_ATTR_FILE_DATALENGTH != 0 {
            push_i64(&mut buf, e.data_length.unwrap_or(0));
        }

        if let (Some(pos), Some(name)) = (name_ref_pos, e.name) {
            let name_start = buf.len();
            let offset = (name_start - pos) as i32;
            let name_bytes = name.as_bytes();
            let attr_len = (name_bytes.len() + 1) as u32;
            buf.extend_from_slice(name_bytes);
            buf.push(0); // NUL terminator
            while !buf.len().is_multiple_of(8) {
                buf.push(0);
            }
            buf[pos..pos + 4].copy_from_slice(&offset.to_ne_bytes());
            buf[pos + 4..pos + 8].copy_from_slice(&attr_len.to_ne_bytes());
        } else {
            while !buf.len().is_multiple_of(8) {
                buf.push(0);
            }
        }

        let total_len = buf.len() as u32;
        buf[0..4].copy_from_slice(&total_len.to_ne_bytes());
        buf
    }

    #[test]
    fn macos_scanner_skips_firmlink_double_count_and_virtual_mounts() {
        assert!(should_skip_macos_scan_path("/", "/System/Volumes/Data"));
        assert!(should_skip_macos_scan_path("/", "/System/Volumes/VM"));
        assert!(should_skip_macos_scan_path("/", "/System/Volumes/Preboot"));
        assert!(should_skip_macos_scan_path("/", "/System/Volumes/Update"));
        assert!(should_skip_macos_scan_path("/", "/System/Volumes/Recovery"));
        assert!(should_skip_macos_scan_path(
            "/System",
            "/System/Volumes/Data"
        ));
        assert!(should_skip_macos_scan_path(
            "/System/Volumes",
            "/System/Volumes/Data"
        ));
        assert!(should_skip_macos_scan_path(
            "/System/Volumes",
            "/System/Volumes/VM"
        ));
        assert!(should_skip_macos_scan_path("/", "/Volumes"));
        assert!(should_skip_macos_scan_path("/", "/dev"));
        assert!(should_skip_macos_scan_path("/", "/net"));
        assert!(should_skip_macos_scan_path("/", "/home"));

        assert!(!should_skip_macos_scan_path("/", "/Users"));
        assert!(!should_skip_macos_scan_path("/", "/Applications"));
        assert!(!should_skip_macos_scan_path("/", "/Library"));
        assert!(!should_skip_macos_scan_path(
            "/Volumes/ExternalSSD",
            "/Volumes/ExternalSSD/Projects"
        ));
        assert!(!should_skip_macos_scan_path(
            "/System/Volumes/Data",
            "/System/Volumes/Data/Users"
        ));
    }

    #[test]
    fn macos_bsd_flags_map_dataless_hidden_compressed_sparse() {
        // SF_DATALESS sets CLOUD_OFFLINE and must not also set SPARSE
        let dataless = map_darwin_bsd_flags(SF_DATALESS, "cloud.mov", 500_000, 0);
        assert!(dataless.contains(NodeFlags::CLOUD_OFFLINE));
        assert!(!dataless.contains(NodeFlags::SPARSE));

        // UF_HIDDEN sets HIDDEN
        let hidden_flag = map_darwin_bsd_flags(UF_HIDDEN, "Library", 0, 0);
        assert!(hidden_flag.contains(NodeFlags::HIDDEN));

        // Leading '.' sets HIDDEN even without UF_HIDDEN
        let dotfile = map_darwin_bsd_flags(0, ".DS_Store", 4096, 4096);
        assert!(dotfile.contains(NodeFlags::HIDDEN));

        // UF_COMPRESSED sets COMPRESSED and does not falsely set SPARSE
        let compressed = map_darwin_bsd_flags(UF_COMPRESSED, "app.bin", 16_384, 4_096);
        assert!(compressed.contains(NodeFlags::COMPRESSED));
        assert!(!compressed.contains(NodeFlags::SPARSE));

        // Sparse regular file (allocated < logical, not compressed, not dataless)
        let sparse = map_darwin_bsd_flags(0, "disk.img", 1_048_576, 4_096);
        assert!(sparse.contains(NodeFlags::SPARSE));
        assert!(!sparse.contains(NodeFlags::CLOUD_OFFLINE));
        assert!(!sparse.contains(NodeFlags::COMPRESSED));

        // UF_IMMUTABLE / SF_IMMUTABLE map to READONLY
        assert!(map_darwin_bsd_flags(UF_IMMUTABLE, "locked.txt", 10, 4096)
            .contains(NodeFlags::READONLY));
        assert!(map_darwin_bsd_flags(SF_IMMUTABLE, "sys.txt", 10, 4096)
            .contains(NodeFlags::READONLY));
    }

    #[test]
    fn macos_dataless_directory_is_recorded_without_recursing() {
        let dataless_dir = map_darwin_bsd_flags(SF_DATALESS, "iCloudFolder", 0, 0) | NodeFlags::DIR;
        assert!(dataless_dir.contains(NodeFlags::DIR));
        assert!(dataless_dir.contains(NodeFlags::CLOUD_OFFLINE));
        assert!(!should_recurse_macos_dir(dataless_dir));

        let regular_dir = map_darwin_bsd_flags(0, "Projects", 0, 0) | NodeFlags::DIR;
        assert!(should_recurse_macos_dir(regular_dir));

        let hidden_dir = map_darwin_bsd_flags(UF_HIDDEN, ".git", 0, 0) | NodeFlags::DIR;
        assert!(should_recurse_macos_dir(hidden_dir));

        let regular_file = map_darwin_bsd_flags(0, "notes.txt", 128, 4096);
        assert!(!should_recurse_macos_dir(regular_file));
    }

    #[test]
    fn macos_dev_crossing_allows_only_root_and_paired_data_volume() {
        assert!(is_allowed_macos_dev(100, 100, Some(200)));
        assert!(is_allowed_macos_dev(200, 100, Some(200)));
        assert!(!is_allowed_macos_dev(300, 100, Some(200)));
        assert!(!is_allowed_macos_dev(200, 100, None));
    }

    #[test]
    fn parse_getattrlistbulk_entry_decodes_regular_file_with_unaligned_u64s() {
        let raw = build_mock_bulk_entry(&MockBulkEntry {
            commonattr: DARWIN_ATTR_CMN_NAME
                | DARWIN_ATTR_CMN_DEVID
                | DARWIN_ATTR_CMN_OBJTYPE
                | DARWIN_ATTR_CMN_CRTIME
                | DARWIN_ATTR_CMN_MODTIME
                | DARWIN_ATTR_CMN_ACCTIME
                | DARWIN_ATTR_CMN_ACCESSMASK
                | DARWIN_ATTR_CMN_FLAGS
                | DARWIN_ATTR_CMN_FILEID,
            dirattr: 0,
            fileattr: DARWIN_ATTR_FILE_LINKCOUNT
                | DARWIN_ATTR_FILE_ALLOCSIZE
                | DARWIN_ATTR_FILE_DATALENGTH,
            error: None,
            name: Some("photo.heic"),
            dev: Some(0x0100_0004),
            obj_type: Some(DARWIN_VREG),
            crtime: Some(1_700_000_001),
            mtime: Some(1_700_000_002),
            atime: Some(1_700_000_003),
            access_mask: Some(0o100_444),
            bsd_flags: Some(UF_HIDDEN | UF_COMPRESSED),
            file_id: Some(0xDEAD_BEEF_CAFE_0001),
            mount_status: None,
            link_count: Some(2),
            alloc_size: Some(8_192),
            data_length: Some(24_576),
        });

        let parsed = parse_getattrlistbulk_entry(&raw).expect("valid regular file entry");
        assert_eq!(parsed.entry_len, raw.len());
        assert_eq!(parsed.error, None);
        assert_eq!(parsed.name.as_deref(), Some("photo.heic"));
        assert_eq!(parsed.dev, Some(0x0100_0004));
        assert_eq!(parsed.obj_type, Some(DARWIN_VREG));
        assert_eq!(parsed.crtime_secs, Some(1_700_000_001));
        assert_eq!(parsed.mtime_secs, Some(1_700_000_002));
        assert_eq!(parsed.atime_secs, Some(1_700_000_003));
        assert_eq!(parsed.access_mask, Some(0o100_444));
        assert_eq!(parsed.bsd_flags, UF_HIDDEN | UF_COMPRESSED);
        assert_eq!(parsed.file_id, Some(0xDEAD_BEEF_CAFE_0001));
        assert_eq!(parsed.mount_status, None);
        assert_eq!(parsed.link_count, Some(2));
        assert_eq!(parsed.alloc_size, Some(8_192));
        assert_eq!(parsed.data_length, Some(24_576));
    }

    #[test]
    fn parse_getattrlistbulk_entry_handles_error_after_returned_attrs_and_multi_entry_buffer() {
        let dir_entry = build_mock_bulk_entry(&MockBulkEntry {
            commonattr: DARWIN_ATTR_CMN_NAME
                | DARWIN_ATTR_CMN_OBJTYPE
                | DARWIN_ATTR_CMN_MODTIME
                | DARWIN_ATTR_CMN_FLAGS
                | DARWIN_ATTR_CMN_FILEID,
            dirattr: DARWIN_ATTR_DIR_MOUNTSTATUS,
            fileattr: 0,
            error: None,
            name: Some("Documents"),
            dev: None,
            obj_type: Some(DARWIN_VDIR),
            crtime: None,
            mtime: Some(1_710_000_000),
            atime: None,
            access_mask: None,
            bsd_flags: Some(0),
            file_id: Some(42),
            mount_status: Some(DARWIN_DIR_MNTSTATUS_MNTPOINT),
            link_count: None,
            alloc_size: None,
            data_length: None,
        });

        let err_entry = build_mock_bulk_entry(&MockBulkEntry {
            commonattr: DARWIN_ATTR_CMN_ERROR | DARWIN_ATTR_CMN_NAME,
            dirattr: 0,
            fileattr: 0,
            error: Some(13), // EACCES
            name: Some("Secret"),
            dev: None,
            obj_type: None,
            crtime: None,
            mtime: None,
            atime: None,
            access_mask: None,
            bsd_flags: None,
            file_id: None,
            mount_status: None,
            link_count: None,
            alloc_size: None,
            data_length: None,
        });

        let mut combined = Vec::new();
        combined.extend_from_slice(&dir_entry);
        combined.extend_from_slice(&err_entry);

        let first = parse_getattrlistbulk_entry(&combined).expect("first entry");
        assert_eq!(first.name.as_deref(), Some("Documents"));
        assert_eq!(first.obj_type, Some(DARWIN_VDIR));
        assert_eq!(first.file_id, Some(42));
        assert_eq!(first.mount_status, Some(DARWIN_DIR_MNTSTATUS_MNTPOINT));
        assert_eq!(first.data_length, None);

        let second =
            parse_getattrlistbulk_entry(&combined[first.entry_len..]).expect("second entry");
        assert_eq!(second.error, Some(13));
        assert_eq!(second.name.as_deref(), Some("Secret"));
        assert_eq!(first.entry_len + second.entry_len, combined.len());

        // Truncated or malformed buffers return None safely without panicking
        assert_eq!(parse_getattrlistbulk_entry(&[]), None);
        assert_eq!(parse_getattrlistbulk_entry(&[0, 0, 0, 0]), None);
        assert_eq!(parse_getattrlistbulk_entry(&combined[..10]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_scan_targets_walks_tempdir_in_apfs_mode() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let file_a = sub.join("a.bin");
        std::fs::write(&file_a, vec![0xABu8; 16_384]).unwrap();
        let hidden = dir.path().join(".hidden");
        std::fs::write(&hidden, b"secret").unwrap();
        let hardlink = dir.path().join("a_link.bin");
        std::fs::hard_link(&file_a, &hardlink).unwrap();
        let symlink = dir.path().join("sym_sub");
        std::os::unix::fs::symlink(&sub, &symlink).unwrap();

        let opts = ScanOptions {
            targets: vec![dir.path().to_string_lossy().into_owned()],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        let cancel = ScanCancelToken::new();
        let store = scan_macos_targets(&opts, &cancel, |_| {}).expect("APFS scan should succeed");

        assert_eq!(store.scan_mode(), ScanMode::Apfs);
        let root = store.node(store.root_id());
        // Files: a.bin, .hidden, a_link.bin, sym_sub (4 non-dir nodes)
        assert_eq!(root.file_count, 4);
        assert_eq!(root.folder_count, 1);
        // Logical includes both hardlink entries (16384 + 16384 + 6), while allocated deduplicates one hardlink
        assert_eq!(root.logical_size, 16_384 + 16_384 + 6);
        assert!(root.allocated_size > 0);
        assert!(root.allocated_size < 16_384 * 2);

        let mut saw_hidden = false;
        let mut saw_symlink = false;
        let mut deduped_count = 0usize;
        for idx in 1..store.len() {
            let id = NodeId(idx as u32);
            let n = store.node(id);
            let name = store.name(id);
            if name == ".hidden" {
                assert!(n.flags.contains(NodeFlags::HIDDEN));
                saw_hidden = true;
            }
            if name == "sym_sub" {
                assert!(n.flags.contains(NodeFlags::SYMLINK));
                assert_eq!(n.logical_size, 0);
                saw_symlink = true;
            }
            if (name == "a.bin" || name == "a_link.bin")
                && n.flags.contains(NodeFlags::HARDLINK_DEDUPED)
            {
                deduped_count += 1;
            }
        }
        assert!(saw_hidden, "expected .hidden node with HIDDEN flag");
        assert!(saw_symlink, "expected sym_sub node with SYMLINK flag");
        assert_eq!(deduped_count, 1, "expected exactly one hardlink copy to be deduped");
    }
}
