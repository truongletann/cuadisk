use serde::{Deserialize, Serialize};

pub mod macos;
pub mod path;
#[cfg(unix)]
pub mod posix_common;
#[cfg(windows)]
pub mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlatformOs {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ElevationModel {
    UacAdmin,
    FullDiskAccess,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DedupStrategy {
    NtfsHardlink,
    ApfsClone,
    PosixHardlink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TitlebarStyle {
    CustomWindows,
    MacosOverlay,
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilities {
    pub os: PlatformOs,
    pub path_separator: String,
    pub titlebar_style: TitlebarStyle,
    pub elevation_model: ElevationModel,
    pub dedup_strategy: DedupStrategy,
    pub supports_mft: bool,
    pub supports_explorer_menu: bool,
    pub supports_portable_mode: bool,
    pub supports_system_bloat: bool,
    pub file_manager_name: String,
    pub trash_name: String,
    pub shortcut_modifier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskAccessStatus {
    pub granted: bool,
    pub model: ElevationModel,
    pub can_open_settings: bool,
    pub detail: Option<String>,
}

pub fn platform_capabilities_for(os: PlatformOs) -> PlatformCapabilities {
    match os {
        PlatformOs::Windows => PlatformCapabilities {
            os: PlatformOs::Windows,
            path_separator: "\\".into(),
            titlebar_style: TitlebarStyle::CustomWindows,
            elevation_model: ElevationModel::UacAdmin,
            dedup_strategy: DedupStrategy::NtfsHardlink,
            supports_mft: true,
            supports_explorer_menu: true,
            supports_portable_mode: true,
            supports_system_bloat: true,
            file_manager_name: "Explorer".into(),
            trash_name: "Recycle Bin".into(),
            shortcut_modifier: "Ctrl".into(),
        },
        PlatformOs::Macos => PlatformCapabilities {
            os: PlatformOs::Macos,
            path_separator: "/".into(),
            titlebar_style: TitlebarStyle::MacosOverlay,
            elevation_model: ElevationModel::FullDiskAccess,
            dedup_strategy: DedupStrategy::ApfsClone,
            supports_mft: false,
            supports_explorer_menu: false,
            supports_portable_mode: false,
            supports_system_bloat: true,
            file_manager_name: "Finder".into(),
            trash_name: "Trash".into(),
            shortcut_modifier: "⌘".into(),
        },
        PlatformOs::Linux => PlatformCapabilities {
            os: PlatformOs::Linux,
            path_separator: "/".into(),
            titlebar_style: TitlebarStyle::Native,
            elevation_model: ElevationModel::None,
            dedup_strategy: DedupStrategy::PosixHardlink,
            supports_mft: false,
            supports_explorer_menu: false,
            supports_portable_mode: false,
            supports_system_bloat: false,
            file_manager_name: "Files".into(),
            trash_name: "Trash".into(),
            shortcut_modifier: "Ctrl".into(),
        },
    }
}

pub fn current_platform_capabilities() -> PlatformCapabilities {
    #[cfg(windows)]
    {
        platform_capabilities_for(PlatformOs::Windows)
    }
    #[cfg(target_os = "macos")]
    {
        platform_capabilities_for(PlatformOs::Macos)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        platform_capabilities_for(PlatformOs::Linux)
    }
}

pub fn check_disk_access() -> DiskAccessStatus {
    #[cfg(windows)]
    {
        windows::check_disk_access()
    }
    #[cfg(target_os = "macos")]
    {
        macos::access::check_disk_access()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        DiskAccessStatus {
            granted: true,
            model: ElevationModel::None,
            can_open_settings: false,
            detail: None,
        }
    }
}

pub fn open_disk_access_settings() -> crate::CoreResult<()> {
    #[cfg(windows)]
    {
        windows::open_disk_access_settings()
    }
    #[cfg(target_os = "macos")]
    {
        macos::access::open_disk_access_settings()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Err(crate::CoreError::Other(
            "open_disk_access_settings is only supported on macOS".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_capabilities_serializes_with_camel_case_keys_for_all_os_profiles() {
        let win = platform_capabilities_for(PlatformOs::Windows);
        let win_json = serde_json::to_string(&win).unwrap();
        for expected in [
            "\"os\":\"windows\"",
            "\"pathSeparator\":\"\\\\\"",
            "\"titlebarStyle\":\"customWindows\"",
            "\"elevationModel\":\"uacAdmin\"",
            "\"dedupStrategy\":\"ntfsHardlink\"",
            "\"supportsMft\":true",
            "\"supportsExplorerMenu\":true",
            "\"supportsPortableMode\":true",
            "\"supportsSystemBloat\":true",
            "\"fileManagerName\":\"Explorer\"",
            "\"trashName\":\"Recycle Bin\"",
            "\"shortcutModifier\":\"Ctrl\"",
        ] {
            assert!(win_json.contains(expected), "missing {expected} in {win_json}");
        }
        assert_eq!(serde_json::from_str::<PlatformCapabilities>(&win_json).unwrap(), win);

        let mac = platform_capabilities_for(PlatformOs::Macos);
        let mac_json = serde_json::to_string(&mac).unwrap();
        for expected in [
            "\"os\":\"macos\"",
            "\"pathSeparator\":\"/\"",
            "\"titlebarStyle\":\"macosOverlay\"",
            "\"elevationModel\":\"fullDiskAccess\"",
            "\"dedupStrategy\":\"apfsClone\"",
            "\"supportsMft\":false",
            "\"supportsExplorerMenu\":false",
            "\"supportsPortableMode\":false",
            "\"supportsSystemBloat\":true",
            "\"fileManagerName\":\"Finder\"",
            "\"trashName\":\"Trash\"",
            "\"shortcutModifier\":\"⌘\"",
        ] {
            assert!(mac_json.contains(expected), "missing {expected} in {mac_json}");
        }
        assert_eq!(serde_json::from_str::<PlatformCapabilities>(&mac_json).unwrap(), mac);

        let linux = platform_capabilities_for(PlatformOs::Linux);
        let linux_json = serde_json::to_string(&linux).unwrap();
        for expected in [
            "\"os\":\"linux\"",
            "\"pathSeparator\":\"/\"",
            "\"titlebarStyle\":\"native\"",
            "\"elevationModel\":\"none\"",
            "\"dedupStrategy\":\"posixHardlink\"",
            "\"supportsMft\":false",
            "\"supportsExplorerMenu\":false",
            "\"supportsPortableMode\":false",
            "\"supportsSystemBloat\":false",
            "\"fileManagerName\":\"Files\"",
            "\"trashName\":\"Trash\"",
            "\"shortcutModifier\":\"Ctrl\"",
        ] {
            assert!(
                linux_json.contains(expected),
                "missing {expected} in {linux_json}"
            );
        }
        assert_eq!(
            serde_json::from_str::<PlatformCapabilities>(&linux_json).unwrap(),
            linux
        );
    }

    #[test]
    fn disk_access_status_serializes_with_camel_case_keys() {
        let status = DiskAccessStatus {
            granted: false,
            model: ElevationModel::FullDiskAccess,
            can_open_settings: true,
            detail: Some("Full Disk Access required".into()),
        };
        let json = serde_json::to_string(&status).unwrap();
        for expected in [
            "\"granted\":false",
            "\"model\":\"fullDiskAccess\"",
            "\"canOpenSettings\":true",
            "\"detail\":\"Full Disk Access required\"",
        ] {
            assert!(json.contains(expected), "missing {expected} in {json}");
        }
        assert_eq!(serde_json::from_str::<DiskAccessStatus>(&json).unwrap(), status);
    }

    #[test]
    fn current_platform_capabilities_matches_host_target() {
        let caps = current_platform_capabilities();
        #[cfg(windows)]
        assert_eq!(caps.os, PlatformOs::Windows);
        #[cfg(target_os = "macos")]
        assert_eq!(caps.os, PlatformOs::Macos);
        #[cfg(not(any(windows, target_os = "macos")))]
        assert_eq!(caps.os, PlatformOs::Linux);
    }

    #[test]
    fn check_disk_access_matches_host_elevation_model() {
        let status = check_disk_access();
        #[cfg(windows)]
        {
            assert_eq!(status.model, ElevationModel::UacAdmin);
            assert!(!status.can_open_settings);
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(status.model, ElevationModel::FullDiskAccess);
            assert!(status.can_open_settings);
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            assert_eq!(status.model, ElevationModel::None);
            assert!(status.granted);
            assert!(!status.can_open_settings);
            assert!(open_disk_access_settings().is_err());
        }
    }
}
