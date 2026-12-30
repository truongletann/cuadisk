use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(target_os = "macos")]
use crate::file_ops::{BatchOpReport, DeleteMode};
#[cfg(target_os = "macos")]
use crate::platform::path::normalize_display_target;
#[cfg(target_os = "macos")]
use crate::platform::posix_common::{delete_permanent_posix, is_protected_delete_target};
#[cfg(target_os = "macos")]
use crate::scanner::ScanCancelToken;
#[cfg(target_os = "macos")]
use crate::{CoreError, CoreResult};

const GET_INFO_APPLESCRIPT: &str = "\
on run argv
    set targetFile to POSIX file (item 1 of argv) as alias
    tell application \"Finder\"
        activate
        open information window of targetFile
    end tell
end run";

const SSH_TERMINAL_APPLESCRIPT: &str = "\
on run argv
    tell application \"Terminal\"
        activate
        do script (item 1 of argv)
    end tell
end run";

/// Quote a single shell argument using POSIX single-quoting (`'` -> `'\''`).
/// Safe for `sh`, `bash`, and `zsh` regardless of spaces, quotes, backslashes,
/// parentheses, `$`, backticks, or non-ASCII Unicode characters.
pub fn posix_shell_quote(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Build arguments for `open` to reveal a file or folder in Finder (`open -R <path>`).
pub fn build_reveal_in_finder_args(path: &str) -> Vec<String> {
    vec!["-R".to_owned(), path.to_owned()]
}

/// Build arguments for `open` to open macOS Terminal at a directory (`open -a Terminal <dir>`).
pub fn build_open_terminal_args(dir: &Path) -> Vec<String> {
    vec![
        "-a".to_owned(),
        "Terminal".to_owned(),
        dir.to_string_lossy().into_owned(),
    ]
}

/// Build arguments for `osascript` to open Finder's Get Info window.
///
/// The target path is passed via `argv` (never interpolated into the AppleScript
/// source string) to eliminate AppleScript injection with quotes, backslashes, or
/// special characters.
pub fn build_get_info_osascript_args(path: &str) -> Vec<String> {
    vec![
        "-e".to_owned(),
        GET_INFO_APPLESCRIPT.to_owned(),
        "--".to_owned(),
        path.to_owned(),
    ]
}

/// Build arguments for `osascript` to run an SSH command in macOS Terminal.
///
/// Every SSH argument is POSIX single-quoted and the assembled command line is
/// passed as a separate `argv` entry to `do script (item 1 of argv)` (never
/// interpolated into AppleScript source).
pub fn build_ssh_terminal_osascript_args(ssh_args: &[String]) -> Vec<String> {
    let mut cmd = String::from("ssh");
    for arg in ssh_args {
        cmd.push(' ');
        cmd.push_str(&posix_shell_quote(arg));
    }
    vec![
        "-e".to_owned(),
        SSH_TERMINAL_APPLESCRIPT.to_owned(),
        "--".to_owned(),
        cmd,
    ]
}

#[cfg(target_os = "macos")]
fn validate_existing_macos_path(raw: &str) -> CoreResult<(String, std::fs::Metadata)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput("path must not be empty".into()));
    }
    if trimmed.contains('\0') {
        return Err(CoreError::InvalidInput(
            "path must not contain NUL bytes".into(),
        ));
    }
    let display = normalize_display_target(trimmed);
    if display.is_empty() {
        return Err(CoreError::InvalidInput("path must not be empty".into()));
    }
    match std::fs::symlink_metadata(Path::new(&display)) {
        Ok(meta) => Ok((display, meta)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(CoreError::NotFound(display)),
        Err(err) => Err(CoreError::Io(err)),
    }
}

#[cfg(target_os = "macos")]
fn delete_trash_macos(
    paths: &[String],
    cancel: &ScanCancelToken,
    on_progress: &impl Fn(usize, u64, &str),
) -> BatchOpReport {
    let mut report = BatchOpReport::default();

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
        let size = if !meta.file_type().is_symlink() && meta.is_file() {
            meta.len()
        } else {
            0
        };

        match trash::delete(path) {
            Ok(()) => {
                report.succeeded += 1;
                report.freed_bytes = report.freed_bytes.saturating_add(size);
                report.bytes_processed = report.bytes_processed.saturating_add(size);
                on_progress(report.succeeded, report.freed_bytes, raw);
            }
            Err(err) => {
                report
                    .errors
                    .push((raw.clone(), format!("move to Trash failed: {err}")));
            }
        }
    }

    report
}

#[cfg(target_os = "macos")]
pub fn delete_paths(
    paths: &[String],
    mode: DeleteMode,
    cancel: &ScanCancelToken,
    on_progress: impl Fn(usize, u64, &str),
) -> BatchOpReport {
    match mode {
        DeleteMode::RecycleBin => delete_trash_macos(paths, cancel, &on_progress),
        DeleteMode::Permanent => delete_permanent_posix(paths, cancel, &on_progress),
    }
}

#[cfg(target_os = "macos")]
pub fn open_in_explorer(path: &str) -> CoreResult<()> {
    let (display, _) = validate_existing_macos_path(path)?;
    Command::new("open")
        .args(build_reveal_in_finder_args(&display))
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn open_terminal_at(path: &str) -> CoreResult<()> {
    let (display, sym_meta) = validate_existing_macos_path(path)?;
    let is_dir = if sym_meta.file_type().is_symlink() {
        std::fs::metadata(Path::new(&display)).is_ok_and(|m| m.is_dir())
    } else {
        sym_meta.is_dir()
    };
    let dir: PathBuf = if is_dir {
        PathBuf::from(&display)
    } else {
        Path::new(&display)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| CoreError::InvalidInput("cannot resolve parent directory".into()))?
    };

    Command::new("open")
        .args(build_open_terminal_args(&dir))
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn show_properties_dialog(path: &str) -> CoreResult<()> {
    let (display, _) = validate_existing_macos_path(path)?;
    Command::new("osascript")
        .args(build_get_info_osascript_args(&display))
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn open_ssh_terminal_macos(ssh_args: &[String]) -> CoreResult<()> {
    if ssh_args.iter().any(|arg| arg.contains('\0')) {
        return Err(CoreError::InvalidInput(
            "SSH argument must not contain NUL bytes".into(),
        ));
    }
    Command::new("osascript")
        .args(build_ssh_terminal_osascript_args(ssh_args))
        .spawn()
        .map_err(|err| CoreError::Other(format!("failed to open SSH terminal: {err}")))?;
    Ok(())
}
