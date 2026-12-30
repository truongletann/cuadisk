use std::collections::HashSet;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::scanner::{
    normalize_display_target, strip_extended_prefix, to_extended_path, ScanCancelToken,
};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteMode {
    RecycleBin,
    Permanent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    Skip,
    AutoRename,
    Overwrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StructureMode {
    Flatten,
    PreserveRelative(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchOpReport {
    pub succeeded: usize,
    pub freed_bytes: u64,
    pub bytes_processed: u64,
    pub errors: Vec<(String, String)>,
}

pub fn delete_paths(
    paths: &[String],
    mode: DeleteMode,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(usize, u64, &str),
) -> BatchOpReport {
    #[cfg(windows)]
    {
        match mode {
            DeleteMode::Permanent => win::delete_permanent(paths, cancel, &on_progress),
            DeleteMode::RecycleBin => win::delete_recycle_bin(paths, cancel, &on_progress),
        }
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::file_ops::delete_paths(paths, mode, cancel, on_progress)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        match mode {
            DeleteMode::Permanent => {
                crate::platform::posix_common::delete_permanent_posix(paths, cancel, &on_progress)
            }
            DeleteMode::RecycleBin => {
                let mut report = BatchOpReport::default();
                for path in paths {
                    report.errors.push((
                        path.clone(),
                        "move to Trash is not supported on this platform".into(),
                    ));
                }
                report
            }
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (mode, cancel, on_progress);
        let mut report = BatchOpReport::default();
        for path in paths {
            report
                .errors
                .push((path.clone(), "deletion is only supported on Windows".into()));
        }
        report
    }
}

pub fn open_in_explorer(path: &str) -> CoreResult<()> {
    #[cfg(windows)]
    {
        win::open_in_explorer(path)
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::file_ops::open_in_explorer(path)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        Err(CoreError::Other(
            "open_in_explorer is only supported on Windows and macOS".into(),
        ))
    }
}

pub fn open_terminal_at(path: &str) -> CoreResult<()> {
    #[cfg(windows)]
    {
        win::open_terminal_at(path)
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::file_ops::open_terminal_at(path)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        Err(CoreError::Other(
            "open_terminal_at is only supported on Windows and macOS".into(),
        ))
    }
}

pub fn show_properties_dialog(path: &str) -> CoreResult<()> {
    #[cfg(windows)]
    {
        win::show_properties_dialog(path)
    }
    #[cfg(target_os = "macos")]
    {
        crate::platform::macos::file_ops::show_properties_dialog(path)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        Err(CoreError::Other(
            "show_properties_dialog is only supported on Windows and macOS".into(),
        ))
    }
}

const STREAM_BUF_LEN: usize = 64 * 1024;
const BULK_PROGRESS_THROTTLE: Duration = Duration::from_millis(50);

fn normalize_cmp_key(raw: &str) -> String {
    crate::platform::path::normalize_cmp_key(raw)
}

fn is_same_or_descendant_key(src_key: &str, dest_key: &str) -> bool {
    if src_key == dest_key {
        return true;
    }
    let sep = if src_key.starts_with('/') { '/' } else { '\\' };
    let prefix = if src_key.ends_with(sep) {
        src_key.to_owned()
    } else {
        format!("{src_key}{sep}")
    };
    dest_key.starts_with(&prefix)
}

fn is_same_or_descendant_dir(src: &Path, dest_dir: &Path) -> bool {
    let src_key = normalize_cmp_key(&src.to_string_lossy());
    let dest_key = normalize_cmp_key(&dest_dir.to_string_lossy());
    if is_same_or_descendant_key(&src_key, &dest_key) {
        return true;
    }
    if let (Ok(c_src), Ok(c_dest)) = (std::fs::canonicalize(src), std::fs::canonicalize(dest_dir)) {
        let c_src_key = normalize_cmp_key(&c_src.to_string_lossy());
        let c_dest_key = normalize_cmp_key(&c_dest.to_string_lossy());
        if is_same_or_descendant_key(&c_src_key, &c_dest_key) {
            return true;
        }
    }
    false
}

fn is_exact_same_path(a: &Path, b: &Path) -> bool {
    let a_key = normalize_cmp_key(&a.to_string_lossy());
    let b_key = normalize_cmp_key(&b.to_string_lossy());
    if a_key == b_key {
        return true;
    }
    let ext_a = to_extended_path(a);
    let ext_b = to_extended_path(b);
    if std::fs::symlink_metadata(&ext_a).is_ok() && std::fs::symlink_metadata(&ext_b).is_ok() {
        if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(&ext_a), std::fs::canonicalize(&ext_b)) {
            return normalize_cmp_key(&ca.to_string_lossy())
                == normalize_cmp_key(&cb.to_string_lossy());
        }
    }
    false
}

#[cfg(windows)]
fn is_reparse_point_meta(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT_RAW: u32 = 0x0400;
    let attrs = meta.file_attributes();
    meta.file_type().is_symlink() || (attrs & FILE_ATTRIBUTE_REPARSE_POINT_RAW) != 0
}

#[cfg(not(windows))]
fn is_reparse_point_meta(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[cfg(windows)]
fn is_dir_attribute(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY_RAW: u32 = 0x0010;
    (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY_RAW) != 0
}

#[cfg(not(windows))]
fn is_dir_attribute(meta: &std::fs::Metadata) -> bool {
    meta.is_dir()
}

fn remove_reparse_point(ext_path: &Path, meta: &std::fs::Metadata) -> std::io::Result<()> {
    clear_readonly_if_present(ext_path);
    if is_dir_attribute(meta) {
        std::fs::remove_dir(ext_path)
    } else {
        std::fs::remove_file(ext_path)
    }
}

fn is_cross_device_error(err: &std::io::Error) -> bool {
    const ERROR_NOT_SAME_DEVICE_RAW: i32 = 17;
    err.kind() == std::io::ErrorKind::CrossesDevices
        || err.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE_RAW)
}

fn clear_readonly_if_present(ext_path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(ext_path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(ext_path, perms);
        }
    }
}

fn normalized_raw_components(path: &Path) -> Vec<String> {
    let raw = path.to_string_lossy();
    if crate::platform::path::PathStyle::detect(&raw) == crate::platform::path::PathStyle::Posix {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        return abs
            .components()
            .filter_map(|c| match c {
                Component::CurDir => None,
                _ => Some(c.as_os_str().to_string_lossy().into_owned()),
            })
            .collect();
    }
    let stripped = strip_extended_prefix(&raw).replace('/', "\\");
    let abs = std::path::absolute(Path::new(&stripped)).unwrap_or_else(|_| PathBuf::from(&stripped));
    let abs_stripped = strip_extended_prefix(&abs.to_string_lossy()).replace('/', "\\");
    Path::new(&abs_stripped)
        .components()
        .filter_map(|c| match c {
            Component::CurDir => None,
            _ => Some(c.as_os_str().to_string_lossy().into_owned()),
        })
        .collect()
}

fn normalized_components_lower(path: &Path) -> Vec<String> {
    normalized_raw_components(path)
        .into_iter()
        .map(|s| s.to_lowercase())
        .collect()
}

fn relative_subpath_for(
    src: &Path,
    structure: &StructureMode,
    fallback_anchor: Option<&Path>,
) -> CoreResult<PathBuf> {
    let file_name = src
        .file_name()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| CoreError::InvalidInput("cannot determine item name".into()))?;

    let base_opt = match structure {
        StructureMode::Flatten => None,
        StructureMode::PreserveRelative(base) if !base.trim().is_empty() => Some(Path::new(base.trim())),
        StructureMode::PreserveRelative(_) => fallback_anchor,
    };

    if let Some(base) = base_opt {
        let base_lower = normalized_components_lower(base);
        let src_lower = normalized_components_lower(src);
        let src_raw = normalized_raw_components(src);
        if !base_lower.is_empty()
            && src_lower.len() > base_lower.len()
            && src_lower[..base_lower.len()] == base_lower[..]
        {
            let mut rel = PathBuf::new();
            for seg in &src_raw[base_lower.len()..] {
                rel.push(seg);
            }
            if !rel.as_os_str().is_empty() {
                return Ok(rel);
            }
        }
        if let Some(anchor) = fallback_anchor {
            let anchor_lower = normalized_components_lower(anchor);
            if !anchor_lower.is_empty()
                && src_lower.len() > anchor_lower.len()
                && src_lower[..anchor_lower.len()] == anchor_lower[..]
            {
                let mut rel = PathBuf::new();
                for seg in &src_raw[anchor_lower.len()..] {
                    rel.push(seg);
                }
                if !rel.as_os_str().is_empty() {
                    return Ok(rel);
                }
            }
        }
    }

    Ok(PathBuf::from(file_name))
}

fn append_collision_suffix(name: &str, idx: usize, is_dir: bool) -> String {
    if is_dir {
        return format!("{name} ({idx})");
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.is_empty() {
        format!("{name} ({idx})")
    } else {
        format!("{stem} ({idx}).{ext}")
    }
}

fn resolve_transfer_destination(
    src: &Path,
    dest: &Path,
    is_dir: bool,
    policy: ConflictPolicy,
) -> CoreResult<Option<PathBuf>> {
    if is_exact_same_path(src, dest) {
        return match policy {
            ConflictPolicy::Skip => Ok(None),
            ConflictPolicy::Overwrite => Err(CoreError::InvalidInput(
                "source and destination resolve to the exact same path".into(),
            )),
            ConflictPolicy::AutoRename => find_unused_dest_path(dest, is_dir).map(Some),
        };
    }

    let ext_dest = to_extended_path(dest);
    if std::fs::symlink_metadata(&ext_dest).is_err() {
        return Ok(Some(dest.to_path_buf()));
    }

    match policy {
        ConflictPolicy::Skip => Ok(None),
        ConflictPolicy::Overwrite => Ok(Some(dest.to_path_buf())),
        ConflictPolicy::AutoRename => find_unused_dest_path(dest, is_dir).map(Some),
    }
}

fn find_unused_dest_path(dest: &Path, is_dir: bool) -> CoreResult<PathBuf> {
    let parent = dest.parent().unwrap_or_else(|| Path::new(""));
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| CoreError::InvalidInput("invalid destination file name".into()))?;
    for idx in 1usize.. {
        let candidate_name = append_collision_suffix(name, idx, is_dir);
        let candidate = parent.join(candidate_name);
        if std::fs::symlink_metadata(to_extended_path(&candidate)).is_err() {
            return Ok(candidate);
        }
    }
    Err(CoreError::Other("exhausted auto-rename attempts".into()))
}

fn copy_file_verified(
    ext_src: &Path,
    ext_dest: &Path,
    src_size: u64,
    cancel: &ScanCancelToken,
) -> CoreResult<u64> {
    if let Ok(dest_meta) = std::fs::symlink_metadata(ext_dest) {
        if is_reparse_point_meta(&dest_meta) {
            remove_reparse_point(ext_dest, &dest_meta)?;
        } else if dest_meta.is_dir() {
            return Err(CoreError::InvalidInput(
                "cannot overwrite existing directory with a file".into(),
            ));
        }
    }
    clear_readonly_if_present(ext_dest);
    let mut reader = std::fs::File::open(ext_src)?;
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(ext_dest)?;

    let mut buf = vec![0u8; STREAM_BUF_LEN];
    let mut written: u64 = 0;
    loop {
        if cancel.is_cancelled() {
            drop(writer);
            let _ = std::fs::remove_file(ext_dest);
            return Err(CoreError::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        written = written.saturating_add(n as u64);
    }
    writer.flush()?;
    drop(writer);

    let dest_len = std::fs::symlink_metadata(ext_dest)?.len();
    if written != src_size || dest_len != src_size {
        let _ = std::fs::remove_file(ext_dest);
        return Err(CoreError::Other(format!(
            "copied size mismatch: expected {src_size} bytes, got {dest_len}"
        )));
    }
    Ok(written)
}

fn transfer_single_file(
    src: &Path,
    dest: &Path,
    is_move: bool,
    policy: ConflictPolicy,
    cancel: &ScanCancelToken,
) -> CoreResult<(bool, u64)> {
    let ext_src = to_extended_path(src);
    let src_meta = std::fs::symlink_metadata(&ext_src)?;
    let src_size = src_meta.len();

    let Some(target) = resolve_transfer_destination(src, dest, false, policy)? else {
        return Ok((false, 0));
    };
    if is_exact_same_path(src, &target) {
        return Err(CoreError::InvalidInput(
            "source and destination resolve to the exact same path".into(),
        ));
    }

    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(to_extended_path(parent))?;
        }
    }

    let ext_target = to_extended_path(&target);
    if let Ok(existing_meta) = std::fs::symlink_metadata(&ext_target) {
        if existing_meta.is_dir() && !is_reparse_point_meta(&existing_meta) {
            return Err(CoreError::InvalidInput(
                "cannot overwrite existing directory with a file".into(),
            ));
        }
        clear_readonly_if_present(&ext_target);
        if is_reparse_point_meta(&existing_meta) {
            remove_reparse_point(&ext_target, &existing_meta)?;
        }
    }

    if is_move {
        match std::fs::rename(&ext_src, &ext_target) {
            Ok(()) => return Ok((true, src_size)),
            Err(err) if is_cross_device_error(&err) => {}
            Err(err) => {
                // On Windows, rename can fail if destination exists with certain flags; fall back
                // only for cross-device or when Overwrite needs explicit replace.
                if policy != ConflictPolicy::Overwrite {
                    return Err(CoreError::Io(err));
                }
            }
        }
        let copied = copy_file_verified(&ext_src, &ext_target, src_size, cancel)?;
        clear_readonly_if_present(&ext_src);
        std::fs::remove_file(&ext_src)?;
        return Ok((true, copied));
    }

    let copied = copy_file_verified(&ext_src, &ext_target, src_size, cancel)?;
    Ok((true, copied))
}

fn transfer_directory_iterative(
    src_dir: &Path,
    dest_dir: &Path,
    is_move: bool,
    policy: ConflictPolicy,
    cancel: &ScanCancelToken,
    report: &mut BatchOpReport,
    on_progress: &impl Fn(usize, u64, &str),
    last_progress: &mut Instant,
) -> (bool, bool) {
    let ext_src_root = to_extended_path(src_dir);
    let Some(target_root) = (match resolve_transfer_destination(src_dir, dest_dir, true, policy) {
        Ok(t) => t,
        Err(err) => {
            report
                .errors
                .push((src_dir.to_string_lossy().into_owned(), err.to_string()));
            return (false, false);
        }
    }) else {
        return (false, false);
    };

    if is_same_or_descendant_dir(src_dir, &target_root) {
        report.errors.push((
            src_dir.to_string_lossy().into_owned(),
            "cannot move or copy directory into itself or a descendant".into(),
        ));
        return (false, false);
    }

    if let Some(parent) = target_root.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(err) = std::fs::create_dir_all(to_extended_path(parent)) {
                report
                    .errors
                    .push((src_dir.to_string_lossy().into_owned(), err.to_string()));
                return (false, false);
            }
        }
    }

    let ext_target_root = to_extended_path(&target_root);
    let target_exists = match std::fs::symlink_metadata(&ext_target_root) {
        Ok(meta) => {
            if !meta.is_dir() {
                if policy == ConflictPolicy::Overwrite {
                    let remove_res = if is_reparse_point_meta(&meta) {
                        remove_reparse_point(&ext_target_root, &meta)
                    } else {
                        clear_readonly_if_present(&ext_target_root);
                        std::fs::remove_file(&ext_target_root)
                    };
                    if let Err(err) = remove_res {
                        report
                            .errors
                            .push((target_root.to_string_lossy().into_owned(), err.to_string()));
                        return (false, false);
                    }
                    false
                } else {
                    report.errors.push((
                        target_root.to_string_lossy().into_owned(),
                        "destination exists as a file".into(),
                    ));
                    return (false, false);
                }
            } else {
                true
            }
        }
        Err(_) => false,
    };

    if is_move && !target_exists {
        match std::fs::rename(&ext_src_root, &ext_target_root) {
            Ok(()) => return (true, false),
            Err(err) if is_cross_device_error(&err) => {}
            Err(err) => {
                report
                    .errors
                    .push((src_dir.to_string_lossy().into_owned(), err.to_string()));
                return (false, false);
            }
        }
    }

    transfer_directory_into_target(
        src_dir,
        target_root,
        is_move,
        policy,
        cancel,
        report,
        on_progress,
        last_progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn transfer_directory_into_target(
    src_dir: &Path,
    target_root: PathBuf,
    is_move: bool,
    policy: ConflictPolicy,
    cancel: &ScanCancelToken,
    report: &mut BatchOpReport,
    on_progress: &impl Fn(usize, u64, &str),
    last_progress: &mut Instant,
) -> (bool, bool) {
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src_dir.to_path_buf(), target_root)];
    let mut had_error = false;
    let mut had_reparse = false;
    let mut had_skipped = false;
    let mut cancelled = false;

    while let Some((cur_src, cur_dest)) = stack.pop() {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }
        let ext_cur_src = to_extended_path(&cur_src);
        let ext_cur_dest = to_extended_path(&cur_dest);
        if let Err(err) = std::fs::create_dir_all(&ext_cur_dest) {
            report
                .errors
                .push((cur_dest.to_string_lossy().into_owned(), err.to_string()));
            had_error = true;
            continue;
        }

        let entries = match std::fs::read_dir(&ext_cur_src) {
            Ok(rd) => rd,
            Err(err) => {
                report
                    .errors
                    .push((cur_src.to_string_lossy().into_owned(), err.to_string()));
                had_error = true;
                continue;
            }
        };

        for entry_res in entries {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    report
                        .errors
                        .push((cur_src.to_string_lossy().into_owned(), err.to_string()));
                    had_error = true;
                    continue;
                }
            };
            let name = entry.file_name();
            let child_src = cur_src.join(&name);
            let child_dest = cur_dest.join(&name);
            let ext_child_src = to_extended_path(&child_src);

            let meta = match std::fs::symlink_metadata(&ext_child_src) {
                Ok(m) => m,
                Err(err) => {
                    report
                        .errors
                        .push((child_src.to_string_lossy().into_owned(), err.to_string()));
                    had_error = true;
                    continue;
                }
            };

            if is_reparse_point_meta(&meta) {
                had_reparse = true;
                continue;
            }

            if meta.is_dir() {
                stack.push((child_src, child_dest));
            } else {
                let final_dest = match resolve_transfer_destination(
                    &child_src,
                    &child_dest,
                    false,
                    policy,
                ) {
                    Ok(Some(p)) => p,
                    Ok(None) => {
                        had_skipped = true;
                        continue;
                    }
                    Err(err) => {
                        report
                            .errors
                            .push((child_src.to_string_lossy().into_owned(), err.to_string()));
                        had_error = true;
                        continue;
                    }
                };
                let ext_final_dest = to_extended_path(&final_dest);
                match copy_file_verified(&ext_child_src, &ext_final_dest, meta.len(), cancel) {
                    Ok(bytes) => {
                        report.bytes_processed = report.bytes_processed.saturating_add(bytes);
                        if last_progress.elapsed() >= BULK_PROGRESS_THROTTLE {
                            on_progress(
                                report.succeeded,
                                report.bytes_processed,
                                &child_src.to_string_lossy(),
                            );
                            *last_progress = Instant::now();
                        }
                    }
                    Err(CoreError::Cancelled) => {
                        cancelled = true;
                        break;
                    }
                    Err(err) => {
                        report
                            .errors
                            .push((child_src.to_string_lossy().into_owned(), err.to_string()));
                        had_error = true;
                    }
                }
            }
        }
        if cancelled {
            break;
        }
    }

    if cancelled || had_error {
        return (false, cancelled);
    }

    if is_move && !had_reparse && !had_skipped {
        let src_str = src_dir.to_string_lossy().into_owned();
        let del_report = delete_paths(
            std::slice::from_ref(&src_str),
            DeleteMode::Permanent,
            cancel,
            |_, _, _| {},
        );
        if !del_report.errors.is_empty() {
            report.errors.extend(del_report.errors);
            return (false, false);
        }
    } else if is_move && (had_reparse || had_skipped) {
        let msg = if had_reparse && had_skipped {
            "directory contained skipped junctions/symlinks and conflicting files; source kept intact"
        } else if had_reparse {
            "directory contained a junction/symlink that was skipped; source kept intact"
        } else {
            "directory contained conflicting files that were skipped; source kept intact"
        };
        report
            .errors
            .push((src_dir.to_string_lossy().into_owned(), msg.into()));
        return (false, false);
    }

    (true, false)
}

pub fn bulk_transfer(
    paths: &[String],
    dest_dir: &str,
    is_move: bool,
    structure: &StructureMode,
    conflict: ConflictPolicy,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(usize, u64, &str),
) -> BatchOpReport {
    let mut report = BatchOpReport::default();
    let dest_trimmed = dest_dir.trim();
    if dest_trimmed.is_empty() || dest_trimmed.contains('\0') {
        for raw in paths {
            report
                .errors
                .push((raw.clone(), "destination directory must not be empty".into()));
        }
        return report;
    }

    let dest_path = Path::new(dest_trimmed);
    let ext_dest_root = to_extended_path(dest_path);
    let dest_exists = match std::fs::symlink_metadata(&ext_dest_root) {
        Ok(meta) if !meta.is_dir() => {
            for raw in paths {
                report.errors.push((
                    raw.clone(),
                    "destination exists and is not a directory".into(),
                ));
            }
            return report;
        }
        Ok(_) => true,
        Err(_) => false,
    };

    // Preflight directory self/descendant checks before creating dest_dir so
    // rejected self-move/copy never pollutes the source tree with empty folders.
    let mut rejected_self_descendant = false;
    let mut skip_indices = vec![false; paths.len()];
    for (idx, raw) in paths.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') || is_drive_or_unc_root(trimmed) {
            continue;
        }
        let src_path = Path::new(trimmed);
        let ext_src = to_extended_path(src_path);
        if let Ok(meta) = std::fs::symlink_metadata(&ext_src) {
            if !is_reparse_point_meta(&meta)
                && meta.is_dir()
                && is_same_or_descendant_dir(src_path, dest_path)
            {
                report.errors.push((
                    raw.clone(),
                    "cannot move or copy directory into itself or a descendant".into(),
                ));
                skip_indices[idx] = true;
                rejected_self_descendant = true;
            }
        }
    }
    if rejected_self_descendant && !dest_exists {
        return report;
    }
    if !dest_exists && paths.iter().enumerate().any(|(i, _)| !skip_indices[i]) {
        if let Err(err) = std::fs::create_dir_all(&ext_dest_root) {
            for raw in paths {
                report.errors.push((
                    raw.clone(),
                    format!("failed to create destination directory: {err}"),
                ));
            }
            return report;
        }
    }

    let mut last_progress = Instant::now() - BULK_PROGRESS_THROTTLE;
    for (idx, raw) in paths.iter().enumerate() {
        if skip_indices[idx] {
            continue;
        }
        if cancel.is_cancelled() {
            break;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            report
                .errors
                .push((raw.clone(), "source path must not be empty".into()));
            continue;
        }
        if is_drive_or_unc_root(trimmed) {
            report.errors.push((
                raw.clone(),
                "refusing to transfer drive or share root".into(),
            ));
            continue;
        }

        let src_path = Path::new(trimmed);
        let ext_src = to_extended_path(src_path);
        let meta = match std::fs::symlink_metadata(&ext_src) {
            Ok(m) => m,
            Err(err) => {
                report.errors.push((raw.clone(), err.to_string()));
                continue;
            }
        };

        if is_reparse_point_meta(&meta) {
            report.errors.push((
                raw.clone(),
                "refusing to follow junction or symlink target".into(),
            ));
            continue;
        }

        let rel = match relative_subpath_for(src_path, structure, None) {
            Ok(r) => r,
            Err(err) => {
                report.errors.push((raw.clone(), err.to_string()));
                continue;
            }
        };
        let target_path = dest_path.join(rel);

        if meta.is_dir() {
            if is_same_or_descendant_dir(src_path, dest_path) {
                report.errors.push((
                    raw.clone(),
                    "cannot move or copy directory into itself or a descendant".into(),
                ));
                continue;
            }
            let (ok, cancelled) = transfer_directory_iterative(
                src_path,
                &target_path,
                is_move,
                conflict,
                cancel,
                &mut report,
                &on_progress,
                &mut last_progress,
            );
            if ok {
                report.succeeded += 1;
                on_progress(report.succeeded, report.bytes_processed, raw);
                last_progress = Instant::now();
            }
            if cancelled {
                break;
            }
        } else {
            match transfer_single_file(src_path, &target_path, is_move, conflict, cancel) {
                Ok((transferred, bytes)) => {
                    if transferred {
                        report.succeeded += 1;
                        report.bytes_processed = report.bytes_processed.saturating_add(bytes);
                        on_progress(report.succeeded, report.bytes_processed, raw);
                        last_progress = Instant::now();
                    }
                }
                Err(CoreError::Cancelled) => break,
                Err(err) => report.errors.push((raw.clone(), err.to_string())),
            }
        }
    }

    report
}

struct TempZipCleanup {
    path: PathBuf,
    active: bool,
}

impl Drop for TempZipCleanup {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn path_to_zip_slashes(rel: &Path) -> String {
    let mut parts = Vec::new();
    for comp in rel.components() {
        if let Component::Normal(seg) = comp {
            let s = seg.to_string_lossy();
            if !s.is_empty() {
                parts.push(s.into_owned());
            }
        }
    }
    parts.join("/")
}

fn allocate_unique_zip_name(
    raw_name: &str,
    is_dir: bool,
    used_lower: &mut HashSet<String>,
) -> String {
    let trimmed = raw_name.trim_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if is_dir {
        format!("{trimmed}/")
    } else {
        trimmed.to_owned()
    };
    if used_lower.insert(candidate.to_lowercase()) {
        return candidate;
    }

    let (dir_prefix, base_name) = match trimmed.rsplit_once('/') {
        Some((p, b)) => (Some(p), b),
        None => (None, trimmed),
    };
    for idx in 1usize.. {
        let next_base = append_collision_suffix(base_name, idx, is_dir);
        let next_full = match (dir_prefix, is_dir) {
            (Some(p), true) => format!("{p}/{next_base}/"),
            (Some(p), false) => format!("{p}/{next_base}"),
            (None, true) => format!("{next_base}/"),
            (None, false) => next_base,
        };
        if used_lower.insert(next_full.to_lowercase()) {
            return next_full;
        }
    }
    candidate
}

fn stream_file_into_zip(
    zip_writer: &mut ZipWriter<BufWriter<std::fs::File>>,
    ext_src: &Path,
    entry_name: &str,
    file_size: u64,
    cancel: &ScanCancelToken,
) -> CoreResult<u64> {
    let mut src_file = std::fs::File::open(ext_src)?;
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(file_size >= u32::MAX as u64);
    zip_writer
        .start_file(entry_name, options)
        .map_err(|e| CoreError::Other(format!("zip start_file failed: {e}")))?;

    let mut buf = vec![0u8; STREAM_BUF_LEN];
    let mut written: u64 = 0;
    loop {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let n = src_file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        zip_writer.write_all(&buf[..n])?;
        written = written.saturating_add(n as u64);
    }
    Ok(written)
}

fn verify_zip_archive(ext_zip: &Path, expected: &[(String, u64)]) -> CoreResult<()> {
    let file = std::fs::File::open(ext_zip)?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| CoreError::Other(format!("zip verification open failed: {e}")))?;

    if archive.len() != expected.len() {
        return Err(CoreError::Other(format!(
            "zip verification entry count mismatch: expected {}, found {}",
            expected.len(),
            archive.len()
        )));
    }

    for (idx, (expected_name, expected_size)) in expected.iter().enumerate() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| CoreError::Other(format!("zip verification read error at {idx}: {e}")))?;
        let actual_name = entry
            .name()
            .map_err(|e| CoreError::Other(format!("zip entry name decode error at {idx}: {e}")))?;
        if actual_name.as_ref() != expected_name.as_str() {
            return Err(CoreError::Other(format!(
                "zip verification name mismatch at {idx}: expected '{expected_name}', found '{actual_name}'"
            )));
        }
        if entry.size() != *expected_size {
            return Err(CoreError::Other(format!(
                "zip verification size mismatch for '{expected_name}': expected {expected_size}, found {}",
                entry.size()
            )));
        }
    }
    Ok(())
}

pub fn bulk_zip(
    paths: &[String],
    dest_zip: &str,
    structure: &StructureMode,
    delete_originals_after_verify: bool,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(usize, u64, &str),
) -> BatchOpReport {
    let mut report = BatchOpReport::default();
    let dest_trimmed = dest_zip.trim();
    if dest_trimmed.is_empty() || dest_trimmed.contains('\0') {
        for raw in paths {
            report
                .errors
                .push((raw.clone(), "destination zip path must not be empty".into()));
        }
        return report;
    }

    let dest_path = Path::new(dest_trimmed);
    let ext_dest = to_extended_path(dest_path);

    // Preflight: reject any source that matches dest_zip or contains dest_zip (or its parent)
    // before creating directories or the temporary .tmp archive.
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') || is_drive_or_unc_root(trimmed) {
            continue;
        }
        let src_path = Path::new(trimmed);
        if is_exact_same_path(src_path, dest_path) {
            report.errors.push((
                raw.clone(),
                "destination zip path cannot overwrite a source path".into(),
            ));
            continue;
        }
        let src_is_dir = std::fs::symlink_metadata(to_extended_path(src_path))
            .map(|m| m.is_dir())
            .unwrap_or(false);
        if src_is_dir
            && (is_same_or_descendant_dir(src_path, dest_path)
                || dest_path
                    .parent()
                    .is_some_and(|p| !p.as_os_str().is_empty() && is_same_or_descendant_dir(src_path, p)))
        {
            report.errors.push((
                raw.clone(),
                "destination zip cannot reside inside a source directory".into(),
            ));
        }
    }
    if !report.errors.is_empty() {
        return report;
    }

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(err) = std::fs::create_dir_all(to_extended_path(parent)) {
                for raw in paths {
                    report.errors.push((
                        raw.clone(),
                        format!("failed to create zip output directory: {err}"),
                    ));
                }
                return report;
            }
        }
    }

    let tmp_name = format!(
        "{}.{}.tmp",
        dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archive.zip"),
        std::process::id()
    );
    let tmp_path = dest_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(tmp_name);
    let ext_tmp = to_extended_path(&tmp_path);

    let tmp_file = match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&ext_tmp)
    {
        Ok(f) => f,
        Err(err) => {
            for raw in paths {
                report
                    .errors
                    .push((raw.clone(), format!("failed to create zip file: {err}")));
            }
            return report;
        }
    };

    let mut tmp_guard = TempZipCleanup {
        path: ext_tmp.clone(),
        active: true,
    };

    let mut zip_writer = ZipWriter::new(BufWriter::new(tmp_file));
    let mut used_names: HashSet<String> = HashSet::new();
    let mut expected_entries: Vec<(String, u64)> = Vec::new();
    let mut verified_originals: Vec<String> = Vec::new();
    let mut last_progress = Instant::now() - BULK_PROGRESS_THROTTLE;
    let mut cancelled = false;

    for raw in paths {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            report
                .errors
                .push((raw.clone(), "source path must not be empty".into()));
            continue;
        }
        if is_drive_or_unc_root(trimmed) {
            report.errors.push((
                raw.clone(),
                "refusing to archive drive or share root".into(),
            ));
            continue;
        }

        let src_path = Path::new(trimmed);
        let ext_src = to_extended_path(src_path);
        let meta = match std::fs::symlink_metadata(&ext_src) {
            Ok(m) => m,
            Err(err) => {
                report.errors.push((raw.clone(), err.to_string()));
                continue;
            }
        };

        if is_reparse_point_meta(&meta) {
            report.errors.push((
                raw.clone(),
                "refusing to follow junction or symlink target".into(),
            ));
            continue;
        }

        if meta.is_dir() {
            let fallback_anchor = src_path.parent();
            let mut stack: Vec<PathBuf> = vec![src_path.to_path_buf()];
            let mut item_failed = false;
            let mut item_skipped_reparse = false;

            while let Some(cur_dir) = stack.pop() {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                let ext_cur = to_extended_path(&cur_dir);
                let rd = match std::fs::read_dir(&ext_cur) {
                    Ok(r) => r,
                    Err(err) => {
                        report
                            .errors
                            .push((cur_dir.to_string_lossy().into_owned(), err.to_string()));
                        item_failed = true;
                        continue;
                    }
                };

                let mut entry_count = 0usize;
                for entry_res in rd {
                    if cancel.is_cancelled() {
                        cancelled = true;
                        break;
                    }
                    let entry = match entry_res {
                        Ok(e) => e,
                        Err(err) => {
                            report
                                .errors
                                .push((cur_dir.to_string_lossy().into_owned(), err.to_string()));
                            item_failed = true;
                            continue;
                        }
                    };
                    entry_count += 1;
                    let child = cur_dir.join(entry.file_name());
                    if is_exact_same_path(&child, dest_path) || is_exact_same_path(&child, &tmp_path)
                    {
                        continue;
                    }

                    let ext_child = to_extended_path(&child);
                    let child_meta = match std::fs::symlink_metadata(&ext_child) {
                        Ok(m) => m,
                        Err(err) => {
                            report
                                .errors
                                .push((child.to_string_lossy().into_owned(), err.to_string()));
                            item_failed = true;
                            continue;
                        }
                    };

                    if is_reparse_point_meta(&child_meta) {
                        item_skipped_reparse = true;
                        continue;
                    }

                    if child_meta.is_dir() {
                        stack.push(child);
                    } else {
                        let rel = match relative_subpath_for(&child, structure, fallback_anchor) {
                            Ok(r) => r,
                            Err(err) => {
                                report
                                    .errors
                                    .push((child.to_string_lossy().into_owned(), err.to_string()));
                                item_failed = true;
                                continue;
                            }
                        };
                        let raw_entry = path_to_zip_slashes(&rel);
                        let unique_name = allocate_unique_zip_name(&raw_entry, false, &mut used_names);
                        let file_size = child_meta.len();
                        match stream_file_into_zip(
                            &mut zip_writer,
                            &ext_child,
                            &unique_name,
                            file_size,
                            cancel,
                        ) {
                            Ok(bytes) => {
                                expected_entries.push((unique_name, file_size));
                                report.bytes_processed =
                                    report.bytes_processed.saturating_add(bytes);
                                if last_progress.elapsed() >= BULK_PROGRESS_THROTTLE {
                                    on_progress(
                                        report.succeeded,
                                        report.bytes_processed,
                                        &child.to_string_lossy(),
                                    );
                                    last_progress = Instant::now();
                                }
                            }
                            Err(CoreError::Cancelled) => {
                                cancelled = true;
                                break;
                            }
                            Err(err) => {
                                report
                                    .errors
                                    .push((child.to_string_lossy().into_owned(), err.to_string()));
                                item_failed = true;
                            }
                        }
                    }
                }

                if cancelled {
                    break;
                }

                if entry_count == 0 && matches!(structure, StructureMode::PreserveRelative(_)) {
                    if let Ok(rel) = relative_subpath_for(&cur_dir, structure, fallback_anchor) {
                        let raw_dir = path_to_zip_slashes(&rel);
                        if !raw_dir.is_empty() {
                            let dir_entry = format!("{raw_dir}/");
                            if used_names.insert(dir_entry.to_lowercase()) {
                                let opts = SimpleFileOptions::default();
                                if let Err(err) = zip_writer.add_directory(&dir_entry, opts) {
                                    report.errors.push((
                                        cur_dir.to_string_lossy().into_owned(),
                                        err.to_string(),
                                    ));
                                    item_failed = true;
                                } else {
                                    expected_entries.push((dir_entry, 0));
                                }
                            }
                        }
                    }
                }
            }

            if cancelled {
                break;
            }
            if !item_failed {
                report.succeeded += 1;
                if !item_skipped_reparse {
                    verified_originals.push(raw.clone());
                }
                on_progress(report.succeeded, report.bytes_processed, raw);
                last_progress = Instant::now();
            }
        } else {
            if is_exact_same_path(src_path, dest_path) || is_exact_same_path(src_path, &tmp_path) {
                continue;
            }
            let rel = match relative_subpath_for(src_path, structure, None) {
                Ok(r) => r,
                Err(err) => {
                    report.errors.push((raw.clone(), err.to_string()));
                    continue;
                }
            };
            let raw_entry = path_to_zip_slashes(&rel);
            let unique_name = allocate_unique_zip_name(&raw_entry, false, &mut used_names);
            let file_size = meta.len();
            match stream_file_into_zip(&mut zip_writer, &ext_src, &unique_name, file_size, cancel) {
                Ok(bytes) => {
                    expected_entries.push((unique_name, file_size));
                    report.succeeded += 1;
                    report.bytes_processed = report.bytes_processed.saturating_add(bytes);
                    verified_originals.push(raw.clone());
                    on_progress(report.succeeded, report.bytes_processed, raw);
                    last_progress = Instant::now();
                }
                Err(CoreError::Cancelled) => {
                    cancelled = true;
                    break;
                }
                Err(err) => report.errors.push((raw.clone(), err.to_string())),
            }
        }
    }

    if cancelled {
        drop(zip_writer);
        return report;
    }

    match zip_writer.finish() {
        Ok(mut buf_writer) => {
            if let Err(err) = buf_writer.flush() {
                report
                    .errors
                    .push((dest_trimmed.to_owned(), format!("zip flush failed: {err}")));
                return report;
            }
        }
        Err(err) => {
            report
                .errors
                .push((dest_trimmed.to_owned(), format!("zip finish failed: {err}")));
            return report;
        }
    }

    clear_readonly_if_present(&ext_dest);
    if let Err(err) = std::fs::rename(&ext_tmp, &ext_dest) {
        report
            .errors
            .push((dest_trimmed.to_owned(), format!("failed to finalize zip: {err}")));
        return report;
    }
    tmp_guard.active = false;

    if delete_originals_after_verify && !verified_originals.is_empty() {
        match verify_zip_archive(&ext_dest, &expected_entries) {
            Ok(()) => {
                let del_report = delete_paths(
                    &verified_originals,
                    DeleteMode::Permanent,
                    cancel,
                    |_, _, _| {},
                );
                report.freed_bytes = report.freed_bytes.saturating_add(del_report.freed_bytes);
                report.errors.extend(del_report.errors);
            }
            Err(err) => {
                report
                    .errors
                    .push((dest_trimmed.to_owned(), err.to_string()));
            }
        }
    }

    report
}

fn is_root_shape(path_str: &str) -> bool {
    crate::platform::path::is_root_shape(path_str)
}

fn is_drive_or_unc_root(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_root_shape(trimmed) {
        return true;
    }
    let style = crate::platform::path::PathStyle::detect(trimmed);
    if style == crate::platform::path::PathStyle::current() {
        let candidate = if style == crate::platform::path::PathStyle::Windows {
            strip_extended_prefix(trimmed).replace('/', "\\")
        } else {
            trimmed.to_owned()
        };
        if let Ok(abs) = std::path::absolute(Path::new(&candidate)) {
            if is_root_shape(&abs.to_string_lossy()) {
                return true;
            }
        }
    }
    false
}

fn normalize_shell_path(raw: &str) -> CoreResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput("path must not be empty".into()));
    }
    let display = normalize_display_target(trimmed);
    if display.is_empty() {
        return Err(CoreError::InvalidInput("path must not be empty".into()));
    }
    if display.contains('\0') || display.contains('"') {
        return Err(CoreError::InvalidInput(
            "path contains invalid characters".into(),
        ));
    }
    Ok(display)
}

const MAX_PATH_NO_NUL: usize = 259;

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TerminalLaunchSpec {
    program: PathBuf,
    args: Vec<String>,
    current_dir: Option<String>,
    env: Vec<(&'static str, String)>,
    new_console: bool,
}

#[cfg(any(windows, test))]
fn plan_terminal_launches(dir: &str, wt_path: Option<&Path>) -> Vec<TerminalLaunchSpec> {
    let mut plan = Vec::with_capacity(3);
    // wt.exe treats ';' as a subcommand separator even inside quoted -d args,
    // so bypass it whenever the directory contains ';'.
    if let Some(wt) = wt_path {
        if !dir.contains(';') {
            plan.push(TerminalLaunchSpec {
                program: wt.to_path_buf(),
                args: vec!["-d".into(), dir.to_string()],
                current_dir: None,
                env: Vec::new(),
                new_console: false,
            });
        }
    }
    // Pass dir via cwd + env var so PowerShell 5.1 never parses user characters
    // (including Unicode curly quotes U+2018..U+201B) as script syntax.
    plan.push(TerminalLaunchSpec {
        program: PathBuf::from("powershell.exe"),
        args: vec![
            "-NoExit".into(),
            "-Command".into(),
            "Set-Location -LiteralPath $env:CUADISK_TARGET_DIR".into(),
        ],
        current_dir: Some(dir.to_string()),
        env: vec![("CUADISK_TARGET_DIR", dir.to_string())],
        new_console: true,
    });
    // Pass dir via cwd only so cmd.exe never expands %VAR% inside a cd /D string.
    plan.push(TerminalLaunchSpec {
        program: PathBuf::from("cmd.exe"),
        args: vec!["/K".into()],
        current_dir: Some(dir.to_string()),
        env: Vec::new(),
        new_console: true,
    });
    plan
}

#[cfg(any(windows, test))]
fn recycle_parsing_path(trimmed: &str) -> String {
    // SHCreateItemFromParsingName rejects \\?\ prefixes; pass standard paths (including 256-259 chars).
    normalize_display_target(trimmed)
}

#[cfg(any(windows, test))]
fn format_shell_item_error(display: &str, err_detail: &str) -> String {
    if display.encode_utf16().count() > MAX_PATH_NO_NUL {
        format!(
            "path exceeds MAX_PATH ({MAX_PATH_NO_NUL} chars) and Recycle Bin rejected it ({err_detail}); use Permanent Delete instead"
        )
    } else {
        format!("failed to create shell item: {err_detail}")
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, ERROR_PATH_NOT_FOUND,
        HANDLE, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
    };
    use windows::Win32::Storage::FileSystem::{
        DeleteFileW, FindClose, FindFirstFileW, FindNextFileW, GetFileAttributesExW,
        GetFileAttributesW, GetFileExInfoStandard, RemoveDirectoryW, SetFileAttributesW,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES, INVALID_FILE_ATTRIBUTES,
        WIN32_FILE_ATTRIBUTE_DATA, WIN32_FIND_DATAW,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, ShellExecuteExW,
        FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use super::{
        format_shell_item_error, is_drive_or_unc_root, normalize_shell_path,
        plan_terminal_launches, recycle_parsing_path, BatchOpReport,
    };
    use crate::scanner::{
        normalize_display_target, strip_extended_prefix, to_extended_path, ScanCancelToken,
    };
    use crate::{CoreError, CoreResult};

    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    const PROGRESS_THROTTLE: Duration = Duration::from_millis(50);

    struct FindHandleGuard(HANDLE);

    impl Drop for FindHandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }

    struct ComGuard;

    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }

    struct DirFrame {
        wide_path: Vec<u16>,
        attrs: u32,
        parent_idx: Option<usize>,
        failed: bool,
    }

    struct RecycleCandidate {
        raw: String,
        display: String,
        ext_wide: Vec<u16>,
        size: u64,
    }

    struct RecycleProgressEvent {
        succeeded: usize,
        freed_bytes: u64,
        path: String,
    }

    fn to_wide_null_str(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn path_to_wide_no_null(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().collect()
    }

    fn with_null(wide: &[u16]) -> Vec<u16> {
        let mut buf = Vec::with_capacity(wide.len() + 1);
        buf.extend_from_slice(wide);
        buf.push(0);
        buf
    }

    fn join_wide(parent: &[u16], child: &[u16]) -> Vec<u16> {
        let mut buf = Vec::with_capacity(parent.len() + 1 + child.len());
        buf.extend_from_slice(parent);
        if !parent.ends_with(&[b'\\' as u16]) {
            buf.push(b'\\' as u16);
        }
        buf.extend_from_slice(child);
        buf
    }

    fn wide_to_display(wide: &[u16]) -> String {
        strip_extended_prefix(&String::from_utf16_lossy(wide))
    }

    fn find_data_name(fd: &WIN32_FIND_DATAW) -> &[u16] {
        let len = fd
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(fd.cFileName.len());
        &fd.cFileName[..len]
    }

    fn is_dot_or_dotdot(name: &[u16]) -> bool {
        const DOT: u16 = b'.' as u16;
        name == [DOT] || name == [DOT, DOT]
    }

    fn get_file_attrs_wide(wide_null: &[u16]) -> Result<u32, std::io::Error> {
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wide_null.as_ptr())) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(attrs)
        }
    }

    fn get_file_size_wide(wide_null: &[u16]) -> u64 {
        let mut info = WIN32_FILE_ATTRIBUTE_DATA::default();
        let ok = unsafe {
            GetFileAttributesExW(
                PCWSTR(wide_null.as_ptr()),
                GetFileExInfoStandard,
                (&mut info as *mut WIN32_FILE_ATTRIBUTE_DATA).cast(),
            )
        };
        if ok.is_ok() {
            (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow)
        } else {
            0
        }
    }

    fn clear_readonly_if_needed(wide_null: &[u16], attrs: u32) {
        if attrs & FILE_ATTRIBUTE_READONLY.0 != 0 {
            let cleared = attrs & !FILE_ATTRIBUTE_READONLY.0;
            let next_attrs = if cleared == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                FILE_FLAGS_AND_ATTRIBUTES(cleared)
            };
            unsafe {
                let _ = SetFileAttributesW(PCWSTR(wide_null.as_ptr()), next_attrs);
            }
        }
    }

    fn delete_file_entry(wide_null: &[u16], attrs: u32) -> Result<(), std::io::Error> {
        clear_readonly_if_needed(wide_null, attrs);
        unsafe { DeleteFileW(PCWSTR(wide_null.as_ptr())) }.map_err(|_| std::io::Error::last_os_error())
    }

    fn remove_dir_entry(wide_null: &[u16], attrs: u32) -> Result<(), std::io::Error> {
        clear_readonly_if_needed(wide_null, attrs);
        unsafe { RemoveDirectoryW(PCWSTR(wide_null.as_ptr())) }
            .map_err(|_| std::io::Error::last_os_error())
    }

    fn is_not_found_error(err: &std::io::Error) -> bool {
        matches!(
            err.raw_os_error().map(|c| c as u32),
            Some(c) if c == ERROR_FILE_NOT_FOUND.0 || c == ERROR_PATH_NOT_FOUND.0
        )
    }

    fn map_existence_error(display: String, err: std::io::Error) -> CoreError {
        match err.raw_os_error().map(|c| c as u32) {
            Some(c) if c == ERROR_FILE_NOT_FOUND.0 || c == ERROR_PATH_NOT_FOUND.0 => {
                CoreError::NotFound(display)
            }
            Some(c) if c == ERROR_ACCESS_DENIED.0 => CoreError::AccessDenied(display),
            _ => CoreError::Io(err),
        }
    }

    fn check_exists_attrs(display: &str) -> CoreResult<u32> {
        let ext = to_extended_path(Path::new(display));
        let ext_null = with_null(&path_to_wide_no_null(&ext));
        get_file_attrs_wide(&ext_null).map_err(|e| map_existence_error(display.to_string(), e))
    }

    pub(super) fn delete_permanent(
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
            if is_drive_or_unc_root(trimmed) {
                report.errors.push((
                    raw.clone(),
                    "refusing to delete drive or share root".into(),
                ));
                continue;
            }

            let ext_root = to_extended_path(Path::new(trimmed));
            let root_wide = path_to_wide_no_null(&ext_root);
            let root_null = with_null(&root_wide);
            let attrs = match get_file_attrs_wide(&root_null) {
                Ok(a) => a,
                Err(e) => {
                    report.errors.push((raw.clone(), e.to_string()));
                    continue;
                }
            };

            if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                let res = if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                    remove_dir_entry(&root_null, attrs)
                } else {
                    delete_file_entry(&root_null, attrs)
                };
                match res {
                    Ok(()) => {
                        report.succeeded += 1;
                        on_progress(report.succeeded, report.freed_bytes, raw);
                        last_progress = Instant::now();
                    }
                    Err(e) => report.errors.push((raw.clone(), e.to_string())),
                }
                continue;
            }

            if attrs & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
                let size = get_file_size_wide(&root_null);
                match delete_file_entry(&root_null, attrs) {
                    Ok(()) => {
                        report.succeeded += 1;
                        report.freed_bytes = report.freed_bytes.saturating_add(size);
                        report.bytes_processed = report.bytes_processed.saturating_add(size);
                        on_progress(report.succeeded, report.freed_bytes, raw);
                        last_progress = Instant::now();
                    }
                    Err(e) => report.errors.push((raw.clone(), e.to_string())),
                }
                continue;
            }

            let (cancelled, root_failed) = delete_directory_iterative(
                root_wide,
                attrs,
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

    fn delete_directory_iterative(
        root_wide: Vec<u16>,
        root_attrs: u32,
        cancel: &ScanCancelToken,
        report: &mut BatchOpReport,
        on_progress: &impl Fn(usize, u64, &str),
        last_progress: &mut Instant,
    ) -> (bool, bool) {
        let mut pending: Vec<(Vec<u16>, u32, Option<usize>)> =
            vec![(root_wide, root_attrs, None)];
        let mut post_dirs: Vec<DirFrame> = Vec::new();
        let mut cancelled = false;
        let star = [b'*' as u16];

        while let Some((dir_wide, fallback_attrs, parent_idx)) = pending.pop() {
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }

            // Re-check attributes directly before opening to avoid TOCTOU traversal into junctions.
            let dir_null = with_null(&dir_wide);
            let dir_attrs = match get_file_attrs_wide(&dir_null) {
                Ok(a) => a,
                Err(e) => {
                    report.errors.push((wide_to_display(&dir_wide), e.to_string()));
                    if let Some(p) = parent_idx {
                        post_dirs[p].failed = true;
                    } else {
                        return (false, true);
                    }
                    continue;
                }
            };

            if dir_attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                if let Err(e) = remove_dir_entry(&dir_null, dir_attrs) {
                    report.errors.push((wide_to_display(&dir_wide), e.to_string()));
                    if let Some(p) = parent_idx {
                        post_dirs[p].failed = true;
                    } else {
                        return (false, true);
                    }
                }
                continue;
            }

            let frame_idx = post_dirs.len();
            post_dirs.push(DirFrame {
                wide_path: dir_wide.clone(),
                attrs: dir_attrs | (fallback_attrs & FILE_ATTRIBUTE_READONLY.0),
                parent_idx,
                failed: false,
            });

            let pattern = with_null(&join_wide(&dir_wide, &star));
            let mut find_data = WIN32_FIND_DATAW::default();
            let handle = match unsafe { FindFirstFileW(PCWSTR(pattern.as_ptr()), &mut find_data) } {
                Ok(h) => h,
                Err(_) => {
                    let err = std::io::Error::last_os_error();
                    let code = err.raw_os_error().map(|c| c as u32);
                    if code != Some(ERROR_NO_MORE_FILES.0) && code != Some(ERROR_FILE_NOT_FOUND.0) {
                        report.errors.push((wide_to_display(&dir_wide), err.to_string()));
                        post_dirs[frame_idx].failed = true;
                    }
                    continue;
                }
            };
            let _guard = FindHandleGuard(handle);

            loop {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }

                let name = find_data_name(&find_data);
                if !is_dot_or_dotdot(name) {
                    let child_wide = join_wide(&dir_wide, name);
                    let entry_attrs = find_data.dwFileAttributes;

                    if entry_attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                        let child_null = with_null(&child_wide);
                        let res = if entry_attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                            remove_dir_entry(&child_null, entry_attrs)
                        } else {
                            delete_file_entry(&child_null, entry_attrs)
                        };
                        if let Err(e) = res {
                            report
                                .errors
                                .push((wide_to_display(&child_wide), e.to_string()));
                            post_dirs[frame_idx].failed = true;
                        }
                    } else if entry_attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                        pending.push((child_wide, entry_attrs, Some(frame_idx)));
                    } else {
                        let child_null = with_null(&child_wide);
                        let size = (u64::from(find_data.nFileSizeHigh) << 32)
                            | u64::from(find_data.nFileSizeLow);
                        match delete_file_entry(&child_null, entry_attrs) {
                            Ok(()) => {
                                report.freed_bytes = report.freed_bytes.saturating_add(size);
                                report.bytes_processed = report.bytes_processed.saturating_add(size);
                                if last_progress.elapsed() >= PROGRESS_THROTTLE {
                                    let display = wide_to_display(&child_wide);
                                    on_progress(report.succeeded, report.freed_bytes, &display);
                                    *last_progress = Instant::now();
                                }
                            }
                            Err(e) => {
                                report
                                    .errors
                                    .push((wide_to_display(&child_wide), e.to_string()));
                                post_dirs[frame_idx].failed = true;
                            }
                        }
                    }
                }

                if unsafe { FindNextFileW(handle, &mut find_data) }.is_err() {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error().map(|c| c as u32) != Some(ERROR_NO_MORE_FILES.0) {
                        report.errors.push((wide_to_display(&dir_wide), err.to_string()));
                        post_dirs[frame_idx].failed = true;
                    }
                    break;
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

            let dir_null = with_null(&post_dirs[idx].wide_path);
            if let Err(e) = remove_dir_entry(&dir_null, post_dirs[idx].attrs) {
                let display = wide_to_display(&post_dirs[idx].wide_path);
                report.errors.push((display, e.to_string()));
                if let Some(p) = post_dirs[idx].parent_idx {
                    post_dirs[p].failed = true;
                } else {
                    root_failed = true;
                }
            }
        }

        (false, root_failed)
    }

    pub(super) fn delete_recycle_bin(
        paths: &[String],
        cancel: &ScanCancelToken,
        on_progress: &impl Fn(usize, u64, &str),
    ) -> BatchOpReport {
        let mut report = BatchOpReport::default();
        let mut candidates = Vec::new();

        for raw in paths {
            if cancel.is_cancelled() {
                return report;
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                report
                    .errors
                    .push((raw.clone(), "path must not be empty".into()));
                continue;
            }
            if is_drive_or_unc_root(trimmed) {
                report.errors.push((
                    raw.clone(),
                    "refusing to delete drive or share root".into(),
                ));
                continue;
            }

            let display = recycle_parsing_path(trimmed);
            let ext = to_extended_path(Path::new(trimmed));
            let ext_wide = with_null(&path_to_wide_no_null(&ext));
            let attrs = match get_file_attrs_wide(&ext_wide) {
                Ok(a) => a,
                Err(e) => {
                    report.errors.push((raw.clone(), e.to_string()));
                    continue;
                }
            };
            let size = if attrs & (FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0) == 0
            {
                get_file_size_wide(&ext_wide)
            } else {
                0
            };

            candidates.push(RecycleCandidate {
                raw: raw.clone(),
                display,
                ext_wide,
                size,
            });
        }

        if candidates.is_empty() || cancel.is_cancelled() {
            return report;
        }

        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let events = if hr == S_OK || hr == S_FALSE {
            let _com = ComGuard;
            execute_recycle_bin_sta(&candidates, cancel, &mut report)
        } else if hr == RPC_E_CHANGED_MODE {
            // Caller thread is MTA; run IFileOperation on a dedicated STA thread.
            let (sta_report, sta_events) = std::thread::scope(|s| {
                s.spawn(|| {
                    let mut thread_report = BatchOpReport::default();
                    let sub_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                    if sub_hr != S_OK && sub_hr != S_FALSE {
                        for cand in &candidates {
                            thread_report
                                .errors
                                .push((cand.raw.clone(), format!("COM init failed: {sub_hr:?}")));
                        }
                        return (thread_report, Vec::new());
                    }
                    let _com = ComGuard;
                    let thread_events =
                        execute_recycle_bin_sta(&candidates, cancel, &mut thread_report);
                    (thread_report, thread_events)
                })
                .join()
                .unwrap_or_else(|_| {
                    let mut panic_report = BatchOpReport::default();
                    for cand in &candidates {
                        panic_report
                            .errors
                            .push((cand.raw.clone(), "Recycle Bin worker thread panicked".into()));
                    }
                    (panic_report, Vec::new())
                })
            });
            report.succeeded = report.succeeded.saturating_add(sta_report.succeeded);
            report.freed_bytes = report.freed_bytes.saturating_add(sta_report.freed_bytes);
            report.bytes_processed = report
                .bytes_processed
                .saturating_add(sta_report.bytes_processed);
            report.errors.extend(sta_report.errors);
            sta_events
        } else {
            for cand in &candidates {
                report
                    .errors
                    .push((cand.raw.clone(), format!("COM init failed: {hr:?}")));
            }
            Vec::new()
        };

        for ev in events {
            on_progress(ev.succeeded, ev.freed_bytes, &ev.path);
        }
        report
    }

    fn execute_recycle_bin_sta(
        candidates: &[RecycleCandidate],
        cancel: &ScanCancelToken,
        report: &mut BatchOpReport,
    ) -> Vec<RecycleProgressEvent> {
        let mut events = Vec::new();

        let file_op: IFileOperation = match unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
        {
            Ok(op) => op,
            Err(e) => {
                for cand in candidates {
                    report.errors.push((
                        cand.raw.clone(),
                        format!("failed to create IFileOperation: {e}"),
                    ));
                }
                return events;
            }
        };

        // FOFX_RECYCLEONDELETE (without FOF_WANTNUKEWARNING) forces failure instead of silently
        // permanently deleting items that cannot be recycled (e.g., oversized items).
        let flags = FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOFX_RECYCLEONDELETE;
        if let Err(e) = unsafe { file_op.SetOperationFlags(flags) } {
            for cand in candidates {
                report.errors.push((
                    cand.raw.clone(),
                    format!("failed to configure IFileOperation flags: {e}"),
                ));
            }
            return events;
        }

        let mut queued: Vec<&RecycleCandidate> = Vec::with_capacity(candidates.len());
        for cand in candidates {
            if cancel.is_cancelled() {
                break;
            }

            let parsing_wide = to_wide_null_str(&cand.display);

            let item: IShellItem =
                match unsafe { SHCreateItemFromParsingName(PCWSTR(parsing_wide.as_ptr()), None) } {
                    Ok(i) => i,
                    Err(e) => {
                        let msg = format_shell_item_error(&cand.display, &e.to_string());
                        report.errors.push((cand.raw.clone(), msg));
                        continue;
                    }
                };

            if let Err(e) = unsafe { file_op.DeleteItem(&item, None) } {
                report
                    .errors
                    .push((cand.raw.clone(), format!("failed to queue deletion: {e}")));
                continue;
            }
            queued.push(cand);
        }

        if queued.is_empty() || cancel.is_cancelled() {
            return events;
        }

        let perform_res = unsafe { file_op.PerformOperations() };
        let aborted = unsafe { file_op.GetAnyOperationsAborted() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        for cand in queued {
            match get_file_attrs_wide(&cand.ext_wide) {
                Err(e) if is_not_found_error(&e) => {
                    report.succeeded += 1;
                    report.freed_bytes = report.freed_bytes.saturating_add(cand.size);
                    report.bytes_processed = report.bytes_processed.saturating_add(cand.size);
                    events.push(RecycleProgressEvent {
                        succeeded: report.succeeded,
                        freed_bytes: report.freed_bytes,
                        path: cand.raw.clone(),
                    });
                }
                _ => {
                    let msg = if let Err(ref e) = perform_res {
                        format!("Recycle Bin operation failed: {e}")
                    } else if aborted {
                        "Recycle Bin operation aborted (item may be in use, access denied, or too large for Recycle Bin)".into()
                    } else {
                        "item could not be moved to Recycle Bin (may be too large, in use, or unsupported volume)".into()
                    };
                    report.errors.push((cand.raw.clone(), msg));
                }
            }
        }

        events
    }

    pub(super) fn find_on_path(exe_name: &str) -> Option<PathBuf> {
        let path_var = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    pub(super) fn open_in_explorer(path: &str) -> CoreResult<()> {
        let display = normalize_shell_path(path)?;
        let attrs = check_exists_attrs(&display)?;
        if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
            Command::new("explorer.exe").arg(&display).spawn()?;
        } else {
            Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{display}\""))
                .spawn()?;
        }
        Ok(())
    }

    pub(super) fn open_terminal_at(path: &str) -> CoreResult<()> {
        let display = normalize_shell_path(path)?;
        let attrs = check_exists_attrs(&display)?;
        let dir = if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
            display
        } else {
            Path::new(&display)
                .parent()
                .map(|p| normalize_display_target(&p.to_string_lossy()))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| CoreError::InvalidInput("cannot resolve parent directory".into()))?
        };
        if dir.contains('\0') || dir.contains('"') {
            return Err(CoreError::InvalidInput(
                "directory path contains invalid characters".into(),
            ));
        }

        let wt_path = find_on_path("wt.exe");
        let plan = plan_terminal_launches(&dir, wt_path.as_deref());
        let mut last_err = None;
        for spec in plan {
            let mut cmd = Command::new(&spec.program);
            cmd.args(&spec.args);
            if let Some(ref cwd) = spec.current_dir {
                cmd.current_dir(cwd);
            }
            for (key, value) in &spec.env {
                cmd.env(key, value);
            }
            if spec.new_console {
                cmd.creation_flags(CREATE_NEW_CONSOLE);
            }
            match cmd.spawn() {
                Ok(_) => return Ok(()),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err
            .map(CoreError::Io)
            .unwrap_or_else(|| CoreError::Other("failed to launch terminal".into())))
    }

    pub(super) fn show_properties_dialog(path: &str) -> CoreResult<()> {
        let display = normalize_shell_path(path)?;
        check_exists_attrs(&display)?;

        let verb_wide = to_wide_null_str("properties");
        let file_wide = to_wide_null_str(&display);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST,
            lpVerb: PCWSTR(verb_wide.as_ptr()),
            lpFile: PCWSTR(file_wide.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }
            .map_err(|e| CoreError::Other(format!("ShellExecuteExW failed: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::scanner::to_extended_path;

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

    #[test]
    fn dtos_serialize_with_camel_case_keys() {
        let mode_json = serde_json::to_string(&DeleteMode::RecycleBin).unwrap();
        assert_eq!(mode_json, "\"recycleBin\"");
        let perm_json = serde_json::to_string(&DeleteMode::Permanent).unwrap();
        assert_eq!(perm_json, "\"permanent\"");

        let report = BatchOpReport {
            succeeded: 2,
            freed_bytes: 1024,
            bytes_processed: 2048,
            errors: vec![("bad".into(), "oops".into())],
        };
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"freedBytes\":1024"));
        assert!(json.contains("\"bytesProcessed\":2048"));
        assert!(json.contains("\"succeeded\":2"));
    }

    #[cfg(windows)]
    #[test]
    fn permanent_delete_removes_junction_only_without_touching_target_files() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("important_data");
        std::fs::create_dir_all(&target).unwrap();
        let secret = target.join("keep.txt");
        std::fs::write(&secret, b"must survive").unwrap();

        let wrapper = tmp.path().join("wrapper");
        std::fs::create_dir_all(&wrapper).unwrap();
        let junc = wrapper.join("link_to_important");
        create_test_junction(&junc, &target);

        let report = delete_paths(
            &[wrapper.to_string_lossy().into()],
            DeleteMode::Permanent,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.errors.len(), 0);
        assert_eq!(report.succeeded, 1);
        assert!(!wrapper.exists());
        assert!(secret.exists());
        assert_eq!(std::fs::read(&secret).unwrap(), b"must survive");
    }

    #[cfg(windows)]
    #[test]
    fn permanent_delete_top_level_junction_preserves_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target_dir");
        std::fs::create_dir_all(&target).unwrap();
        let secret = target.join("keep.txt");
        std::fs::write(&secret, b"still here").unwrap();

        let junc = tmp.path().join("top_junction");
        create_test_junction(&junc, &target);

        let report = delete_paths(
            &[junc.to_string_lossy().into()],
            DeleteMode::Permanent,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.errors.len(), 0);
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.freed_bytes, 0);
        assert!(std::fs::symlink_metadata(&junc).is_err());
        assert!(secret.exists());
        assert_eq!(std::fs::read(&secret).unwrap(), b"still here");
    }

    #[test]
    fn permanent_delete_handles_long_path_unicode_files_and_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let deep_dir = tmp
            .path()
            .join("Thư mục Tiếng Việt")
            .join("a".repeat(120))
            .join("b".repeat(120));
        let ext_deep = to_extended_path(&deep_dir);
        std::fs::create_dir_all(&ext_deep).unwrap();
        let deep_file = deep_dir.join("tệp_dữ_liệu_quan_trọng.bin");
        let ext_file = to_extended_path(&deep_file);
        let payload = vec![7u8; 4096];
        std::fs::write(&ext_file, &payload).unwrap();

        assert!(deep_file.to_string_lossy().len() > 260);

        let top = tmp.path().join("Thư mục Tiếng Việt");
        let report = delete_paths(
            &[top.to_string_lossy().into()],
            DeleteMode::Permanent,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.errors.len(), 0);
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.freed_bytes, 4096);
        assert_eq!(report.bytes_processed, 4096);
        assert!(!to_extended_path(&top).exists());
    }

    #[test]
    fn permanent_delete_removes_readonly_files_and_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let ro_dir = tmp.path().join("ro_dir");
        std::fs::create_dir_all(&ro_dir).unwrap();
        let ro_file = ro_dir.join("ro_file.txt");
        std::fs::write(&ro_file, b"readonly bytes").unwrap();

        let mut file_perms = std::fs::metadata(&ro_file).unwrap().permissions();
        file_perms.set_readonly(true);
        std::fs::set_permissions(&ro_file, file_perms).unwrap();

        let mut dir_perms = std::fs::metadata(&ro_dir).unwrap().permissions();
        dir_perms.set_readonly(true);
        std::fs::set_permissions(&ro_dir, dir_perms).unwrap();

        let report = delete_paths(
            &[ro_dir.to_string_lossy().into()],
            DeleteMode::Permanent,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.errors.len(), 0);
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.freed_bytes, b"readonly bytes".len() as u64);
        assert!(!ro_dir.exists());
    }

    #[test]
    fn delete_paths_refuses_bare_drive_and_unc_roots_in_both_modes() {
        let bad_paths: Vec<String> = vec![
            "".into(),
            "   ".into(),
            r"C:\".into(),
            "d:/".into(),
            "E:".into(),
            r"\\?\C:\".into(),
            r"\\server\share".into(),
            r"\\server\share\".into(),
            r"\\?\UNC\server\share\".into(),
        ];

        for mode in [DeleteMode::Permanent, DeleteMode::RecycleBin] {
            let report = delete_paths(&bad_paths, mode, &ScanCancelToken::new(), |_, _, _| {});
            assert_eq!(report.succeeded, 0, "mode={mode:?}");
            assert_eq!(report.errors.len(), bad_paths.len(), "mode={mode:?}");
        }
    }

    #[test]
    fn is_drive_or_unc_root_handles_dot_segments_and_normal_paths() {
        assert!(is_drive_or_unc_root(r"C:\"));
        assert!(is_drive_or_unc_root(r"C:\."));
        assert!(is_drive_or_unc_root(r"C:\foo\.."));
        assert!(is_drive_or_unc_root(r"\\server\share\sub\.."));
        assert!(!is_drive_or_unc_root(r"C:\Users\Travis"));
        assert!(!is_drive_or_unc_root(r"\\server\share\folder"));
    }

    #[test]
    fn permanent_delete_respects_cancel_token() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("keep.bin");
        std::fs::write(&file, vec![1u8; 128]).unwrap();

        let cancel = ScanCancelToken::new();
        cancel.cancel();

        let report = delete_paths(
            &[file.to_string_lossy().into()],
            DeleteMode::Permanent,
            &cancel,
            |_, _, _| {},
        );
        assert_eq!(report.succeeded, 0);
        assert!(file.exists());
    }

    #[test]
    fn permanent_delete_reports_missing_path_and_continues_batch() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("does_not_exist.txt");
        let existing = tmp.path().join("real.txt");
        std::fs::write(&existing, b"hello world").unwrap();

        let progress_calls = AtomicUsize::new(0);
        let report = delete_paths(
            &[
                missing.to_string_lossy().into(),
                existing.to_string_lossy().into(),
            ],
            DeleteMode::Permanent,
            &ScanCancelToken::new(),
            |_, _, _| {
                progress_calls.fetch_add(1, Ordering::Relaxed);
            },
        );
        assert_eq!(report.succeeded, 1);
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.freed_bytes, 11);
        assert_eq!(report.bytes_processed, 11);
        assert!(!existing.exists());
        assert!(progress_calls.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn recycle_bin_reports_nonexistent_and_root_errors_without_polluting_bin() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("no_such_recycle_target.txt");
        let report = delete_paths(
            &[missing.to_string_lossy().into(), r"C:\".into()],
            DeleteMode::RecycleBin,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.succeeded, 0);
        assert_eq!(report.errors.len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn shell_helpers_reject_empty_and_missing_paths() {
        assert!(matches!(
            open_in_explorer(""),
            Err(CoreError::InvalidInput(_))
        ));
        assert!(matches!(
            open_terminal_at("   "),
            Err(CoreError::InvalidInput(_))
        ));
        assert!(matches!(
            show_properties_dialog(""),
            Err(CoreError::InvalidInput(_))
        ));
        assert!(matches!(
            open_in_explorer(r#"C:\bad"quote"#),
            Err(CoreError::InvalidInput(_))
        ));

        let missing = r"Z:\__cuadisk_nonexistent_path_for_test__";
        assert!(matches!(
            open_in_explorer(missing),
            Err(CoreError::NotFound(_))
        ));
        assert!(matches!(
            open_terminal_at(missing),
            Err(CoreError::NotFound(_))
        ));
        assert!(matches!(
            show_properties_dialog(missing),
            Err(CoreError::NotFound(_))
        ));
    }

    #[test]
    fn terminal_launch_plan_prevents_injection_across_all_shells() {
        let wt = Path::new(r"C:\Apps\wt.exe");

        // Normal path uses wt.exe first, then safe PowerShell, then safe cmd.exe.
        let normal_dir = r"D:\Projects\cuadisk";
        let normal_plan = plan_terminal_launches(normal_dir, Some(wt));
        assert_eq!(normal_plan.len(), 3);
        assert_eq!(normal_plan[0].program, wt);
        assert_eq!(normal_plan[0].args, vec!["-d", normal_dir]);
        assert!(!normal_plan[0].new_console);

        // Hostile path containing wt.exe ';', ASCII/curly single quotes, $env, and %VAR%.
        let hostile_dir =
            "D:\\O'Brien\u{2018}\u{2019}\u{201A}\u{201B};new-tab cmd.exe;$env:TEMP;%TEMP%";
        let hostile_plan = plan_terminal_launches(hostile_dir, Some(wt));
        assert_eq!(hostile_plan.len(), 2);
        assert!(hostile_plan
            .iter()
            .all(|s| s.program != Path::new(r"C:\Apps\wt.exe")));

        let ps = &hostile_plan[0];
        assert_eq!(ps.program, PathBuf::from("powershell.exe"));
        assert_eq!(
            ps.args,
            vec![
                "-NoExit",
                "-Command",
                "Set-Location -LiteralPath $env:CUADISK_TARGET_DIR",
            ]
        );
        assert_eq!(ps.current_dir.as_deref(), Some(hostile_dir));
        assert_eq!(ps.env, vec![("CUADISK_TARGET_DIR", hostile_dir.into())]);
        assert!(ps.new_console);

        let cmd = &hostile_plan[1];
        assert_eq!(cmd.program, PathBuf::from("cmd.exe"));
        assert_eq!(cmd.args, vec!["/K"]);
        assert_eq!(cmd.current_dir.as_deref(), Some(hostile_dir));
        assert!(cmd.env.is_empty());
        assert!(cmd.new_console);
    }

    #[test]
    fn recycle_bin_parsing_path_and_error_respect_max_path_boundary() {
        let len_258 = format!(r"C:\{}", "a".repeat(255));
        assert_eq!(len_258.encode_utf16().count(), 258);
        let extended_258 = format!(r"\\?\{len_258}");
        assert_eq!(recycle_parsing_path(&extended_258), len_258);

        let len_259 = format!(r"C:\{}", "a".repeat(256));
        assert_eq!(len_259.encode_utf16().count(), 259);
        let err_259 = format_shell_item_error(&len_259, "E_FAIL");
        assert_eq!(err_259, "failed to create shell item: E_FAIL");

        let len_260 = format!(r"C:\{}", "a".repeat(257));
        assert_eq!(len_260.encode_utf16().count(), 260);
        let err_260 = format_shell_item_error(&len_260, "E_INVALIDARG");
        assert!(err_260.contains("MAX_PATH"));
        assert!(err_260.contains("259"));
        assert!(err_260.contains("Permanent Delete"));
    }

    #[cfg(windows)]
    #[test]
    fn find_on_path_returns_none_for_missing_binary() {
        assert!(win::find_on_path("__cuadisk_no_such_exe_12345__.exe").is_none());
    }

    #[test]
    fn bulk_move_preserves_structure_and_zip_archives_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let src_root = tmp.path().join("src_root");
        let sub_a = src_root.join("sub").join("a.txt");
        let other_a = src_root.join("other").join("a.txt");
        std::fs::create_dir_all(sub_a.parent().unwrap()).unwrap();
        std::fs::create_dir_all(other_a.parent().unwrap()).unwrap();
        std::fs::write(&sub_a, b"from sub").unwrap();
        std::fs::write(&other_a, b"from other").unwrap();

        let dest_dir = tmp.path().join("dest_dir");
        std::fs::create_dir_all(&dest_dir).unwrap();

        let src_paths = vec![
            sub_a.to_string_lossy().into_owned(),
            other_a.to_string_lossy().into_owned(),
        ];
        let move_report = bulk_transfer(
            &src_paths,
            &dest_dir.to_string_lossy(),
            true,
            &StructureMode::PreserveRelative(src_root.to_string_lossy().into_owned()),
            ConflictPolicy::AutoRename,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(move_report.errors.is_empty(), "{:?}", move_report.errors);
        assert_eq!(move_report.succeeded, 2);
        assert!(!sub_a.exists());
        assert!(!other_a.exists());
        assert_eq!(
            std::fs::read(dest_dir.join("sub").join("a.txt")).unwrap(),
            b"from sub"
        );
        assert_eq!(
            std::fs::read(dest_dir.join("other").join("a.txt")).unwrap(),
            b"from other"
        );

        let moved_paths = vec![
            dest_dir.join("sub").join("a.txt").to_string_lossy().into_owned(),
            dest_dir.join("other").join("a.txt").to_string_lossy().into_owned(),
        ];
        let zip_path = tmp.path().join("bundle.zip");
        let zip_report = bulk_zip(
            &moved_paths,
            &zip_path.to_string_lossy(),
            &StructureMode::PreserveRelative(dest_dir.to_string_lossy().into_owned()),
            false,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(zip_report.errors.is_empty(), "{:?}", zip_report.errors);
        assert_eq!(zip_report.succeeded, 2);
        assert!(zip_path.exists());

        let file = std::fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert_eq!(archive.len(), 2);

        let mut names = Vec::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            let entry_name = entry.name().unwrap().into_owned();
            let mut content = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut content).unwrap();
            names.push((entry_name, content));
        }
        names.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(names[0].0, "other/a.txt");
        assert_eq!(names[0].1, b"from other");
        assert_eq!(names[1].0, "sub/a.txt");
        assert_eq!(names[1].1, b"from sub");
    }

    #[test]
    fn bulk_transfer_auto_rename_handles_file_and_dir_collisions() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();

        let file1 = src.join("report.txt");
        std::fs::write(&file1, b"new report").unwrap();
        std::fs::write(dest.join("report.txt"), b"existing 0").unwrap();
        std::fs::write(dest.join("report (1).txt"), b"existing 1").unwrap();

        let dir1 = src.join("v1.0");
        std::fs::create_dir_all(&dir1).unwrap();
        std::fs::write(dir1.join("inside.txt"), b"dir payload").unwrap();
        std::fs::create_dir_all(dest.join("v1.0")).unwrap();

        let report = bulk_transfer(
            &[
                file1.to_string_lossy().into_owned(),
                dir1.to_string_lossy().into_owned(),
            ],
            &dest.to_string_lossy(),
            false,
            &StructureMode::Flatten,
            ConflictPolicy::AutoRename,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.succeeded, 2);
        assert_eq!(std::fs::read(dest.join("report.txt")).unwrap(), b"existing 0");
        assert_eq!(std::fs::read(dest.join("report (1).txt")).unwrap(), b"existing 1");
        assert_eq!(std::fs::read(dest.join("report (2).txt")).unwrap(), b"new report");
        assert_eq!(
            std::fs::read(dest.join("v1.0 (1)").join("inside.txt")).unwrap(),
            b"dir payload"
        );
    }

    #[test]
    fn bulk_transfer_rejects_drive_root_move_into_self_and_same_path_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("parent");
        let child_dir = src_dir.join("child");
        std::fs::create_dir_all(&child_dir).unwrap();
        let f = src_dir.join("keep.txt");
        std::fs::write(&f, b"intact").unwrap();

        // Reject move/copy into self or descendant and bare drive root.
        let report_into_child = bulk_transfer(
            &[r"C:\".into(), src_dir.to_string_lossy().into_owned()],
            &child_dir.to_string_lossy(),
            true,
            &StructureMode::Flatten,
            ConflictPolicy::Overwrite,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report_into_child.succeeded, 0);
        assert_eq!(report_into_child.errors.len(), 2);
        assert!(f.exists());

        // Reject overwriting when source and destination resolve to the exact same path.
        let same_report = bulk_transfer(
            &[f.to_string_lossy().into_owned()],
            &src_dir.to_string_lossy(),
            false,
            &StructureMode::Flatten,
            ConflictPolicy::Overwrite,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(same_report.succeeded, 0);
        assert_eq!(same_report.errors.len(), 1);
        assert_eq!(std::fs::read(&f).unwrap(), b"intact");
    }

    #[test]
    fn bulk_zip_vietnamese_unicode_round_trip_and_verified_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("Tài liệu Tiếng Việt");
        let sub_a = src_dir.join("nhánh một");
        let sub_b = src_dir.join("nhánh hai");
        std::fs::create_dir_all(&sub_a).unwrap();
        std::fs::create_dir_all(&sub_b).unwrap();

        let file_a = sub_a.join("báo cáo.txt");
        let file_b = sub_b.join("báo cáo.txt");
        std::fs::write(&file_a, "Nội dung 1 — Việt Nam".as_bytes()).unwrap();
        std::fs::write(&file_b, "Nội dung 2 — Hồ Chí Minh".as_bytes()).unwrap();

        // Flatten deduplicates colliding Vietnamese filenames and deletes originals ONLY after verify.
        let zip_path = tmp.path().join("lưu trữ.zip");
        let report = bulk_zip(
            &[
                file_a.to_string_lossy().into_owned(),
                file_b.to_string_lossy().into_owned(),
            ],
            &zip_path.to_string_lossy(),
            &StructureMode::Flatten,
            true,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.succeeded, 2);
        assert!(!file_a.exists());
        assert!(!file_b.exists());
        assert!(report.freed_bytes > 0);

        let file = std::fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert_eq!(archive.len(), 2);
        let entry0 = archive.by_index(0).unwrap().name().unwrap().into_owned();
        let entry1 = archive.by_index(1).unwrap().name().unwrap().into_owned();
        assert_eq!(entry0, "báo cáo.txt");
        assert_eq!(entry1, "báo cáo (1).txt");
    }

    #[cfg(windows)]
    #[test]
    fn bulk_transfer_and_zip_do_not_follow_junction_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let secret_dir = tmp.path().join("secret_target");
        std::fs::create_dir_all(&secret_dir).unwrap();
        let secret_file = secret_dir.join("keep.txt");
        std::fs::write(&secret_file, b"do not copy or delete").unwrap();

        let src_wrapper = tmp.path().join("src_wrapper");
        std::fs::create_dir_all(&src_wrapper).unwrap();
        std::fs::write(src_wrapper.join("normal.txt"), b"normal").unwrap();
        create_test_junction(&src_wrapper.join("junc"), &secret_dir);

        let copy_dest = tmp.path().join("copy_dest");
        let copy_report = bulk_transfer(
            &[src_wrapper.to_string_lossy().into_owned()],
            &copy_dest.to_string_lossy(),
            false,
            &StructureMode::Flatten,
            ConflictPolicy::AutoRename,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(copy_report.errors.is_empty(), "{:?}", copy_report.errors);
        assert_eq!(
            std::fs::read(copy_dest.join("src_wrapper").join("normal.txt")).unwrap(),
            b"normal"
        );
        assert!(!copy_dest.join("src_wrapper").join("junc").exists());
        assert_eq!(std::fs::read(&secret_file).unwrap(), b"do not copy or delete");

        let zip_path = tmp.path().join("safe.zip");
        let zip_report = bulk_zip(
            &[src_wrapper.to_string_lossy().into_owned()],
            &zip_path.to_string_lossy(),
            &StructureMode::PreserveRelative(tmp.path().to_string_lossy().into_owned()),
            true,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(zip_report.errors.is_empty(), "{:?}", zip_report.errors);
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(
            archive.by_index(0).unwrap().name().unwrap().as_ref(),
            "src_wrapper/normal.txt"
        );
        // Junction target remains completely untouched!
        assert_eq!(std::fs::read(&secret_file).unwrap(), b"do not copy or delete");
    }

    #[cfg(unix)]
    #[test]
    fn bulk_transfer_and_zip_do_not_follow_symlink_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let secret_dir = tmp.path().join("secret_target");
        std::fs::create_dir_all(&secret_dir).unwrap();
        let secret_file = secret_dir.join("keep.txt");
        std::fs::write(&secret_file, b"do not copy or delete").unwrap();

        let src_wrapper = tmp.path().join("src_wrapper");
        std::fs::create_dir_all(&src_wrapper).unwrap();
        std::fs::write(src_wrapper.join("normal.txt"), b"normal").unwrap();
        std::os::unix::fs::symlink(&secret_dir, src_wrapper.join("dir_link")).unwrap();

        let copy_dest = tmp.path().join("copy_dest");
        let copy_report = bulk_transfer(
            &[src_wrapper.to_string_lossy().into_owned()],
            &copy_dest.to_string_lossy(),
            false,
            &StructureMode::Flatten,
            ConflictPolicy::AutoRename,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(copy_report.errors.is_empty(), "{:?}", copy_report.errors);
        assert_eq!(
            std::fs::read(copy_dest.join("src_wrapper").join("normal.txt")).unwrap(),
            b"normal"
        );
        assert!(!copy_dest.join("src_wrapper").join("dir_link").exists());
        assert_eq!(std::fs::read(&secret_file).unwrap(), b"do not copy or delete");

        let zip_path = tmp.path().join("safe.zip");
        let zip_report = bulk_zip(
            &[src_wrapper.to_string_lossy().into_owned()],
            &zip_path.to_string_lossy(),
            &StructureMode::PreserveRelative(tmp.path().to_string_lossy().into_owned()),
            true,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(zip_report.errors.is_empty(), "{:?}", zip_report.errors);
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(
            archive.by_index(0).unwrap().name().unwrap().as_ref(),
            "src_wrapper/normal.txt"
        );
        // Symlink target remains completely untouched!
        assert_eq!(std::fs::read(&secret_file).unwrap(), b"do not copy or delete");
    }

    #[test]
    fn bulk_dtos_serialize_with_camel_case_keys() {
        assert_eq!(
            serde_json::to_string(&ConflictPolicy::AutoRename).unwrap(),
            "\"autoRename\""
        );
        assert_eq!(
            serde_json::to_string(&StructureMode::Flatten).unwrap(),
            "\"flatten\""
        );
        assert_eq!(
            serde_json::to_string(&StructureMode::PreserveRelative("D:\\Root".into())).unwrap(),
            "{\"preserveRelative\":\"D:\\\\Root\"}"
        );
    }

    #[test]
    fn bulk_transfer_skip_and_overwrite_policies_handle_readonly_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();

        let src_file = src.join("item.txt");
        let dest_file = dest.join("item.txt");
        std::fs::write(&src_file, b"new content").unwrap();
        std::fs::write(&dest_file, b"old content").unwrap();

        let mut perms = std::fs::metadata(&dest_file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&dest_file, perms).unwrap();

        // Skip leaves both destination and source untouched.
        let skip_report = bulk_transfer(
            &[src_file.to_string_lossy().into_owned()],
            &dest.to_string_lossy(),
            true,
            &StructureMode::Flatten,
            ConflictPolicy::Skip,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(skip_report.errors.is_empty(), "{:?}", skip_report.errors);
        assert_eq!(skip_report.succeeded, 0);
        assert_eq!(std::fs::read(&dest_file).unwrap(), b"old content");
        assert!(src_file.exists());

        // Overwrite replaces even a readonly destination file and removes moved source.
        let overwrite_report = bulk_transfer(
            &[src_file.to_string_lossy().into_owned()],
            &dest.to_string_lossy(),
            true,
            &StructureMode::Flatten,
            ConflictPolicy::Overwrite,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(overwrite_report.errors.is_empty(), "{:?}", overwrite_report.errors);
        assert_eq!(overwrite_report.succeeded, 1);
        assert_eq!(std::fs::read(&dest_file).unwrap(), b"new content");
        assert!(!src_file.exists());

        // Clear readonly if needed before tempdir cleanup.
        let mut clean_perms = std::fs::metadata(&dest_file).unwrap().permissions();
        clean_perms.set_readonly(false);
        let _ = std::fs::set_permissions(&dest_file, clean_perms);
    }

    #[test]
    fn bulk_zip_cancel_cleans_up_temp_file_and_keeps_originals() {
        let tmp = tempfile::tempdir().unwrap();
        let src_file = tmp.path().join("keep.bin");
        std::fs::write(&src_file, vec![9u8; 1024]).unwrap();

        let zip_path = tmp.path().join("aborted.zip");
        let cancel = ScanCancelToken::new();
        cancel.cancel();

        let report = bulk_zip(
            &[src_file.to_string_lossy().into_owned()],
            &zip_path.to_string_lossy(),
            &StructureMode::Flatten,
            true,
            &cancel,
            |_, _, _| {},
        );
        assert_eq!(report.succeeded, 0);
        assert!(!zip_path.exists());
        assert!(src_file.exists());
        let left_tmp = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!left_tmp, "partial .tmp zip file should be cleaned up on cancel");
    }

    #[test]
    fn bulk_zip_rejects_dest_matching_source_or_inside_source_dir_without_touching_files() {
        let tmp = tempfile::tempdir().unwrap();
        let src_file = tmp.path().join("existing.zip");
        std::fs::write(&src_file, b"original-archive-bytes").unwrap();

        let same_report = bulk_zip(
            &[src_file.to_string_lossy().into_owned()],
            &src_file.to_string_lossy(),
            &StructureMode::Flatten,
            false,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(same_report.succeeded, 0);
        assert_eq!(same_report.errors.len(), 1);
        assert_eq!(std::fs::read(&src_file).unwrap(), b"original-archive-bytes");

        let src_dir = tmp.path().join("work");
        std::fs::create_dir_all(&src_dir).unwrap();
        let payload = src_dir.join("data.txt");
        std::fs::write(&payload, b"important").unwrap();
        let nested_zip = src_dir.join("nested").join("out.zip");

        let inside_report = bulk_zip(
            &[src_dir.to_string_lossy().into_owned()],
            &nested_zip.to_string_lossy(),
            &StructureMode::Flatten,
            true,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(inside_report.succeeded, 0);
        assert_eq!(inside_report.errors.len(), 1);
        assert!(!nested_zip.exists());
        assert!(!src_dir.join("nested").exists());
        assert_eq!(std::fs::read(&payload).unwrap(), b"important");
    }

    #[cfg(windows)]
    #[test]
    fn bulk_transfer_overwrite_never_writes_through_symlink_or_junction_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target_dir = tmp.path().join("target_dir");
        std::fs::create_dir_all(&target_dir).unwrap();
        let secret = target_dir.join("secret.txt");
        std::fs::write(&secret, b"untouched-secret").unwrap();

        let src_dir = tmp.path().join("src");
        let dest_dir = tmp.path().join("dest");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dest_dir).unwrap();
        let replacement = src_dir.join("entry.txt");
        std::fs::write(&replacement, b"overwritten-entry").unwrap();

        // Case A: destination entry is a directory junction; overwriting with a file
        // removes the junction link itself without touching target_dir/secret.txt.
        let dest_entry = dest_dir.join("entry.txt");
        create_test_junction(&dest_entry, &target_dir);
        let report_junc = bulk_transfer(
            &[replacement.to_string_lossy().into_owned()],
            &dest_dir.to_string_lossy(),
            false,
            &StructureMode::Flatten,
            ConflictPolicy::Overwrite,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert!(report_junc.errors.is_empty(), "{:?}", report_junc.errors);
        assert_eq!(std::fs::read(&dest_entry).unwrap(), b"overwritten-entry");
        assert_eq!(std::fs::read(&secret).unwrap(), b"untouched-secret");

        // Case B: if file symlinks are permitted on this host, verify Overwrite removes
        // the symlink entry instead of truncating/writing through to secret.txt.
        let sym_dest_dir = tmp.path().join("sym_dest");
        std::fs::create_dir_all(&sym_dest_dir).unwrap();
        let sym_entry = sym_dest_dir.join("entry.txt");
        if std::os::windows::fs::symlink_file(&secret, &sym_entry).is_ok() {
            let report_sym = bulk_transfer(
                &[replacement.to_string_lossy().into_owned()],
                &sym_dest_dir.to_string_lossy(),
                false,
                &StructureMode::Flatten,
                ConflictPolicy::Overwrite,
                &ScanCancelToken::new(),
                |_, _, _| {},
            );
            assert!(report_sym.errors.is_empty(), "{:?}", report_sym.errors);
            let meta = std::fs::symlink_metadata(&sym_entry).unwrap();
            assert!(!meta.file_type().is_symlink());
            assert_eq!(std::fs::read(&sym_entry).unwrap(), b"overwritten-entry");
            assert_eq!(std::fs::read(&secret).unwrap(), b"untouched-secret");
        }
    }

    #[test]
    fn bulk_transfer_directory_move_skip_preserves_conflicting_source_file() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src").join("project");
        let dest_root = tmp.path().join("dest");
        let existing_target = dest_root.join("project");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&existing_target).unwrap();

        std::fs::write(src_dir.join("conflict.txt"), b"source-version").unwrap();
        std::fs::write(src_dir.join("unique.txt"), b"unique-version").unwrap();
        std::fs::write(existing_target.join("conflict.txt"), b"dest-version").unwrap();

        // Case 1: bulk_transfer skips the existing target directory and leaves source intact.
        let report = bulk_transfer(
            &[src_dir.to_string_lossy().into_owned()],
            &dest_root.to_string_lossy(),
            true,
            &StructureMode::Flatten,
            ConflictPolicy::Skip,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.succeeded, 0);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(
            std::fs::read(src_dir.join("conflict.txt")).unwrap(),
            b"source-version"
        );
        assert_eq!(
            std::fs::read(src_dir.join("unique.txt")).unwrap(),
            b"unique-version"
        );
        assert_eq!(
            std::fs::read(existing_target.join("conflict.txt")).unwrap(),
            b"dest-version"
        );
        assert!(!existing_target.join("unique.txt").exists());

        // Case 2: if a conflicting target file exists during directory merge (e.g., TOCTOU race),
        // had_skipped must prevent permanent deletion of src_dir.
        let mut merge_report = BatchOpReport::default();
        let mut last_progress = Instant::now();
        let (ok, cancelled) = transfer_directory_into_target(
            &src_dir,
            existing_target.clone(),
            true,
            ConflictPolicy::Skip,
            &ScanCancelToken::new(),
            &mut merge_report,
            &|_, _, _| {},
            &mut last_progress,
        );
        assert!(!ok);
        assert!(!cancelled);
        assert_eq!(merge_report.errors.len(), 1);
        assert!(
            merge_report.errors[0].1.contains("skipped"),
            "unexpected error message: {:?}",
            merge_report.errors
        );
        assert_eq!(
            std::fs::read(src_dir.join("conflict.txt")).unwrap(),
            b"source-version"
        );
        assert_eq!(
            std::fs::read(existing_target.join("conflict.txt")).unwrap(),
            b"dest-version"
        );
        assert_eq!(
            std::fs::read(existing_target.join("unique.txt")).unwrap(),
            b"unique-version"
        );
    }

    #[test]
    fn bulk_transfer_rejects_descendant_dest_without_creating_dest_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("work");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("a.txt"), b"hello").unwrap();
        let dest_dir = src_dir.join("nested").join("out");

        let report = bulk_transfer(
            &[src_dir.to_string_lossy().into_owned()],
            &dest_dir.to_string_lossy(),
            true,
            &StructureMode::Flatten,
            ConflictPolicy::AutoRename,
            &ScanCancelToken::new(),
            |_, _, _| {},
        );
        assert_eq!(report.succeeded, 0);
        assert_eq!(report.errors.len(), 1);
        assert!(!dest_dir.exists());
        assert!(!src_dir.join("nested").exists());
        assert!(src_dir.join("a.txt").exists());
    }

    #[test]
    fn is_root_shape_handles_lowercase_unc_and_volume_guid_roots() {
        assert!(is_root_shape(r"\\?\unc\server\share"));
        assert!(is_root_shape(r"\\?\unc\server\share\"));
        assert!(!is_root_shape(r"\\?\unc\server\share\sub"));
        assert!(is_root_shape(
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\"
        ));
        assert!(is_root_shape(
            r"\\?\volume{12345678-1234-1234-1234-123456789abc}\"
        ));
        assert!(!is_root_shape(
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\Users"
        ));
        assert!(!is_root_shape(
            r"Volume{12345678-1234-1234-1234-123456789abc}"
        ));
    }
}
