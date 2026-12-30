use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::CoreResult;

#[cfg(not(target_os = "macos"))]
const DEFAULT_CLUSTER_SIZE: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub root: String,
    pub label: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub cluster_size: u32,
    pub mft_eligible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_pool_id: Option<String>,
}

#[cfg(windows)]
pub fn list_drives() -> CoreResult<Vec<DriveInfo>> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK, DRIVE_REMOVABLE, DRIVE_UNKNOWN,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for i in 0u8..26 {
        if mask & (1u32 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i) as char;
        let root = format!("{letter}:\\");
        let root_w = str_to_wide_null(&root);
        let root_ptr = PCWSTR(root_w.as_ptr());

        let drive_type = unsafe { GetDriveTypeW(root_ptr) };
        if drive_type == DRIVE_UNKNOWN || drive_type == DRIVE_NO_ROOT_DIR {
            continue;
        }

        let mut total_bytes = 0u64;
        let mut free_bytes = 0u64;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                root_ptr,
                None,
                Some(&mut total_bytes),
                Some(&mut free_bytes),
            )
        }
        .is_ok();

        if drive_type == DRIVE_CDROM && !space_ok {
            continue;
        }

        let mut label_buf = [0u16; 261];
        let mut fs_buf = [0u16; 64];
        let vol_ok = unsafe {
            GetVolumeInformationW(
                root_ptr,
                Some(&mut label_buf),
                None,
                None,
                None,
                Some(&mut fs_buf),
            )
        }
        .is_ok();

        let (label, fs_type) = if vol_ok {
            (wide_buf_to_string(&label_buf), wide_buf_to_string(&fs_buf))
        } else {
            (String::new(), String::new())
        };

        let cluster_size = query_cluster_size_wide(root_ptr);
        let mft_eligible = matches!(drive_type, DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_RAMDISK)
            && fs_type.eq_ignore_ascii_case("NTFS");

        drives.push(DriveInfo {
            root,
            label,
            fs_type,
            total_bytes,
            free_bytes,
            cluster_size,
            mft_eligible,
            storage_pool_id: None,
        });
    }

    Ok(drives)
}

#[cfg(target_os = "macos")]
pub fn list_drives() -> CoreResult<Vec<DriveInfo>> {
    crate::platform::macos::drives::list_macos_drives()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn list_drives() -> CoreResult<Vec<DriveInfo>> {
    Err(crate::CoreError::Other(
        "drive enumeration is only supported on Windows and macOS".into(),
    ))
}

#[cfg(windows)]
pub(crate) fn query_cluster_size(path: &Path) -> u32 {
    use windows::core::PCWSTR;

    let display = crate::scanner::strip_extended_prefix(&path.to_string_lossy());
    let Some(root) = volume_root_for_path(&display) else {
        return DEFAULT_CLUSTER_SIZE;
    };
    let root_w = str_to_wide_null(&root);
    query_cluster_size_wide(PCWSTR(root_w.as_ptr()))
}

#[cfg(target_os = "macos")]
pub(crate) fn query_cluster_size(path: &Path) -> u32 {
    crate::platform::macos::drives::query_macos_cluster_size(path)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn query_cluster_size(_path: &Path) -> u32 {
    DEFAULT_CLUSTER_SIZE
}

#[cfg(windows)]
fn query_cluster_size_wide(root_ptr: windows::core::PCWSTR) -> u32 {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceW;

    let mut sectors_per_cluster = 0u32;
    let mut bytes_per_sector = 0u32;
    let ok = unsafe {
        GetDiskFreeSpaceW(
            root_ptr,
            Some(&mut sectors_per_cluster),
            Some(&mut bytes_per_sector),
            None,
            None,
        )
    }
    .is_ok();
    if !ok {
        return DEFAULT_CLUSTER_SIZE;
    }
    let cluster = sectors_per_cluster.saturating_mul(bytes_per_sector);
    if cluster == 0 {
        DEFAULT_CLUSTER_SIZE
    } else {
        cluster
    }
}

#[cfg(windows)]
fn volume_root_for_path(path: &str) -> Option<String> {
    let normalized = path.replace('/', "\\");
    if let Some(rest) = normalized.strip_prefix(r"\\") {
        let mut parts = rest.split('\\').filter(|p| !p.is_empty());
        let server = parts.next()?;
        let share = parts.next()?;
        return Some(format!(r"\\{server}\{share}\"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Some(format!("{}:\\", bytes[0].to_ascii_uppercase() as char));
    }
    None
}

#[cfg(windows)]
fn str_to_wide_null(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn wide_buf_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn list_drives_returns_at_least_one_valid_drive() {
        let drives = list_drives().expect("list_drives should succeed on Windows");
        assert!(!drives.is_empty(), "expected at least one mounted drive");
        let fixed = drives.iter().find(|d| d.total_bytes > 0);
        assert!(
            fixed.is_some(),
            "expected at least one drive with total_bytes > 0"
        );
        for drive in &drives {
            assert!(
                drive.root.ends_with(":\\"),
                "unexpected root format: {}",
                drive.root
            );
            assert!(
                drive.cluster_size > 0,
                "cluster_size must be > 0 for {}",
                drive.root
            );
        }
    }

    #[test]
    fn drive_info_serializes_with_camel_case_keys() {
        let info = DriveInfo {
            root: "C:\\".into(),
            label: "Windows".into(),
            fs_type: "NTFS".into(),
            total_bytes: 1000,
            free_bytes: 400,
            cluster_size: 4096,
            mft_eligible: true,
            storage_pool_id: None,
        };
        let s = serde_json::to_string(&info).unwrap();
        assert!(s.contains("\"fsType\""));
        assert!(s.contains("\"totalBytes\""));
        assert!(s.contains("\"freeBytes\""));
        assert!(s.contains("\"clusterSize\""));
        assert!(s.contains("\"mftEligible\""));
        assert!(!s.contains("storagePoolId"));
        assert_eq!(serde_json::from_str::<DriveInfo>(&s).unwrap(), info);

        let apfs = DriveInfo {
            root: "/".into(),
            label: "Macintosh HD".into(),
            fs_type: "APFS".into(),
            total_bytes: 500_000,
            free_bytes: 200_000,
            cluster_size: 4096,
            mft_eligible: false,
            storage_pool_id: Some("disk3".into()),
        };
        let apfs_json = serde_json::to_string(&apfs).unwrap();
        assert!(apfs_json.contains("\"storagePoolId\":\"disk3\""));
        assert_eq!(serde_json::from_str::<DriveInfo>(&apfs_json).unwrap(), apfs);
    }

    #[cfg(windows)]
    #[test]
    fn volume_root_extracts_drive_and_unc_roots() {
        assert_eq!(
            volume_root_for_path(r"C:\Users\Travis\docs"),
            Some(r"C:\".into())
        );
        assert_eq!(volume_root_for_path("d:/games"), Some(r"D:\".into()));
        assert_eq!(
            volume_root_for_path(r"\\server\share\folder\file.txt"),
            Some(r"\\server\share\".into())
        );
    }
}
