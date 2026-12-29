#[cfg(target_os = "macos")]
use std::fs::File;
#[cfg(target_os = "macos")]
use std::process::Command;

use crate::platform::{DiskAccessStatus, ElevationModel};
#[cfg(target_os = "macos")]
use crate::{CoreError, CoreResult};

pub const TCC_PROBE_DIR: &str = "/Library/Application Support/com.apple.TCC";
pub const TCC_PROBE_DB: &str = "/Library/Application Support/com.apple.TCC/TCC.db";
pub const FDA_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";

pub fn disk_access_status_from_probe(granted: bool) -> DiskAccessStatus {
    DiskAccessStatus {
        granted,
        model: ElevationModel::FullDiskAccess,
        can_open_settings: true,
        detail: if granted {
            None
        } else {
            Some(
                "Full Disk Access is not granted. Enable cuadisk in System Settings > Privacy & Security > Full Disk Access to scan protected folders."
                    .into(),
            )
        },
    }
}

/// Probe macOS Full Disk Access without triggering any intrusive TCC prompt.
///
/// Reading `/Library/Application Support/com.apple.TCC` (and `TCC.db` if present)
/// fails silently with `EPERM` when FDA is not granted and succeeds when FDA is granted.
#[cfg(target_os = "macos")]
pub fn check_disk_access() -> DiskAccessStatus {
    let granted = match std::fs::read_dir(TCC_PROBE_DIR) {
        Ok(_) => match File::open(TCC_PROBE_DB) {
            Ok(_) => true,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
            Err(_) => false,
        },
        Err(_) => false,
    };
    disk_access_status_from_probe(granted)
}

/// Open macOS System Settings directly to Privacy & Security -> Full Disk Access.
#[cfg(target_os = "macos")]
pub fn open_disk_access_settings() -> CoreResult<()> {
    Command::new("open")
        .arg(FDA_SETTINGS_URL)
        .spawn()
        .map_err(|err| CoreError::Other(format!("failed to open System Settings: {err}")))?;
    Ok(())
}
