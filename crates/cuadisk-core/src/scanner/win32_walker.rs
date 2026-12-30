use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use crate::drives::query_cluster_size;
use crate::scanner::{
    normalize_display_target, to_extended_path, ScanCancelToken, ScanMode, ScanOptions,
    ScanProgress, TopChildPreview,
};
use crate::{CoreError, CoreResult, NodeFlags, NodeId, ScanStore};

const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const FILETIME_TICKS_PER_SEC: u64 = 10_000_000;
const PROGRESS_INTERVAL_MS: u64 = 100;
const TOP_CHILDREN_LIMIT: usize = 10;

pub(crate) fn filetime_to_unix_secs(low: u32, high: u32) -> i64 {
    let ticks = (u64::from(high) << 32) | u64::from(low);
    if ticks == 0 {
        return 0;
    }
    (ticks / FILETIME_TICKS_PER_SEC) as i64 - WINDOWS_TO_UNIX_EPOCH_SECS
}

pub(crate) fn round_up_to_cluster(size: u64, cluster_size: u64) -> u64 {
    if size == 0 || cluster_size <= 1 {
        return size;
    }
    let rem = size % cluster_size;
    if rem == 0 {
        size
    } else {
        size.saturating_add(cluster_size - rem)
    }
}

pub(crate) fn build_excludes(patterns: &[String]) -> CoreResult<Option<GlobSet>> {
    let mut builder = GlobSetBuilder::new();
    let mut count = 0usize;
    for raw in patterns {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let normalized = trimmed.replace('\\', "/");
        let glob = GlobBuilder::new(&normalized)
            .case_insensitive(true)
            .literal_separator(false)
            .build()
            .map_err(|e| CoreError::InvalidInput(format!("invalid exclude pattern '{raw}': {e}")))?;
        builder.add(glob);
        count += 1;
    }
    if count == 0 {
        return Ok(None);
    }
    let set = builder
        .build()
        .map_err(|e| CoreError::InvalidInput(format!("failed to compile exclude patterns: {e}")))?;
    Ok(Some(set))
}

#[inline]
pub(crate) fn is_excluded(excludes: &Option<GlobSet>, name: &str, full_slash_path: &str) -> bool {
    let Some(set) = excludes else {
        return false;
    };
    set.is_match(name) || set.is_match(full_slash_path)
}

#[cfg(windows)]
fn attributes_to_flags(attrs: u32, reparse_tag: u32) -> NodeFlags {
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
    };
    use windows::Win32::System::SystemServices::IO_REPARSE_TAG_SYMLINK;

    let mut flags = NodeFlags::empty();
    if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        flags |= NodeFlags::DIR;
    }
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        flags |= NodeFlags::REPARSE;
        if reparse_tag == IO_REPARSE_TAG_SYMLINK {
            flags |= NodeFlags::SYMLINK;
        }
    }
    if attrs & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
        flags |= NodeFlags::HIDDEN;
    }
    if attrs & FILE_ATTRIBUTE_SYSTEM.0 != 0 {
        flags |= NodeFlags::SYSTEM;
    }
    if attrs & FILE_ATTRIBUTE_READONLY.0 != 0 {
        flags |= NodeFlags::READONLY;
    }
    if attrs & FILE_ATTRIBUTE_ARCHIVE.0 != 0 {
        flags |= NodeFlags::ARCHIVE;
    }
    if attrs & FILE_ATTRIBUTE_COMPRESSED.0 != 0 {
        flags |= NodeFlags::COMPRESSED;
    }
    if attrs & FILE_ATTRIBUTE_SPARSE_FILE.0 != 0 {
        flags |= NodeFlags::SPARSE;
    }
    let offline_mask = FILE_ATTRIBUTE_OFFLINE.0
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0;
    if attrs & offline_mask != 0 {
        flags |= NodeFlags::CLOUD_OFFLINE;
    }
    flags
}

struct PendingEntry {
    name: String,
    flags: NodeFlags,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
    ctime_secs: i64,
    atime_secs: i64,
    display_path: Option<String>,
    ext_path: Option<PathBuf>,
}

struct TopBucket {
    name: String,
    is_dir: bool,
    bytes: AtomicU64,
}

struct WalkContext<'a, F> {
    store: Mutex<ScanStore>,
    mode: ScanMode,
    excludes: Option<GlobSet>,
    cancel: &'a ScanCancelToken,
    on_progress: &'a F,
    start: Instant,
    last_emit_ms: AtomicU64,
    files_scanned: AtomicU64,
    folders_scanned: AtomicU64,
    bytes_scanned: AtomicU64,
    access_denied: AtomicU64,
    top_buckets: OnceLock<Vec<TopBucket>>,
}

impl<'a, F: Fn(ScanProgress) + Send + Sync> WalkContext<'a, F> {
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

struct TargetInfo {
    display: String,
    ext_path: PathBuf,
    cluster_size: u64,
}

#[cfg(windows)]
fn validate_target(raw: &str) -> CoreResult<TargetInfo> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED};
    use windows::Win32::Storage::FileSystem::{
        GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, INVALID_FILE_ATTRIBUTES,
    };

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput("empty scan target".into()));
    }
    let display = normalize_display_target(trimmed);
    let ext_path = to_extended_path(Path::new(&display));
    let wide = path_to_wide_null(&ext_path);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return Err(CoreError::AccessDenied(display));
        }
        return Err(CoreError::NotFound(display));
    }
    if attrs & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
        return Err(CoreError::InvalidInput(format!(
            "scan target is not a directory: {display}"
        )));
    }
    let cluster_size = u64::from(query_cluster_size(&ext_path).max(1));
    Ok(TargetInfo {
        display,
        ext_path,
        cluster_size,
    })
}

#[cfg(windows)]
pub(crate) fn walk_targets(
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
        targets.push(validate_target(raw)?);
    }

    let is_combined = targets.len() > 1;
    let mode = if is_combined {
        ScanMode::Combined
    } else {
        ScanMode::Win32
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
            initial_tasks.push((
                child_id,
                target.display,
                target.ext_path,
                target.cluster_size,
                Some(idx),
                false,
            ));
        }
        let _ = top_buckets.set(buckets);
    } else {
        let target = targets.into_iter().next().unwrap();
        initial_tasks.push((
            root_id,
            target.display,
            target.ext_path,
            target.cluster_size,
            None,
            true,
        ));
    }

    let ctx = WalkContext {
        store: Mutex::new(store),
        mode,
        excludes,
        cancel,
        on_progress: &on_progress,
        start: Instant::now(),
        last_emit_ms: AtomicU64::new(0),
        files_scanned: AtomicU64::new(0),
        folders_scanned: AtomicU64::new(if is_combined { initial_tasks.len() as u64 } else { 0 }),
        bytes_scanned: AtomicU64::new(0),
        access_denied: AtomicU64::new(0),
        top_buckets,
    };

    rayon::scope(|scope| {
        for (dir_id, display, ext_path, cluster_size, bucket_idx, is_single_root) in initial_tasks {
            let ctx_ref = &ctx;
            scope.spawn(move |s| {
                walk_dir(
                    s,
                    ctx_ref,
                    dir_id,
                    display,
                    ext_path,
                    cluster_size,
                    bucket_idx,
                    is_single_root,
                );
            });
        }
    });

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let denied = ctx.access_denied.load(Ordering::Relaxed);
    let mut store = ctx
        .store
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
        elapsed_ms: ctx.start.elapsed().as_millis() as u64,
        access_denied_count: denied,
        top_children,
    });

    Ok(store)
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn walk_targets(
    _opts: &ScanOptions,
    _cancel: &ScanCancelToken,
    _on_progress: impl Fn(ScanProgress) + Send + Sync,
) -> CoreResult<ScanStore> {
    Err(CoreError::Other(
        "Win32 directory walking is only supported on Windows".into(),
    ))
}

#[cfg(windows)]
struct FindHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for FindHandle {
    fn drop(&mut self) {
        use windows::Win32::Storage::FileSystem::FindClose;
        let _ = unsafe { FindClose(self.0) };
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn walk_dir<'scope, F: Fn(ScanProgress) + Send + Sync>(
    scope: &rayon::Scope<'scope>,
    ctx: &'scope WalkContext<'scope, F>,
    parent_id: NodeId,
    display_dir: String,
    ext_dir: PathBuf,
    cluster_size: u64,
    bucket_idx: Option<usize>,
    is_single_root: bool,
) {
    use core::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
    };

    if ctx.cancel.is_cancelled() {
        return;
    }

    let mut search_pattern: Vec<u16> = ext_dir.as_os_str().encode_wide().collect();
    while search_pattern.last() == Some(&(b'\\' as u16)) {
        search_pattern.pop();
    }
    let dir_ext_len = search_pattern.len();
    search_pattern.push(b'\\' as u16);
    search_pattern.push(b'*' as u16);
    search_pattern.push(0);

    let mut find_data = WIN32_FIND_DATAW::default();
    let handle = match unsafe {
        FindFirstFileExW(
            PCWSTR(search_pattern.as_ptr()),
            FindExInfoBasic,
            (&mut find_data as *mut WIN32_FIND_DATAW).cast::<c_void>(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    } {
        Ok(h) => FindHandle(h),
        Err(err) => {
            if err.code() == windows::Win32::Foundation::ERROR_ACCESS_DENIED.to_hresult() {
                ctx.access_denied.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
    };

    let display_trimmed = display_dir.trim_end_matches('\\');
    let mut slash_buf = display_trimmed.replace('\\', "/");
    let slash_dir_len = slash_buf.len();

    let mut entries = Vec::new();
    let mut local_files = 0u64;
    let mut local_folders = 0u64;
    let mut local_bytes = 0u64;

    loop {
        if ctx.cancel.is_cancelled() {
            return;
        }

        let name_slice = wide_cstr_slice(&find_data.cFileName);
        let is_dot = name_slice == [b'.' as u16] || name_slice == [b'.' as u16, b'.' as u16];
        if !is_dot && !name_slice.is_empty() {
            let name = String::from_utf16_lossy(name_slice);
            slash_buf.truncate(slash_dir_len);
            slash_buf.push('/');
            slash_buf.push_str(&name);

            if !is_excluded(&ctx.excludes, &name, &slash_buf) {
                let flags = attributes_to_flags(find_data.dwFileAttributes, find_data.dwReserved0);
                let is_dir = flags.contains(NodeFlags::DIR);
                let is_reparse = flags.contains(NodeFlags::REPARSE);

                let (logical_size, allocated_size) = if is_dir {
                    (0, 0)
                } else {
                    let logical = (u64::from(find_data.nFileSizeHigh) << 32)
                        | u64::from(find_data.nFileSizeLow);
                    let allocated = if flags.contains(NodeFlags::CLOUD_OFFLINE) {
                        0
                    } else if flags.intersects(NodeFlags::COMPRESSED | NodeFlags::SPARSE) {
                        let child_ext = join_extended_child(&search_pattern[..dir_ext_len], name_slice);
                        query_compressed_file_size(&child_ext)
                            .unwrap_or_else(|| round_up_to_cluster(logical, cluster_size))
                    } else {
                        round_up_to_cluster(logical, cluster_size)
                    };
                    (logical, allocated)
                };

                let mtime_secs = filetime_to_unix_secs(
                    find_data.ftLastWriteTime.dwLowDateTime,
                    find_data.ftLastWriteTime.dwHighDateTime,
                );
                let ctime_secs = filetime_to_unix_secs(
                    find_data.ftCreationTime.dwLowDateTime,
                    find_data.ftCreationTime.dwHighDateTime,
                );
                let atime_secs = filetime_to_unix_secs(
                    find_data.ftLastAccessTime.dwLowDateTime,
                    find_data.ftLastAccessTime.dwHighDateTime,
                );

                let (display_path, ext_path) = if is_dir && !is_reparse {
                    let child_display = format!("{display_trimmed}\\{name}");
                    let child_ext = join_extended_child(&search_pattern[..dir_ext_len], name_slice);
                    (Some(child_display), Some(child_ext))
                } else {
                    (None, None)
                };

                if is_dir {
                    local_folders += 1;
                } else {
                    local_files += 1;
                    local_bytes = local_bytes.saturating_add(logical_size);
                }

                entries.push(PendingEntry {
                    name,
                    flags,
                    logical_size,
                    allocated_size,
                    mtime_secs,
                    ctime_secs,
                    atime_secs,
                    display_path,
                    ext_path,
                });
            }
        }

        if unsafe { FindNextFileW(handle.0, &mut find_data) }.is_err() {
            break;
        }
    }

    drop(handle);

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
                0,
            );

            if let (Some(child_display), Some(child_ext)) = (entry.display_path, entry.ext_path) {
                subdirs.push((child_id, child_display, child_ext, child_bucket));
            }
        }
    }

    if let Some(buckets) = root_buckets {
        let _ = ctx.top_buckets.set(buckets);
    } else if let (Some(idx), Some(buckets)) = (bucket_idx, ctx.top_buckets.get()) {
        if local_bytes > 0 {
            buckets[idx].bytes.fetch_add(local_bytes, Ordering::Relaxed);
        }
    }

    ctx.files_scanned.fetch_add(local_files, Ordering::Relaxed);
    ctx.folders_scanned
        .fetch_add(local_folders, Ordering::Relaxed);
    ctx.bytes_scanned.fetch_add(local_bytes, Ordering::Relaxed);
    ctx.maybe_emit_progress();

    for (child_id, child_display, child_ext, child_bucket) in subdirs {
        if ctx.cancel.is_cancelled() {
            return;
        }
        scope.spawn(move |s| {
            walk_dir(
                s,
                ctx,
                child_id,
                child_display,
                child_ext,
                cluster_size,
                child_bucket,
                false,
            );
        });
    }
}

#[cfg(windows)]
fn join_extended_child(parent_without_slash: &[u16], child_name: &[u16]) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let mut wide = Vec::with_capacity(parent_without_slash.len() + 1 + child_name.len());
    wide.extend_from_slice(parent_without_slash);
    wide.push(b'\\' as u16);
    wide.extend_from_slice(child_name);
    PathBuf::from(OsString::from_wide(&wide))
}

#[cfg(windows)]
fn query_compressed_file_size(path: &Path) -> Option<u64> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, NO_ERROR};
    use windows::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};

    let wide = path_to_wide_null(path);
    let mut high = 0u32;
    let low = unsafe { GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high)) };
    if low == INVALID_FILE_SIZE && unsafe { GetLastError() } != NO_ERROR {
        return None;
    }
    Some((u64::from(high) << 32) | u64::from(low))
}

#[cfg(windows)]
pub(crate) fn path_to_wide_null(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn wide_cstr_slice(buf: &[u16]) -> &[u16] {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    &buf[..len]
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use std::path::Path;
    #[cfg(windows)]
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[cfg(windows)]
    use std::sync::Arc;

    use super::*;
    use crate::scanner::scan_targets;
    #[cfg(windows)]
    use crate::scanner::to_extended_path;
    #[cfg(windows)]
    use crate::NodeFlags;
    use crate::{CoreError, ScanMode};

    #[cfg(windows)]
    fn create_test_junction(link: &Path, target: &Path) {
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("failed to invoke cmd mklink /J");
        assert!(
            output.status.success(),
            "mklink /J failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(windows)]
    #[test]
    fn walker_handles_long_unicode_paths_excludes_and_does_not_recurse_junctions() {
        let tmp = tempfile::tempdir().unwrap();
        let keep_dir = tmp
            .path()
            .join("Thư mục Tiếng Việt")
            .join("a".repeat(120))
            .join("b".repeat(120));
        std::fs::create_dir_all(to_extended_path(&keep_dir)).unwrap();
        std::fs::write(
            to_extended_path(&keep_dir.join("tệp_dữ_liệu.bin")),
            vec![1u8; 4096],
        )
        .unwrap();

        let ignored = tmp.path().join("ignored_cache");
        std::fs::create_dir_all(&ignored).unwrap();
        std::fs::write(ignored.join("skip.bin"), vec![2u8; 8192]).unwrap();

        // Create real Windows NTFS junction pointing back to tmp root (cycle!)
        let junc = tmp.path().join("cycle_junction");
        create_test_junction(&junc, tmp.path());

        let opts = ScanOptions {
            targets: vec![tmp.path().to_string_lossy().into()],
            prefer_mft: false,
            exclude_patterns: vec!["*ignored_cache*".into()],
        };
        let progress_calls = Arc::new(AtomicUsize::new(0));
        let progress_calls_ref = Arc::clone(&progress_calls);
        let store = scan_targets(&opts, &ScanCancelToken::new(), move |p| {
            assert_eq!(p.mode, ScanMode::Win32);
            progress_calls_ref.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();

        assert_eq!(store.scan_mode(), ScanMode::Win32);
        assert_eq!(store.node(store.root_id()).file_count, 1);
        assert_eq!(store.node(store.root_id()).logical_size, 4096);
        assert!(store.children_of(store.root_id()).any(|id| {
            store.name(id) == "cycle_junction" && store.node(id).flags.contains(NodeFlags::REPARSE)
        }));
        assert!(!store
            .children_of(store.root_id())
            .any(|id| store.name(id) == "ignored_cache"));
        assert!(progress_calls.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn walker_combines_multiple_targets_under_combined_scan_root() {
        let tmp_a = tempfile::tempdir().unwrap();
        let tmp_b = tempfile::tempdir().unwrap();
        std::fs::write(tmp_a.path().join("a.bin"), vec![1u8; 1024]).unwrap();
        std::fs::write(tmp_b.path().join("b.bin"), vec![2u8; 2048]).unwrap();

        let opts = ScanOptions {
            targets: vec![
                tmp_a.path().to_string_lossy().into(),
                tmp_b.path().to_string_lossy().into(),
            ],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        let store = scan_targets(&opts, &ScanCancelToken::new(), |_| {}).unwrap();

        assert_eq!(store.scan_mode(), ScanMode::Combined);
        assert_eq!(store.root_path(), "[Combined Scan]");
        assert_eq!(store.node(store.root_id()).file_count, 2);
        assert_eq!(store.node(store.root_id()).logical_size, 3072);
        assert_eq!(store.children_of(store.root_id()).count(), 2);
    }

    #[test]
    fn walker_respects_cancel_token() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("file.bin"), vec![0u8; 10]).unwrap();

        let cancel = ScanCancelToken::new();
        cancel.cancel();

        let opts = ScanOptions {
            targets: vec![tmp.path().to_string_lossy().into()],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        let err = scan_targets(&opts, &cancel, |_| {}).unwrap_err();
        assert!(
            matches!(err, CoreError::Cancelled),
            "expected Cancelled, got {err:?}"
        );
    }

    #[test]
    fn walker_rejects_empty_and_missing_targets() {
        let empty = ScanOptions {
            targets: vec![],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        assert!(matches!(
            scan_targets(&empty, &ScanCancelToken::new(), |_| {}),
            Err(CoreError::InvalidInput(_))
        ));

        let missing = ScanOptions {
            targets: vec![r"C:\definitely_does_not_exist_cuadisk_12345".into()],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        assert!(matches!(
            scan_targets(&missing, &ScanCancelToken::new(), |_| {}),
            Err(CoreError::NotFound(_))
        ));
    }

    #[test]
    fn filetime_to_unix_secs_converts_epoch_and_zero() {
        assert_eq!(filetime_to_unix_secs(0, 0), 0);
        // 1970-01-01 00:00:00 UTC in 100ns intervals since 1601-01-01
        let unix_epoch_ft: u64 = 116_444_736_000_000_000;
        assert_eq!(
            filetime_to_unix_secs(unix_epoch_ft as u32, (unix_epoch_ft >> 32) as u32),
            0
        );
        // 2024-01-01 00:00:00 UTC = 1_704_067_200
        let sample_ft: u64 = unix_epoch_ft + 1_704_067_200 * 10_000_000;
        assert_eq!(
            filetime_to_unix_secs(sample_ft as u32, (sample_ft >> 32) as u32),
            1_704_067_200
        );
        // 1969-12-31 23:59:59 UTC = -1
        let before_epoch_ft: u64 = unix_epoch_ft - 10_000_000;
        assert_eq!(
            filetime_to_unix_secs(before_epoch_ft as u32, (before_epoch_ft >> 32) as u32),
            -1
        );
    }

    #[test]
    fn round_up_to_cluster_handles_boundaries() {
        assert_eq!(round_up_to_cluster(0, 4096), 0);
        assert_eq!(round_up_to_cluster(1, 4096), 4096);
        assert_eq!(round_up_to_cluster(4096, 4096), 4096);
        assert_eq!(round_up_to_cluster(4097, 4096), 8192);
        assert_eq!(round_up_to_cluster(123, 0), 123);
        assert_eq!(round_up_to_cluster(123, 1), 123);
    }

    #[cfg(windows)]
    #[test]
    fn attributes_to_flags_maps_reparse_symlink_and_cloud_offline() {
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY,
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
        };
        use windows::Win32::System::SystemServices::{
            IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK,
        };

        let junc_flags = attributes_to_flags(
            FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0,
            IO_REPARSE_TAG_MOUNT_POINT,
        );
        assert!(junc_flags.contains(NodeFlags::DIR | NodeFlags::REPARSE));
        assert!(!junc_flags.contains(NodeFlags::SYMLINK));

        let sym_flags = attributes_to_flags(
            FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0,
            IO_REPARSE_TAG_SYMLINK,
        );
        assert!(sym_flags.contains(
            NodeFlags::REPARSE | NodeFlags::SYMLINK | NodeFlags::HIDDEN | NodeFlags::SYSTEM
        ));

        let cloud_flags = attributes_to_flags(
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
                | FILE_ATTRIBUTE_OFFLINE.0
                | FILE_ATTRIBUTE_COMPRESSED.0
                | FILE_ATTRIBUTE_SPARSE_FILE.0
                | FILE_ATTRIBUTE_READONLY.0
                | FILE_ATTRIBUTE_ARCHIVE.0,
            0,
        );
        assert!(cloud_flags.contains(
            NodeFlags::CLOUD_OFFLINE
                | NodeFlags::COMPRESSED
                | NodeFlags::SPARSE
                | NodeFlags::READONLY
                | NodeFlags::ARCHIVE
        ));
    }
}
