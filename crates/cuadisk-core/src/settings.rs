use std::collections::HashMap;
#[cfg(not(target_os = "macos"))]
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::export::write_atomic;
use crate::scanner::to_extended_path;
use crate::{CoreError, CoreResult};

pub const PORTABLE_MARKER_FILE: &str = "cuadisk.portable";
pub const SETTINGS_FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub language: String,
    pub theme: String,
    pub always_elevate: bool,
    pub exclude_patterns: Vec<String>,
    pub extension_groups: HashMap<String, String>,
    pub explorer_menu_enabled: bool,
    pub snapshot_include_all_files: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
            theme: "dark".to_owned(),
            always_elevate: false,
            exclude_patterns: Vec::new(),
            extension_groups: HashMap::new(),
            explorer_menu_enabled: false,
            snapshot_include_all_files: false,
        }
    }
}

pub fn is_portable_mode(exe_dir: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = exe_dir;
        crate::platform::macos::settings::is_portable_mode()
    }
    #[cfg(not(target_os = "macos"))]
    {
        exe_dir.join(PORTABLE_MARKER_FILE).exists()
    }
}

pub fn resolve_settings_path(exe_dir: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let _ = exe_dir;
        crate::platform::macos::settings::resolve_settings_path()
    }
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA");
        resolve_settings_path_with_appdata(exe_dir, appdata.as_deref())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if is_portable_mode(exe_dir) {
            return exe_dir.join(SETTINGS_FILE_NAME);
        }
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg)
                    .join(crate::APP_NAME)
                    .join(SETTINGS_FILE_NAME);
            }
        }
        let appdata = std::env::var_os("APPDATA");
        resolve_settings_path_with_appdata(exe_dir, appdata.as_deref())
    }
}

#[cfg(not(target_os = "macos"))]
fn resolve_settings_path_with_appdata(exe_dir: &Path, appdata: Option<&OsStr>) -> PathBuf {
    if is_portable_mode(exe_dir) {
        return exe_dir.join(SETTINGS_FILE_NAME);
    }
    if let Some(dir) = appdata {
        if !dir.is_empty() {
            return PathBuf::from(dir)
                .join(crate::APP_NAME)
                .join(SETTINGS_FILE_NAME);
        }
    }
    exe_dir.join(SETTINGS_FILE_NAME)
}

pub fn load_settings(path: &Path) -> CoreResult<AppSettings> {
    let ext_path = to_extended_path(path);
    if !ext_path.exists() {
        return Ok(AppSettings::default());
    }
    let raw = std::fs::read_to_string(&ext_path)?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(AppSettings::default());
    }
    serde_json::from_str(trimmed)
        .map_err(|err| CoreError::InvalidInput(format!("invalid settings JSON: {err}")))
}

pub fn save_settings(path: &Path, settings: &AppSettings) -> CoreResult<()> {
    let json = serde_json::to_vec_pretty(settings)
        .map_err(|err| CoreError::Other(format!("failed to serialize settings: {err}")))?;
    write_atomic(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_marker_switches_settings_directory_next_to_exe() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!is_portable_mode(tmp.path()));

        #[cfg(target_os = "macos")]
        {
            std::fs::write(tmp.path().join("cuadisk.portable"), b"").unwrap();
            assert!(!is_portable_mode(tmp.path()));
            let mac_path = resolve_settings_path(tmp.path());
            assert!(!mac_path.starts_with(tmp.path()));
            assert!(mac_path.ends_with(Path::new("cuadisk").join("settings.json")));
        }

        #[cfg(not(target_os = "macos"))]
        {
            let appdata_path = resolve_settings_path(tmp.path());
            if std::env::var_os("APPDATA").is_some_and(|v| !v.is_empty()) {
                assert!(!appdata_path.starts_with(tmp.path()));
                assert!(appdata_path.ends_with(Path::new("cuadisk").join("settings.json")));
            }

            let fallback = resolve_settings_path_with_appdata(tmp.path(), None);
            assert_eq!(fallback, tmp.path().join("settings.json"));

            std::fs::write(tmp.path().join("cuadisk.portable"), b"").unwrap();
            assert!(is_portable_mode(tmp.path()));
            let portable_path = resolve_settings_path(tmp.path());
            assert_eq!(portable_path, tmp.path().join("settings.json"));
        }
    }

    #[test]
    fn load_settings_returns_defaults_when_missing_and_roundtrips_json() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested").join("settings.json");

        let defaults = load_settings(&path).unwrap();
        assert_eq!(defaults.language, "en");
        assert_eq!(defaults.theme, "dark");
        assert!(!defaults.always_elevate);
        assert!(defaults.exclude_patterns.is_empty());
        assert!(defaults.extension_groups.is_empty());
        assert!(!defaults.explorer_menu_enabled);
        assert!(!defaults.snapshot_include_all_files);

        // Also tolerate UTF-8 BOM written by Windows Notepad / PowerShell 5.1.
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "\u{feff}{\"language\":\"en\",\"theme\":\"light\"}").unwrap();
        let bom_loaded = load_settings(&path).unwrap();
        assert_eq!(bom_loaded.theme, "light");

        let mut custom = AppSettings {
            language: "en".into(),
            theme: "light".into(),
            always_elevate: true,
            exclude_patterns: vec!["**/node_modules/**".into(), "*.tmp".into()],
            extension_groups: HashMap::from([("vtt".into(), "video".into())]),
            explorer_menu_enabled: true,
            snapshot_include_all_files: true,
        };
        save_settings(&path, &custom).unwrap();
        assert!(path.exists());

        let loaded = load_settings(&path).unwrap();
        assert_eq!(loaded, custom);

        custom.theme = "dark".into();
        save_settings(&path, &custom).unwrap();
        assert_eq!(load_settings(&path).unwrap().theme, "dark");
    }

    #[test]
    fn app_settings_json_uses_camel_case_and_fills_missing_fields_with_defaults() {
        let raw = r#"{ "language": "en", "alwaysElevate": true }"#;
        let parsed: AppSettings = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.language, "en");
        assert_eq!(parsed.theme, "dark");
        assert!(parsed.always_elevate);
        assert!(!parsed.snapshot_include_all_files);
    }
}
