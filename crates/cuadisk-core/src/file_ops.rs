use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::scanner::{normalize_display_target, strip_extended_prefix, ScanCancelToken};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteMode {
    RecycleBin,
    Permanent,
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
    #[cfg(not(windows))]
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
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(CoreError::Other(
            "open_in_explorer is only supported on Windows".into(),
        ))
    }
}

pub fn open_terminal_at(path: &str) -> CoreResult<()> {
    #[cfg(windows)]
    {
        win::open_terminal_at(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(CoreError::Other(
            "open_terminal_at is only supported on Windows".into(),
        ))
    }
}

pub fn show_properties_dialog(path: &str) -> CoreResult<()> {
    #[cfg(windows)]
    {
        win::show_properties_dialog(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(CoreError::Other(
            "show_properties_dialog is only supported on Windows".into(),
        ))
    }
}

fn is_root_shape(path_str: &str) -> bool {
    let stripped = strip_extended_prefix(path_str).replace('/', "\\");
    let no_trail = stripped.trim_end_matches('\\');
    if no_trail.is_empty() {
        return true;
    }
    let bytes = no_trail.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    if let Some(unc) = no_trail.strip_prefix("\\\\") {
        let parts: Vec<&str> = unc.split('\\').filter(|s| !s.is_empty()).collect();
        if parts.len() <= 2 {
            return true;
        }
    }
    false
}

fn is_drive_or_unc_root(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_root_shape(trimmed) {
        return true;
    }
    let stripped = strip_extended_prefix(trimmed).replace('/', "\\");
    if let Ok(abs) = std::path::absolute(Path::new(&stripped)) {
        if is_root_shape(&abs.to_string_lossy()) {
            return true;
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
}
