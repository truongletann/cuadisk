#[cfg(target_os = "macos")]
use std::ffi::CString;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "macos")]
use std::path::Path;

#[cfg(target_os = "macos")]
use crate::drives::DriveInfo;
#[cfg(target_os = "macos")]
use crate::{CoreError, CoreResult};

pub const MNT_RDONLY: u32 = 0x0000_0001;
pub const MNT_LOCAL: u32 = 0x0000_1000;

#[cfg(target_os = "macos")]
const DEFAULT_CLUSTER_SIZE: u32 = 4096;

/// Extract the shared APFS container disk identifier (e.g. `"disk3"`) from a Darwin
/// `f_mntfromname` device path such as `"/dev/disk3s5"`, `"/dev/disk3s1s1"`, or
/// `"com.apple.os.update-<hash>@/dev/disk3s1"`.
///
/// Returns `None` for non-APFS filesystems so non-container volumes count independently.
pub fn extract_apfs_pool_id(mnt_from: &str, fs_type: &str) -> Option<String> {
    if !fs_type.eq_ignore_ascii_case("apfs") {
        return None;
    }
    let trimmed = mnt_from.trim();
    let dev_part = trimmed
        .rsplit_once('@')
        .map(|(_, rhs)| rhs)
        .unwrap_or(trimmed);
    let dev_name = dev_part.strip_prefix("/dev/").unwrap_or(dev_part);
    let after_disk = dev_name.strip_prefix("disk")?;
    let digit_len = after_disk
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digit_len == 0 {
        return None;
    }
    let remainder = &after_disk[digit_len..];
    if !remainder.is_empty() && !remainder.starts_with('s') {
        return None;
    }
    Some(format!("disk{}", &after_disk[..digit_len]))
}

/// Filter mounted Darwin filesystems for the Overview drive cards.
///
/// - Always includes `"/"` (even though macOS 10.15+ mounts the Sealed System Volume with `MNT_RDONLY`).
/// - Includes local, read-write mounts under `"/Volumes/"` (excluding Time Machine local
///   snapshot mounts `"/Volumes/.timemachine/*"` and `"/Volumes/Recovery"`).
/// - Excludes virtual/pseudo filesystems (`devfs`, `autofs`, `nullfs`, `lifs`, etc.),
///   read-only `.dmg` installers, network mounts (`MNT_LOCAL` unset), `"/System/Volumes/*"`,
///   and `"/private/var/vm"`.
pub fn should_include_macos_mount(mount_point: &str, fs_type: &str, flags: u32) -> bool {
    let mp = mount_point.trim();
    if mp.is_empty() {
        return false;
    }
    let norm_mp = if mp == "/" {
        "/"
    } else {
        mp.trim_end_matches('/')
    };

    let fs_lower = fs_type.trim().to_ascii_lowercase();
    if matches!(
        fs_lower.as_str(),
        "devfs" | "autofs" | "nullfs" | "lifs" | "volfs" | "fdesc" | "procfs" | "synthesized"
    ) {
        return false;
    }

    if norm_mp == "/" {
        return true;
    }

    let mp_lower = norm_mp.to_ascii_lowercase();
    if mp_lower.starts_with("/system/volumes/")
        || mp_lower == "/system/volumes"
        || mp_lower == "/private/var/vm"
        || mp_lower.starts_with("/private/var/vm/")
    {
        return false;
    }

    let Some(rest) = mp_lower.strip_prefix("/volumes/") else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    if rest == ".timemachine"
        || rest.starts_with(".timemachine/")
        || rest == "recovery"
        || rest.starts_with("recovery/")
    {
        return false;
    }

    // Require local read-write volume under /Volumes/* (excludes DMGs and SMB/NFS shares).
    (flags & MNT_LOCAL) != 0 && (flags & MNT_RDONLY) == 0
}

pub fn format_macos_fs_type(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "apfs" => "APFS".into(),
        "hfs" => "HFS+".into(),
        "exfat" => "ExFAT".into(),
        "msdos" => "FAT32".into(),
        "ntfs" => "NTFS".into(),
        "" => String::new(),
        _ => trimmed.to_ascii_uppercase(),
    }
}

/// Parse the output buffer of `getattrlist(path, ATTR_VOL_INFO | ATTR_VOL_NAME, ...)`.
///
/// Layout: `[u32 length][i32 attr_dataoffset][u32 attr_length][...utf8 bytes + NUL]`,
/// where `attr_dataoffset` is relative to offset 4 (the start of `attrreference_t`).
pub fn parse_vol_name_attrbuf(buf: &[u8]) -> Option<String> {
    if buf.len() < 12 {
        return None;
    }
    let total_len = u32::from_ne_bytes(buf[0..4].try_into().ok()?) as usize;
    if total_len < 12 || total_len > buf.len() {
        return None;
    }
    let data_offset = i32::from_ne_bytes(buf[4..8].try_into().ok()?);
    let data_len = u32::from_ne_bytes(buf[8..12].try_into().ok()?) as usize;
    if data_offset < 0 || data_len == 0 {
        return None;
    }
    let start = 4usize.checked_add(data_offset as usize)?;
    let end = start.checked_add(data_len)?;
    if end > total_len {
        return None;
    }
    let raw = &buf[start..end];
    let nul_trimmed = raw.split(|&b| b == 0).next().unwrap_or(raw);
    if nul_trimmed.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(nul_trimmed).into_owned())
}

#[cfg(target_os = "macos")]
fn c_char_buf_to_string(buf: &[libc::c_char]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let bytes: Vec<u8> = buf[..len].iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(target_os = "macos")]
#[repr(align(8))]
struct AlignedVolBuf([u8; 1040]);

#[cfg(target_os = "macos")]
fn query_volume_name(mount_point: &str) -> Option<String> {
    let c_path = CString::new(mount_point).ok()?;
    let mut attrs: libc::attrlist = unsafe { std::mem::zeroed() };
    attrs.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    attrs.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_NAME;

    let mut buf = AlignedVolBuf([0u8; 1040]);
    let rc = unsafe {
        libc::getattrlist(
            c_path.as_ptr(),
            (&mut attrs as *mut libc::attrlist).cast::<libc::c_void>(),
            buf.0.as_mut_ptr().cast::<libc::c_void>(),
            buf.0.len(),
            0u32,
        )
    };
    if rc != 0 {
        return None;
    }
    parse_vol_name_attrbuf(&buf.0)
}

#[cfg(target_os = "macos")]
pub fn list_macos_drives() -> CoreResult<Vec<DriveInfo>> {
    let needed = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if needed < 0 {
        return Err(CoreError::Io(std::io::Error::last_os_error()));
    }
    if needed == 0 {
        return Ok(Vec::new());
    }

    // Add headroom in case a volume mounts between the count query and fetch.
    let cap = (needed as usize).saturating_add(8);
    let mut stats: Vec<libc::statfs> = (0..cap).map(|_| unsafe { std::mem::zeroed() }).collect();
    let buf_bytes = i32::try_from(stats.len().saturating_mul(std::mem::size_of::<libc::statfs>()))
        .unwrap_or(i32::MAX);

    let actual = unsafe { libc::getfsstat(stats.as_mut_ptr(), buf_bytes, libc::MNT_NOWAIT) };
    if actual < 0 {
        return Err(CoreError::Io(std::io::Error::last_os_error()));
    }

    let count = (actual as usize).min(stats.len());
    let mut drives = Vec::new();

    for sfs in &stats[..count] {
        let mount_point = c_char_buf_to_string(&sfs.f_mntonname);
        let fs_type_raw = c_char_buf_to_string(&sfs.f_fstypename);
        if !should_include_macos_mount(&mount_point, &fs_type_raw, sfs.f_flags) {
            continue;
        }

        let mnt_from = c_char_buf_to_string(&sfs.f_mntfromname);
        let bsize = u64::from(sfs.f_bsize);
        let total_bytes = sfs.f_blocks.saturating_mul(bsize);
        let free_bytes = sfs.f_bavail.saturating_mul(bsize);
        let cluster_size = if sfs.f_bsize > 0 {
            sfs.f_bsize
        } else {
            DEFAULT_CLUSTER_SIZE
        };

        let label = if mount_point == "/" {
            query_volume_name("/").unwrap_or_else(|| "Macintosh HD".into())
        } else {
            query_volume_name(&mount_point).unwrap_or_else(|| {
                mount_point
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&mount_point)
                    .to_owned()
            })
        };

        let storage_pool_id = extract_apfs_pool_id(&mnt_from, &fs_type_raw);

        drives.push(DriveInfo {
            root: mount_point,
            label,
            fs_type: format_macos_fs_type(&fs_type_raw),
            total_bytes,
            free_bytes,
            cluster_size,
            mft_eligible: false,
            storage_pool_id,
        });
    }

    drives.sort_by(|a, b| {
        let a_root = a.root == "/";
        let b_root = b.root == "/";
        b_root
            .cmp(&a_root)
            .then_with(|| a.root.to_lowercase().cmp(&b.root.to_lowercase()))
    });

    Ok(drives)
}

#[cfg(target_os = "macos")]
pub fn query_macos_cluster_size(path: &Path) -> u32 {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return DEFAULT_CLUSTER_SIZE;
    };
    let mut sfs: libc::statfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statfs(c_path.as_ptr(), &mut sfs) };
    if rc == 0 && sfs.f_bsize > 0 {
        sfs.f_bsize
    } else {
        DEFAULT_CLUSTER_SIZE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_drives_filter_excludes_dmg_network_and_virtual_mounts() {
        assert!(should_include_macos_mount("/", "apfs", MNT_LOCAL));
        assert!(should_include_macos_mount(
            "/",
            "apfs",
            MNT_LOCAL | MNT_RDONLY
        ));
        assert!(should_include_macos_mount("/Volumes/SSD", "apfs", MNT_LOCAL));
        assert!(!should_include_macos_mount(
            "/Volumes/Installer",
            "hfs",
            MNT_LOCAL | MNT_RDONLY
        ));
        assert!(!should_include_macos_mount("/Volumes/NAS", "smbfs", 0));
        assert!(!should_include_macos_mount(
            "/Volumes/.timemachine/abc",
            "apfs",
            MNT_LOCAL
        ));
        assert!(!should_include_macos_mount(
            "/Volumes/Recovery",
            "apfs",
            MNT_LOCAL
        ));
        assert!(!should_include_macos_mount(
            "/System/Volumes/Data",
            "apfs",
            MNT_LOCAL
        ));
        assert!(!should_include_macos_mount("/dev", "devfs", MNT_LOCAL));
        assert!(!should_include_macos_mount(
            "/private/var/vm",
            "apfs",
            MNT_LOCAL
        ));
    }

    #[test]
    fn extract_apfs_pool_id_groups_container_slices() {
        assert_eq!(
            extract_apfs_pool_id("/dev/disk3s5", "apfs"),
            Some("disk3".into())
        );
        assert_eq!(
            extract_apfs_pool_id("/dev/disk3s1s1", "apfs"),
            Some("disk3".into())
        );
        assert_eq!(
            extract_apfs_pool_id("com.apple.os.update-abc123@/dev/disk3s1", "apfs"),
            Some("disk3".into())
        );
        assert_eq!(
            extract_apfs_pool_id("/dev/disk12s2", "APFS"),
            Some("disk12".into())
        );
        assert_eq!(extract_apfs_pool_id("/dev/disk4s1", "exfat"), None);
        assert_eq!(extract_apfs_pool_id("devfs", "devfs"), None);
    }

    #[test]
    fn parse_vol_name_attrbuf_extracts_utf8_name_and_rejects_malformed_buffers() {
        let name = b"Macintosh HD\0";
        let mut buf = Vec::new();
        let total_len = (12 + name.len()) as u32;
        buf.extend_from_slice(&total_len.to_ne_bytes());
        buf.extend_from_slice(&8i32.to_ne_bytes()); // offset from byte 4 -> byte 12
        buf.extend_from_slice(&(name.len() as u32).to_ne_bytes());
        buf.extend_from_slice(name);

        assert_eq!(
            parse_vol_name_attrbuf(&buf),
            Some("Macintosh HD".to_owned())
        );
        assert_eq!(parse_vol_name_attrbuf(&[]), None);
        assert_eq!(parse_vol_name_attrbuf(&buf[..10]), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_list_drives_returns_root_with_positive_capacity() {
        let drives = list_macos_drives().expect("list_macos_drives should succeed on macOS");
        let root = drives
            .iter()
            .find(|d| d.root == "/")
            .expect("expected root '/' drive in macOS drive list");
        assert!(root.total_bytes > 0, "expected '/' total_bytes > 0");
        assert!(root.cluster_size > 0, "expected '/' cluster_size > 0");
        assert!(!root.mft_eligible);
        assert!(query_macos_cluster_size(Path::new("/")) > 0);
    }
}
