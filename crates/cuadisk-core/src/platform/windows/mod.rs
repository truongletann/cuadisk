use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::platform::{DiskAccessStatus, ElevationModel};
use crate::{CoreError, CoreResult};

/// Query whether the current Windows process token is elevated (Administrator).
pub fn is_process_elevated() -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let res = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    res.is_ok() && elevation.TokenIsElevated != 0
}

/// Report Windows UAC disk access elevation status using the unified `DiskAccessStatus` DTO.
pub fn check_disk_access() -> DiskAccessStatus {
    let granted = is_process_elevated();
    DiskAccessStatus {
        granted,
        model: ElevationModel::UacAdmin,
        can_open_settings: false,
        detail: if granted {
            None
        } else {
            Some("Run as Administrator to enable fast NTFS MFT scanning.".into())
        },
    }
}

pub fn open_disk_access_settings() -> CoreResult<()> {
    Err(CoreError::Other(
        "Full Disk Access settings are not applicable on Windows; use UAC elevation instead".into(),
    ))
}
