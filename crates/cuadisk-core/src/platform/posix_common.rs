use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use globset::GlobSet;

use crate::duplicates::{full_blake3, HardlinkBatchOutcome};
use crate::file_ops::BatchOpReport;
use crate::owners::{ACCESS_DENIED_OWNER, UNKNOWN_OWNER};
use crate::platform::path::{
    is_protected_posix_root, is_root_shape, normalize_cmp_key, normalize_display_target,
};
use crate::scanner::win32_walker::build_excludes;
use crate::scanner::{ScanCancelToken, ScanMode, ScanOptions, ScanProgress, TopChildPreview};
use crate::{CoreError, CoreResult, NodeFlags, NodeId, ScanStore};

const PROGRESS_INTERVAL_MS: u64 = 100;
const TOP_CHILDREN_LIMIT: usize = 10;
const DELETE_PROGRESS_THROTTLE: Duration = Duration::from_millis(50);

static POSIX_TEMP_LINK_COUNTER: AtomicU64 = AtomicU64::new(1);

#[inline]
fn is_permission_denied(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(code) if code == libc::EACCES || code == libc::EPERM)
}

fn system_time_to_unix_secs(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_secs()).ok(),
        Err(err) => i64::try_from(err.duration().as_secs()).ok().map(|s| -s),
    }
}

fn join_posix_child(display_dir: &str, name: &str) -> String {
    if display_dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", display_dir.trim_end_matches('/'))
    }
}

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

struct TopBucket {
    name: String,
    is_dir: bool,
    bytes: AtomicU64,
}

struct PosixWalkState<'a> {
    store: &'a Mutex<ScanStore>,
    mode: ScanMode,
    excludes: Option<&'a GlobSet>,
    skip_predicate: &'a (dyn Fn(&str) -> bool + Send + Sync),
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

impl<'a> PosixWalkState<'a> {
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
    fs_path: PathBuf,
    root_dev: u64,
}

fn validate_posix_target(raw: &str) -> CoreResult<TargetInfo> {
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
    Ok(TargetInfo {
        display,
        fs_path,
        root_dev: meta.dev(),
    })
}

pub fn walk_posix_targets(
    opts: &ScanOptions,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(ScanProgress) + Send + Sync,
) -> CoreResult<ScanStore> {
    walk_posix_targets_with_mode(opts, ScanMode::Posix, &|_| false, cancel, on_progress)
}

pub fn walk_posix_targets_with_mode(
    opts: &ScanOptions,
    single_mode: ScanMode,
    skip_predicate: &(dyn Fn(&str) -> bool + Send + Sync),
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
        targets.push(validate_posix_target(raw)?);
    }

    let is_combined = targets.len() > 1;
    let mode = if is_combined {
        ScanMode::Combined
    } else {
        single_mode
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
                target.fs_path,
                target.root_dev,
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
            target.fs_path,
            target.root_dev,
            None,
            true,
        ));
    }

    let store_mutex = Mutex::new(store);
    let seen_hardlinks = Mutex::new(HashSet::new());
    let access_denied = AtomicU64::new(0);

    let state = PosixWalkState {
        store: &store_mutex,
        mode,
        excludes: excludes.as_ref(),
        skip_predicate,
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
        for (dir_id, display, fs_path, root_dev, bucket_idx, is_single_root) in initial_tasks {
            let state_ref = &state;
            scope.spawn(move |s| {
                walk_posix_dir_scoped(
                    s,
                    state_ref,
                    dir_id,
                    display,
                    fs_path,
                    root_dev,
                    false,
                    bucket_idx,
                    is_single_root,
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

#[allow(clippy::too_many_arguments)]
pub fn walk_posix_dir_into(
    root: &Path,
    display_root: &str,
    parent_id: NodeId,
    store: &Mutex<ScanStore>,
    root_dev: u64,
    allow_dev_crossing: bool,
    skip_predicate: &(dyn Fn(&str) -> bool + Send + Sync),
    excludes: Option<&GlobSet>,
    seen_hardlinks: &Mutex<HashSet<(u64, u64)>>,
    access_denied: &AtomicU64,
    cancel: &ScanCancelToken,
    on_progress: &(dyn Fn(ScanProgress) + Send + Sync),
    mode: ScanMode,
) {
    if cancel.is_cancelled() {
        return;
    }

    let state = PosixWalkState {
        store,
        mode,
        excludes,
        skip_predicate,
        seen_hardlinks,
        cancel,
        on_progress,
        start: Instant::now(),
        last_emit_ms: AtomicU64::new(0),
        files_scanned: AtomicU64::new(0),
        folders_scanned: AtomicU64::new(0),
        bytes_scanned: AtomicU64::new(0),
        access_denied,
        top_buckets: OnceLock::new(),
    };

    let display = normalize_display_target(display_root);
    let root_buf = root.to_path_buf();
    rayon::scope(|scope| {
        let state_ref = &state;
        scope.spawn(move |s| {
            walk_posix_dir_scoped(
                s,
                state_ref,
                parent_id,
                display,
                root_buf,
                root_dev,
                allow_dev_crossing,
                None,
                false,
            );
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn walk_posix_dir_scoped<'scope>(
    scope: &rayon::Scope<'scope>,
    ctx: &'scope PosixWalkState<'scope>,
    parent_id: NodeId,
    display_dir: String,
    fs_dir: PathBuf,
    root_dev: u64,
    allow_dev_crossing: bool,
    bucket_idx: Option<usize>,
    is_single_root: bool,
) {
    if ctx.cancel.is_cancelled() {
        return;
    }

    let read_dir = match std::fs::read_dir(&fs_dir) {
        Ok(iter) => iter,
        Err(err) => {
            if is_permission_denied(&err) {
                ctx.access_denied.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
    };

    let mut entries = Vec::new();
    let mut local_files = 0u64;
    let mut local_folders = 0u64;
    let mut local_bytes = 0u64;

    for entry_res in read_dir {
        if ctx.cancel.is_cancelled() {
            return;
        }

        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                if is_permission_denied(&err) {
                    ctx.access_denied.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
        };

        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }

        let child_display = join_posix_child(&display_dir, &name);
        if (ctx.skip_predicate)(&child_display) {
            continue;
        }
        if ctx
            .excludes
            .is_some_and(|set| set.is_match(&name) || set.is_match(&child_display))
        {
            continue;
        }

        let child_path = entry.path();
        let meta = match std::fs::symlink_metadata(&child_path) {
            Ok(m) => m,
            Err(err) => {
                if is_permission_denied(&err) {
                    ctx.access_denied.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
        };

        let ft = meta.file_type();
        let is_symlink = ft.is_symlink();
        let is_dir = !is_symlink && ft.is_dir();
        let is_regular = !is_symlink && ft.is_file();

        // Do not cross mount boundaries into nested filesystems unless explicitly allowed.
        if is_dir && !allow_dev_crossing && meta.dev() != root_dev {
            continue;
        }

        let mut flags = NodeFlags::empty();
        if is_dir {
            flags |= NodeFlags::DIR;
        }
        if is_symlink {
            flags |= NodeFlags::SYMLINK;
        }
        if name.starts_with('.') {
            flags |= NodeFlags::HIDDEN;
        }
        if !is_symlink && meta.permissions().readonly() {
            flags |= NodeFlags::READONLY;
        }

        let (logical_size, allocated_size, frn) = if is_regular {
            let logical = meta.len();
            let mut allocated = meta.blocks().saturating_mul(512);
            if meta.nlink() > 1 {
                let key = (meta.dev(), meta.ino());
                let first_seen = ctx
                    .seen_hardlinks
                    .lock()
                    .map(|mut set| set.insert(key))
                    .unwrap_or(true);
                if !first_seen {
                    flags |= NodeFlags::HARDLINK_DEDUPED;
                    allocated = 0;
                }
            }
            if !flags.contains(NodeFlags::HARDLINK_DEDUPED)
                && logical > 0
                && allocated < logical
            {
                flags |= NodeFlags::SPARSE;
            }
            (logical, allocated, meta.ino())
        } else {
            (0, 0, 0)
        };

        let mtime_secs = meta.mtime();
        let ctime_secs = meta
            .created()
            .ok()
            .and_then(system_time_to_unix_secs)
            .unwrap_or_else(|| meta.ctime());
        let atime_secs = meta.atime();

        let (next_display, next_path) = if is_dir {
            (Some(child_display), Some(child_path))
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
            frn,
            display_path: next_display,
            fs_path: next_path,
        });
    }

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

    for (child_id, child_display, child_path, child_bucket) in subdirs {
        if ctx.cancel.is_cancelled() {
            return;
        }
        scope.spawn(move |s| {
            walk_posix_dir_scoped(
                s,
                ctx,
                child_id,
                child_display,
                child_path,
                root_dev,
                allow_dev_crossing,
                child_bucket,
                false,
            );
        });
    }
}

pub fn resolve_uid_owner(
    path: &Path,
    cache: &RwLock<HashMap<u32, String>>,
    lookup_count: &AtomicUsize,
) -> String {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if is_permission_denied(&err) => return ACCESS_DENIED_OWNER.to_owned(),
        Err(_) => return UNKNOWN_OWNER.to_owned(),
    };
    let uid = meta.uid();

    if let Some(cached) = cache
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&uid)
        .cloned()
    {
        return cached;
    }

    let mut write_guard = cache.write().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = write_guard.get(&uid) {
        return cached.clone();
    }

    lookup_count.fetch_add(1, Ordering::Relaxed);
    let resolved = lookup_uid_name(uid);
    write_guard.insert(uid, resolved.clone());
    resolved
}

fn lookup_uid_name(uid: u32) -> String {
    let sys_buf = unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) };
    let mut buf_len = if sys_buf > 0 {
        (sys_buf as usize).clamp(1024, 65_536)
    } else {
        4096
    };

    while buf_len <= 1024 * 1024 {
        let mut buf = vec![0u8; buf_len];
        let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
        let mut result: *mut libc::passwd = std::ptr::null_mut();

        let rc = unsafe {
            libc::getpwuid_r(
                uid as libc::uid_t,
                &mut pwd,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            )
        };

        if rc == 0 {
            if !result.is_null() && !pwd.pw_name.is_null() {
                let name = unsafe { CStr::from_ptr(pwd.pw_name) }
                    .to_string_lossy()
                    .into_owned();
                if !name.is_empty() {
                    return name;
                }
            }
            break;
        }
        if rc == libc::ERANGE {
            buf_len = buf_len.saturating_mul(2);
            continue;
        }
        break;
    }

    format!("uid:{uid}")
}

struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn create_sibling_hardlink(master_path: &Path, dup_path: &Path) -> Result<PathBuf, String> {
    let parent = dup_path
        .parent()
        .ok_or_else(|| "duplicate path has no parent directory".to_owned())?;
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = POSIX_TEMP_LINK_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".cuadisk_hl_{pid}_{seq}.tmp"));
        match std::fs::hard_link(master_path, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("hard_link failed: {err}")),
        }
    }
    Err("could not allocate unique temporary hardlink name".into())
}

pub fn deduplicate_posix_hardlink_detailed(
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

    let master_p = Path::new(master_path);
    let master_meta = match std::fs::symlink_metadata(master_p) {
        Ok(m) => m,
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

    if master_meta.file_type().is_symlink() {
        for dup in duplicate_paths {
            outcome
                .report
                .errors
                .push((dup.clone(), "master path is a symlink".into()));
        }
        return outcome;
    }
    if master_meta.is_dir() {
        for dup in duplicate_paths {
            outcome
                .report
                .errors
                .push((dup.clone(), "master path is a directory".into()));
        }
        return outcome;
    }
    if !master_meta.is_file() {
        for dup in duplicate_paths {
            outcome
                .report
                .errors
                .push((dup.clone(), "master path is not a regular file".into()));
        }
        return outcome;
    }

    let master_dev = master_meta.dev();
    let master_ino = master_meta.ino();
    let master_size = master_meta.len();
    let master_norm = normalize_cmp_key(master_path);

    let cancel = ScanCancelToken::new();
    let Some(master_hash) = full_blake3(master_p, Some(master_size), &cancel) else {
        for dup in duplicate_paths {
            outcome.report.errors.push((
                dup.clone(),
                "failed to read master file for verification".into(),
            ));
        }
        return outcome;
    };

    for dup_path in duplicate_paths {
        let dup_norm = normalize_cmp_key(dup_path);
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

        let dup_p = Path::new(dup_path);
        let dup_meta = match std::fs::symlink_metadata(dup_p) {
            Ok(m) => m,
            Err(err) => {
                outcome.report.errors.push((dup_path.clone(), err.to_string()));
                continue;
            }
        };

        if dup_meta.file_type().is_symlink() {
            outcome
                .report
                .errors
                .push((dup_path.clone(), "cannot hardlink a symlink".into()));
            continue;
        }
        if dup_meta.is_dir() {
            outcome
                .report
                .errors
                .push((dup_path.clone(), "cannot hardlink a directory".into()));
            continue;
        }
        if !dup_meta.is_file() {
            outcome
                .report
                .errors
                .push((dup_path.clone(), "cannot hardlink a non-regular file".into()));
            continue;
        }
        if dup_meta.dev() != master_dev {
            outcome.report.errors.push((
                dup_path.clone(),
                format!(
                    "cross-volume hardlink rejected (master dev {master_dev} != duplicate dev {})",
                    dup_meta.dev()
                ),
            ));
            continue;
        }
        if dup_meta.ino() == master_ino {
            outcome.already_linked_paths.push(dup_path.clone());
            continue;
        }
        if dup_meta.len() != master_size {
            outcome.report.errors.push((
                dup_path.clone(),
                format!(
                    "size mismatch ({} != {master_size}); file may have changed",
                    dup_meta.len()
                ),
            ));
            continue;
        }

        let Some(dup_hash) = full_blake3(dup_p, Some(master_size), &cancel) else {
            outcome
                .report
                .errors
                .push((dup_path.clone(), "duplicate file is unreadable".into()));
            continue;
        };
        if dup_hash != master_hash {
            outcome.report.errors.push((
                dup_path.clone(),
                "content hash mismatch; duplicate file was modified after scan".into(),
            ));
            continue;
        }

        // Re-verify master identity immediately before creating the temporary link.
        let master_recheck = std::fs::symlink_metadata(master_p);
        if !master_recheck.as_ref().is_ok_and(|m| {
            m.is_file()
                && !m.file_type().is_symlink()
                && m.dev() == master_dev
                && m.ino() == master_ino
                && m.len() == master_size
        }) {
            outcome.report.errors.push((
                dup_path.clone(),
                "master file changed during deduplication".into(),
            ));
            continue;
        }

        let tmp_path = match create_sibling_hardlink(master_p, dup_p) {
            Ok(p) => p,
            Err(err) => {
                outcome.report.errors.push((dup_path.clone(), err));
                continue;
            }
        };
        let mut guard = TempFileGuard {
            path: tmp_path,
            armed: true,
        };

        match std::fs::rename(&guard.path, dup_p) {
            Ok(()) => {
                guard.disarm();
                outcome.report.succeeded += 1;
                outcome.report.freed_bytes =
                    outcome.report.freed_bytes.saturating_add(dup_meta.len());
                outcome.report.bytes_processed =
                    outcome.report.bytes_processed.saturating_add(dup_meta.len());
                outcome.succeeded_paths.push(dup_path.clone());
            }
            Err(err) => {
                outcome.report.errors.push((
                    dup_path.clone(),
                    format!("atomic rename failed (original preserved): {err}"),
                ));
            }
        }
    }

    outcome
}

fn ensure_dir_owner_rwx(dir: &Path, meta: &std::fs::Metadata) {
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return;
    }
    let mode = meta.permissions().mode();
    if mode & 0o700 != 0o700 {
        let mut perms = meta.permissions();
        perms.set_mode(mode | 0o700);
        let _ = std::fs::set_permissions(dir, perms);
    }
}

struct PosixDirFrame {
    path: PathBuf,
    parent_idx: Option<usize>,
    failed: bool,
}

fn delete_posix_dir_iterative(
    root: PathBuf,
    cancel: &ScanCancelToken,
    report: &mut BatchOpReport,
    on_progress: &impl Fn(usize, u64, &str),
    last_progress: &mut Instant,
) -> (bool, bool) {
    let mut pending: Vec<(PathBuf, Option<usize>)> = vec![(root, None)];
    let mut post_dirs: Vec<PosixDirFrame> = Vec::new();
    let mut cancelled = false;

    while let Some((dir_path, parent_idx)) = pending.pop() {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }

        // Re-check symlink_metadata directly before reading directory (TOCTOU guard).
        let dir_meta = match std::fs::symlink_metadata(&dir_path) {
            Ok(m) => m,
            Err(err) => {
                report
                    .errors
                    .push((dir_path.to_string_lossy().into_owned(), err.to_string()));
                if let Some(p) = parent_idx {
                    post_dirs[p].failed = true;
                } else {
                    return (false, true);
                }
                continue;
            }
        };

        if dir_meta.file_type().is_symlink() {
            if let Err(err) = std::fs::remove_file(&dir_path) {
                report
                    .errors
                    .push((dir_path.to_string_lossy().into_owned(), err.to_string()));
                if let Some(p) = parent_idx {
                    post_dirs[p].failed = true;
                } else {
                    return (false, true);
                }
            }
            continue;
        }

        if !dir_meta.is_dir() {
            let size = dir_meta.len();
            match std::fs::remove_file(&dir_path) {
                Ok(()) => {
                    report.freed_bytes = report.freed_bytes.saturating_add(size);
                    report.bytes_processed = report.bytes_processed.saturating_add(size);
                }
                Err(err) => {
                    report
                        .errors
                        .push((dir_path.to_string_lossy().into_owned(), err.to_string()));
                    if let Some(p) = parent_idx {
                        post_dirs[p].failed = true;
                    } else {
                        return (false, true);
                    }
                }
            }
            continue;
        }

        ensure_dir_owner_rwx(&dir_path, &dir_meta);

        let frame_idx = post_dirs.len();
        post_dirs.push(PosixDirFrame {
            path: dir_path.clone(),
            parent_idx,
            failed: false,
        });

        let read_dir = match std::fs::read_dir(&dir_path) {
            Ok(iter) => iter,
            Err(err) => {
                report
                    .errors
                    .push((dir_path.to_string_lossy().into_owned(), err.to_string()));
                post_dirs[frame_idx].failed = true;
                continue;
            }
        };

        for entry_res in read_dir {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }

            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    report
                        .errors
                        .push((dir_path.to_string_lossy().into_owned(), err.to_string()));
                    post_dirs[frame_idx].failed = true;
                    continue;
                }
            };

            let child_path = entry.path();
            let child_meta = match std::fs::symlink_metadata(&child_path) {
                Ok(m) => m,
                Err(err) => {
                    report
                        .errors
                        .push((child_path.to_string_lossy().into_owned(), err.to_string()));
                    post_dirs[frame_idx].failed = true;
                    continue;
                }
            };

            if child_meta.file_type().is_symlink() {
                if let Err(err) = std::fs::remove_file(&child_path) {
                    report
                        .errors
                        .push((child_path.to_string_lossy().into_owned(), err.to_string()));
                    post_dirs[frame_idx].failed = true;
                }
            } else if child_meta.is_dir() {
                pending.push((child_path, Some(frame_idx)));
            } else {
                let size = child_meta.len();
                match std::fs::remove_file(&child_path) {
                    Ok(()) => {
                        report.freed_bytes = report.freed_bytes.saturating_add(size);
                        report.bytes_processed = report.bytes_processed.saturating_add(size);
                        if last_progress.elapsed() >= DELETE_PROGRESS_THROTTLE {
                            let display = child_path.to_string_lossy();
                            on_progress(report.succeeded, report.freed_bytes, &display);
                            *last_progress = Instant::now();
                        }
                    }
                    Err(err) => {
                        report
                            .errors
                            .push((child_path.to_string_lossy().into_owned(), err.to_string()));
                        post_dirs[frame_idx].failed = true;
                    }
                }
            }
        }

        if cancelled {
            break;
        }
    }

    if cancelled {
        return (true, true);
    }

    let mut root_failed = false;
    for idx in (0..post_dirs.len()).rev() {
        if cancel.is_cancelled() {
            return (true, true);
        }
        if post_dirs[idx].failed {
            if let Some(p) = post_dirs[idx].parent_idx {
                post_dirs[p].failed = true;
            } else {
                root_failed = true;
            }
            continue;
        }

        if let Err(err) = std::fs::remove_dir(&post_dirs[idx].path) {
            let display = post_dirs[idx].path.to_string_lossy().into_owned();
            report.errors.push((display, err.to_string()));
            if let Some(p) = post_dirs[idx].parent_idx {
                post_dirs[p].failed = true;
            } else {
                root_failed = true;
            }
        }
    }

    (false, root_failed)
}

fn is_protected_delete_target_with_base(
    trimmed: &str,
    normalized: &str,
    base_dir: Option<&Path>,
) -> bool {
    if normalized.is_empty()
        || is_root_shape(trimmed)
        || is_protected_posix_root(trimmed)
        || is_root_shape(normalized)
        || is_protected_posix_root(normalized)
    {
        return true;
    }

    let abs_path = if Path::new(normalized).is_absolute() {
        PathBuf::from(normalized)
    } else if let Some(base) = base_dir {
        base.join(normalized)
    } else {
        match std::path::absolute(Path::new(normalized)) {
            Ok(p) => p,
            Err(_) => return true,
        }
    };

    let abs_str = abs_path.to_string_lossy();
    let abs_norm = normalize_display_target(&abs_str);
    abs_norm.is_empty()
        || is_root_shape(&abs_str)
        || is_protected_posix_root(&abs_str)
        || is_root_shape(&abs_norm)
        || is_protected_posix_root(&abs_norm)
}

pub(crate) fn is_protected_delete_target(trimmed: &str, normalized: &str) -> bool {
    is_protected_delete_target_with_base(trimmed, normalized, None)
}

pub fn delete_permanent_posix(
    paths: &[String],
    cancel: &ScanCancelToken,
    on_progress: &impl Fn(usize, u64, &str),
) -> BatchOpReport {
    let mut report = BatchOpReport::default();
    let mut last_progress = Instant::now();

    for raw in paths {
        if cancel.is_cancelled() {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            report
                .errors
                .push((raw.clone(), "path must not be empty".into()));
            continue;
        }
        if trimmed.contains('\0') {
            report
                .errors
                .push((raw.clone(), "path must not contain NUL bytes".into()));
            continue;
        }
        let normalized = normalize_display_target(trimmed);
        if is_protected_delete_target(trimmed, &normalized) {
            report.errors.push((
                raw.clone(),
                "refusing to delete protected or root path".into(),
            ));
            continue;
        }

        let path = Path::new(&normalized);
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(err) => {
                report.errors.push((raw.clone(), err.to_string()));
                continue;
            }
        };

        // Never follow symlinks: unlink the symlink itself even if it points to a directory.
        if meta.file_type().is_symlink() {
            match std::fs::remove_file(path) {
                Ok(()) => {
                    report.succeeded += 1;
                    on_progress(report.succeeded, report.freed_bytes, raw);
                    last_progress = Instant::now();
                }
                Err(err) => report.errors.push((raw.clone(), err.to_string())),
            }
            continue;
        }

        if !meta.is_dir() {
            let size = meta.len();
            match std::fs::remove_file(path) {
                Ok(()) => {
                    report.succeeded += 1;
                    report.freed_bytes = report.freed_bytes.saturating_add(size);
                    report.bytes_processed = report.bytes_processed.saturating_add(size);
                    on_progress(report.succeeded, report.freed_bytes, raw);
                    last_progress = Instant::now();
                }
                Err(err) => report.errors.push((raw.clone(), err.to_string())),
            }
            continue;
        }

        let (cancelled, root_failed) = delete_posix_dir_iterative(
            path.to_path_buf(),
            cancel,
            &mut report,
            on_progress,
            &mut last_progress,
        );
        if cancelled {
            break;
        }
        if !root_failed {
            report.succeeded += 1;
            on_progress(report.succeeded, report.freed_bytes, raw);
            last_progress = Instant::now();
        }
    }

    report
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{symlink, MetadataExt};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, RwLock};

    use super::*;
    use crate::NodeFlags;

    #[test]
    fn posix_walker_scans_tree_with_allocated_sizes_excludes_symlinks_and_hardlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let ext_target = tempfile::tempdir().unwrap();
        std::fs::write(ext_target.path().join("external.bin"), vec![9u8; 32_768]).unwrap();

        let sub = tmp.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let regular_a = tmp.path().join("alpha.bin");
        let payload = vec![1u8; 8192];
        std::fs::write(&regular_a, &payload).unwrap();
        let hidden = tmp.path().join(".env");
        std::fs::write(&hidden, b"SECRET=1").unwrap();
        let excluded = sub.join("scratch.tmp");
        std::fs::write(&excluded, vec![3u8; 4096]).unwrap();

        let hardlink_copy = sub.join("alpha_link.bin");
        std::fs::hard_link(&regular_a, &hardlink_copy).unwrap();
        assert_eq!(std::fs::symlink_metadata(&regular_a).unwrap().nlink(), 2);

        let dir_link = tmp.path().join("ext_link");
        symlink(ext_target.path(), &dir_link).unwrap();

        let progress_calls = Arc::new(AtomicUsize::new(0));
        let progress_calls_ref = Arc::clone(&progress_calls);
        let opts = ScanOptions {
            targets: vec![tmp.path().to_string_lossy().into_owned()],
            prefer_mft: false,
            exclude_patterns: vec!["*.tmp".into()],
        };

        let store = walk_posix_targets(&opts, &ScanCancelToken::new(), move |p| {
            assert_eq!(p.mode, ScanMode::Posix);
            progress_calls_ref.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();

        assert_eq!(store.scan_mode(), ScanMode::Posix);
        assert!(progress_calls.load(Ordering::Relaxed) >= 1);

        let mut saw_alpha = false;
        let mut saw_hidden = false;
        let mut saw_symlink = false;
        let mut hardlink_deduped_count = 0usize;
        let mut hardlink_non_deduped_count = 0usize;

        let mut stack = vec![store.root_id()];
        while let Some(id) = stack.pop() {
            for child in store.children_of(id) {
                let name = store.name(child);
                let node = store.node(child);
                assert_ne!(name, "scratch.tmp", "excluded glob should be skipped");
                assert_ne!(name, "external.bin", "symlink target must not be traversed");
                match name {
                    "alpha.bin" | "alpha_link.bin" => {
                        saw_alpha = true;
                        assert_eq!(node.logical_size, 8192);
                        if node.flags.contains(NodeFlags::HARDLINK_DEDUPED) {
                            hardlink_deduped_count += 1;
                            assert_eq!(node.allocated_size, 0);
                        } else {
                            hardlink_non_deduped_count += 1;
                            let expected_alloc = std::fs::symlink_metadata(&regular_a)
                                .unwrap()
                                .blocks()
                                .saturating_mul(512);
                            assert_eq!(node.allocated_size, expected_alloc);
                        }
                    }
                    ".env" => {
                        saw_hidden = true;
                        assert!(node.flags.contains(NodeFlags::HIDDEN));
                        assert_eq!(node.logical_size, 8);
                    }
                    "ext_link" => {
                        saw_symlink = true;
                        assert!(node.flags.contains(NodeFlags::SYMLINK));
                        assert!(!node.flags.contains(NodeFlags::DIR));
                        assert_eq!(node.logical_size, 0);
                        assert_eq!(node.allocated_size, 0);
                    }
                    _ => {}
                }
                if node.is_dir() {
                    stack.push(child);
                }
            }
        }

        assert!(saw_alpha);
        assert!(saw_hidden);
        assert!(saw_symlink);
        assert_eq!(hardlink_non_deduped_count, 1);
        assert_eq!(hardlink_deduped_count, 1);

        let root = store.node(store.root_id());
        // 4 non-dir nodes: alpha.bin, alpha_link.bin, .env, ext_link
        assert_eq!(root.file_count, 4);
        assert_eq!(root.folder_count, 1);
        assert_eq!(root.logical_size, 8192 + 8192 + 8);
    }

    #[test]
    fn posix_walker_combined_multi_target_scan() {
        let tmp_a = tempfile::tempdir().unwrap();
        let tmp_b = tempfile::tempdir().unwrap();
        std::fs::write(tmp_a.path().join("one.bin"), vec![1u8; 1024]).unwrap();
        std::fs::write(tmp_b.path().join("two.bin"), vec![2u8; 2048]).unwrap();

        let opts = ScanOptions {
            targets: vec![
                tmp_a.path().to_string_lossy().into_owned(),
                tmp_b.path().to_string_lossy().into_owned(),
            ],
            prefer_mft: false,
            exclude_patterns: vec![],
        };

        let store = walk_posix_targets(&opts, &ScanCancelToken::new(), |_| {}).unwrap();
        assert_eq!(store.scan_mode(), ScanMode::Combined);
        assert_eq!(store.root_path(), "[Combined Scan]");
        assert_eq!(store.node(store.root_id()).file_count, 2);
        assert_eq!(store.node(store.root_id()).logical_size, 3072);

        let mut file_paths = Vec::new();
        let mut stack = vec![store.root_id()];
        while let Some(id) = stack.pop() {
            for child in store.children_of(id) {
                let node = store.node(child);
                if node.is_dir() {
                    stack.push(child);
                } else {
                    file_paths.push(store.node_path(child));
                }
            }
        }
        assert_eq!(file_paths.len(), 2);
        for p in &file_paths {
            assert!(p.starts_with('/'), "expected POSIX path, got {p}");
            assert!(!p.contains('\\'), "unexpected backslash in {p}");
            assert!(Path::new(p).exists(), "node_path must exist on disk: {p}");
        }
    }

    #[test]
    fn posix_walk_dir_into_honors_custom_skip_predicate() {
        let tmp = tempfile::tempdir().unwrap();
        let keep_dir = tmp.path().join("keep");
        let skip_dir = tmp.path().join("skip_me");
        std::fs::create_dir_all(&keep_dir).unwrap();
        std::fs::create_dir_all(&skip_dir).unwrap();
        std::fs::write(keep_dir.join("ok.txt"), b"hello").unwrap();
        std::fs::write(skip_dir.join("secret.txt"), b"ignored").unwrap();

        let display_root = tmp.path().to_string_lossy().into_owned();
        let skip_target = skip_dir.to_string_lossy().into_owned();
        let root_dev = std::fs::metadata(tmp.path()).unwrap().dev();
        let store = Mutex::new(ScanStore::new(display_root.clone(), ScanMode::Apfs));
        let root_id = store.lock().unwrap().root_id();
        let seen_hardlinks = Mutex::new(HashSet::new());
        let access_denied = AtomicU64::new(0);
        let cancel = ScanCancelToken::new();

        walk_posix_dir_into(
            tmp.path(),
            &display_root,
            root_id,
            &store,
            root_dev,
            false,
            &|p| p == skip_target,
            None,
            &seen_hardlinks,
            &access_denied,
            &cancel,
            &|_| {},
            ScanMode::Apfs,
        );

        let mut store = store.into_inner().unwrap();
        store.finalize_aggregation();
        assert_eq!(store.node(store.root_id()).file_count, 1);
        assert_eq!(store.node(store.root_id()).logical_size, 5);
        assert!(!store
            .children_of(store.root_id())
            .any(|id| store.name(id) == "skip_me"));
    }

    #[test]
    fn posix_owner_resolves_current_uid_and_caches() {
        let tmp = tempfile::tempdir().unwrap();
        let f1 = tmp.path().join("first.txt");
        let f2 = tmp.path().join("second.txt");
        std::fs::write(&f1, b"a").unwrap();
        std::fs::write(&f2, b"b").unwrap();

        let cache = RwLock::new(HashMap::new());
        let lookups = AtomicUsize::new(0);

        let owner1 = resolve_uid_owner(&f1, &cache, &lookups);
        assert!(!owner1.is_empty());
        assert_ne!(owner1, "(Unknown)");
        assert_ne!(owner1, "(Access Denied)");
        assert_eq!(lookups.load(Ordering::Relaxed), 1);

        let owner2 = resolve_uid_owner(&f2, &cache, &lookups);
        assert_eq!(owner1, owner2);
        assert_eq!(lookups.load(Ordering::Relaxed), 1);
        assert_eq!(cache.read().unwrap().len(), 1);
    }

    #[test]
    fn posix_hardlink_dedup_links_atomically_and_detects_already_linked() {
        let tmp = tempfile::tempdir().unwrap();
        let master = tmp.path().join("master.bin");
        let dup = tmp.path().join("dup.bin");
        let payload = vec![42u8; 16_384];
        std::fs::write(&master, &payload).unwrap();
        std::fs::write(&dup, &payload).unwrap();

        let meta_m_before = std::fs::symlink_metadata(&master).unwrap();
        let meta_d_before = std::fs::symlink_metadata(&dup).unwrap();
        assert_ne!(meta_m_before.ino(), meta_d_before.ino());

        let first = deduplicate_posix_hardlink_detailed(
            &master.to_string_lossy(),
            &[dup.to_string_lossy().into_owned()],
        );
        assert!(first.report.errors.is_empty(), "{:?}", first.report.errors);
        assert_eq!(first.report.succeeded, 1);
        assert_eq!(first.report.freed_bytes, payload.len() as u64);
        assert_eq!(first.succeeded_paths.len(), 1);
        assert!(first.already_linked_paths.is_empty());

        let meta_m_after = std::fs::symlink_metadata(&master).unwrap();
        let meta_d_after = std::fs::symlink_metadata(&dup).unwrap();
        assert_eq!(meta_m_after.ino(), meta_d_after.ino());
        assert_eq!(meta_m_after.nlink(), 2);

        let second = deduplicate_posix_hardlink_detailed(
            &master.to_string_lossy(),
            &[dup.to_string_lossy().into_owned()],
        );
        assert!(second.report.errors.is_empty(), "{:?}", second.report.errors);
        assert_eq!(second.report.succeeded, 0);
        assert_eq!(second.report.freed_bytes, 0);
        assert_eq!(second.already_linked_paths.len(), 1);
    }

    #[test]
    fn posix_permanent_delete_blocks_protected_roots_and_does_not_follow_dir_symlinks() {
        let protected = vec![
            "/".to_string(),
            "/System/".to_string(),
            "/Users/.".to_string(),
            "/Volumes/MySSD".to_string(),
        ];
        let protected_report =
            delete_permanent_posix(&protected, &ScanCancelToken::new(), &|_, _, _| {});
        assert_eq!(protected_report.succeeded, 0);
        assert_eq!(protected_report.errors.len(), protected.len());

        let tmp = tempfile::tempdir().unwrap();
        let target_dir = tmp.path().join("populated_target");
        std::fs::create_dir_all(&target_dir).unwrap();
        let keep_file = target_dir.join("keep.txt");
        std::fs::write(&keep_file, b"must survive").unwrap();

        // Top-level symlink pointing to a populated directory
        let top_symlink = tmp.path().join("dir_symlink");
        symlink(&target_dir, &top_symlink).unwrap();

        let top_report = delete_permanent_posix(
            &[top_symlink.to_string_lossy().into_owned()],
            &ScanCancelToken::new(),
            &|_, _, _| {},
        );
        assert!(top_report.errors.is_empty(), "{:?}", top_report.errors);
        assert_eq!(top_report.succeeded, 1);
        assert_eq!(top_report.freed_bytes, 0);
        assert!(std::fs::symlink_metadata(&top_symlink).is_err());
        assert!(keep_file.exists());
        assert_eq!(std::fs::read(&keep_file).unwrap(), b"must survive");

        // Top-level symlink passed with a trailing '/' must NOT dereference into target dir
        let trailing_symlink = tmp.path().join("dir_symlink_trailing");
        symlink(&target_dir, &trailing_symlink).unwrap();
        let trailing_arg = format!("{}/", trailing_symlink.to_string_lossy());
        let trailing_report =
            delete_permanent_posix(&[trailing_arg], &ScanCancelToken::new(), &|_, _, _| {});
        assert!(
            trailing_report.errors.is_empty(),
            "{:?}",
            trailing_report.errors
        );
        assert_eq!(trailing_report.succeeded, 1);
        assert_eq!(trailing_report.freed_bytes, 0);
        assert!(std::fs::symlink_metadata(&trailing_symlink).is_err());
        assert!(keep_file.exists());
        assert_eq!(std::fs::read(&keep_file).unwrap(), b"must survive");

        // Directory containing a nested symlink pointing to the populated directory
        let wrapper = tmp.path().join("wrapper");
        std::fs::create_dir_all(&wrapper).unwrap();
        let nested_symlink = wrapper.join("nested_link");
        symlink(&target_dir, &nested_symlink).unwrap();

        let nested_report = delete_permanent_posix(
            &[wrapper.to_string_lossy().into_owned()],
            &ScanCancelToken::new(),
            &|_, _, _| {},
        );
        assert!(nested_report.errors.is_empty(), "{:?}", nested_report.errors);
        assert_eq!(nested_report.succeeded, 1);
        assert!(!wrapper.exists());
        assert!(keep_file.exists());
        assert_eq!(std::fs::read(&keep_file).unwrap(), b"must survive");
    }

    #[test]
    fn posix_walker_tracks_access_denied_on_unreadable_dir() {
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let locked = tmp.path().join("no_read");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(locked.join("hidden.txt"), b"secret").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();

        let opts = ScanOptions {
            targets: vec![tmp.path().to_string_lossy().into_owned()],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        let store = walk_posix_targets(&opts, &ScanCancelToken::new(), |_| {});

        // Always restore permissions before asserting so TempDir cleanup succeeds.
        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700));

        let store = store.unwrap();
        assert_eq!(store.access_denied_count(), 1);
    }

    #[test]
    fn posix_permanent_delete_blocks_relative_paths_to_protected_roots_and_nul_bytes() {
        let check = |raw: &str, base: &str| {
            let trimmed = raw.trim();
            let norm = normalize_display_target(trimmed);
            is_protected_delete_target_with_base(trimmed, &norm, Some(Path::new(base)))
        };

        assert!(check(".", "/"));
        assert!(check("..", "/"));
        assert!(check(".", "/System"));
        assert!(check("..", "/System/Library"));
        assert!(check("../Users", "/System"));
        assert!(check("../System", "/Users"));
        assert!(check(".", "/Volumes/MySSD"));
        assert!(check("..", "/Volumes/MySSD/Projects"));
        assert!(check("./", "/Users"));

        assert!(!check("work/file.txt", "/Users/alice"));
        assert!(!check("./Projects/demo", "/Volumes/MySSD"));

        let nul_report = delete_permanent_posix(
            &["/tmp/bad\0path".to_string()],
            &ScanCancelToken::new(),
            &|_, _, _| {},
        );
        assert_eq!(nul_report.succeeded, 0);
        assert_eq!(nul_report.errors.len(), 1);
        assert!(
            nul_report.errors[0].1.contains("NUL"),
            "expected NUL-byte error message, got: {}",
            nul_report.errors[0].1
        );
    }
}
