use std::ffi::OsStr;
use std::path::PathBuf;

use crate::settings::SETTINGS_FILE_NAME;

/// Resolve the macOS settings file path under `~/Library/Application Support/cuadisk/settings.json`.
///
/// Never stores settings inside the `.app` bundle (which would break code signing and fail
/// on read-only mounts). Falls back to the system temp directory if `HOME` is unset.
pub fn resolve_macos_settings_path(home: Option<&OsStr>) -> PathBuf {
    if let Some(home_dir) = home.filter(|h| !h.is_empty()) {
        return PathBuf::from(home_dir)
            .join("Library")
            .join("Application Support")
            .join(crate::APP_NAME)
            .join(SETTINGS_FILE_NAME);
    }
    std::env::temp_dir()
        .join(crate::APP_NAME)
        .join(SETTINGS_FILE_NAME)
}

#[cfg(target_os = "macos")]
pub fn resolve_settings_path() -> PathBuf {
    resolve_macos_settings_path(std::env::var_os("HOME").as_deref())
}

#[cfg(target_os = "macos")]
pub const fn is_portable_mode() -> bool {
    false
}
