use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use crate::store::ScanMode;
use crate::{CoreResult, ScanStore};

pub mod mft_parser;
pub mod mft_reader;
pub mod ssh;
pub mod win32_walker;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanOptions {
    pub targets: Vec<String>,
    pub prefer_mft: bool,
    pub exclude_patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopChildPreview {
    pub name: String,
    pub bytes: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub mode: ScanMode,
    pub files_scanned: u64,
    pub folders_scanned: u64,
    pub bytes_scanned: u64,
    pub elapsed_ms: u64,
    #[serde(default)]
    pub access_denied_count: u64,
    pub top_children: Vec<TopChildPreview>,
}

#[derive(Debug, Clone, Default)]
pub struct ScanCancelToken(Arc<AtomicBool>);

impl ScanCancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[cfg(windows)]
pub fn to_extended_path(path: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    const BACKSLASH: u16 = b'\\' as u16;
    const SLASH: u16 = b'/' as u16;
    const QUESTION: u16 = b'?' as u16;
    const DOT: u16 = b'.' as u16;
    const COLON: u16 = b':' as u16;

    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    if raw.starts_with(&[BACKSLASH, BACKSLASH, QUESTION, BACKSLASH])
        || raw.starts_with(&[BACKSLASH, BACKSLASH, DOT, BACKSLASH])
    {
        return path.to_path_buf();
    }

    let mut normalized: Vec<u16> = raw
        .iter()
        .map(|&c| if c == SLASH { BACKSLASH } else { c })
        .collect();

    if normalized.starts_with(&[BACKSLASH, BACKSLASH, QUESTION, BACKSLASH])
        || normalized.starts_with(&[BACKSLASH, BACKSLASH, DOT, BACKSLASH])
    {
        return PathBuf::from(OsString::from_wide(&normalized));
    }

    let is_unc = normalized.starts_with(&[BACKSLASH, BACKSLASH]);
    let has_drive_root = normalized.len() >= 3
        && normalized[0] < 128
        && (normalized[0] as u8).is_ascii_alphabetic()
        && normalized[1] == COLON
        && normalized[2] == BACKSLASH;
    let has_dot_segment = normalized
        .split(|&c| c == BACKSLASH)
        .any(|seg| seg == [DOT] || seg == [DOT, DOT]);

    if (!has_drive_root && !is_unc) || has_dot_segment {
        if let Ok(abs) = std::path::absolute(path) {
            normalized = abs
                .as_os_str()
                .encode_wide()
                .map(|c| if c == SLASH { BACKSLASH } else { c })
                .collect();
            if normalized.starts_with(&[BACKSLASH, BACKSLASH, QUESTION, BACKSLASH])
                || normalized.starts_with(&[BACKSLASH, BACKSLASH, DOT, BACKSLASH])
            {
                return PathBuf::from(OsString::from_wide(&normalized));
            }
        }
    }

    let (prefix, rest) = if normalized.starts_with(&[BACKSLASH, BACKSLASH]) {
        (r"\\?\UNC\", &normalized[2..])
    } else {
        (r"\\?\", &normalized[..])
    };
    let mut out: Vec<u16> = prefix.encode_utf16().collect();
    out.extend_from_slice(rest);
    PathBuf::from(OsString::from_wide(&out))
}

#[cfg(not(windows))]
pub fn to_extended_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

pub fn strip_extended_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest.as_bytes()[..4].eq_ignore_ascii_case(b"UNC\\") {
            return format!(r"\\{}", &rest[4..]);
        }
        rest.to_string()
    } else {
        path.to_string()
    }
}

fn is_drive_root_str(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

pub fn normalize_display_target(raw: &str) -> String {
    let mut stripped = strip_extended_prefix(raw.trim()).replace('/', "\\");
    while stripped.ends_with(r"\.") {
        let new_len = stripped.len() - 2;
        stripped.truncate(new_len);
        while stripped.ends_with('\\') && !is_drive_root_str(&stripped) && stripped != r"\\" {
            stripped.pop();
        }
        if stripped.len() == 2
            && stripped.as_bytes()[0].is_ascii_alphabetic()
            && stripped.as_bytes()[1] == b':'
        {
            break;
        }
    }
    if stripped.len() == 2
        && stripped.as_bytes()[0].is_ascii_alphabetic()
        && stripped.as_bytes()[1] == b':'
    {
        return format!("{stripped}\\");
    }
    if is_drive_root_str(&stripped) {
        stripped
    } else {
        stripped.trim_end_matches('\\').to_string()
    }
}

pub fn scan_targets(
    opts: &ScanOptions,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(ScanProgress) + Send + Sync,
) -> CoreResult<ScanStore> {
    scan_targets_with(
        opts,
        is_drive_mft_eligible,
        |letter| mft_reader::scan_ntfs_mft(letter, &opts.exclude_patterns, cancel, &on_progress),
        || win32_walker::walk_targets(opts, cancel, &on_progress),
    )
}

fn single_local_drive_root(targets: &[String]) -> Option<char> {
    if targets.len() != 1 {
        return None;
    }
    let normalized = normalize_display_target(&targets[0]);
    let bytes = normalized.as_bytes();
    if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        Some(bytes[0].to_ascii_uppercase() as char)
    } else {
        None
    }
}

fn is_drive_mft_eligible(letter: char) -> bool {
    let target = format!("{letter}:\\");
    crate::drives::list_drives()
        .map(|drives| {
            drives
                .iter()
                .any(|d| d.root.eq_ignore_ascii_case(&target) && d.mft_eligible)
        })
        .unwrap_or(false)
}

fn scan_targets_with<FMft, FWin32>(
    opts: &ScanOptions,
    is_mft_eligible: impl Fn(char) -> bool,
    try_mft: FMft,
    fallback_win32: FWin32,
) -> CoreResult<ScanStore>
where
    FMft: FnOnce(char) -> CoreResult<ScanStore>,
    FWin32: FnOnce() -> CoreResult<ScanStore>,
{
    if opts.prefer_mft {
        if let Some(letter) = single_local_drive_root(&opts.targets) {
            if is_mft_eligible(letter) {
                match try_mft(letter) {
                    Ok(store) => return Ok(store),
                    Err(crate::CoreError::AccessDenied(_)) => {}
                    Err(err) => return Err(err),
                }
            }
        }
    }
    fallback_win32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_extended_path_handles_local_unc_and_already_extended_paths() {
        assert_eq!(
            to_extended_path(Path::new(r"C:\foo\bar")),
            PathBuf::from(r"\\?\C:\foo\bar")
        );
        assert_eq!(
            to_extended_path(Path::new(r"C:/foo/bar")),
            PathBuf::from(r"\\?\C:\foo\bar")
        );
        assert_eq!(
            to_extended_path(Path::new(r"C:\")),
            PathBuf::from(r"\\?\C:\")
        );
        assert_eq!(
            to_extended_path(Path::new(r"\\server\share\dir")),
            PathBuf::from(r"\\?\UNC\server\share\dir")
        );
        assert_eq!(
            to_extended_path(Path::new(r"\\?\C:\already\extended")),
            PathBuf::from(r"\\?\C:\already\extended")
        );
        assert_eq!(
            to_extended_path(Path::new(r"\\?\UNC\server\share\dir")),
            PathBuf::from(r"\\?\UNC\server\share\dir")
        );
        assert_eq!(
            to_extended_path(Path::new(r"\\server\share\a\..\b")),
            PathBuf::from(r"\\?\UNC\server\share\b")
        );
        let expected_c_drive = std::path::absolute(Path::new("C:")).unwrap();
        let actual_c_drive = to_extended_path(Path::new("C:"));
        assert_eq!(
            actual_c_drive,
            PathBuf::from(format!(r"\\?\{}", expected_c_drive.to_string_lossy()))
        );
        assert!(actual_c_drive.to_string_lossy().starts_with(r"\\?\C:\"));

        let expected_c_rel = std::path::absolute(Path::new(r"C:foo\bar")).unwrap();
        let actual_c_rel = to_extended_path(Path::new(r"C:foo\bar"));
        assert_eq!(
            actual_c_rel,
            PathBuf::from(format!(r"\\?\{}", expected_c_rel.to_string_lossy()))
        );
        assert!(actual_c_rel.to_string_lossy().starts_with(r"\\?\C:\"));
        assert!(actual_c_rel.to_string_lossy().ends_with(r"\foo\bar"));
    }

    #[test]
    fn scan_dtos_serialize_with_camel_case_keys() {
        let opts = ScanOptions {
            targets: vec![r"C:\".into()],
            prefer_mft: true,
            exclude_patterns: vec!["*.tmp".into()],
        };
        let opts_json = serde_json::to_string(&opts).unwrap();
        assert!(opts_json.contains("\"preferMft\""));
        assert!(opts_json.contains("\"excludePatterns\""));

        let prog = ScanProgress {
            mode: ScanMode::Win32,
            files_scanned: 10,
            folders_scanned: 2,
            bytes_scanned: 4096,
            elapsed_ms: 55,
            access_denied_count: 1,
            top_children: vec![TopChildPreview {
                name: "sub".into(),
                bytes: 4096,
                is_dir: true,
            }],
        };
        let prog_json = serde_json::to_string(&prog).unwrap();
        assert!(prog_json.contains("\"filesScanned\""));
        assert!(prog_json.contains("\"foldersScanned\""));
        assert!(prog_json.contains("\"bytesScanned\""));
        assert!(prog_json.contains("\"elapsedMs\""));
        assert!(prog_json.contains("\"topChildren\""));
        assert!(prog_json.contains("\"isDir\""));
    }

    #[test]
    fn single_local_drive_root_matches_only_drive_roots() {
        assert_eq!(single_local_drive_root(&[r"C:\".into()]), Some('C'));
        assert_eq!(single_local_drive_root(&["d:/".into()]), Some('D'));
        assert_eq!(single_local_drive_root(&[r"\\?\e:\".into()]), Some('E'));
        assert_eq!(single_local_drive_root(&[r"F:".into()]), Some('F'));
        assert_eq!(single_local_drive_root(&[r"C:\Users".into()]), None);
        assert_eq!(single_local_drive_root(&[r"\\server\share".into()]), None);
        assert_eq!(
            single_local_drive_root(&[r"C:\".into(), r"D:\".into()]),
            None
        );
        assert_eq!(single_local_drive_root(&[]), None);
    }

    #[test]
    fn scan_targets_with_falls_back_to_win32_on_access_denied() {
        use std::cell::Cell;
        let opts = ScanOptions {
            targets: vec![r"C:\".into()],
            prefer_mft: true,
            exclude_patterns: vec![],
        };
        let mft_called = Cell::new(false);
        let win32_called = Cell::new(false);

        let store = scan_targets_with(
            &opts,
            |ch| ch == 'C',
            |ch| {
                assert_eq!(ch, 'C');
                mft_called.set(true);
                Err(crate::CoreError::AccessDenied("need admin".into()))
            },
            || {
                win32_called.set(true);
                Ok(ScanStore::new(r"C:\", ScanMode::Win32))
            },
        )
        .unwrap();

        assert!(mft_called.get());
        assert!(win32_called.get());
        assert_eq!(store.scan_mode(), ScanMode::Win32);
    }

    #[test]
    fn scan_targets_with_propagates_cancel_and_skips_mft_when_ineligible_or_disabled() {
        let opts = ScanOptions {
            targets: vec![r"C:\".into()],
            prefer_mft: true,
            exclude_patterns: vec![],
        };
        let cancelled = scan_targets_with(
            &opts,
            |_| true,
            |_| Err(crate::CoreError::Cancelled),
            || panic!("must not fall back to win32 on cancellation"),
        );
        assert!(matches!(cancelled, Err(crate::CoreError::Cancelled)));

        let disabled = ScanOptions {
            targets: vec![r"C:\".into()],
            prefer_mft: false,
            exclude_patterns: vec![],
        };
        let store = scan_targets_with(
            &disabled,
            |_| true,
            |_| panic!("must not invoke mft when prefer_mft=false"),
            || Ok(ScanStore::new(r"C:\", ScanMode::Win32)),
        )
        .unwrap();
        assert_eq!(store.scan_mode(), ScanMode::Win32);

        let non_ntfs = scan_targets_with(
            &opts,
            |_| false,
            |_| panic!("must not invoke mft on non-NTFS volume"),
            || Ok(ScanStore::new(r"C:\", ScanMode::Win32)),
        )
        .unwrap();
        assert_eq!(non_ntfs.scan_mode(), ScanMode::Win32);

        let subdir = ScanOptions {
            targets: vec![r"C:\Users".into()],
            prefer_mft: true,
            exclude_patterns: vec![],
        };
        let store_sub = scan_targets_with(
            &subdir,
            |_| true,
            |_| panic!("must not invoke mft for subdirectory target"),
            || Ok(ScanStore::new(r"C:\Users", ScanMode::Win32)),
        )
        .unwrap();
        assert_eq!(store_sub.scan_mode(), ScanMode::Win32);
    }

    #[test]
    fn strip_extended_prefix_handles_lowercase_unc_and_normalize_strips_trailing_dot() {
        assert_eq!(
            strip_extended_prefix(r"\\?\UNC\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(
            strip_extended_prefix(r"\\?\unc\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(
            strip_extended_prefix(r"\\?\Unc\server\share"),
            r"\\server\share"
        );
        assert_eq!(normalize_display_target(r"C:\."), r"C:\");
        assert_eq!(normalize_display_target(r"C:\\."), r"C:\");
        assert_eq!(normalize_display_target(r"D:\My Projects\."), r"D:\My Projects");
        assert_eq!(normalize_display_target(r"D:\My Projects\\."), r"D:\My Projects");
        assert_eq!(normalize_display_target(r"\\?\unc\server\share\."), r"\\server\share");
        assert_eq!(normalize_display_target(r"C:\dir\.."), r"C:\dir\..");
    }
}
