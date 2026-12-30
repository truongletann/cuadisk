#[cfg(target_os = "macos")]
use std::ffi::CString;
#[cfg(target_os = "macos")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "macos")]
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "macos")]
use crate::duplicates::{full_blake3, HardlinkBatchOutcome};
#[cfg(target_os = "macos")]
use crate::platform::macos::scanner::SF_DATALESS;
#[cfg(target_os = "macos")]
use crate::platform::path::normalize_cmp_key;
#[cfg(target_os = "macos")]
use crate::scanner::ScanCancelToken;

pub const APFS_REQUIRED_ERROR: &str = "APFS volume required for Copy-on-Write clone";

#[cfg(target_os = "macos")]
const MAX_EXTENT_STEPS: usize = 65_536;

/// Darwin `<sys/clonefile.h>` `CLONE_NOFOLLOW` flag (not exported by `libc 0.2.192`).
#[cfg(target_os = "macos")]
const CLONE_NOFOLLOW: u32 = 0x0001;

#[cfg(target_os = "macos")]
static APFS_TEMP_CLONE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Return `true` if a `statfs::f_fstypename` string identifies an APFS volume.
pub fn is_apfs_fstype(fs_type: &str) -> bool {
    fs_type.trim().eq_ignore_ascii_case("apfs")
}

#[cfg(target_os = "macos")]
pub(crate) fn is_dataless_metadata(meta: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt as MacosMetadataExt;
    (meta.st_flags() & SF_DATALESS) != 0
}

#[cfg(target_os = "macos")]
pub(crate) fn is_dataless_path(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|m| m.file_type().is_symlink() || is_dataless_metadata(&m))
}

/// Verify that `path` resides on an APFS volume via `libc::statfs`.
///
/// Non-APFS volumes (e.g. HFS+, ExFAT, SMB) are refused with `APFS_REQUIRED_ERROR`
/// rather than silently downgrading to hardlinks when Copy-on-Write semantics are promised.
#[cfg(target_os = "macos")]
pub fn check_is_apfs(path: &Path) -> Result<(), String> {
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| "path contains interior NUL byte".to_owned())?;
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        return Err(format!("statfs failed: {err}"));
    }
    let raw_bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(
            stat.f_fstypename.as_ptr().cast::<u8>(),
            stat.f_fstypename.len(),
        )
    };
    let nul_pos = raw_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(raw_bytes.len());
    let fs_type = String::from_utf8_lossy(&raw_bytes[..nul_pos]);
    if is_apfs_fstype(&fs_type) {
        Ok(())
    } else {
        Err(APFS_REQUIRED_ERROR.to_owned())
    }
}

#[cfg(target_os = "macos")]
fn query_log2phys_ext(fd: libc::c_int, logical_offset: u64, contig_request: u64) -> Option<(i64, i64)> {
    let req_off = libc::off_t::try_from(logical_offset).ok()?;
    let req_len = libc::off_t::try_from(contig_request).unwrap_or(libc::off_t::MAX);

    let mut l2p: libc::log2phys = unsafe { std::mem::zeroed() };
    l2p.l2p_flags = 0;
    l2p.l2p_contigbytes = req_len;
    l2p.l2p_devoffset = req_off;

    let rc = unsafe { libc::fcntl(fd, libc::F_LOG2PHYS_EXT, &mut l2p as *mut libc::log2phys) };
    if rc != 0 {
        return None;
    }

    // Copy fields out of packed(4) libc::log2phys by value (never take references).
    let dev_offset: i64 = l2p.l2p_devoffset;
    let contig_bytes: i64 = l2p.l2p_contigbytes;
    Some((dev_offset, contig_bytes))
}

/// Check whether two regular files on the same APFS volume already share identical
/// physical block extents using `fcntl(fd, F_LOG2PHYS_EXT)`.
///
/// Returns `false` on any error, mismatch, non-regular/symlink/dataless file,
/// zero-length file, cross-device pair, or unallocated/sparse extent.
#[cfg(target_os = "macos")]
pub fn files_share_apfs_extents(a: &Path, b: &Path) -> bool {
    let (Ok(meta_a), Ok(meta_b)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b))
    else {
        return false;
    };

    if meta_a.file_type().is_symlink()
        || meta_b.file_type().is_symlink()
        || !meta_a.is_file()
        || !meta_b.is_file()
        || is_dataless_metadata(&meta_a)
        || is_dataless_metadata(&meta_b)
    {
        return false;
    }

    if meta_a.dev() != meta_b.dev() || meta_a.len() != meta_b.len() {
        return false;
    }

    let len = meta_a.len();
    if len == 0 {
        return false;
    }

    if meta_a.ino() == meta_b.ino() {
        return true;
    }

    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    let open_nofollow = |p: &Path| {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(p)
    };
    let (Ok(file_a), Ok(file_b)) = (open_nofollow(a), open_nofollow(b)) else {
        return false;
    };
    let (Ok(fmeta_a), Ok(fmeta_b)) = (file_a.metadata(), file_b.metadata()) else {
        return false;
    };
    if !fmeta_a.is_file()
        || !fmeta_b.is_file()
        || is_dataless_metadata(&fmeta_a)
        || is_dataless_metadata(&fmeta_b)
        || fmeta_a.dev() != fmeta_b.dev()
        || fmeta_a.len() != len
        || fmeta_b.len() != len
    {
        return false;
    }

    let fd_a = file_a.as_raw_fd();
    let fd_b = file_b.as_raw_fd();

    let mut offset = 0u64;
    for _ in 0..MAX_EXTENT_STEPS {
        if offset >= len {
            return true;
        }
        let remaining = len - offset;
        let Some((dev_off_a, contig_a)) = query_log2phys_ext(fd_a, offset, remaining) else {
            return false;
        };
        let Some((dev_off_b, contig_b)) = query_log2phys_ext(fd_b, offset, remaining) else {
            return false;
        };

        if dev_off_a <= 0 || dev_off_b <= 0 || contig_a <= 0 || contig_b <= 0 {
            return false;
        }
        if dev_off_a != dev_off_b || contig_a != contig_b {
            return false;
        }

        offset = offset.saturating_add(contig_a as u64);
    }

    offset >= len
}

#[cfg(target_os = "macos")]
struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

#[cfg(target_os = "macos")]
impl TempFileGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

#[cfg(target_os = "macos")]
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(target_os = "macos")]
fn create_sibling_apfs_clone(master_path: &Path, dup_path: &Path) -> Result<PathBuf, String> {
    let parent = dup_path
        .parent()
        .ok_or_else(|| "duplicate path has no parent directory".to_owned())?;
    let master_cstr = CString::new(master_path.as_os_str().as_bytes())
        .map_err(|_| "master path contains interior NUL byte".to_owned())?;
    let pid = std::process::id();

    for _ in 0..64 {
        let seq = APFS_TEMP_CLONE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".cuadisk_clone_{pid}_{seq}.tmp"));
        let cand_cstr = CString::new(candidate.as_os_str().as_bytes())
            .map_err(|_| "temporary clone path contains interior NUL byte".to_owned())?;
        let rc = unsafe { libc::clonefile(master_cstr.as_ptr(), cand_cstr.as_ptr(), CLONE_NOFOLLOW) };
        if rc == 0 {
            return Ok(candidate);
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            continue;
        }
        if err.raw_os_error() == Some(libc::ENOTSUP) {
            return Err(APFS_REQUIRED_ERROR.to_owned());
        }
        return Err(format!("clonefile failed: {err}"));
    }

    Err("could not allocate unique temporary clone name".into())
}

/// Deduplicate `duplicate_paths` against `master_path` using atomic APFS Copy-on-Write
/// `clonefile()` + `rename()`.
///
/// Refuses non-APFS volumes, symlinks, directories, `SF_DATALESS` cloud files, cross-volume
/// targets, and content mismatches. Files that already share the same inode or identical
/// APFS physical extents are reported in `already_linked_paths` with `freed_bytes = 0`.
#[cfg(target_os = "macos")]
pub fn deduplicate_apfs_clone_detailed(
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
    if is_dataless_metadata(&master_meta) {
        for dup in duplicate_paths {
            outcome.report.errors.push((
                dup.clone(),
                "master file is cloud-only (dataless) and cannot be cloned".into(),
            ));
        }
        return outcome;
    }
    if let Err(err) = check_is_apfs(master_p) {
        for dup in duplicate_paths {
            outcome.report.errors.push((dup.clone(), err.clone()));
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
                .push((dup_path.clone(), "cannot clone a file onto itself".into()));
            continue;
        }

        let dup_p = Path::new(dup_path);
        let dup_meta = match std::fs::symlink_metadata(dup_p) {
            Ok(m) => m,
            Err(err) => {
                outcome
                    .report
                    .errors
                    .push((dup_path.clone(), err.to_string()));
                continue;
            }
        };

        if dup_meta.file_type().is_symlink() {
            outcome
                .report
                .errors
                .push((dup_path.clone(), "cannot clone over a symlink".into()));
            continue;
        }
        if dup_meta.is_dir() {
            outcome
                .report
                .errors
                .push((dup_path.clone(), "cannot clone over a directory".into()));
            continue;
        }
        if !dup_meta.is_file() {
            outcome.report.errors.push((
                dup_path.clone(),
                "cannot clone over a non-regular file".into(),
            ));
            continue;
        }
        if is_dataless_metadata(&dup_meta) {
            outcome.report.errors.push((
                dup_path.clone(),
                "duplicate file is cloud-only (dataless) and cannot be cloned".into(),
            ));
            continue;
        }
        if dup_meta.dev() != master_dev {
            outcome.report.errors.push((
                dup_path.clone(),
                format!(
                    "cross-volume APFS clone rejected (master dev {master_dev} != duplicate dev {})",
                    dup_meta.dev()
                ),
            ));
            continue;
        }
        if let Err(err) = check_is_apfs(dup_p) {
            outcome.report.errors.push((dup_path.clone(), err));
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
        if files_share_apfs_extents(master_p, dup_p) {
            outcome.already_linked_paths.push(dup_path.clone());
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

        // Re-verify master identity immediately before cloning.
        let master_recheck = std::fs::symlink_metadata(master_p);
        if !master_recheck.as_ref().is_ok_and(|m| {
            m.is_file()
                && !m.file_type().is_symlink()
                && !is_dataless_metadata(m)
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

        let tmp_path = match create_sibling_apfs_clone(master_p, dup_p) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_apfs_fstype_accepts_only_apfs() {
        assert!(is_apfs_fstype("apfs"));
        assert!(is_apfs_fstype("APFS"));
        assert!(is_apfs_fstype(" apfs "));
        assert!(!is_apfs_fstype("hfs"));
        assert!(!is_apfs_fstype("exfat"));
        assert!(!is_apfs_fstype("smbfs"));
        assert!(!is_apfs_fstype(""));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn apfs_clone_dedup_is_cow_and_detects_already_cloned() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(
            check_is_apfs(tmp.path()).is_ok(),
            "expected tempdir on APFS volume: {}",
            tmp.path().display()
        );

        let payload = vec![0x5Au8; 16 * 1024];
        let file_a = tmp.path().join("master.bin");
        let file_b = tmp.path().join("dup.bin");
        std::fs::write(&file_a, &payload).unwrap();
        std::fs::write(&file_b, &payload).unwrap();

        assert!(
            !files_share_apfs_extents(&file_a, &file_b),
            "distinct written files must not initially share physical extents"
        );

        let a_str = file_a.to_string_lossy().into_owned();
        let b_str = file_b.to_string_lossy().into_owned();

        let first = deduplicate_apfs_clone_detailed(&a_str, &[b_str.clone()]);
        assert!(first.report.errors.is_empty(), "errors: {:?}", first.report.errors);
        assert_eq!(first.report.succeeded, 1);
        assert_eq!(first.report.freed_bytes, payload.len() as u64);
        assert_eq!(first.succeeded_paths, vec![b_str.clone()]);
        assert!(first.already_linked_paths.is_empty());

        assert!(
            files_share_apfs_extents(&file_a, &file_b),
            "cloned files must share APFS physical extents"
        );

        // Repeat dedup must detect already-cloned extents and report 0 freed bytes.
        let second = deduplicate_apfs_clone_detailed(&a_str, &[b_str.clone()]);
        assert!(second.report.errors.is_empty(), "errors: {:?}", second.report.errors);
        assert_eq!(second.report.succeeded, 0);
        assert_eq!(second.report.freed_bytes, 0);
        assert_eq!(second.already_linked_paths, vec![b_str]);

        // True Copy-on-Write check: mutating file A in-place must NOT alter file B!
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().write(true).open(&file_a).unwrap();
            let mut modified_head = payload[..4096].to_vec();
            modified_head[0] ^= 0xFF;
            f.write_all(&modified_head).unwrap();
            f.sync_data().unwrap();
        }

        assert_eq!(
            std::fs::read(&file_b).unwrap(),
            payload,
            "modifying master in-place must leave APFS clone untouched"
        );
        assert!(
            !files_share_apfs_extents(&file_a, &file_b),
            "diverged files must no longer report identical shared extents"
        );
    }
}
