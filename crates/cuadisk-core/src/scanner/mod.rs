use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use crate::store::ScanMode;
use crate::{CoreResult, ScanStore};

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

pub(crate) fn strip_extended_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

pub(crate) fn normalize_display_target(raw: &str) -> String {
    let stripped = strip_extended_prefix(raw.trim()).replace('/', "\\");
    if stripped.len() == 2 && stripped.as_bytes()[0].is_ascii_alphabetic() && stripped.as_bytes()[1] == b':' {
        return format!("{stripped}\\");
    }
    let is_drive_root = stripped.len() == 3
        && stripped.as_bytes()[0].is_ascii_alphabetic()
        && stripped.as_bytes()[1] == b':'
        && stripped.as_bytes()[2] == b'\\';
    if is_drive_root {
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
    win32_walker::walk_targets(opts, cancel, on_progress)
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
}
